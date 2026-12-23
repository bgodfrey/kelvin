use crate::kicad11::notice;
use super::*;

#[derive(Debug, Default)]
pub struct BoardItems {
    pub(super) keys: Vec<Kiid>,
    pub(super) items: Vec<crate::pcb::expr::item::ItemId>,
    pub(super) shared: std::collections::BTreeMap<Kiid, Vec<crate::pcb::expr::item::ItemId>>,
}

impl BoardItems {
    pub fn get(&self, uuid: &Kiid) -> Option<&crate::pcb::expr::item::ItemId> {
        self.keys.binary_search(uuid).ok().map(|at| &self.items[at])
    }

    pub fn contains_key(&self, uuid: &Kiid) -> bool {
        self.keys.binary_search(uuid).is_ok()
    }

    pub fn sharing(&self, uuid: &Kiid) -> &[crate::pcb::expr::item::ItemId] {
        self.shared.get(uuid).map_or(&[], Vec::as_slice)
    }
}

impl Engine {
    pub fn open_with<T: Send>(path: &Path, early: impl FnOnce(Early<'_>) -> T + Send) -> Result<(Engine, Option<T>), OpenError> {
        Engine::open_early(path, Some(early), &BTreeMap::new(), true)
    }

    pub fn load_errors(&self) -> Vec<String> {
        let sheets = self.design.schematic.iter().flat_map(|schematic| schematic.errors.iter());
        sheets.chain(&self.load_errors).cloned().collect()
    }

    pub fn unread_notices(&self) -> Vec<String> {
        let board = self.design.board.iter().filter_map(|(_, board)| notice(&board.unread()));
        let schematic = self.design.schematic.iter().filter_map(|schematic| notice(&schematic.kicad11_unseen()));
        board.chain(schematic).collect()
    }

    pub fn open(path: &Path) -> Result<Engine, OpenError> {
        Engine::open_early(path, None::<fn(Early<'_>)>, &BTreeMap::new(), false).map(|(engine, _)| engine)
    }

    pub fn open_draft(path: &Path, draft: &BTreeMap<PathBuf, Vec<u8>>) -> Result<Engine, String> {
        let (mut engine, _) = Self::open_early(path, None::<fn(Early<'_>)>, draft, false).map_err(|error| error.to_string())?;
        let design = engine.design();
        let screens = design.schematic.iter().flat_map(|s| (0..s.screens.len()).map(DocId::Screen));
        let docs = screens.chain(design.board.iter().map(|_| DocId::Board));
        let dirty: Vec<_> = docs.filter(|doc| draft.contains_key(design.file(*doc))).collect();
        if dirty.is_empty() || dirty.len() != draft.len() || !engine.load_errors().is_empty() {
            return Err(format!("Cannot load the full draft. The recovery copy is unchanged. {}", engine.load_errors().join(" ")));
        }
        for doc in dirty {
            engine.mark_unsaved(doc);
        }
        Ok(engine)
    }

    fn open_early<T: Send>(path: &Path, early: Option<impl FnOnce(Early<'_>) -> T + Send>, draft: &BTreeMap<PathBuf, Vec<u8>>, new_board: bool) -> Result<(Engine, Option<T>), OpenError> {
        crate::trace::mark("engine open: start");
        let mut load_errors = Vec::new();
        let path = std::path::absolute(path).map_err(|error| OpenError::Io { path: path.to_path_buf(), error })?;
        let path = sch::hierarchy::normalize(&path);
        let dir = path.parent().unwrap_or(Path::new("")).to_path_buf();
        let seen_at_start = DiskStamps::default();
        seen_at_start.note([path.as_path(), &path.with_extension("kicad_pro"), &path.with_extension("kicad_pcb"), &path.with_extension("kicad_sch")]);
        let extension = path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_string();
        if !["kicad_pro", "kicad_sch", "kicad_pcb", "kicad_wks"].contains(&extension.as_str()) {
            return Err(OpenError::Unsupported(path));
        }
        if extension == "kicad_wks" {
            return open_drawing_sheet(path, dir).map(|engine| (engine, None));
        }
        let sheets_from = |file: &Path| {
            if draft.is_empty() {
                return load_fixed(file);
            }
            sch::eeschema_helpers::load_schematic_with(file, |files, name| sch::hierarchy::load_sheets(files, name, false, draft)).map(|loaded| loaded.schematic)
        };
        let board_from = |file: PathBuf, prefetched| {
            let Some(bytes) = draft.get(&file) else { return load_board(file, prefetched) };
            load_board(file.clone(), Some((file, bytes.clone())))
        };
        let project_file = path.with_extension("kicad_pro");
        let (project, schematic, board) = if project_file.is_file() {
            match Project::open(&project_file) {
                Ok(project) => {
                    let guess = project_file.with_extension("kicad_pcb");
                    let prefetch = std::thread::spawn(move || std::fs::read(&guess).map(|bytes| (guess, bytes)));
                    crate::trace::mark("engine open: project opened");
                    let json = std::fs::read_to_string(&project_file).map_err(|error| OpenError::Io { path: project_file.clone(), error })?;
                    let sheets = sch::project_top_level_sheets(&json, &dir, &project.name);
                    let root = match sheets.is_empty() {
                        true => Some(project_file.with_extension("kicad_sch")).filter(|file| file.is_file()),
                        false => sheets.iter().map(|sheet| dir.join(&sheet.file_name)).find(|file| file.is_file()),
                    };
                    let (schematic, board) = rayon::join(
                        || root.map(|root| sheets_from(&root)),
                        || {
                            let prefetched = prefetch.join().ok().and_then(Result::ok);
                            project.board_file.clone().map(|file| board_from(file, prefetched))
                        },
                    );
                    crate::trace::mark("engine open: schematic and board loaded");
                    let schematic = match (schematic, extension.as_str()) {
                        (None, _) => None,
                        (Some(schematic), "kicad_sch") => Some(schematic.map_err(OpenError::Schematic)?),
                        (Some(schematic), _) => schematic.map_err(|error| load_errors.push(error.to_string())).ok(),
                    };
                    let board = match board {
                        Some(Ok(board)) => Some(board),
                        Some(Err(error)) if extension == "kicad_pcb" => return Err(error),
                        Some(Err(error)) => {
                            load_errors.push(error.to_string());
                            None
                        }
                        None => None,
                    };
                    (Some(project), schematic, board)
                }
                Err(error) if draft.is_empty() && project_file_damage(&error, &project_file) => {
                    load_errors.push(format!("{error}. Kelvin opened the design files without the project; the project file is left as it is."));
                    match open_without_project(&path, &extension, &mut load_errors) {
                        Ok((None, None)) => return Err(OpenError::Project(error)),
                        Ok((schematic, board)) => (None, schematic, board),
                        Err(error) => return Err(error),
                    }
                }
                Err(error) => return Err(OpenError::Project(error)),
            }
        } else if !path.is_file() {
            return Err(OpenError::Io { path, error: std::io::Error::from(std::io::ErrorKind::NotFound) });
        } else if extension == "kicad_sch" {
            (None, Some(sheets_from(&path).map_err(OpenError::Schematic)?), None)
        } else if extension == "kicad_pcb" {
            (None, None, Some(board_from(path, None)?))
        } else {
            return Err(OpenError::Io { path, error: std::io::Error::from(std::io::ErrorKind::NotFound) });
        };
        let (mut project, mut board) = (project, board);
        if new_board && board.is_none() && schematic.is_some() {
            board = project.as_ref().map(|project| project.path.with_extension("kicad_pcb")).map(|file| load_board(file.clone(), Some((file, crate::project::create::stub_board().into_bytes())))).transpose()?;
        }
        let legacy_view = board.as_ref().is_some_and(|(_, board)| board.legacy.visible_layers.is_some() || board.legacy.visible_items.is_some());
        let board_modified = legacy_view || board.as_ref().is_some_and(|(_, board)| board.legacy.design_settings_loaded);
        let mut settings_moved = false;
        if let (Some(project), Some((_, board))) = (project.as_mut(), board.as_mut()) {
            if board_project::legacy_settings_loaded(board) {
                board_project::set_project(&mut project.file, board);
                settings_moved = true;
            }
            let (layers, items) = (board.legacy.visible_layers.take(), board.legacy.visible_items.take());
            if layers.is_some() || items.is_some() {
                let name = format!("{}.kicad_prl", project.name);
                project.local_settings.get_or_insert_with(|| LocalSettings::new_default(&name)).set_legacy_view(layers, items.as_ref());
            }
        }
        let local_settings_moved = legacy_view && project.is_some();
        let board_project_pending = project.is_none() && board.is_some();
        if let Some(project) = project.as_mut() {
            embedded_sheets::sync_embedded_sheets_of(board.as_ref().map(|(_, board)| board), schematic.as_ref(), project);
            project.resolve_drawing_sheets();
        }
        crate::trace::mark("engine open: legacy and drawing sheets done");
        let mut board = board.map(|(file, mut board)| {
            if let Some(project) = &project {
                let settings = crate::pcb::design_settings::BoardDesignSettings::load(Some(&project.file), &board);
                settings.write_margins_to(&mut board);
                if settings.teardrop_t_junction.enabled
                    && let Err(error) = crate::pcb::zone_fill::identify_t_fillets(&mut board, &file, &project.file)
                {
                    load_errors.push(format!("{}: Cannot identify T-junction teardrops. {}", file.display(), checks::rules_error_text(error)));
                }
            }
            (file, Arc::new(board))
        });
        let seen = early.as_ref().and(board.as_ref()).map(|(_, board)| board.clone());
        let (early, connectivity, library_manager) = std::thread::scope(|scope| {
            let early = early.map(|early| {
                let args = Early { board: board.clone(), schematic: schematic.as_ref(), project: project.as_ref() };
                scope.spawn(move || early(args))
            });
            let libraries = scope.spawn(|| {
                let made = match &project {
                    Some(project) => LibraryManager::for_project(project),
                    None => LibraryManager::for_directory(Some(&dir)),
                };
                crate::trace::mark("engine open: libraries");
                made
            });
            let connectivity = board.as_mut().map(|(_, board)| design::board_connectivity(board));
            crate::trace::mark("engine open: connectivity built");
            let library_manager = libraries.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic));
            (early.map(|early| early.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic))), connectivity, library_manager)
        });
        drop(seen);
        crate::trace::mark("engine open: early joined");
        load_errors.extend(library_manager.problems().iter().map(|problem| format!("{}: {}", problem.table.display(), problem.message)));
        if let Some(project) = &project {
            load_errors.extend(project.problems.iter().cloned());
        }
        let (connectivity, stale) = connectivity.unzip();
        let board = board.zip(connectivity).map(|((file, board), connectivity)| (file, board, connectivity));
        let mut design = Design::new(dir, schematic, board, library_manager);
        if let Some(stale) = stale {
            design.rebuild_ratsnest_after_open(stale);
        }
        crate::trace::mark("engine open: design new");
        design.drc_rules = match design.drc_rules_file() {
            Some(file) => match crate::richio::read_utf8_text(&file) {
                Ok(text) => Some(text),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
                Err(error) => {
                    load_errors.push(format!("{}: {error}. DRC runs without its custom rules.", file.display()));
                    None
                }
            },
            None => None,
        };
        if let Some(project) = project.as_mut() {
            read_project_settings(&mut design, &project.file);
            settings_moved |= sch_project::update_project_bus_aliases(&design, &mut project.file);
            match crate::project::read_drawing_sheet(project.schematic_drawing_sheet_file.as_deref()) {
                Ok(sheet) => design.drawing_sheet = sheet,
                Err(error) => {
                    load_errors.push(format!("{error}. Kelvin uses the default drawing sheet for page output."));
                    design.drawing_sheet = crate::project::drawing_sheet::DrawingSheet::default_sheet();
                }
            }
            design.refdes_tracker.deserialize(project.file.get("schematic.used_designators").and_then(|value| value.as_str()).unwrap_or_default());
        }
        let fill_memo_owner = design.board.as_ref().map(|(file, _)| crate::pcb::zone_fill::FillMemoOwner::new(file.clone()));
        let mut engine = Engine {
            identity: Arc::default(),
            design,
            project,
            route: route_steps::RouteSession::default(),
            undo: Vec::new(),
            redo: Vec::new(),
            revision: 0,
            newest_revision: 0,
            modified: if board_modified { BTreeSet::from([DocId::Board]) } else { BTreeSet::new() },
            project_modified: false,
            project_marked_in_draft: false,
            settings_moved,
            local_settings_moved,
            board_project_pending,
            dirty_zones: BTreeSet::new(),
            load_errors,
            kept_sheets: Vec::new(),
            drc_rules_modified: false,
            autoplace_hooks: Default::default(),
            empty_drawing_sheet_pending: false,
            free_pads: false,
            pending_fill: None,
            pending_autoroute: None,
            autoroute_reports: Default::default(),
            drafting: None,
            agent_run: None,
            check_reported: Default::default(),
            pending_marks: Vec::new(),
            checkpoints: Default::default(),
            poisoned: None,
            #[cfg(any(test, debug_assertions))]
            panic_in_undo: false,
            courtyard_cache: Default::default(),
            courtyard_facts: Default::default(),
            snap_index: Default::default(),
            board_items: Default::default(),
            board_lineage: Default::default(),
            edits: Default::default(),
            coedit: Default::default(),
            actor: Default::default(),
            rebasing: false,
            mingled: false,
            board_children: Default::default(),
            app_host: None,
            app_requests: Vec::new(),
            first_save: Default::default(),
            ax_cache: Default::default(),
            run_job: Arc::new(job::Job::default()),
            settings_read: Default::default(),
            disk: Default::default(),
            fill_memo_owner,
            interrupt: None,
        };
        engine.disk.note(engine.stamped_files().iter().map(PathBuf::as_path));
        engine.disk.keep_earlier(&seen_at_start);
        engine.note_settings_read();
        crate::trace::mark("engine open: done");
        Ok((engine, early))
    }
}

fn project_file_damage(error: &ProjectError, project_file: &Path) -> bool {
    match error {
        ProjectError::ProjectFile { path, .. } | ProjectError::Io { path, .. } => path == project_file,
        ProjectError::LocalSettings { .. } | ProjectError::LibraryTable { .. } => false,
    }
}

fn open_without_project(path: &Path, extension: &str, load_errors: &mut Vec<String>) -> Result<(Option<sch::Schematic>, Option<(PathBuf, Board)>), OpenError> {
    let schematic_file = (extension == "kicad_sch").then(|| path.to_path_buf()).or_else(|| Some(path.with_extension("kicad_sch"))).filter(|file| file.is_file());
    let board_file = (extension == "kicad_pcb").then(|| path.to_path_buf()).or_else(|| Some(path.with_extension("kicad_pcb"))).filter(|file| file.is_file());
    let schematic = match schematic_file {
        Some(file) => match load_fixed(&file) {
            Ok(loaded) => Some(loaded),
            Err(error) if extension == "kicad_sch" => return Err(OpenError::Schematic(error)),
            Err(error) => {
                load_errors.push(error.to_string());
                None
            }
        },
        None => None,
    };
    let board = match board_file {
        Some(file) => match load_board(file, None) {
            Ok(board) => Some(board),
            Err(error) if extension == "kicad_pcb" => return Err(error),
            Err(error) => {
                load_errors.push(error.to_string());
                None
            }
        },
        None => None,
    };
    Ok((schematic, board))
}

pub(super) fn reload_drawing_sheet(design: &mut Design, project: &mut Project) -> Option<String> {
    if project.resolve_drawing_sheets() {
        return match crate::project::read_drawing_sheet(project.schematic_drawing_sheet_file.as_deref()) {
            Ok(sheet) => {
                design.drawing_sheet = sheet;
                None
            }
            Err(error) => {
                design.drawing_sheet = DrawingSheet::default_sheet();
                Some(format!("{error}. Kelvin uses the default drawing sheet for page output."))
            }
        };
    }
    None
}

pub(super) fn read_project_settings(design: &mut Design, file: &crate::project::project_file::ProjectFile) {
    design.net_settings = Some(file.net_settings());
    design.annotation = sch::annotate::AnnotationSettings::from_project(|key| file.get(key).and_then(|value| value.as_i64()));
    let globals = std::mem::take(&mut design.drawing.global_template_fields);
    design.drawing = sch::bounding_box::DrawingSettings::from_project(|key| file.get(key).and_then(|value| value.as_f64()));
    design.drawing.intersheets_ref_show = file.get("schematic.drawing.intersheets_ref_show").and_then(|value| value.as_bool()).unwrap_or(false);
    design.drawing.template_field_names = crate::sch::field::resolve_templates(crate::sch::field::template_field_names(file.get("schematic.drawing.field_names")), &globals);
    design.drawing.global_template_fields = globals;
    design.text_vars = file.text_variables();
    design.refdes_tracker.reuse_ref_des = file.get("schematic.reuse_designators").and_then(|value| value.as_bool()).unwrap_or(true);
}

pub(super) fn open_drawing_sheet(path: PathBuf, dir: PathBuf) -> Result<Engine, OpenError> {
    let seen_at_start = DiskStamps::default();
    seen_at_start.note([path.as_path()]);
    let bytes = std::fs::read(&path).map_err(|error| OpenError::Io { path: path.clone(), error })?;
    let sheet = DrawingSheet::parse(&String::from_utf8_lossy(&bytes)).map_err(|error| OpenError::DrawingSheet { path: path.clone(), message: error.to_string() })?;
    let engine = drawing_sheet_engine(path, dir, sheet);
    engine.disk.note(engine.stamped_files().iter().map(PathBuf::as_path));
    engine.disk.keep_earlier(&seen_at_start);
    Ok(engine)
}

pub(super) fn drawing_sheet_engine(path: PathBuf, dir: PathBuf, sheet: DrawingSheet) -> Engine {
    let mut design = Design::new(dir, None, None, no_libraries());
    design.drawing_sheet_doc = Some(design::DsDocument { path, state: design::DsState::new(sheet) });
    Engine {
        identity: Arc::default(),
        design,
        project: None,
        route: route_steps::RouteSession::default(),
        undo: Vec::new(),
        redo: Vec::new(),
        revision: 0,
        newest_revision: 0,
        modified: BTreeSet::new(),
        project_modified: false,
        project_marked_in_draft: false,
        settings_moved: false,
        local_settings_moved: false,
        board_project_pending: false,
        dirty_zones: BTreeSet::new(),
        load_errors: Vec::new(),
        kept_sheets: Vec::new(),
        drc_rules_modified: false,
        autoplace_hooks: Default::default(),
        empty_drawing_sheet_pending: false,
            free_pads: false,
            pending_fill: None,
            pending_autoroute: None,
            autoroute_reports: Default::default(),
            drafting: None,
            agent_run: None,
            check_reported: Default::default(),
            pending_marks: Vec::new(),
            checkpoints: Default::default(),
            poisoned: None,
            #[cfg(any(test, debug_assertions))]
            panic_in_undo: false,
            courtyard_cache: Default::default(),
            courtyard_facts: Default::default(),
            snap_index: Default::default(),
            board_items: Default::default(),
            board_lineage: Default::default(),
            edits: Default::default(),
            coedit: Default::default(),
            actor: Default::default(),
            rebasing: false,
            mingled: false,
            board_children: Default::default(),
            app_host: None,
            app_requests: Vec::new(),
            first_save: Default::default(),
            ax_cache: Default::default(),
            run_job: Arc::new(job::Job::default()),
            settings_read: Default::default(),
        disk: Default::default(),
            fill_memo_owner: None,
            interrupt: None,
    }
}

pub(super) fn no_libraries() -> LibraryManager {
    LibraryManager::new(crate::project::env_vars::Environment::from_process(), None, None, None)
}

pub(super) fn load_fixed(root: &Path) -> Result<sch::Schematic, LoadError> {
    sch::eeschema_helpers::load_schematic(root).map(|loaded| loaded.schematic)
}

pub(crate) fn board_item_map(board: &Board) -> BoardItems {
    let all = crate::pcb::expr::item::all_items(board);
    let mut pairs: Vec<(Kiid, crate::pcb::expr::item::ItemId)> = all.iter().map(|&item| (item.uuid(board), item)).collect();
    drop(all);
    pairs.sort_by_key(|&(uuid, _)| uuid);
    let mut found = BoardItems { keys: Vec::with_capacity(pairs.len()), items: Vec::with_capacity(pairs.len()), shared: Default::default() };
    for &(uuid, item) in &pairs {
        if found.keys.last() == Some(&uuid) {
            let first = found.items[found.items.len() - 1];
            found.shared.entry(uuid).or_insert_with(|| vec![first]).push(item);
        } else {
            found.keys.push(uuid);
            found.items.push(item);
        }
    }
    found
}

pub(super) fn load_board(path: PathBuf, prefetched: Option<(PathBuf, Vec<u8>)>) -> Result<(PathBuf, Board), OpenError> {
    crate::trace::mark("load_board: start");
    let bytes = match prefetched {
        Some((file, bytes)) if file == path => bytes,
        _ => std::fs::read(&path).map_err(|error| OpenError::Io { path: path.clone(), error })?,
    };
    crate::trace::mark("load_board: read");
    let parsed = crate::pcb::parse_board(&crate::richio::utf8_text(&bytes));
    crate::trace::mark("load_board: parsed");
    match parsed {
        Ok(mut board) => {
            if crate::backplane::compatible() {
                board.plan = std::sync::Arc::new(crate::pcb::plan::BoardPlan::load_for(&path));
            }
            Ok((path, board))
        }
        Err(error) => Err(OpenError::Board { path, error }),
    }
}

impl Engine {
    pub fn set_run_job(&mut self, job: std::sync::Arc<job::Job>) {
        self.run_job = job;
    }

    pub fn run_job(&self) -> std::sync::Arc<job::Job> {
        self.run_job.clone()
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::super::pcb_tests::{board, board_with_project, call};

    const TRACK: &str = "dddddddd-0000-4000-8000-000000000001";

    fn track_on_vcc() -> String {
        format!("(segment (start 0 0) (end 10 0) (width 0.25) (layer \"F.Cu\") (net \"VCC\") (uuid \"{TRACK}\"))")
    }

    fn net_class(engine: &super::super::Engine) -> String {
        let listed = engine.query("item.properties", &json!({ "id": TRACK })).unwrap();
        let property = listed["properties"].as_array().unwrap().iter().find(|property| property["name"] == "Net Class").unwrap();
        property["value"].as_str().or_else(|| property["value"]["name"].as_str()).unwrap().to_string()
    }

    #[test]
    fn net_class_follows_a_project_edit_and_undo() {
        let mut engine = board_with_project("netclass-edit", &track_on_vcc());
        assert_eq!(net_class(&engine), "Default");
        engine
            .apply_batch(&[call(
                "net_classes.set",
                json!({ "classes": [{ "name": "Default" }, { "name": "Power", "clearance": 200_000, "track_width": 300_000, "via_diameter": 600_000, "via_drill": 300_000, "microvia_diameter": 300_000, "microvia_drill": 100_000, "diff_pair_width": 200_000, "diff_pair_gap": 150_000, "wire_width": 1, "bus_width": 1, "tuning_profile": "Stripline" }], "patterns": [{ "pattern": "VCC*", "netclass": "Power" }] }),
            )])
            .unwrap();
        assert_eq!(net_class(&engine), "Power", "the Net Class property follows the project edit");
        engine.undo().unwrap();
        assert_eq!(net_class(&engine), "Default", "and the undo");
    }

    #[test]
    fn a_created_project_reports_its_net_classes() {
        let mut engine = board("netclass-created", &track_on_vcc());
        assert!(engine.design().net_settings.is_none(), "no project, no net classes");
        let dir = engine.design().dir.clone();
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("b.kicad_pro");
        std::fs::write(
            &file,
            r#"{"meta":{"filename":"b.kicad_pro","version":3},"net_settings":{"classes":[{"name":"Default","priority":2147483647},{"name":"Power","priority":0,"clearance":0.2,"track_width":0.3,"via_diameter":0.6,"via_drill":0.3,"microvia_diameter":0.3,"microvia_drill":0.1,"diff_pair_width":0.2,"diff_pair_gap":0.15,"wire_width":0.15,"bus_width":0.3,"tuning_profile":"Stripline"}],"meta":{"version":4},"netclass_patterns":[{"pattern":"VCC*","netclass":"Power"}]}}"#,
        )
        .unwrap();
        engine.adopt_created_project(&file).unwrap();
        let names = engine.design().net_class_names();
        let board = engine.design().pcb();
        let at = board.nets.iter().position(|net| net == "VCC").expect("the track is on VCC");
        assert_eq!(names[at], "Power");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
