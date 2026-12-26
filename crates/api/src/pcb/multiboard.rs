// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) pcbnew/api/api_pcb_multiboard.cpp.

use std::path::{Path, PathBuf};

use kelvin_engine::atomic_file;
use kelvin_engine::core::{AppRequest, Engine};
use kelvin_engine::multiboard::assembly::{assembly_interferences, mated_pin_alignment, resolve_connector_mates, Assembly};
use kelvin_engine::multiboard::solids::solid_collisions;
use kelvin_engine::multiboard::discovery::{auto_map_entry_pins, discover_child_module};
use kelvin_engine::multiboard::eco::{actions_json, apply_import, import_eco, pad_nets, push_eco, EcoAction};
use kelvin_engine::multiboard::erc::{accept_net_names, cross_board_erc, reverse_connection_pinout, swap_connection_pins, system_bom, system_netlist};
use kelvin_engine::multiboard::schematic::Schematic;
use kelvin_engine::same_file::same_file_on_disk;

use super::commit::staged_footprint;
use super::info::validate_document;
use super::{board, PcbHandler};
use crate::kiapi::backplane::assembly as mb;
use crate::kiapi::common::{ApiRequest, ApiResponseStatus, ApiStatusCode};
use crate::server::{bad_request, run, status, ApiResult};

type Checked<T> = Result<T, String>;

#[derive(Clone, Debug)]
pub struct UnsavedMultiBoard {
    pub path: PathBuf,
    pub source: String,
}

fn check(valid: bool, error: impl Into<String>) -> Checked<()> {
    if valid { Ok(()) } else { Err(error.into()) }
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

trait Document: Sized {
    fn parse(text: &str) -> Checked<Self>;
    fn load(path: &Path) -> Checked<Self>;
    fn to_sexpr(&self) -> String;
    fn set_base(&mut self, folder: &Path);
    fn verified(&self) -> Checked<()>;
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

    fn verified(&self) -> Checked<()> {
        self.verify()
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
                let maps = auto_map_entry_pins(self.endpoint(&ends.from_module, &ends.from_entry)?, self.endpoint(&ends.to_module, &ends.to_entry)?);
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

    fn verified(&self) -> Checked<()> {
        self.verify()
    }

    fn edit(&mut self, edit: &mb::Edit) -> Checked<()> {
        if edit.action == "resolve" {
            self.verified()?;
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
    document.verified()?;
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
    pub fn set_multi_boards(&mut self, unsaved: Vec<UnsavedMultiBoard>) {
        self.multi_boards = unsaved;
    }

    fn source_of(&self, path: &Path, source: String) -> String {
        let shown = self.multi_boards.iter().find(|open| same_file_on_disk(&open.path, path)).filter(|_| source.is_empty());
        shown.map_or(source, |open| open.source.clone())
    }

    fn push_to_pads(&mut self, engine: &mut Engine, connection: u64, client: &str, schematic: &Schematic, actions: &[EcoAction]) -> Result<(), ApiResponseStatus> {
        if self.commits.any_active() {
            return Err(bad_request("Editor is busy"));
        }
        let (path, live) = board(engine)?;
        let changed = pad_nets(schematic, actions, path, live).map_err(bad_request)?;
        let footprints: Vec<_> = changed.pads.into_iter().filter_map(|(id, pin, net)| Some((live.footprints.iter().find(|footprint| footprint.uuid == id)?.clone(), pin, net))).collect();
        let pending = self.commits.current(connection, client);
        for (footprint, pin, net) in footprints {
            staged_footprint(pending, &footprint).pads.iter_mut().filter(|pad| pad.number == pin).for_each(|pad| pad.net = net);
        }
        pending.nets = Some(changed.nets);
        self.commits.push(engine, connection, client, "Multi-board connector ECO")
    }

    fn apply_multi_board_eco(&mut self, engine: &mut Engine, connection: u64, client: &str, request: &mb::ApplyMultiBoardEco) -> Result<mb::MultiBoardResponse, ApiResponseStatus> {
        validate_document(engine, request.board.as_ref())?;
        let (path, is_schematic) = document_path(&request.path).map_err(bad_request)?;
        check(is_schematic, "ECO requires a multi-board schematic").map_err(bad_request)?;
        let mut schematic: Schematic = open(&path, &self.source_of(&path, request.source.clone())).map_err(bad_request)?;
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
                let (source, out) = (self.source_of(&path, String::new()), mb::MultiBoardResponse::default());
                let read = if is_schematic { open::<Schematic>(&path, &source).map(|document| answer(&document, out)) } else { open::<Assembly>(&path, &source).map(|document| answer(&document, out)) };
                read.map_err(bad_request)
            }),
            "EditMultiBoard" => run(request, |_, mut request: mb::EditMultiBoard| {
                validate_document(engine, request.board.as_ref())?;
                let (path, is_schematic) = document_path(&request.path).map_err(bad_request)?;
                if request.save && self.commits.any_active() {
                    return Err(bad_request("Editor is busy"));
                }
                if request.save && self.multi_boards.iter().any(|open| same_file_on_disk(&open.path, &path)) {
                    return Err(bad_request("Editor contains unsaved changes"));
                }
                request.source = self.source_of(&path, request.source);
                if is_schematic { edited::<Schematic>(&path, &request) } else { edited::<Assembly>(&path, &request) }.map_err(bad_request)
            }),
            "ValidateMultiBoard" => run(request, |_, mut request: mb::ValidateMultiBoard| {
                validate_document(engine, request.board.as_ref())?;
                let (path, is_schematic) = document_path(&request.path).map_err(bad_request)?;
                request.source = self.source_of(&path, request.source);
                if is_schematic { validated::<Schematic>(&path, &request) } else { validated::<Assembly>(&path, &request) }.map_err(bad_request)
            }),
            "ApplyMultiBoardEco" => run(request, |client, request| self.apply_multi_board_eco(engine, connection, client, &request)),
            "OpenMultiBoardEditor" => run(request, |_, request: mb::OpenMultiBoardEditor| -> Result<mb::MultiBoardResponse, _> {
                validate_document(engine, request.board.as_ref())?;
                if !engine.app_hosted() {
                    return Err(status(ApiStatusCode::AsUnimplemented, "OpenMultiBoardEditor is not available in headless mode"));
                }
                let (path, is_schematic) = document_path(&request.path).map_err(bad_request)?;
                if self.multi_boards.iter().any(|open| !same_file_on_disk(&open.path, &path)) {
                    return Err(bad_request("Editor contains unsaved changes"));
                }
                let (source, out) = (self.source_of(&path, String::new()), mb::MultiBoardResponse::default());
                let shown = if is_schematic { open::<Schematic>(&path, &source).map(|document| answer(&document, out)) } else { open::<Assembly>(&path, &source).map(|document| answer(&document, out)) };
                let shown = shown.map_err(bad_request)?;
                engine.post_app_request(AppRequest::OpenMultiBoard(path));
                Ok(shown)
            }),
            _ => return None,
        })
    }
}
