pub mod args;
pub mod calc;
pub mod checks;
mod zone_fill_job;
pub use zone_fill_job::ZoneFillInput;
mod pcb_route_auto_job;
pub use self::{pcb_route_auto::RoutedNet, pcb_route_auto_job::{AutorouteInput, Autorouted}};
mod stamp;
pub use stamp::Stamp;
mod disk_stamps;
use disk_stamps::{ChangedOnDisk, DiskStamps};
mod file_errors;
pub use file_errors::{OpenError, SaveError};
#[cfg(test)]
mod stamp_tests;
mod circuit;
mod circuit_routing;
mod inspection;
mod sch_inspection;
pub mod commands;
mod coedit;
pub mod commit;
pub mod typed_items;
mod sch_headless;
pub mod sch_typed;
mod design_block;
mod parts_library;
pub mod design;
mod draft;
mod named;
pub use named::Named;
mod edit_log;
pub use edit_log::{EditNote, EditsAfter};
mod write_targets;
mod effects;
pub use effects::{Effect, FileArg, ReadScope};
pub mod drawing_sheet;
pub mod footprint_edit;
mod drc_rules;
pub mod job;
pub(crate) mod rule_state;
mod item_effects;
mod item_properties;
pub mod library;
pub mod listing;
mod board_project;
mod board_save_as;
mod embedded_sheets;
mod sch_embedded;
mod sch_project;
mod sch_save_as;
mod pcb_align;
mod pcb_carry;
mod pcb_commit;
pub(crate) mod pcb_edit;
mod pcb_footprint_children;
mod pcb_edit_attributes;
mod pcb_increment;
mod pcb_global_teardrops;
mod pcb_teardrops;
#[cfg(test)]
mod pcb_teardrops_property_tests;
#[cfg(test)]
mod pcb_teardrops_tests;
mod pcb_group;
mod pcb_pad_primitives;
mod pcb_pad_properties;
mod pcb_property;
pub use pcb_property::layer_by_name;
mod pcb_filter_selection;
mod board_required;
mod schematic_only;
mod pcb_select;
mod pcb_select_point;
mod pcb_select_unconnected;
mod pcb_append;
mod pcb_repair;
mod pcb_microwave;
mod pcb_style;
mod pcb_unroute;
mod pcb_corner;
mod pcb_embedded;
mod pcb_marker;
mod sch_symbol_editor;
#[cfg(test)]
mod board_project_tests;
#[cfg(test)]
mod board_only_tests;
#[cfg(test)]
mod save_tests;
#[cfg(test)]
mod incomplete_sheet_tests;
#[cfg(test)]
mod open_tests;
#[cfg(test)]
mod bus_aliases_tests;
#[cfg(test)]
mod sch_symbol_editor_tests;
mod pcb_origin;
mod pcb_properties;
mod pcb_page;
mod pcb_snap;
mod lookup_carry;
#[cfg(test)]
mod lookup_carry_tests;
#[cfg(test)]
mod lookup_carry_attack_tests;
pub use pcb_snap::snap_board;
mod pcb_inspect;
pub mod pcb_item_reads;
mod pcb_shape_edit;
mod pcb_modify_lines;
mod pcb_polygon_boolean;
mod pcb_delete;
mod pcb_fillet_tracks;
pub mod ar_autoplacer;
mod ar_matrix;
mod pcb_autoplace;
pub use pcb_autoplace::{AutoplaceJob, AutoplaceOutcome};
pub use pcb_route_couple::share_of;
#[cfg(test)]
mod pcb_autoplace_tests;
#[cfg(test)]
mod pcb_autoroute_tests;
#[cfg(test)]
mod sketch_route_tests;
mod pcb_courtyard_conflicts;
mod board_facts;
pub use board_facts::CourtyardFacts;
#[cfg(test)]
mod board_items_tests;
#[cfg(test)]
mod board_facts_tests;
#[cfg(test)]
mod courtyard_build_tests;
pub use pcb_courtyard_conflicts::Conflict;
#[cfg(test)]
mod edit_speed_tests;
mod revision_cache;
pub use revision_cache::RevisionCache;
#[cfg(test)]
mod pcb_courtyard_conflicts_tests;
#[cfg(test)]
mod pcb_rules_tests;
#[cfg(test)]
mod pcb_multichannel_tests;
mod pcb_clipboard;
mod pcb_copy_text;
mod pcb_outset;
mod pcb_convert;
mod pcb_convert_polys;
pub mod footprint_wizard;
mod pcb_array;
mod pcb_array_numbering;
mod pcb_pack;
mod pcb_swap;
mod pcb_specctra;
mod pcb_swap_nets;
mod pcb_expand;
mod pcb_sync_selection;
mod pcb_search;
#[cfg(test)]
mod pcb_search_tests;
mod pcb_find;
mod pcb_net_query;
mod pcb_net_colors;
#[cfg(test)]
mod pcb_net_colors_tests;
mod pcb_net_inspector;
#[cfg(test)]
mod pcb_net_inspector_tests;
mod pcb_create;
mod pcb_dimension;
mod pcb_table_board;
mod pcb_via;
mod pcb_fanout;
mod stitch_vias;
mod impedance_targets;
mod stackup_preset;
mod fab_apply;
pub mod footprint_defaults;
mod sch_power_flag;
mod pcb_via_drc;
pub mod pcb_draw;
mod pcb_barcode;
mod image_properties;
mod pcb_image;
pub mod pcb_import_graphics;
mod pcb_global_delete;
mod pcb_global_edit;
mod pcb_global_tracks;
mod pcb_track_via_net;
mod pcb_track_via_properties;
mod pcb_step_sizes;
mod pcb_unused_pad_layers;
pub(crate) mod pcb_footprint_fields;
#[cfg(test)]
mod pcb_footprint_fields_tests;
mod pcb_footprint_properties;
mod pcb_collect_models;
mod pcb_migrate_3d;
#[cfg(test)]
mod project_import_sheet_tests;
mod sch_back_annotate;
mod sch_back_annotate_nets;
mod sch_back_annotate_swaps;
mod pcb_footprint_embedded;
mod pcb_footprint_models;
mod pcb_zone_edit;
mod pcb_swap_layers;
pub(crate) mod pcb_text;
mod pcb_track;
mod pcb_point;
mod pcb_table_create;
mod pcb_table_cells;
mod pcb_table_paste;
mod pcb_table_edit;
mod project_ipc2581;
#[cfg(test)]
mod project_ipc2581_tests;
mod pcb_zone_create;
mod pcb_zone_derived;
mod pcb_cleanup_graphics;
mod pcb_multichannel;
mod pcb_multichannel_areas;
mod pcb_multichannel_copy;
mod pcb_multichannel_generate;
mod pcb_multichannel_sheet;
mod pcb_cleanup_tracks;
mod zone_merge;
mod xray_widen;
pub use xray_widen::{Widened, XrayWidenInput};
#[cfg(test)]
mod xray_widen_tests;
mod pcb_optimize_tracks;
mod pcb_associations;
mod pcb_reannotate;
mod pcb_position_relative;
mod pcb_tidy_silk;
pub use pcb_position_relative::selection_anchor;
pub use pcb_select_point::{Coverage, Flashes, PickGeometry, coverage, coverage_ratios, pad_flashes, text_box_hits, text_hits};
pub use pcb_carry::{carry_connectivity, carry_connectivity_of_unique_items};
pub use pcb_via::ViaMagnetic;
mod pcb_zone_manager;
mod pcb_zone_priorities;
mod pcb_zone_damage;
mod pcb_zone_tools;
pub use pcb_zone_tools::zone_priority_room;
mod pcb_autoroute;
mod engine_apply;
mod engine_lookups;
mod engine_open;
pub use engine_open::BoardItems;
mod engine_route;
pub(crate) use engine_open::board_item_map;
use engine_open::{drawing_sheet_engine, no_libraries, read_project_settings, reload_drawing_sheet};
mod pcb_route_auto;
mod pcb_route_intent; pub mod focus_lens; #[cfg(test)] mod focus_lens_tests;
mod pcb_route_close;
mod pcb_route_connect;
mod pcb_route_couple;
mod pcb_route_explain;
mod pcb_route_fix;
mod pcb_route_field;
mod pcb_place_near;
mod pcb_route_why;
mod pcb_route_pairs;
mod pcb_route_plan;
mod pcb_route_protect;
mod pcb_route_contract;
mod pcb_route_repair;
#[cfg(test)]
mod repair_tests;
mod pcb_route_check;
mod pcb_route_report;
pub use pcb_route_report::{board_copper, digest as autoroute_digest};
mod pcb_route_limits;
mod pcb_route_spec;
mod pcb_route_tune;
mod pcb_route_verify;
pub mod pcb_item;
mod pcb_generators;
mod pcb_route;
mod pcb_route_pair;
mod route_loans;
mod route_steps;
mod runs;
mod save;
mod settings_merge;
pub use save::{Editor, LaterWrites, TextKind};
pub mod pcb_transform;
pub mod project;
mod project_import;
mod project_import_board;
mod project_import_geda;
mod project_import_libs;
mod project_import_settings;
pub use project_import_settings::apply_loaded_net_settings;
mod project_import_sch;
mod project_pcm;
pub mod queries;
pub mod sch_align;
pub mod sch_annotate;
pub mod sch_bus;
pub mod sch_change_symbols;
pub mod sch_clipboard;
pub mod sch_bom;
pub mod sch_connection;
pub mod sch_move_to_sheet;
pub mod pcb_netclass_assign;
pub mod sch_netclass_assign;
pub mod sch_net_navigator;
pub mod sch_copy_text;
pub mod sch_create;
pub mod sch_label_orientation;
pub mod sch_cvpcb;
pub mod sch_delete;
mod sch_field_items;
pub mod sch_drag;
pub mod sch_draw;
mod sch_import_graphics;
pub mod sch_place;
pub mod sch_edit;
pub mod sch_fields;
pub mod sch_fields_table;
#[cfg(test)]
mod sch_bom_tests;
#[cfg(test)]
mod sch_fields_table_tests;
pub mod sch_find;
mod sch_search;
pub mod sch_import;
pub mod sch_grid;
pub mod sch_terminal;
pub mod sch_increment;
pub mod sch_item;
pub mod sch_bus_migration;
pub mod sch_field_text;
mod sch_symbol_field_rows;
mod sch_pin_alt;
mod sch_pin_display;
pub mod sch_global_edit;
pub mod sch_justify;
pub mod sch_label;
pub mod sch_net_rename;
pub mod sch_point_editor;
pub mod sch_properties;
pub mod sch_repeat;
pub mod sch_sheet;
mod sch_table_cells;
mod sch_table_edit;
mod sch_wire_label;
mod sch_page;
pub mod sch_swap;
pub mod sch_swap_labels;
mod sch_pin_helper;
pub mod sch_swap_pins;
mod sch_remap;
mod sch_rescue;
mod sch_rescue_legacy;
#[cfg(test)]
mod sch_rescue_tests;
#[cfg(test)]
mod sch_remap_tests;
pub mod sch_symbol;
pub mod sch_wire;
pub mod setup;
mod sim_model_editor;
#[cfg(test)]
mod sch_netlist_tests;
#[cfg(test)]
mod sim_model_editor_tests;
mod sim_tuner;
pub mod symbol_edit;
pub mod sync;
pub mod variants;
mod compare;
mod vcs;
#[cfg(test)]
mod project_import_altium_tests;
#[cfg(test)]
mod project_import_settings_tests;
#[cfg(test)]
mod project_import_layers_tests;
#[cfg(test)]
mod pcb_connectivity_tests;
#[cfg(test)]
mod pcb_vrml_tests;
#[cfg(test)]
mod checks_tests;
#[cfg(test)]
mod save_board_later_tests;
#[cfg(test)]
mod inspection_tests;
#[cfg(test)]
mod pcb_snap_tests;
#[cfg(test)]
mod pcb_shape_edit_tests;
#[cfg(test)]
mod pcb_delete_tests;
#[cfg(test)]
mod pcb_generators_tests;
#[cfg(test)]
mod pcb_array_tests;
#[cfg(test)]
mod pcb_array_numbering_tests;
#[cfg(test)]
mod pcb_embedded_tests;
#[cfg(test)]
mod embedded_sheets_tests;
#[cfg(test)]
mod sch_embedded_tests;
#[cfg(test)]
mod pcb_cleanup_tracks_tests;
#[cfg(test)]
mod pcb_optimize_tracks_tests;
#[cfg(test)]
mod pcb_clipboard_tests;
#[cfg(test)]
mod pcb_convert_footprint_tests;
#[cfg(test)]
mod pcb_convert_tests;
#[cfg(test)]
mod pcb_position_relative_tests;
#[cfg(test)]
mod pcb_find_tests;
#[cfg(test)]
mod pcb_reannotate_tests;
#[cfg(test)]
mod pcb_select_point_tests;
#[cfg(test)]
mod pcb_select_unconnected_tests;
#[cfg(test)]
mod pcb_corner_tests;
#[cfg(test)]
mod pcb_range_tests;
#[cfg(test)]
mod pcb_tests;
#[cfg(test)]
mod pcb_barcode_tests;
#[cfg(test)]
mod pcb_collect_models_tests;
#[cfg(test)]
mod pcb_migrate_3d_tests;
#[cfg(test)]
mod sch_back_annotate_tests;
#[cfg(test)]
mod sch_back_annotate_swaps_tests;
#[cfg(test)]
mod pcb_footprint_embedded_tests;
#[cfg(test)]
mod pcb_footprint_models_tests;
#[cfg(test)]
mod pcb_image_tests;
#[cfg(test)]
mod pcb_import_graphics_tests;
#[cfg(test)]
mod pcb_table_cells_tests;
#[cfg(test)]
mod pcb_table_paste_tests;
#[cfg(test)]
mod pcb_unroute_tests;
#[cfg(test)]
mod pcb_append_tests;
#[cfg(test)]
mod pcb_repair_tests;
#[cfg(test)]
mod pcb_zone_merge_tests;
#[cfg(test)]
mod pcb_microwave_tests;
#[cfg(test)]
mod pcb_edit_gaps_tests;
#[cfg(test)]
mod pcb_increment_tests;
#[cfg(test)]
mod pcb_group_members_tests;
#[cfg(test)]
mod pcb_table_edit_tests;
#[cfg(test)]
mod pcb_inspect_tests;
#[cfg(test)]
mod pcb_place_near_tests;
#[cfg(test)]
mod pcb_create_tests;
#[cfg(test)]
mod route_command_tests;
#[cfg(test)]
mod route_tests;
#[cfg(test)]
mod route_attack_tests;
#[cfg(test)]
mod route_world_tests;
#[cfg(test)]
mod route_field_tests;
#[cfg(test)]
mod route_run_tests;
#[cfg(test)]
mod route_safety_tests;
#[cfg(test)]
mod route_soundness_tests;
#[cfg(test)]
mod sch_clipboard_tests;
#[cfg(test)]
mod sch_page_tests;
#[cfg(test)]
mod sch_import_tests;
#[cfg(test)]
mod sch_global_edit_tests;
#[cfg(test)]
mod sch_import_graphics_tests;
#[cfg(test)]
mod document_inference_tests;
#[cfg(test)]
mod sch_move_to_sheet_tests;
#[cfg(test)]
mod sch_table_cells_tests;
#[cfg(test)]
mod sch_wire_label_tests;
#[cfg(test)]
mod sch_text_tests;
#[cfg(test)]
mod sch_net_rename_tests;
#[cfg(test)]
mod sch_net_navigator_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod variant_tests;
#[cfg(test)]
mod vcs_tests;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::pcb::design_settings::BoardDesignSettings;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::board_connected_item::ItemRef;
use crate::pcb::connectivity::{ConnectivityData, RnDynamicLine};
use crate::library::LibraryManager;
use crate::project::{Project, ProjectError, drawing_sheet::DrawingSheet, local_settings::LocalSettings};
use crate::sch::{self, LoadError};

pub use args::{ArgDef, ArgKind, Args, PROBLEMS_SHOWN, Problem, ProblemKind, call_problems, problem_sentences};
pub use commands::{COMMANDS, CommandDef, find_command};
pub use coedit::{Activity, Change, CoEdit, Heard, Notice, actor_for_client, now_ms};
pub use commit::Commit;
pub use board_save_as::ensure_board_extension;
pub use design::{Design, DocId, Item};
pub use draft::{Draft, DraftMark, Parked, Refill, Stale};
pub(crate) use draft::holds_pour;
pub use runs::{Checkpoint, RunUndoError, RunUndone};
use runs::Entry;
pub use sch_project::CREATE_PROJECT_CALL;
pub use pcb_property::completed as board_property_completed;
pub use pcb_teardrops::{foreign_ids, free_teardrop_ids, teardrop_edit, teardrops_possible};
pub use pcb_text::{GraphicsDefault, graphics_defaults};
pub use project::{PROJECT_OPS, ProjectOpDef, project_op};
pub use queries::{QUERIES, QueryDef, find_query, instead_of};
pub use route_steps::{ROUTE_STEPS, RouteLoan, RouteStep, StepDef, find_route_step};
pub use vcs::{REWRITES, VCS_COMMANDS, VCS_QUERIES, VcsCommandDef, VcsProject, find_vcs_command, vcs_call, vcs_command};

use commit::{Finished, Picker, diff, put_data_in_previous_state};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Call {
    pub command: String,
    #[serde(default)]
    pub args: Value,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Diff {
    pub added: Vec<ItemChange>,
    pub removed: Vec<ItemChange>,
    pub modified: Vec<ItemChange>,
}

impl Diff {
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.removed.is_empty() && self.modified.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ItemChange {
    pub document: String,
    pub id: String,
    pub kind: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Author {
    Human,
    Agent { name: String },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Transaction {
    pub label: String,
    pub author: Author,
    pub calls: Vec<Call>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Applied {
    pub revision: u64,
    pub description: String,
    pub diff: Diff,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub output: Vec<Value>,
}

impl Applied {
    pub fn join(&mut self, next: Applied) {
        self.revision = next.revision;
        self.description = next.description;
        self.diff.added.extend(next.diff.added);
        self.diff.removed.extend(next.diff.removed);
        self.diff.modified.extend(next.diff.modified);
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum CommandError {
    UnknownCommand(String),
    Argument { name: String, reason: String },
    Arguments(Vec<Problem>),
    UnknownDocument(String),
    UnknownItem(Kiid),
    InsideItem { id: Kiid, parent: Kiid },
    AmbiguousItem(Kiid),
    DuplicateItem(Kiid),
    Text(String),
    Refused(String),
    UnknownProperty(String),
    ReadOnlyProperty(String),
    PropertyNotAvailable(String),
    PropertyOutOfRange { name: String, reason: String },
    Interrupted,
    Internal(String),
}

impl CommandError {
    pub fn argument(name: &str, reason: String) -> CommandError {
        CommandError::Argument { name: name.to_string(), reason }
    }

    pub fn from_problems(mut problems: Vec<Problem>) -> CommandError {
        if problems.len() > 1 {
            return CommandError::Arguments(problems);
        }
        let problem = problems.pop().expect("a refusal names a problem");
        CommandError::Argument { name: problem.argument, reason: problem.said }
    }

    pub fn problems(&self) -> Vec<Problem> {
        match self {
            CommandError::Argument { name, reason } => vec![Problem::new(name, ProblemKind::InvalidValue, reason.clone())],
            CommandError::Arguments(problems) => problems.clone(),
            _ => Vec::new(),
        }
    }

    pub fn leading(self) -> CommandError {
        match self {
            CommandError::Arguments(mut problems) => {
                problems.truncate(1);
                CommandError::from_problems(problems)
            }
            other => other,
        }
    }
}

fn refused(error: impl std::fmt::Display) -> CommandError {
    CommandError::Refused(error.to_string())
}

fn bad(name: &str, message: &str) -> CommandError {
    CommandError::argument(name, message.to_string())
}

fn bad_rows(reason: impl Into<String>) -> CommandError {
    CommandError::argument("rows", reason.into())
}

impl fmt::Display for CommandError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CommandError::UnknownCommand(name) => write!(f, "There is no command or query named '{name}'.{}", instead_of(name)),
            CommandError::Argument { name, reason } => write!(f, "The argument '{name}': {}.", reason.trim_end_matches('.')),
            CommandError::Arguments(problems) => f.write_str(&problem_sentences(problems)),
            CommandError::UnknownDocument(name) => write!(f, "No document is named '{name}'. List the open documents with the summary query."),
            CommandError::UnknownItem(id) => write!(f, "The item {id} is no longer in the design."),
            CommandError::InsideItem { id, parent } => {
                write!(f, "The item {id} is inside the item {parent}, so it cannot be changed on its own. Select {parent} to change what is inside it.")
            }
            CommandError::AmbiguousItem(id) => write!(f, "More than one item has the same id ({id}). Run Repair Board."),
            CommandError::DuplicateItem(id) => write!(f, "The id {id} is already in use. Choose another id."),
            CommandError::Text(message) => write!(f, "The item text is not valid: {message}. Fix the text, then try again."),
            CommandError::Refused(message) => f.write_str(message),
            CommandError::UnknownProperty(name) => write!(f, "This item has no property '{name}'. List its properties first."),
            CommandError::ReadOnlyProperty(name) => write!(f, "The property '{name}' cannot be changed."),
            CommandError::PropertyNotAvailable(name) => write!(f, "The property '{name}' does not apply to this item now."),
            CommandError::PropertyOutOfRange { name, reason } => write!(f, "The property '{name}': {reason}"),
            CommandError::Interrupted => f.write_str("The run was stopped, so the batch did not finish."),
            CommandError::Internal(message) => write!(f, "internal error: {message}. The design was put back as it was before the command"),
        }
    }
}

impl std::error::Error for CommandError {}

#[derive(Debug, Clone, PartialEq)]
pub struct BatchError {
    pub index: usize,
    pub command: String,
    pub error: CommandError,
}

impl fmt::Display for BatchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Step {} ({}) failed: {}", self.index + 1, self.command, self.error)
    }
}

impl std::error::Error for BatchError {}

const EMPTY_DRAWING_SHEET_FILE: &str = "empty.kicad_wks";

#[derive(Debug)]
pub struct Engine {
    design: Design,
    fill_memo_owner: Option<crate::pcb::zone_fill::FillMemoOwner>,
    pub project: Option<Project>,
    route: route_steps::RouteSession,
    undo: Vec<Entry>,
    redo: Vec<Entry>,
    coedit: CoEdit,
    actor: String,
    rebasing: bool,
    mingled: bool,
    revision: u64,
    newest_revision: u64,
    modified: BTreeSet<DocId>,
    project_modified: bool,
    project_marked_in_draft: bool,
    settings_moved: bool,
    local_settings_moved: bool,
    board_project_pending: bool,
    dirty_zones: BTreeSet<Kiid>,
    load_errors: Vec<String>,
    kept_sheets: Vec<String>,
    drc_rules_modified: bool,
    settings_read: settings_merge::Read,
    autoplace_hooks: ar_autoplacer::AutoplaceHooks,
    empty_drawing_sheet_pending: bool,
    free_pads: bool,
    pending_fill: Option<Box<Board>>,
    pending_autoroute: Option<Arc<Autorouted>>,
    autoroute_reports: pcb_route_contract::Reports,
    drafting: Option<BTreeSet<DocId>>,
    agent_run: Option<u64>,
    pub(crate) check_reported: std::sync::Mutex<(Option<u64>, std::collections::BTreeSet<u32>)>,
    pending_marks: Vec<String>,
    checkpoints: BTreeMap<String, Checkpoint>,
    poisoned: Option<String>,
    #[cfg(any(test, debug_assertions))]
    panic_in_undo: bool,
    courtyard_cache: std::sync::Arc<pcb_courtyard_conflicts::CourtyardCache>,
    courtyard_facts: std::sync::Arc<std::sync::Mutex<Option<(u64, Arc<CourtyardFacts>)>>>,
    snap_index: std::sync::Arc<revision_cache::RevisionCache<pcb_snap::SnapIndex>>,
    board_items: std::sync::Arc<revision_cache::RevisionCache<BoardItems>>,
    board_lineage: lookup_carry::Lineage,
    edits: edit_log::EditLog,
    board_children: Arc<revision_cache::RevisionCache<rustc_hash::FxHashMap<Kiid, u32>>>,
    app_host: Option<fn(&str) -> bool>,
    app_requests: Vec<AppRequest>,
    first_save: crate::project::first_save::FirstSave,
    pub(crate) ax_cache: crate::ax::Cache,
    run_job: std::sync::Arc<job::Job>,
    disk: DiskStamps,
    identity: Arc<()>,
    interrupt: Option<Arc<crate::progress_reporter::ProgressReporter>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppRequest {
    MoveItems { ids: Vec<Kiid>, client: String, connection: u64 },
    RunAction(String),
}

pub struct Early<'a> {
    pub board: Option<(PathBuf, Arc<Board>)>,
    pub schematic: Option<&'a sch::Schematic>,
    pub project: Option<&'a Project>,
}

impl Engine {
    pub fn aside(&self) -> Engine {
        Engine { project: self.project.clone(), revision: self.revision, newest_revision: self.newest_revision, ..Engine::around(self.design.snapshot()) }
    }

    pub fn board_aside(&self) -> Engine {
        Engine { project: self.project.clone(), revision: self.revision, newest_revision: self.newest_revision, ..Engine::around(self.design.board_only()) }
    }

    pub fn empty() -> Engine {
        Engine::around(Design::new(PathBuf::new(), None, None, no_libraries()))
    }

    fn around(design: Design) -> Engine {
        Engine {
            identity: Arc::default(),
            design,
            project: None,
            route: route_steps::RouteSession::default(),
            undo: Vec::new(),
            redo: Vec::new(),
            coedit: CoEdit::default(),
            actor: String::new(),
            rebasing: false,
            mingled: false,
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
            settings_read: Default::default(),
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
            checkpoints: BTreeMap::new(),
            poisoned: None,
            #[cfg(any(test, debug_assertions))]
            panic_in_undo: false,
            courtyard_cache: Default::default(),
            courtyard_facts: Default::default(),
            snap_index: Default::default(),
            board_items: Default::default(),
            board_lineage: Default::default(),
            edits: Default::default(),
            board_children: Default::default(),
            app_host: None,
            app_requests: Vec::new(),
            first_save: Default::default(),
            ax_cache: Default::default(),
            run_job: std::sync::Arc::new(job::Job::default()),
            disk: Default::default(),
            fill_memo_owner: None,
            interrupt: None,
        }
    }

    pub fn set_free_pads(&mut self, on: bool) {
        self.free_pads = on;
    }

    pub fn set_autoplace_options(&mut self, allow_rejustify: bool, align_to_grid: bool) {
        self.design.autoplace_options = crate::sch::autoplace_fields::AutoplaceOptions { allow_rejustify, align_to_grid };
    }

    pub fn hand_over_filled_board(&mut self, filled: Board, of: &Stamp) -> bool {
        let current = *of == self.stamp();
        if current {
            self.pending_fill = Some(Box::new(filled));
        }
        current
    }

    pub fn set_autoplace_hooks(&mut self, hooks: ar_autoplacer::AutoplaceHooks) {
        self.autoplace_hooks = hooks;
    }

    pub fn design(&self) -> &Design {
        &self.design
    }

    pub fn set_keep_nets_on_commit(&mut self, keep: bool) {
        self.design.keep_nets_on_commit = keep;
    }

    pub fn set_ratsnest_later(&mut self, later: bool) {
        self.design.ratsnest_later = later;
    }

    pub fn libraries(&self) -> &LibraryManager {
        &self.design.library_manager
    }

    pub fn set_footprint_editor_defaults(&mut self, settings: &crate::settings::footprint_editor_settings::FootprintEditorSettings) {
        self.design.footprint_editor.settings = crate::pcb::footprint_editor::EditorDesignSettings::from_settings(settings);
    }

    pub fn set_global_field_templates(&mut self, serialized: &str) {
        let globals: Vec<(String, bool)> = crate::sch::field::parse_global_templates(serialized).into_iter().map(|field| (field.name, field.visible)).collect();
        let project = self.project.as_ref().map(|project| crate::sch::field::template_field_names(project.file.get("schematic.drawing.field_names"))).unwrap_or_default();
        self.design.drawing.template_field_names = crate::sch::field::resolve_templates(project, &globals);
        self.design.drawing.global_template_fields = globals;
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn host_app(&mut self, knows_action: fn(&str) -> bool) {
        self.app_host = Some(knows_action);
    }

    pub fn app_hosted(&self) -> bool {
        self.app_host.is_some()
    }

    pub fn app_knows_action(&self, name: &str) -> bool {
        self.app_host.is_some_and(|knows| knows(name))
    }

    pub fn post_app_request(&mut self, request: AppRequest) {
        self.app_requests.push(request);
    }

    pub fn take_app_requests(&mut self) -> Vec<AppRequest> {
        std::mem::take(&mut self.app_requests)
    }

    pub fn can_undo(&self) -> bool {
        self.newest_of_person(false).is_some()
    }

    pub fn undo_depth(&self) -> usize {
        self.undo.len()
    }

    pub fn history_entries(&self) -> impl Iterator<Item = (&str, &Author, Option<u64>)> {
        self.undo.iter().chain(self.redo.iter().rev()).map(|entry| (entry.label.as_str(), &entry.author, entry.run))
    }

    pub fn history_top(&self, redo: bool) -> Option<(&str, &Author)> {
        let index = self.newest_of_person(redo)?;
        let entry = if redo { &self.redo[index] } else { &self.undo[index] };
        Some((&entry.label, &entry.author))
    }

    pub fn history_named(&self, redo: bool) -> Named {
        let stack = if redo { &self.redo } else { &self.undo };
        self.newest_of_person(redo).map_or_else(Named::default, |index| stack[index].named.clone())
    }

    pub fn can_redo(&self) -> bool {
        self.newest_of_person(true).is_some()
    }

    pub fn modified(&self) -> &BTreeSet<DocId> {
        &self.modified
    }

}

pub fn describe(calls: &[Call]) -> String {
    let titles: Vec<&str> = calls.iter().map(|call| find_command(&call.command).map_or(call.command.as_str(), |def| def.title)).collect();
    titles.join(", ")
}

#[cfg(test)]
mod route_critic_tests;
#[cfg(test)]
mod route_inputs_tests;
#[cfg(test)]
mod route_report_tests;
#[cfg(test)]
mod route_tune_run_tests;
#[cfg(test)]
mod runs_tests;
