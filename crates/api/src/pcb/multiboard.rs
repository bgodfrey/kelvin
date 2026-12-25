// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) pcbnew/api/api_pcb_multiboard.cpp.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use kelvin_engine::atomic_file;
use kelvin_engine::core::Engine;
use kelvin_engine::multiboard::assembly::{assembly_interferences, mated_pin_alignment, resolve_connector_mates, Assembly};
use kelvin_engine::multiboard::solids::solid_collisions;
use kelvin_engine::multiboard::discovery::{auto_map_entry_pins, discover_child_module};
use kelvin_engine::multiboard::eco::{actions_json, apply_import, import_eco, push_eco, EcoAction};
use kelvin_engine::multiboard::erc::{accept_net_names, cross_board_erc, reverse_connection_pinout, swap_connection_pins, system_bom, system_netlist};
use kelvin_engine::multiboard::schematic::{BoardEntry, Schematic};
use kelvin_engine::same_file::same_file_on_disk;

use super::commit::staged_footprint;
use super::info::validate_document;
use super::{board, PcbHandler};
use crate::kiapi::backplane::assembly as mb;
use crate::kiapi::common::{ApiRequest, ApiResponseStatus, ApiStatusCode};
use crate::server::{bad_request, run, status, ApiResult};

type Checked<T> = Result<T, String>;

fn check(valid: bool, error: impl Into<String>) -> Checked<()> {
    if valid { Ok(()) } else { Err(error.into()) }
}

fn unique_keys<'a>(keys: impl Iterator<Item = &'a String>) -> Checked<()> {
    let mut seen = HashSet::new();
    keys.into_iter().try_for_each(|key| check(!key.is_empty() && seen.insert(key), format!("Missing or duplicate key: {key}")))
}

fn change<T: Clone>(records: &mut Vec<T>, edit: &mb::Edit, parsed: &[T], key: fn(&T) -> &String) -> Checked<()> {
    check(!edit.id.is_empty(), "Specify the record id")?;
    let found = records.iter().position(|record| *key(record) == edit.id);
    check(found.is_none() == (edit.action == "create"), format!("Unknown or duplicate id: {}", edit.id))?;
    if let (Some(index), "delete") = (found, edit.action.as_str()) {
        records.remove(index);
        return Ok(());
    }
    let [record] = parsed else { return Err("Expected one record matching id".to_owned()) };
    check(*key(record) == edit.id, "Expected one record matching id")?;
    match (found, edit.action.as_str()) {
        (None, _) => records.push(record.clone()),
        (Some(index), "update") => records[index] = record.clone(),
        _ => return Err("Invalid edit action".to_owned()),
    }
    Ok(())
}

fn entry<'a>(schematic: &'a Schematic, module: &str, reference: &str) -> Checked<&'a BoardEntry> {
    schematic.module(module).and_then(|module| module.entry(reference)).ok_or_else(|| format!("Unknown endpoint {module}.{reference}"))
}

trait Document: Sized {
    fn parse(text: &str) -> Checked<Self>;
    fn load(path: &Path) -> Checked<Self>;
    fn to_sexpr(&self) -> String;
    fn set_base(&mut self, folder: &Path);
    fn verify(&self) -> Checked<()>;
    fn edit(&mut self, edit: &mb::Edit) -> Checked<()>;
    fn validate(&mut self, min_clearance_mm: f64, out: &mut mb::MultiBoardResponse) -> Checked<()>;
    fn manifest(&self) -> String;
}

impl Document for Schematic {
    fn parse(text: &str) -> Checked<Schematic> {
        Schematic::parse(text)
    }

    fn load(path: &Path) -> Checked<Schematic> {
        Schematic::load(path)
    }

    fn to_sexpr(&self) -> String {
        Schematic::to_sexpr(self)
    }

    fn set_base(&mut self, folder: &Path) {
        self.base_dir = folder.to_path_buf();
    }

    fn verify(&self) -> Checked<()> {
        unique_keys(self.modules.iter().map(|module| &module.id))?;
        unique_keys(self.connections.iter().map(|connection| &connection.id))?;
        for module in &self.modules {
            unique_keys(module.entries.iter().map(|entry| &entry.reference))?;
            module.entries.iter().try_for_each(|entry| unique_keys(entry.pins.iter().map(|pin| &pin.number)))?;
        }
        for connection in &self.connections {
            let (from, to) = (entry(self, &connection.from_module, &connection.from_entry)?, entry(self, &connection.to_module, &connection.to_entry)?);
            let known = |entry: &BoardEntry, pin: &str| pin.is_empty() || entry.pin(pin).is_some();
            let whole = connection.pin_mappings.iter().all(|map| known(from, &map.from_pin) && known(to, &map.to_pin));
            check(whole, format!("Dangling pin mapping in {}", connection.id))?;
        }
        Ok(())
    }

    fn edit(&mut self, edit: &mb::Edit) -> Checked<()> {
        match (edit.kind.as_str(), edit.action.as_str()) {
            ("module", "discover") => {
                check(!edit.record.is_empty(), "Missing child path")?;
                let module = discover_child_module(&self.resolve_path(&edit.record), &self.base_dir, &edit.id);
                self.modules.push(module);
                return Ok(());
            }
            ("connection", action @ ("swap" | "reverse" | "accept" | "auto_map")) => {
                let connection = self.connection_mut(&edit.id).ok_or("Unknown connection")?;
                if action == "swap" {
                    return check(swap_connection_pins(connection, edit.row_a as usize, edit.row_b as usize), "Cannot swap pins");
                }
                if action == "reverse" {
                    return check(reverse_connection_pinout(connection), "Cannot reverse pins");
                }
                if action == "accept" {
                    return check(accept_net_names(connection, &edit.record.split_whitespace().collect::<Vec<_>>()), "Unknown from-pin to accept");
                }
                let ends = connection.clone();
                let maps = auto_map_entry_pins(entry(self, &ends.from_module, &ends.from_entry)?, entry(self, &ends.to_module, &ends.to_entry)?);
                self.connection_mut(&edit.id).ok_or("Unknown connection")?.pin_mappings = maps;
                return Ok(());
            }
            _ => {}
        }
        let record = match edit.kind.as_str() {
            "pin" => format!("(module M (entry J {}))", edit.record),
            "entry" => format!("(module M {})", edit.record),
            _ => edit.record.clone(),
        };
        let parsed = Schematic::parse(&format!("(kicad_mbsch {record})"))?;
        if edit.kind == "module" {
            return change(&mut self.modules, edit, &parsed.modules, |module| &module.id);
        }
        if edit.kind == "connection" {
            return change(&mut self.connections, edit, &parsed.connections, |connection| &connection.id);
        }
        let module = self.module_mut(&edit.module_id).ok_or("Unknown parent module")?;
        let entries = parsed.modules.first().map(|module| module.entries.as_slice()).unwrap_or_default();
        match edit.kind.as_str() {
            "entry" => change(&mut module.entries, edit, entries, |entry| &entry.reference),
            "pin" => {
                let parent = module.entry_mut(&edit.entry).ok_or("Unknown parent entry")?;
                change(&mut parent.pins, edit, entries.first().map(|entry| entry.pins.as_slice()).unwrap_or_default(), |pin| &pin.number)
            }
            _ => Err("Unknown schematic record".to_owned()),
        }
    }

    fn validate(&mut self, _: f64, out: &mut mb::MultiBoardResponse) -> Checked<()> {
        out.erc_json = cross_board_erc(self);
        out.import_diff_json = actions_json(&import_eco(self));
        out.push_diff_json = actions_json(&push_eco(self));
        out.netlist_json = system_netlist(self);
        out.bom_json = system_bom(self);
        Ok(())
    }

    fn manifest(&self) -> String {
        String::new()
    }
}

impl Document for Assembly {
    fn parse(text: &str) -> Checked<Assembly> {
        Assembly::parse(text)
    }

    fn load(path: &Path) -> Checked<Assembly> {
        Assembly::load(path)
    }

    fn to_sexpr(&self) -> String {
        Assembly::to_sexpr(self)
    }

    fn set_base(&mut self, folder: &Path) {
        self.base_dir = folder.to_path_buf();
    }

    fn verify(&self) -> Checked<()> {
        unique_keys(self.instances.iter().map(|instance| &instance.id))?;
        unique_keys(self.mates.iter().map(|mate| &mate.id))?;
        let whole = |mate: &&kelvin_engine::multiboard::assembly::Mate| self.instance(&mate.from_instance).is_none() || self.instance(&mate.to_instance).is_none();
        self.mates.iter().find(whole).map_or(Ok(()), |mate| Err(format!("Dangling mate: {}", mate.id)))
    }

    fn edit(&mut self, edit: &mb::Edit) -> Checked<()> {
        if edit.action == "resolve" {
            self.verify()?;
            return resolve_connector_mates(self);
        }
        let parsed = Assembly::parse(&format!("(kicad_mbasm {})", edit.record))?;
        match edit.kind.as_str() {
            "instance" => change(&mut self.instances, edit, &parsed.instances, |instance| &instance.id),
            "mate" => change(&mut self.mates, edit, &parsed.mates, |mate| &mate.id),
            _ => Err("Unknown assembly record".to_owned()),
        }
    }

    fn validate(&mut self, min_clearance_mm: f64, out: &mut mb::MultiBoardResponse) -> Checked<()> {
        check(min_clearance_mm.is_finite() && min_clearance_mm >= 0.0, "Invalid clearance")?;
        let hits = if min_clearance_mm > 0.0 { assembly_interferences(self, min_clearance_mm)? } else { solid_collisions(self)? };
        out.collisions = hits.into_iter().map(|hit| mb::Collision {
            first_instance: hit.first.0,
            first_component: hit.first.1,
            second_instance: hit.second.0,
            second_component: hit.second.1,
            clearance_mm: hit.clearance_mm,
            from_box: hit.from_box,
        }).collect();
        if self.schematic_path.is_empty() {
            return Ok(());
        }
        let schematic = Schematic::load(&self.resolve_path(&self.schematic_path))?;
        out.alignment = mated_pin_alignment(&schematic, self).into_iter().map(|pin| mb::Alignment {
            mate_id: pin.mate_id,
            from_pin: pin.from_pin,
            to_pin: pin.to_pin,
            lateral_error_mm: pin.lateral_error_mm,
            z_gap_mm: pin.z_gap_mm,
            aligned: pin.aligned,
        }).collect();
        Ok(())
    }

    fn manifest(&self) -> String {
        self.manifest_json()
    }
}

fn open<D: Document>(path: &Path, source: &str) -> Checked<D> {
    let mut document = if source.is_empty() { D::load(path)? } else { D::parse(source)? };
    document.set_base(path.parent().unwrap_or(Path::new("")));
    Ok(document)
}

fn answer<D: Document>(document: &D, mut out: mb::MultiBoardResponse) -> mb::MultiBoardResponse {
    out.source = document.to_sexpr();
    out.manifest_json = document.manifest();
    out
}

fn edited<D: Document>(path: &Path, request: &mb::EditMultiBoard) -> Checked<mb::MultiBoardResponse> {
    let mut document: D = open(path, &request.source)?;
    if !request.expected_source.is_empty() {
        check(request.expected_source == D::load(path)?.to_sexpr(), "Multi-board document has changed")?;
    }
    request.edits.iter().try_for_each(|edit| document.edit(edit))?;
    document.verify()?;
    if request.save {
        atomic_file::write_text(path, &document.to_sexpr()).map_err(|error| error.to_string())?;
    }
    Ok(answer(&document, mb::MultiBoardResponse::default()))
}

fn validated<D: Document>(path: &Path, request: &mb::ValidateMultiBoard) -> Checked<mb::MultiBoardResponse> {
    let mut document: D = open(path, &request.source)?;
    let mut out = mb::MultiBoardResponse::default();
    document.validate(request.min_clearance_mm, &mut out)?;
    Ok(answer(&document, out))
}

fn document_path(path: &str) -> Checked<(PathBuf, bool)> {
    let path = std::path::absolute(path).map_err(|error| error.to_string())?;
    match path.extension().and_then(|extension| extension.to_str()) {
        Some("kicad_mbsch") => Ok((path, true)),
        Some("kicad_mbasm") => Ok((path, false)),
        _ => Err("Expected .kicad_mbsch or .kicad_mbasm".to_owned()),
    }
}

fn selected_actions(request: &mb::ApplyMultiBoardEco, schematic: &Schematic) -> Checked<Vec<EcoAction>> {
    let actions = if request.push_to_board { push_eco(schematic) } else { import_eco(schematic) };
    check(request.expected_diff_json == actions_json(&actions), "Stale ECO preview")?;
    check(!request.action_ids.is_empty(), "Select ECO action IDs")?;
    check(request.action_ids.iter().all(|id| actions.iter().any(|action| action.id == *id)), "Unknown ECO action ID")?;
    Ok(actions.into_iter().filter(|action| request.action_ids.contains(&action.id)).collect())
}

impl PcbHandler {
    fn push_to_pads(&mut self, engine: &mut Engine, connection: u64, client: &str, schematic: &Schematic, actions: &[EcoAction]) -> Result<(), ApiResponseStatus> {
        if self.commits.any_active() {
            return Err(bad_request("Editor is busy"));
        }
        schematic.verify().map_err(bad_request)?;
        let (path, live) = board(engine)?;
        let mut nets = live.nets.clone();
        let mut footprints = Vec::new();
        for action in actions {
            let module = schematic.module(&action.module_id).filter(|module| same_file_on_disk(&schematic.resolve_path(&module.pcb_path), path));
            module.ok_or_else(|| bad_request("Target the open child PCB for every selected action"))?;
            let found = live.footprints.iter().find(|footprint| footprint.reference() == action.entry && !footprint.locked);
            let footprint = found.ok_or_else(|| bad_request("Missing or locked connector"))?;
            let known = nets.iter().position(|net| *net == action.new_value);
            let net = known.unwrap_or_else(|| {
                nets.push(action.new_value.clone());
                nets.len() - 1
            });
            let pads: Vec<_> = footprint.pads.iter().filter(|pad| pad.number == action.pin).collect();
            let as_expected = |net: &str| action.old_value == if net.is_empty() { "(unconnected)" } else { net };
            if pads.is_empty() {
                return Err(bad_request(format!("Missing pad: {}", action.target())));
            }
            if pads.iter().any(|pad| !as_expected(live.net_name(pad.net))) {
                return Err(bad_request(format!("Locked or changed pad: {}", action.target())));
            }
            footprints.push((footprint.clone(), &action.pin, net as i32));
        }
        let pending = self.commits.current(connection, client);
        for (footprint, pin, net) in footprints {
            staged_footprint(pending, &footprint).pads.iter_mut().filter(|pad| pad.number == *pin).for_each(|pad| pad.net = net);
        }
        pending.nets = Some(nets);
        self.commits.push(engine, connection, client, "Multi-board connector ECO")
    }

    fn apply_multi_board_eco(&mut self, engine: &mut Engine, connection: u64, client: &str, request: &mb::ApplyMultiBoardEco) -> Result<mb::MultiBoardResponse, ApiResponseStatus> {
        validate_document(engine, request.board.as_ref())?;
        let (path, is_schematic) = document_path(&request.path).map_err(bad_request)?;
        check(is_schematic, "ECO requires a multi-board schematic").map_err(bad_request)?;
        let mut schematic: Schematic = open(&path, &request.source).map_err(bad_request)?;
        let actions = selected_actions(request, &schematic).map_err(bad_request)?;
        if request.push_to_board {
            self.push_to_pads(engine, connection, client, &schematic, &actions)?;
        } else {
            apply_import(&mut schematic, &actions).map_err(bad_request)?;
        }
        Ok(mb::MultiBoardResponse { source: schematic.to_sexpr(), ..Default::default() })
    }

    pub(super) fn handle_multiboard(&mut self, name: &str, request: &ApiRequest, engine: &mut Engine, connection: u64) -> Option<ApiResult> {
        Some(match name {
            "GetMultiBoard" => run(request, |_, request: mb::GetMultiBoard| {
                validate_document(engine, request.board.as_ref())?;
                let (path, is_schematic) = document_path(&request.path).map_err(bad_request)?;
                let out = mb::MultiBoardResponse::default();
                let read = if is_schematic { open::<Schematic>(&path, "").map(|document| answer(&document, out)) } else { open::<Assembly>(&path, "").map(|document| answer(&document, out)) };
                read.map_err(bad_request)
            }),
            "EditMultiBoard" => run(request, |_, request: mb::EditMultiBoard| {
                validate_document(engine, request.board.as_ref())?;
                let (path, is_schematic) = document_path(&request.path).map_err(bad_request)?;
                if request.save && self.commits.any_active() {
                    return Err(bad_request("Editor is busy"));
                }
                if is_schematic { edited::<Schematic>(&path, &request) } else { edited::<Assembly>(&path, &request) }.map_err(bad_request)
            }),
            "ValidateMultiBoard" => run(request, |_, request: mb::ValidateMultiBoard| {
                validate_document(engine, request.board.as_ref())?;
                let (path, is_schematic) = document_path(&request.path).map_err(bad_request)?;
                if is_schematic { validated::<Schematic>(&path, &request) } else { validated::<Assembly>(&path, &request) }.map_err(bad_request)
            }),
            "ApplyMultiBoardEco" => run(request, |client, request| self.apply_multi_board_eco(engine, connection, client, &request)),
            "OpenMultiBoardEditor" => run(request, |_, request: mb::OpenMultiBoardEditor| -> Result<mb::MultiBoardResponse, _> {
                validate_document(engine, request.board.as_ref())?;
                Err(status(ApiStatusCode::AsUnimplemented, "OpenMultiBoardEditor is not available in headless mode"))
            }),
            _ => return None,
        })
    }
}
