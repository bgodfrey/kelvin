#[path = "../drawing_sheet_editor/mod.rs"]
pub(crate) mod drawing_sheet_editor;
mod export;
pub(crate) mod dialog_shell;
pub(crate) mod parts;
pub(crate) mod board_files;
mod background_jobs;
mod board_outputs;
pub mod job_specs;
pub mod scene_dir;
mod netlist;
mod selection_prune;
pub(crate) mod habits;
#[cfg(test)]
mod work_like_tests;
mod quit_editor;
mod zoom_keys;
mod fab_board;
mod export_3d;
mod export_studio;
mod bom;
mod import;
mod import_board;
mod job_run;
mod mode_chip;
pub mod net_name;
pub(crate) mod progress;
mod plot;
mod plot_board;
mod print_board;
mod print_sch;
mod agent;
mod attach;
pub(crate) use attach::benchmark::serve as benchmark_host;
pub(crate) mod checks;
pub(crate) mod chrome;
pub(crate) mod home;
pub(crate) mod path_field;
#[path = "../gerbview/mod.rs"]
pub(crate) mod gerbview;
mod api_actions;
mod api_host;
mod groups;
mod auto_repeat;
mod console;
mod console_syntax;
mod find_bar;
mod zone_fill;
pub mod ghost_diff;
pub mod agentbar;
mod number_step;
mod states_scene;
mod scene_table;
mod settings_load;
pub use scene_table::SCENES;
mod reorderable;
mod repeat;
#[path = "../footprint_editor/mod.rs"]
mod footprint_editor;
#[path = "../symbol_editor/mod.rs"]
mod symbol_editor;
mod hierarchy;
mod net_inspector;
mod search_pane;
mod net_navigator;
mod sch_highlight;
mod edit_tail;
pub(crate) mod engine_away;
pub(crate) mod words;
pub(crate) mod names;
pub(crate) mod explain;
pub(crate) mod workspace; pub(crate) mod tour;
pub use engine_away::{holds, holds_input};
mod history;
mod hud; mod rail; mod whats_new;
pub(crate) mod dock;
pub(crate) mod frame;
pub(crate) mod titlebar;
pub(crate) mod native_menu;
mod project_menu;
pub(crate) mod icons;
pub(crate) mod inspector;
pub mod keymap;
mod bell;
pub(crate) mod classified;
pub mod leaving;
pub(crate) mod os_open;
pub(crate) mod layers_panel;
#[cfg(test)]
mod frame_blocking_tests;
#[cfg(test)]
mod surface_tests;
#[cfg(test)]
mod surprise_tests;
#[cfg(test)]
mod frame_guard_tests;
#[cfg(test)]
mod export_frame_tests;
#[cfg(test)]
mod contrast_tests;
#[cfg(test)]
mod dialog_tests;
#[cfg(test)]
mod page_settings_tests;
#[cfg(all(test, windows))]
pub(crate) mod send_input;
#[cfg(all(test, windows))]
mod shell_interactive_tests;
#[cfg(test)]
mod view_control_tests;
#[cfg(test)]
mod command_repairs_tests;
#[cfg(test)]
mod layout_tests;
#[cfg(test)]
mod keyboard_tests;
#[cfg(test)]
mod stack_tests;
#[cfg(test)]
mod manager_tests;
#[cfg(test)]
pub(crate) mod test_keys;
#[cfg(test)]
mod track_via_tests;
#[cfg(test)]
mod zone_properties_tests;
#[cfg(test)]
mod editing_options_tests;
#[cfg(test)]
mod symbol_keys_tests;
#[cfg(test)]
mod symbol_menu_tests;
#[cfg(test)]
mod stackup_tests;
#[cfg(test)]
mod sim_model_tests;
#[cfg(test)]
mod simulator_tests;
#[cfg(test)]
mod assign_tests;
#[cfg(test)]
mod update_pcb_tests;
#[cfg(test)]
mod footprint_viewer_tests;
#[cfg(test)]
mod symbol_viewer_tests;
pub mod model;
mod first_picture;
pub(crate) mod launch;
pub mod open;
pub(crate) mod palette; mod lens;
mod pcb;
mod ratsnest;
mod probe;
mod sync_selection;
mod saving;
mod kiway;
mod view_events;
#[cfg(test)]
mod settings_events_tests;
#[cfg(test)]
mod view_events_tests;
#[cfg(test)]
mod click_tests;
#[cfg(test)]
mod select_hover_tests;
#[cfg(test)]
mod palette_rank_tests;
#[cfg(test)]
mod right_drag_tests;
#[cfg(test)]
mod first_picture_tests;
#[cfg(test)]
mod chrome_feel_tests;
#[cfg(test)]
mod mouse_drag_tests;
#[cfg(test)]
mod kiway_tests;
#[cfg(test)]
mod sync_selection_tests;
mod props;
pub(crate) mod chooser;
pub(crate) mod library_load;
mod chooser_columns;
mod chooser_online;
#[cfg(test)]
mod chooser_online_tests;
mod append_board;
mod board_save;
mod project_less_save;
#[cfg(test)]
mod project_less_save_tests;
#[cfg(test)]
mod board_save_tests;
mod autoplace;
mod vertex_pane;
mod kicad_action;
mod repair_board;
mod clipboard;
mod sheet_image;
mod import_sheet;
#[cfg(test)]
mod focus_tests;
mod status_flash;
#[cfg(test)]
mod import_board_tests;
#[cfg(test)]
mod clipboard_tests;
#[cfg(test)]
mod footprint_library_tests;
#[cfg(test)]
mod pad_table_tests;
#[cfg(test)]
mod fp_fields_tests;
#[cfg(test)]
mod drill_origin_tests;
#[cfg(test)]
mod unconnected_tests;
#[cfg(test)]
mod inline_drag_tests;
#[cfg(test)]
mod tuning_move_tests;
#[cfg(test)]
mod move_variants_tests;
#[cfg(test)]
mod delete_tool_tests;
#[cfg(test)]
mod select_hold_tests;
#[cfg(test)]
mod kicad_action_tests;
#[cfg(test)]
mod navlib_command_tests;
#[cfg(test)]
mod toolbar_strip_tests;
#[cfg(test)]
mod footprint_toolbar_tests;
#[cfg(test)]
mod board_group_tests;
#[cfg(test)]
mod track_layer_tests;
#[cfg(test)]
mod footprint_clipboard_tests;
#[cfg(test)]
mod footprint_draw_tests;
#[cfg(test)]
mod models_panel_tests;
#[cfg(test)]
mod fields_table_tests;
#[cfg(test)]
mod footprint_iterate_tests;
#[cfg(test)]
mod pin_alternates_tests;
#[cfg(test)]
mod update_from_pcb_tests;
#[cfg(test)]
mod sch_edit_text_tests;
#[cfg(test)]
mod layer_switch_tests;
#[cfg(test)]
mod layer_presets_tests;
#[cfg(test)]
mod net_highlight_tests; #[cfg(test)] mod lens_tests;
#[cfg(test)]
mod layer_view_tests;
#[cfg(test)]
mod net_color_tests;
#[cfg(test)]
mod net_inspector_tests;
#[cfg(test)]
mod search_pane_tests;
#[cfg(test)]
mod sch_highlight_tests;
#[cfg(test)]
mod drag_setting_tests;
#[cfg(test)]
mod sch_display_flag_tests;
#[cfg(test)]
mod sheet_zoom_tests;
#[cfg(test)]
mod view_action_tests;
#[cfg(test)]
mod select_actions_tests;
#[cfg(test)]
mod edit_key_tests;
#[cfg(test)]
mod kicad_menu_source;
mod datasheet;
mod library_open;
mod web_help;
mod language;
mod plugin_directory;
pub(crate) mod plugin_runner;
mod plugins;
#[cfg(test)]
mod board_display_tests;
#[cfg(test)]
mod board_rebuild_tests;
#[cfg(test)]
mod edit_counts_tests;
#[cfg(test)]
mod pick_pin_tests;
#[cfg(test)]
mod shown_board_tests;
#[cfg(test)]
mod edit_tail_tests;
#[cfg(test)]
mod engine_away_tests;
#[cfg(test)]
mod cross_probing_tests;
mod cross_flash;
#[cfg(test)]
mod dialog_origin_tests;
#[cfg(test)]
mod cross_flash_tests;
#[cfg(test)]
mod footprint_to_board_tests;
#[cfg(test)]
mod plot_tests;
#[cfg(test)]
pub(crate) mod plot_board_tests;
#[cfg(test)]
mod output_actions_tests;
#[cfg(test)]
mod language_tests;
#[cfg(test)]
mod menu_reach_tests;
#[cfg(test)]
mod netlist_tests;
#[cfg(test)]
mod footprint_properties_tests;
#[cfg(test)]
mod route_drag_tests;
#[cfg(test)]
mod courtyard_tests;
#[cfg(test)]
mod footprint_chooser_tests;
#[cfg(test)]
mod chooser_search_tests;
#[cfg(test)]
mod find_things_tests;
#[cfg(test)]
mod audit_fix_tests;
#[cfg(test)]
mod tools_answer_tests;
#[cfg(test)]
mod route_autoroute_tests;
pub(crate) mod design_blocks;
mod board_strip;
pub(crate) mod toolbar_config;
mod board_display;
pub mod origin;
mod sheet_pin;
mod sheet_sync;
#[cfg(test)]
mod sheet_sync_tests;
#[cfg(test)]
mod zone_fill_tests;
#[cfg(test)]
mod save_beside_tests;
mod sheet_strip;
pub(crate) mod view_strip;
pub(crate) mod confirm;
mod confirm_html;
#[cfg(test)]
pub(crate) mod gap_list;
#[cfg(test)]
pub(crate) mod kicad_source;
mod sheets;
mod stage;
pub(crate) mod feedback;
pub(crate) mod footprint_offer;
pub(crate) mod toasts;
pub(crate) mod tools;
#[path = "../viewer3d/mod.rs"]
pub(crate) mod viewer3d;

use std::{collections::HashSet, path::PathBuf, sync::{OnceLock, mpsc::{Receiver, TryRecvError}}, time::Instant};

use kelvin_app::canvas::Canvas;
use kelvin_engine::{core::{Call, Diff, DocId, Engine}, geom::V2, kiid::Kiid, threads::drop_later};
use kelvin_engine::settings::{app_settings::default_grid_size_list, color4d::Color4d};
use kelvin_engine::settings::common_settings::{CommonSettings, new_common_settings};
use kelvin_engine::settings::eeschema_settings::{EeschemaSettings, new_eeschema_settings};
use kelvin_engine::settings::footprint_editor_settings::{FootprintEditorSettings, new_footprint_editor_settings};
use kelvin_engine::settings::pl_editor_settings::{PlEditorSettings, new_pl_editor_settings};
use kelvin_engine::settings::gerbview_settings::new_gerbview_settings;
use kelvin_engine::settings::pcbnew_settings::{PcbnewSettings, new_pcbnew_settings};
use kelvin_engine::settings::symbol_editor_settings::{SymbolEditorSettings, new_symbol_editor_settings};
use kelvin_render::{Scene, pcb::{ViewOptions, Visibility}};
use rune::{Color, Cursor, Cx, El, Icon, KeyEvent, LiveText, TextEdit, Tx, Waker, col, color, el, icon, row, text};
use serde_json::json;

pub use model::LayerId;
pub(crate) use model::BoardChange;
pub use stage::canvases;
pub use viewer3d::{Viewer3dGpu, preview::slot as footprint_3d_slot};

use classified::{Class, classified};
use keymap::{Action, Keymap};
use model::{Document, Units, length};
use open::{Look, Opened, Opening};
use pcb::{Connected, Pcb, Rebuild, spawn_connectivity, spawn_rebuild, visible_layers};
use sheets::Sheets;
use toasts::Toast;

use crate::setup::setup_page;
use crate::theme::{LayerPalette, Theme, motion, radius, schematic::sheet_colors, space, text as ty};

pub const BOARD: usize = 0;
pub const SHEET: usize = 1;
pub const GERBER: usize = 2;
pub const FOOTPRINT: usize = 3;
pub const SYMBOL: usize = 4;
pub const PREVIEW: usize = 5;
pub const PREVIEW_FOOTPRINT: usize = 6;
const HEADLESS_OPEN_AT: f64 = 0.3;
const COVER_PICTURE_SECONDS: f64 = 1.0;
const HEADLESS_REBUILD_WAIT: f64 = 0.5;
const SCHEMATIC_GRID: usize = 1;
const BOARD_GRID: usize = 15;
const POINTS_PER_INCH: f64 = 96.0;
const DEFAULT_VIEWPORT: [f64; 2] = [1280.0, 772.0];
const MARKER_REACH_NM: i32 = 2_540_000;
const SCH_IU_NM: i32 = 100;

pub static STARTED: OnceLock<Instant> = OnceLock::new();

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum View {
    Board,
    Schematic,
    Gerber,
    Board3d,
    Footprint,
    Symbol,
}

impl View {
    pub fn name(self) -> &'static str {
        match self {
            View::Board => "board",
            View::Schematic => "schematic",
            View::Gerber => "Gerber",
            View::Board3d => "3D",
            View::Footprint => "footprint",
            View::Symbol => "symbol",
        }
    }

    pub(crate) fn canvas(self) -> usize {
        match self {
            View::Board | View::Board3d => BOARD,
            View::Schematic => SHEET,
            View::Gerber => GERBER,
            View::Footprint => FOOTPRINT,
            View::Symbol => SYMBOL,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum List {
    RouteSizes,
    RouteLayers,
    ViaNets,
    SelectionMembers,
    Layers,
    Checks,
    Sheets,
    Palette,
    Setup,
    Recent,
    Templates,
    Files,
    Gerbers,
    RuleEditor,
    PreferencePages,
    PreferenceGrids,
    Footprints,
    Symbols,
    SimulationSignals,
    SimulationDevices,
    SimulationModels,
    SimulationTypes,
}

classified! {
pub struct Ui {
    Tab pub view: View,
    Window pub panels: bool,
    Window pub layers_open: bool,
    Window pub inspector_open: bool,
    Window pub show_empty_fields: bool,
    Window pub docks: Box<[dock::Layout; 6]>,
    Tab pub dock_offsets: [Option<dock::Offset>; 5],
    Window pub action_by_key: bool,
    Window pub window_size: [f32; 2],
    Window seen_layers: bool,
    Window seen_hierarchy: bool,
    Window seen_library: bool,
    Window seen_inspector: bool,
    Window seen_checks: bool,
    Window pub library_tree_open: bool,
    Window pub focus_properties: bool,
    Window pub checks_open: bool,
    Window pub hierarchy_open: bool,
    Tab pub hierarchy_collapsed: HashSet<String>,
    Window pub technical_open: bool,
    Carried pub palette_open: bool,
    Window pub query: TextEdit,
    Window pub palette_index: usize,
    Tab pub hover: Option<(List, usize)>,
    Window pub layer_colors: LayerPalette,
    Window pub user_theme: Option<layers_panel::colors::Theme>,
    Window pub user_theme_file: String,
    Window pub theme_files: Vec<layers_panel::colors::ThemeFile>,
    Window pub footprint_theme: Option<layers_panel::colors::Theme>,
    Window pub layer_picker: Option<Box<inspector::color::Picker>>,
    Tab pub selected_violation: Option<u32>,
    Window pub toasts: Vec<Toast>,
    Window pub next_toast: u64,
    Window pub now: f64,
    Window pub status_flash: Option<(status_flash::Field, f64)>,
    Window pub ring: Option<([f32; 2], f64)>,
    Window pub feedback: Box<feedback::Feedback>,
    Tab pub marquee: Option<[f32; 4]>,
    Window pub by_key: bool,
    Window pub control_states: bool,
    Window pub pointer: Option<[f32; 2]>,
    Window pub pointer_held: Option<[f32; 2]>,
    Window pub pointer_window: Option<[f32; 2]>,
    Window pub pan_pointer: Option<[f32; 2]>,
    Window pub focused: bool,
    Window pub bounding_boxes: bool,
    Window pub advanced: kelvin_engine::project::advanced_config::AdvancedConfig,
    Window pub grids: [Vec<i64>; 5],
    Window pub grid: [usize; 5],
    Tab pub inspect: Box<inspector::Draft>,
    Tab pub inspect_held: Box<inspector::Held>,
    Window pub common: Box<CommonSettings>,
    Window pub toolbars: Box<toolbar_config::Toolbars>,
    Window pub eeschema: Box<EeschemaSettings>,
    Window pub ai: bool,
    Window pub hints_on: bool,
    Window pub move_keeps_wires: bool,
    Window pub pcbnew: Box<PcbnewSettings>,
    Window pub symbol_editor: Box<SymbolEditorSettings>,
    Window pub footprint_editor: Box<FootprintEditorSettings>,
    Window pub pl_editor: Box<PlEditorSettings>,
    Window pub habits: habits::Habits,
}
}

classified! {
pub struct State {
    Window pub theme: Theme,
    Handed pub ui: Ui,
    Window pub keymap: Keymap,
    Tab pub doc: Document,
    Tab doc_board: Option<std::sync::Arc<kelvin_engine::pcb::board::Board>>,
    Tab net_classes: Option<model::NetClassCache>,
    Tab pub engine: Option<Engine>,
    Tab pub engine_nonce: u64,
    Tab pub sheets: Option<Sheets>,
    Tab pub net_navigator: Option<Box<net_navigator::NetNavigator>>,
    Tab pub net_inspector: Option<Box<net_inspector::NetInspector>>,
    Tab pub search_pane: Option<Box<search_pane::SearchPane>>,
    Tab pub pcb: Option<Box<Pcb>>,
    Tab pub canvases: Vec<Canvas>,
    Tab pub opening: Opening,
    Tab pub selected: std::sync::Arc<HashSet<Kiid>>,
    Tab pub selection_order: Vec<Kiid>,
    Tab pub net: Option<i32>,
    Tab pub also_nets: Vec<i32>,
    Tab pub last_net: Option<i32>,
    Tab pub current_net: Option<i32>,
    Tab pub net_filter: rune::TextEdit,
    Tab probe_other: bool,
    Tab cross_flash: Option<cross_flash::CrossFlash>,
    Tab pub cursor: LiveText,
    Tab pub zoom: LiveText,
    Carried pub agents: Box<attach::Agents>,
    Tab pub checks: checks::Checks,
    Window pub api: Option<Box<api_host::ApiHost>>,
    Tab pub api_staged_shown: bool,
    Tab pub(crate) api_discarded: Vec<api_host::Discarded>,
    Tab pub autoplace_run: Option<autoplace::Running>,
    Tab pub vertex_pane: Option<Box<vertex_pane::VertexPane>>,
    Tab pub tools: tools::Tools,
    Tab pub calculator: Option<Box<crate::calculator::Calculator>>,
    Tab pub report: Option<crate::report_dialog::Report>,
    Tab connecting: Option<Receiver<Connected>>,
    Tab rebuilding: Option<(Receiver<(Pcb, Scene)>, f64)>,
    Tab board_waiting: Option<BoardChange>,
    Tab board_view_replay: bool,
    Tab edit_tail: Option<edit_tail::EditTail>,
    Tab away: Option<engine_away::Away>,
    Tab next_step: Option<engine_away::Then>,
    Tab returned: Option<Box<engine_away::Prepared>>,
    Tab pub(crate) defer_refresh: bool,
    Tab net_colors: Option<Box<board_display::NetColors>>,
    Tab saving: Option<saving::Saving>,
    Tab after_backup: Option<saving::Deferred>,
    Tab library_load: Option<library_load::LibraryLoad>,
    Tab parts_job: Option<chooser_online::PartsJob>,
    Handed pub waker: Option<Waker>,
    Handed pub(crate) leaving: leaving::Leaving,
    Window pub(crate) native_menu: native_menu::Refresh,
    Window pub(crate) updates: crate::update_notice::Updates,
    Window pub navlib: crate::navlib::Navlib,
    Window window_memory: frame::WindowMemory,
    Window adapter: u64,
    Window presses_seen: u64,
    Window pub background_jobs: kelvin_engine::background_jobs::BackgroundJobsMonitor,
    Tab pub background_list: bool,
    Tab pending: Option<PathBuf>,
    Tab clipboard: Option<clipboard::Clip>,
    Tab pub pointer_warp: Option<[f32; 2]>,
    Tab paste_special: Option<(String, Option<String>)>,
    Tab append_board_requested: bool,
    Tab pub(crate) migrate_3d_file_requested: bool,
    Tab datasheet_choice: Option<std::path::PathBuf>,
    Tab save_board_requested: Option<bool>,
    Tab keep_view: Option<View>,
    Tab pub first_frame: bool,
    Tab loads_wait: bool,
    Tab cover_picture: Option<(first_picture::Shown, f64)>,
    Tab timed: bool,
    Carried pub palette: palette::Session,
    Window pub translations: kelvin_engine::i18n::Translations,
    Tab pub plugins: plugin_runner::Plugins,
    Tab native: plugins::Native,
    Tab pub appearance: layers_panel::Appearance,
    Tab pub setup: Option<Box<crate::setup::Dialog>>,
    Carried pub manager: Box<crate::project_manager::Manager>,
    Tab pub gerbview: Box<gerbview::Gerbview>,
    Tab pub footprint_editor: Box<footprint_editor::FootprintEditor>,
    Tab pub symbol_editor: Box<symbol_editor::SymbolEditor>,
    Tab pub chooser: Option<chooser::Chooser>,
    Tab pub design_blocks: Option<Box<design_blocks::Panel>>,
    Tab pub sheet_pin: Option<sheet_pin::Prompt>,
    Tab pub confirm: confirm::Confirm,
    Tab panic_reported: bool,
    Tab pub focus_items: Vec<Kiid>, Tab pub lens: lens::LensState,
    Tab pub sheet_sync: Option<sheet_sync::Dialog>,
    Tab pub ds: Option<Box<drawing_sheet_editor::Editor>>,
    Tab pub viewer3d: Box<viewer3d::Viewer3d>,
    Tab pub rule_editor: Option<Box<crate::setup::rule_editor::RuleEditor>>,
    Tab pub fields_table: Option<Box<crate::fields_table::FieldsTable>>,
    Tab pub pin_table: Option<Box<crate::pin_table::PinTable>>,
    Tab pub symbol_checker: Option<Box<crate::symbol_checker::SymbolChecker>>,
    Tab pub lib_properties: Option<Box<crate::lib_properties::LibProperties>>,
    Tab pub pad_table: Option<Box<crate::pad_table::PadTable>>,
    Tab pub fp_fields: Option<Box<crate::fp_fields::FpFields>>,
    Tab pub empty_drawing_sheet_pending: bool,
    Tab pub kept_form: Option<Box<palette::form::Form>>,
    Tab pub lib_links: Option<Box<crate::lib_links::LibLinks>>,
    Tab pub lib_fields: Option<Box<crate::lib_fields::LibFields>>,
    Tab pub simulator: Option<Box<crate::simulator::Simulator>>,
    Tab pub assign: Option<Box<crate::footprint_assignment::Assign>>,
    Tab pub footprint_viewer: Option<Box<crate::footprint_viewer::Viewer>>,
    Tab pub symbol_viewer: Option<Box<crate::symbol_viewer::Viewer>>,
    Tab pub footprint_cache: Option<Box<(i64, kelvin_engine::sch::cvpcb::footprints::FootprintList)>>,
    Tab pub board_statistics: Option<Box<crate::board_statistics::BoardStatistics>>,
    Tab pub embedded_files: Option<Box<crate::embedded_files::EmbeddedFilesDialog>>,
    Tab pub generators_dialog: Option<Box<crate::generators_dialog::GeneratorsDialog>>,
    Tab pub database_settings: Option<Box<crate::database_settings::DatabaseSettingsDialog>>,
    Tab pub syntax_help: Option<Box<crate::syntax_help::SyntaxHelp>>,
    Tab pub image_converter: Option<Box<crate::image_converter::ImageConverter>>,
    Tab pub image_converter_settings: crate::image_converter::Settings,
    Tab pub image_converter_history: Vec<String>,
    Tab pub pcm: Option<Box<crate::pcm_dialog::Pcm>>,
    Tab pub remote_symbols: Option<Box<crate::remote_symbols::RemoteSymbols>>,
    Tab pub remote_panel: Option<Box<crate::remote_panel::RemotePanel>>,
    Tab pub connect_agents: Option<Box<crate::connect_agents::ConnectAgents>>,
    Window pub first_run: Option<Box<crate::first_run::FirstRun>>, Window pub tour: Option<Box<tour::Tour>>, Window pub tour_entry: Option<tour::Entry>,
    Window pub retiring_listener: Option<std::sync::Weak<std::sync::atomic::AtomicBool>>,
    Window pub follow_system: bool,
    Window pub system_dark: std::cell::Cell<Option<bool>>,
    Window pub(crate) reduced_motion: std::cell::Cell<bool>,
    Window pub support: crate::support::Support, Window pub whats_new: whats_new::Notice, Window pub whats_new_held: whats_new::Held,
    Tab pub(crate) receipt: Box<crate::receipt::Pending>,
    Tab pub intro: Option<crate::intro::Intro>,
    Tab pub check_job: Option<Box<crate::check_job::CheckJob>>,
    Tab pub render_job: Option<Box<crate::render_job::RenderJob>>,
    Tab pub job_settings: Option<Box<crate::job_settings::JobSettings>>,
    Tab pub destination_dialog: Option<Box<crate::destination_dialog::DestinationDialog>>,
    Tab pub preferences: Option<Box<crate::preferences::Preferences>>,
    Tab pub library_tables: Option<Box<crate::library_tables::LibraryTables>>,
    Tab pub configure_paths: Option<Box<crate::configure_paths::ConfigurePaths>>,
    Tab pub edit_advanced_config: Option<Box<crate::advanced_config_dialog::EditAdvancedConfig>>,
    Tab pub bom_dialog: Option<Box<crate::bom_dialog::BomDialog>>,
    Tab pub sim_model_dialog: Option<Box<crate::sim_model_dialog::SimModelDialog>>,
    Tab pub statistics_options: crate::board_statistics::Options,
    Tab pub find: crate::dialogs::sch::find::Tool,
    Tab pub last_output: serde_json::Value,
    Tab pub last_added: Vec<kelvin_engine::kiid::Kiid>,
    Tab pub updated_footprints: Vec<kelvin_engine::kiid::Kiid>,
    Tab pub last_changed: usize,
    Tab pub vcs: Box<crate::vcs::Vcs>,
    Tab pub autosave: crate::autosave::Autosave,
    Tab pub find_bar: Option<Box<find_bar::FindBar>>,
    Tab pub agent_bar: Box<agentbar::Bar>,
    Tab pub console: Option<Box<console::Console>>,
    Tab pub auto_repeat: Box<auto_repeat::AutoRepeat>,
    Tab pub local_origins: [V2; 5],
    Tab pub imperial_unit: Units,
    Tab pub idle_units: [(Units, Units); 6],
    Window pub workspace: Box<workspace::Workspace>, Tab pub split: Box<workspace::split::Split>,
    Tab pub sync: Box<workspace::sync::Sync>,
}
}

pub(crate) fn grid_nm(size: &str) -> i64 {
    let (value, unit) = size.trim().split_once(' ').unwrap_or((size, "mm"));
    let value: f64 = value.parse().unwrap_or(0.0);
    (value * if unit == "mil" { 25_400.0 } else { 1e6 }).round() as i64
}

fn grids(app: &str) -> Vec<i64> {
    default_grid_size_list(app).iter().map(|g| grid_nm(&g.x)).collect()
}

fn empty_canvas() -> Canvas {
    Canvas::new(Scene::new([0.0; 3]), [0.0; 2], 1e-5)
}

fn protect_user_settings() {
    if rune::is_headless() || cfg!(test) {
        kelvin_engine::project::protect_user_settings();
    }
}

pub fn init() -> State {
    protect_user_settings();
    let args = rune::tooling::Args::parse();
    let launch_args: &[String] = if cfg!(test) { &[] } else { rune::extra_args() };
    let new_drawing_sheet = launch_args.iter().any(|argument| argument == crate::project_manager::files::NEW_DRAWING_SHEET_FLAG);
    let extra: Vec<String> = launch_args.iter().filter(|argument| *argument != crate::project_manager::files::NEW_DRAWING_SHEET_FLAG).cloned().collect();
    let (calculator, path) = crate::calculator::from_args(&extra);
    let mut s = State::blank();
    if args.headless() {
        s.take_the_theme_of_a_snapshot(args.theme.as_deref());
    }
    s.loads_wait &= !std::env::args().any(|argument| argument == "--realtime");
    s.timed = args.trace.is_some();
    if let Some(dir) = kelvin_engine::project::user_settings_dir().filter(|_| !crate::dialogs::session_only()) {
        crate::dialogs::warn_of_unreadable_settings(&mut s, &dir);
        dock::load(&mut s, &dir);
    }
    s.calculator = calculator.map(Box::new);
    s.ui.advanced = kelvin_engine::project::advanced_config::AdvancedConfig::from_user_settings();
    s.load_app_settings();
    s.check_first_run();
    if let (true, Some((width, height))) = (args.headless(), args.size) {
        s.ui.window_size = [width, height];
        let [_, _, free_w, free_h] = frame::Frame::of(&s, s.ui.window_size).free();
        for canvas in &mut s.canvases {
            canvas.set_viewport([f64::from(free_w), f64::from(free_h)]);
        }
    }
    let paths: Vec<PathBuf> = extra.iter().map(PathBuf::from).collect();
    s.support.helper_launch = crate::embed::on() || new_drawing_sheet || s.calculator.is_some() || gerbview::is_gerber_set(&paths);
    if gerbview::is_gerber_set(&paths) {
        s.queue_gerbers(paths);
        return s;
    }
    if new_drawing_sheet {
        drawing_sheet_editor::open_new(&mut s);
        return s;
    }
    let Some(path) = path else {
        if s.calculator.is_none() {
            crate::project_manager::launch(&mut s);
        }
        return s;
    };
    if path.extension().is_some_and(|extension| extension == "kicad_wks") {
        if let Err(message) = drawing_sheet_editor::open(&mut s, &path) {
            s.opening = Opening::Failed { path, message };
        }
        return s;
    }
    let Some(path) = crate::project_manager::demo::launch_file(&mut s, path) else {
        return s;
    };
    let scene_needs_design = args.scene.as_deref().is_some_and(|scene| scene != "default");
    let at_once = scene_needs_design || (args.script.is_none() && args.strip.is_none() && (args.snap.is_some() || args.tree.is_some()));
    if at_once {
        match open::open(&path, s.look(), None) {
            Ok(opened) => {
                s.install(opened);
                if args.scene.as_deref().is_some_and(|scene| scene.starts_with("gerber-") && scene != "gerber-empty") {
                    s.open_plotted_board_in_gerber_viewer(&path);
                }
            }
            Err(message) => s.opening = Opening::Failed { path, message },
        }
    } else {
        s.pending = Some(path);
    }
    s
}

impl State {
    pub(crate) fn blank() -> State {
        protect_user_settings();
        let theme = Theme::of(crate::preferences::appearance::at_start());
        let mut gerbview = Box::<gerbview::Gerbview>::default();
        gerbview.theme = gerbview::shown_theme(false, LayerPalette::Kelvin, theme.c.appearance, None);
        gerbview.board_colors = gerbview::board_colors(false, LayerPalette::Kelvin, theme.c.appearance);
        State {
            theme,
            keymap: Keymap::at_start(keymap::session_settings_dir().as_deref()),
            ui: Ui {
                view: View::Board,
                panels: true,
                layers_open: true,
                inspector_open: true,
                show_empty_fields: false,
                docks: Box::new(dock::Layout::all_defaults()),
                dock_offsets: [None; 5],
                action_by_key: false,
                window_size: [1440.0, 900.0],
                seen_layers: true,
                seen_hierarchy: true,
                seen_library: true,
                seen_inspector: true,
                seen_checks: false,
                library_tree_open: true,
                focus_properties: false,
                checks_open: false,
                hierarchy_open: true,
                hierarchy_collapsed: HashSet::new(),
                technical_open: false,
                palette_open: false,
                query: TextEdit::new(""),
                palette_index: 0,
                hover: None,
                layer_colors: LayerPalette::Kelvin,
                user_theme: layers_panel::colors::load_user_theme(),
                user_theme_file: layers_panel::colors::USER.to_owned(),
                theme_files: layers_panel::colors::theme_files(kelvin_engine::project::user_settings_dir()),
                footprint_theme: layers_panel::colors::load_footprint_theme(),
                layer_picker: None,
                selected_violation: None,
                toasts: Vec::new(),
                next_toast: 1,
                now: 0.0,
                status_flash: None,
                ring: None,
                feedback: Box::default(),
                marquee: None,
                by_key: false,
                control_states: false,
                pointer: None,
                pointer_held: None,
                pointer_window: None,
                pan_pointer: None,
                focused: true,
                advanced: Default::default(),
                bounding_boxes: false,
                grids: [grids("pcbnew"), grids("eeschema"), grids("gerbview"), grids("fpedit"), grids("symbol_editor")],
                grid: [BOARD_GRID, SCHEMATIC_GRID, usize::try_from(crate::dialogs::app_settings(new_gerbview_settings).base.window.inner.grid.last_size_idx).unwrap_or(0), BOARD_GRID, SCHEMATIC_GRID],
                inspect: Box::default(),
                inspect_held: Box::default(),
                common: Box::default(),
                toolbars: Box::default(),
                eeschema: Box::default(),
                ai: true,
                hints_on: true,
                move_keeps_wires: crate::preferences::wires::at_start(),
                pcbnew: Box::default(),
                symbol_editor: Box::default(),
                footprint_editor: Box::default(),
                pl_editor: Box::default(),
                habits: habits::Habits::load(None),
            },
            doc: Document::default(),
            doc_board: None,
            net_classes: None,
            engine: None,
            engine_nonce: 0,
            sheets: None,
            net_navigator: None,
            net_inspector: None,
            search_pane: None,
            pcb: None,
            canvases: vec![empty_canvas(), empty_canvas(), empty_canvas(), empty_canvas(), empty_canvas(), empty_canvas(), empty_canvas(), empty_canvas(), empty_canvas(), empty_canvas()],
            opening: Opening::Empty,
            selected: Default::default(),
            selection_order: Vec::new(),
            net: None,
            also_nets: Vec::new(),
            last_net: None,
            current_net: None,
            net_filter: TextEdit::new(""),
            probe_other: false,
            cross_flash: None,
            cursor: LiveText::new(""),
            zoom: LiveText::new(""),
            agents: Box::default(),
            checks: checks::Checks::default(),
            api: None,
            api_staged_shown: false,
            api_discarded: Vec::new(),
            autoplace_run: None,
            vertex_pane: None,
            tools: tools::Tools::default(),
            calculator: None,
            report: None,
            connecting: None,
            rebuilding: None,
            board_waiting: None,
            board_view_replay: false,
            edit_tail: None,
            away: None,
            next_step: None,
            returned: None,
            defer_refresh: false,
            net_colors: None,
            saving: None,
            after_backup: None,
            library_load: None,
            parts_job: None,
            waker: None,
            adapter: 0,
            presses_seen: 0,
            updates: Default::default(),
            navlib: crate::navlib::Navlib::default(),
            window_memory: Default::default(),
            pending: None,
            clipboard: None,
            pointer_warp: None,
            paste_special: None,
            append_board_requested: false,
            migrate_3d_file_requested: false,
            datasheet_choice: None,
            save_board_requested: None,
            background_jobs: Default::default(),
            background_list: false,
            keep_view: None,
            first_frame: false,
            loads_wait: rune::is_headless(),
            cover_picture: None,
            timed: false,
            palette: palette::Session::default(),
            translations: language::load(),
            plugins: plugin_runner::Plugins::default(),
            native: plugins::Native::default(),
            appearance: layers_panel::Appearance::default(),
            setup: None,
            manager: Box::default(),
            gerbview,
            footprint_editor: Box::default(),
            symbol_editor: Box::default(),
            chooser: None,
            design_blocks: None,
            sheet_pin: None,
            confirm: confirm::Confirm::default(),
            panic_reported: false,
            focus_items: Vec::new(), lens: Default::default(),
            sheet_sync: None,
            ds: None,
            viewer3d: Box::default(),
            rule_editor: None,
            fields_table: None,
            pin_table: None,
            symbol_checker: None,
            lib_properties: None,
            pad_table: None,
            fp_fields: None,
            empty_drawing_sheet_pending: false,
            kept_form: None,
            lib_links: None,
            lib_fields: None,
            simulator: None,
            assign: None,
            footprint_viewer: None,
            symbol_viewer: None,
            footprint_cache: None,
            board_statistics: None,
            embedded_files: None,
            generators_dialog: None,
            database_settings: None,
            syntax_help: None,
            image_converter: None,
            image_converter_settings: crate::image_converter::Settings::default(),
            image_converter_history: Vec::new(),
            pcm: None,
            remote_symbols: None,
            remote_panel: None,
            connect_agents: None,
            first_run: None, tour: None, tour_entry: None,
            retiring_listener: None,
            follow_system: false,
            system_dark: std::cell::Cell::new(None),
            reduced_motion: std::cell::Cell::new(false),
            support: Default::default(), whats_new: Default::default(), whats_new_held: Default::default(),
            receipt: Box::default(),
            intro: None,
            check_job: None,
            render_job: None,
            job_settings: None,
            destination_dialog: None,
            preferences: None,
            library_tables: None,
            configure_paths: None,
            edit_advanced_config: None,
            bom_dialog: None,
            sim_model_dialog: None,
            statistics_options: crate::board_statistics::Options::default(),
            find: crate::dialogs::sch::find::Tool::default(),
            last_output: serde_json::Value::Null,
            last_added: Vec::new(),
            updated_footprints: Vec::new(),
            last_changed: 0,
            vcs: Box::default(),
            autosave: Default::default(),
            leaving: Default::default(),
            native_menu: Default::default(),
            find_bar: None,
            agent_bar: Box::default(),
            console: None,
            auto_repeat: Default::default(),
            local_origins: [V2::ZERO; 5],
            imperial_unit: Units::Inch,
            idle_units: [(Units::Mm, Units::Inch); 6],
            workspace: Box::default(), split: Box::default(),
            sync: Box::default(),
        }
    }
}

pub fn setup(s: &mut State, waker: Waker) {
    crate::intro::wake(s, waker.clone()); crate::embed::dress(s);
    if let Some(path) = s.pending.take() {
        s.open_project(path, waker.clone());
    }
    s.background_jobs.set_notify(Some(waker.clone()));
    s.start_launch_services(waker.clone());
    s.waker = Some(waker);
    s.start_agent_listener();
    crate::first_run::newer::start(s);
    s.start_first_save_backup();
    s.sync_api_server();
    s.start_queued_gerbers();
}

impl State {
    #[cfg(test)]
    pub(crate) fn save_in_background_for_test(&mut self) -> bool {
        self.waker = Some(std::sync::Arc::new(|| {}));
        self.first_frame = true;
        self.save() && self.saving.is_some()
    }

    #[cfg(test)]
    pub(crate) fn open_for_test(&mut self, path: &std::path::Path) {
        self.install(open::open(path, self.look(), None).unwrap());
    }

    pub(crate) fn waits_for_loads(&self) -> bool {
        self.loads_wait
    }

    pub(crate) fn install(&mut self, mut opened: Opened) {
        kelvin_engine::trace::mark("install: start");
        self.agents_forget_project();
        self.finish_saving();
        self.forget_work_beside_the_frame();
        self.rebuilding = None;
        self.board_waiting = None;
        self.board_view_replay = false;
        self.panic_reported = false;
        if std::mem::take(&mut self.empty_drawing_sheet_pending) {
            opened.engine.use_empty_drawing_sheet();
            opened.doc.dirty = true;
            opened.sheet_ready = None;
            let colors = self.look();
            if let Some(sheets) = opened.sheets.as_mut() {
                sheets.set_drawing_sheet(kelvin_engine::project::drawing_sheet::DrawingSheet::empty_sheet());
                opened.sheet_scene = Some(sheets.build(opened.engine.design(), colors.sheet_colors, &colors.eeschema));
            }
        }
        eprintln!(
            "kelvin: {} opened: engine {:.0} ms, first sheet scene {:.0} ms, board scene {:.0} ms",
            opened.doc.project, opened.parse_ms, opened.scene_ms, opened.board_ms
        );
        for message in opened.engine.load_errors() {
            eprintln!("kelvin: {message}");
        }
        let incomplete: Vec<&str> = opened.engine.design().schematic.iter().flat_map(|schematic| &schematic.screens).filter_map(|loaded| Some(loaded.screen.load_error.as_ref()?.error.as_str())).collect();
        if !incomplete.is_empty() {
            self.say(feedback::Kind::LoadFailed, "Sheet not loaded completely", incomplete.join("\n"));
        }
        self.doc = opened.doc;
        self.doc_board = opened.doc_board;
        self.net_classes = opened.net_classes;
        opened.engine.set_footprint_editor_defaults(&self.ui.footprint_editor);
        opened.engine.set_global_field_templates(&self.ui.eeschema.drawing_field_names);
        opened.engine.set_ratsnest_later(true);
        self.engine = Some(opened.engine);
        self.autosave.opened(opened.as_opened);
        self.engine_nonce = std::hash::BuildHasher::hash_one(&std::collections::hash_map::RandomState::new(), std::time::SystemTime::now());
        self.viewer3d = Box::default();
        self.sheets = opened.sheets;
        if let Some(scene) = opened.sheet_scene {
            self.canvases[SHEET].scene = scene;
            self.canvases[SHEET].prepared = opened.sheet_ready;
        }
        if let Some((pcb, scene)) = opened.pcb {
            self.canvases[BOARD].scene = scene;
            self.canvases[BOARD].prepared = opened.board_ready;
            self.pcb = Some(Box::new(pcb));
            self.read_layer_alphas();
        }
        self.appearance = self.engine.as_ref().map(layers_panel::Appearance::from_engine).unwrap_or_default();
        self.show_appearance();
        self.connecting = opened.connecting;
        if opened.connected {
            self.refresh_net_colors();
        }
        self.ui.view = if self.sheets.is_some() && (opened.requested_schematic || !self.board_drawn() || self.engine.as_ref().and_then(|engine| engine.design().board.as_ref()).is_some_and(|(file, _)| !file.exists())) { View::Schematic } else { View::Board };
        if let Some(view) = self.keep_view.take() {
            self.ui.view = view;
        }
        self.opening = Opening::Ready;
        self.ui.dock_offsets.fill(None);
        self.fit(View::Board, false);
        self.fit(View::Schematic, false);
        self.vcs_refresh();
        self.plugins_opened();
        crate::dialogs::sch::bus_migration::open_after_load(self);
        crate::dialogs::pcb::migrate_3d_models::after_load(self);
        self.start_first_save_backup();
        workspace::sync::baseline(self);
        workspace::split_memory::restore(self);
        self.clear_checks_for_a_new_document();
        kelvin_engine::trace::mark("install: done");
    }

    pub(crate) fn look(&self) -> Look {
        let viewport = self.canvases[BOARD].viewport();
        Look {
            sheet_colors: sheet_colors(self.ui.layer_colors, &self.theme.c, self.ui.user_theme.as_deref()),
            palette: self.ui.layer_colors.board(self.theme.c.appearance),
            theme: self.board_theme(),
            viewport: if viewport[0] > 0.0 { viewport } else { DEFAULT_VIEWPORT },
            eeschema: (*self.ui.eeschema).clone(),
            display: self.board_display_options(),
            hi_contrast_factor: 1.0 - self.ui.common.appearance_hicontrast_dimming_factor,
            ratsnest_global: self.ui.pcbnew.pcb_display_ratsnest_global,
            ratsnest_curved: self.ui.pcbnew.pcb_display_ratsnest_curved,
        }
    }

    pub fn layer_changed(&mut self) {
        if matches!(self.tools.active, Some(tools::Active::Draw(_)))
            && let Some(row) = self.doc.layers.iter_mut().find(|row| row.id == self.doc.active_layer)
        {
            row.visible = true;
        }
        self.show_layers();
    }

    pub(crate) fn board_view_after_rebuild(&mut self) -> bool {
        self.board_view_replay |= self.rebuilding.is_some();
        self.rebuilding.is_some()
    }

    pub fn show_layers(&mut self) {
        if self.board_view_after_rebuild() || self.restyle_later() {
            return;
        }
        let theme = self.board_theme();
        let Some(pcb) = self.pcb.as_mut() else { return };
        let board = pcb.board().clone();
        let layers = visible_layers(&self.doc.layers);
        pcb.show(&mut self.canvases[BOARD].scene, &board, layers, i32::from(self.doc.active_layer.0), self.ui.layer_colors.board(self.theme.c.appearance), theme);
        self.read_layer_alphas();
    }

    fn view_in_background(&self) -> bool {
        self.waker.is_some() && self.first_frame && !tools::any_active(self) && self.connecting.is_none() && self.rebuilding.is_none() && self.board_waiting.is_none() && self.pcb.is_some()
    }

    pub(crate) fn display_later(&mut self) -> bool {
        if !self.view_in_background() {
            return false;
        }
        let options = self.board_display_options();
        let Some(pcb) = self.pcb.as_deref() else { return false };
        let done = pcb::spawn_display(pcb.clone(), self.canvases[BOARD].scene.clone(), options, self.waker.clone());
        self.rebuilding = Some((done, self.ui.now));
        true
    }

    pub(crate) fn restyle_later(&mut self) -> bool {
        if !self.view_in_background() {
            return false;
        }
        let (net_color_mode, net_colors) = self.board_net_colors();
        let a = &self.appearance;
        let look = pcb::Look {
            layers: visible_layers(&self.doc.layers),
            active: i32::from(self.doc.active_layer.0),
            palette: self.ui.layer_colors.board(self.theme.c.appearance),
            theme: self.board_theme(),
            hidden: self.hidden_view_layers(),
            opacity: a.opacities(),
            mode: a.high_contrast,
            hi_contrast_factor: 1.0 - self.ui.common.appearance_hicontrast_dimming_factor,
            hidden_nets: self.hidden_net_codes(),
            rules: self.ratsnest_rules(),
            net_color_mode,
            net_colors,
        };
        let Some(pcb) = self.pcb.as_deref() else { return false };
        let scene = &self.canvases[BOARD].scene;
        let job = pcb::Restyle { pcb: pcb.clone(), scene: scene.clone(), uploaded: scene.clone(), look, stager: self.canvases[BOARD].stager.clone() };
        self.rebuilding = Some((pcb::spawn_restyle(job, self.waker.clone()), self.ui.now));
        true
    }

    fn read_layer_alphas(&mut self) {
        let Some(pcb) = &self.pcb else { return };
        for row in &mut self.doc.layers {
            row.opacity = (pcb.layer_color(i32::from(row.id.0)).a * 100.0).round() as u8;
        }
    }

    pub fn layer_color(&self, id: LayerId) -> Color {
        let c = self.pcb.as_ref().map_or(Color4d::new(0.5, 0.5, 0.5, 1.0), |p| p.layer_color(i32::from(id.0)));
        Color { r: color::srgb_decode(c.r as f32), g: color::srgb_decode(c.g as f32), b: color::srgb_decode(c.b as f32), a: c.a as f32 }
    }

    pub fn element_color(&self, layer: i32) -> Option<Color> {
        let pcb = self.pcb.as_ref().filter(|pcb| pcb.element_visible(layer))?;
        let c = pcb.layer_color(layer);
        Some(Color { r: color::srgb_decode(c.r as f32), g: color::srgb_decode(c.g as f32), b: color::srgb_decode(c.b as f32), a: c.a as f32 })
    }

    fn repaint_board_detail(&mut self) -> bool {
        if !workspace::split::shows(self, View::Board) {
            return false;
        }
        let Some(pcb) = self.pcb.as_mut() else { return false };
        let canvas = &mut self.canvases[BOARD];
        pcb.set_zoom(&mut canvas.scene, canvas.points_per_nm)
    }

    fn repaint_sheet_detail(&mut self) -> bool {
        if !workspace::split::shows(self, View::Schematic) || self.sheet_ghost_shown() {
            return false;
        }
        let now = self.ui.now;
        let zoom = self.canvases[SHEET].points_per_nm;
        let scale = self.canvases[SHEET].pixels_per_point;
        let Some(sheets) = self.sheets.as_mut() else { return false };
        if (zoom / sheets.zoom_seen).ln().abs() > 1e-9 {
            sheets.zoom_seen = zoom;
            sheets.zoom_moved_at = now;
        }
        let first = sheets.zoom <= 0.0;
        let stale = first || scale != sheets.pixels_per_point || (zoom / sheets.zoom).ln().abs() >= sheets::REPAINT_ZOOM_STEP;
        if !stale || !self.engine.as_ref().and_then(|engine| engine.design().schematic.as_ref()).is_some_and(|schematic| sheets.zoom_dependent(schematic)) {
            return false;
        }
        if !first && now - sheets.zoom_moved_at < sheets::ZOOM_SETTLE {
            return true;
        }
        self.paint_sheet();
        true
    }

    pub fn board_drawn(&self) -> bool {
        self.canvases[BOARD].scene.layer_count() > 0
    }

    fn take_opened(&mut self, now: f64) -> bool {
        if self.cover_picture.as_ref().is_some_and(|(_, until)| now >= *until) {
            self.cover_picture = None;
            return true;
        }
        let Opening::Loading { result, path, gpu, picture, clock } = &mut self.opening else { return false };
        if matches!(clock, open::Clock::Staged(_)) {
            return false;
        }
        if let Some(sender) = gpu.take() {
            match self.canvases[BOARD].gpu.clone() {
                Some(parts) => drop(sender.send(parts)),
                None if self.loads_wait && now >= HEADLESS_OPEN_AT => {}
                None => *gpu = Some(sender),
            }
        }
        let received = match (self.loads_wait, now >= HEADLESS_OPEN_AT) {
            (true, false) => return false,
            (true, true) => result.recv().map_err(|_| TryRecvError::Disconnected),
            (false, _) => result.try_recv(),
        };
        match received {
            Ok(Ok(opened)) => {
                let (capture, shown) = (picture.capture(self.adapter), picture.shown.take());
                let elapsed = clock.elapsed(now);
                self.install(opened);
                crate::receipt::installed(self, elapsed);
                self.canvases[BOARD].capture = capture;
                self.canvases[BOARD].drawn_whole = false;
                self.cover_picture = shown.map(|shown| (shown, now + COVER_PICTURE_SECONDS));
            }
            Ok(Err(message)) => self.opening = Opening::Failed { path: path.clone(), message },
            Err(TryRecvError::Disconnected) => self.opening = Opening::Failed { path: path.clone(), message: "The loader stopped before it finished.".into() },
            Err(TryRecvError::Empty) => return picture.poll(),
        }
        true
    }

    fn take_connected(&mut self) -> bool {
        let Some(result) = &self.connecting else { return false };
        let received = if self.loads_wait { result.recv().map_err(|_| TryRecvError::Disconnected) } else { result.try_recv() };
        let connected = match received {
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => None,
            Ok(connected) => Some(connected),
        };
        self.connecting = None;
        let rules = self.ratsnest_rules();
        let (Some(connected), Some(pcb)) = (connected, self.pcb.as_mut()) else { return false };
        if !pcb.holds_board(&connected.board) {
            return false;
        }
        let board = connected.board.clone();
        pcb.set_ratsnest_rules(&mut self.canvases[BOARD].scene, rules);
        pcb.connect(&mut self.canvases[BOARD].scene, &board, connected);
        self.refresh_net_colors();
        true
    }

    fn ratsnest_rules(&self) -> ratsnest::Rules {
        ratsnest::Rules { global: self.ui.pcbnew.pcb_display_ratsnest_global, mode: self.appearance.ratsnest_mode, curved: self.ui.pcbnew.pcb_display_ratsnest_curved }
    }

    pub(crate) fn rebuilding_board(&self) -> bool {
        self.rebuilding.is_some()
    }

    fn take_rebuilt(&mut self) -> bool {
        let Some((done, since)) = &self.rebuilding else { return false };
        let received = match (rune::is_headless(), self.ui.now >= since + HEADLESS_REBUILD_WAIT) {
            (true, false) => return false,
            (true, true) => {
                let started = std::time::Instant::now();
                let received = done.recv().map_err(|_| TryRecvError::Disconnected);
                eprintln!("kelvin: headless rebuild wait {:.3} ms at {:.3} ms", started.elapsed().as_secs_f64() * 1000.0, self.ui.now * 1000.0);
                received
            }
            (false, _) => done.try_recv(),
        };
        match received {
            Err(TryRecvError::Empty) => false,
            Err(TryRecvError::Disconnected) => {
                self.rebuilding = None;
                self.board_waiting = None;
                self.rebuild_board(BoardChange::Whole);
                true
            }
            Ok(built) => {
                self.rebuilding = None;
                self.install_board(built);
                true
            }
        }
    }

    pub(crate) fn finish_board_rebuild(&mut self) {
        loop {
            if let Some((done, _)) = self.rebuilding.take() {
                match done.recv() {
                    Ok(built) => self.install_board(built),
                    Err(_) => {
                        self.board_waiting = None;
                        self.rebuild_board(BoardChange::Whole);
                    }
                }
            }
            match self.board_waiting.take() {
                Some(change) => self.rebuild_board(change),
                None if self.rebuilding.is_none() => return,
                None => {}
            }
        }
    }

    fn install_board(&mut self, (pcb, mut scene): (Pcb, Scene)) {
        let canvas = &mut self.canvases[BOARD].scene;
        scene.inherit_upload(std::mem::replace(canvas, Scene::new([0.0; 3])));
        *canvas = scene;
        drop_later(self.pcb.replace(Box::new(pcb)));
        self.read_layer_alphas();
        self.mark_board();
        self.emphasize();
        let codes = self.hidden_net_codes();
        if let Some(pcb) = self.pcb.as_mut() {
            pcb.hide_nets(&mut self.canvases[BOARD].scene, codes);
        }
        let replay = self.board_view_replay && self.board_waiting.is_none();
        if replay {
            self.board_view_replay = false;
        }
        if !(replay && self.restyle_later()) {
            self.refresh_net_colors();
            if replay {
                self.show_layers();
                self.show_appearance();
            }
        }
        if let Some(change) = self.board_waiting.take() {
            self.rebuild_board(change);
        }
        let settled = self.rebuilding.is_none();
        tools::route::board_installed(self, settled);
    }

    pub(crate) fn refresh(&mut self, board: BoardChange) {
        self.refresh_parts(board, true);
    }

    pub(crate) fn refresh_after(&mut self, diff: &Diff) {
        let board = self.board_change(diff);
        let sheets = !self.board_only(diff);
        self.refresh_parts(board, sheets);
    }

    fn board_only(&self, diff: &Diff) -> bool {
        self.engine.as_ref().is_some_and(|engine| board_only(engine, diff))
    }

    fn refresh_parts(&mut self, board: BoardChange, sheets: bool) {
        self.finish_edit();
        let mut rebuild = None;
        let mut documents = Some(move |s: &mut State| s.refresh_documents(sheets));
        if board != BoardChange::None {
            rebuild = self.prepare_board_rebuild_beside(board, &mut documents);
            self.viewer3d.board_changed();
            tools::autoroute_follow_board(self);
            if workspace::split::shows(self, View::Board3d) && self.ui.pcbnew.pcb_display_live_3d_refresh {
                self.start_3d_build(false);
            }
        }
        let refreshed = match documents.take() {
            Some(documents) => documents(self),
            None => self.engine.is_some(),
        };
        if !refreshed {
            return;
        }
        if sheets {
            self.rebuild_sheet();
        }
        self.rebuild_footprint(false);
        self.rebuild_symbol(false);
        self.reselect_existing();
        self.sync_check_settings();
        net_navigator::refresh(self);
        net_inspector::refresh(self);
        search_pane::refresh(self);
        if let Some(job) = rebuild {
            self.start_board_rebuild(job);
        }
        self.returned = None;
    }

    fn refresh_documents(&mut self, sheets: bool) -> bool {
        if let Some(returned) = self.returned.as_mut().filter(|returned| returned.sheet.is_some() == sheets)
            && let Some(built) = returned.document.take()
        {
            if let (Some(sheet), Some(old)) = (returned.sheet.as_mut(), self.sheets.as_mut()) {
                std::mem::swap(old, &mut sheet.sheets);
            }
            self.adopt_document(built);
            return true;
        }
        let Some(engine) = &self.engine else { return false };
        if let (true, Some(schematic), Some(old)) = (sheets, engine.design().schematic.as_ref(), self.sheets.as_mut()) {
            *old = fresh_sheets(old, schematic, engine.project.as_ref());
        }
        let paths = self.sheet_paths();
        let (components, nets) = if sheets { (Vec::new(), Vec::new()) } else { (std::mem::take(&mut self.doc.components), std::mem::take(&mut self.doc.nets)) };
        let built = built_document(engine, &paths, self.doc_board.as_deref().filter(|_| !sheets), components, nets, &mut self.net_classes);
        self.adopt_document(built);
        true
    }

    fn adopt_document(&mut self, (mut doc, board_now): (Document, Option<std::sync::Arc<kelvin_engine::pcb::board::Board>>)) {
        self.doc_board = board_now;
        for layer in &mut doc.layers {
            if let Some(old) = self.doc.layer(layer.id) {
                layer.visible = old.visible;
                layer.opacity = old.opacity;
            }
        }
        doc.active_layer = self.doc.active_layer;
        doc.cursor = self.doc.cursor;
        doc.agent = std::mem::take(&mut self.doc.agent);
        doc.violations = std::mem::take(&mut self.doc.violations);
        self.doc = doc;
    }

    fn rebuild_board(&mut self, change: BoardChange) {
        if let Some(job) = self.prepare_board_rebuild(change) {
            self.start_board_rebuild(job);
        }
    }

    fn start_board_rebuild(&mut self, job: Rebuild) {
        self.rebuilding = Some((spawn_rebuild(job, self.waker.clone()), self.ui.now));
        if let Some(engine) = &self.engine {
            engine.prepare_board_lookups_later();
        }
    }

    fn prepare_board_rebuild(&mut self, change: BoardChange) -> Option<Rebuild> {
        self.prepare_board_rebuild_beside(change, &mut None::<fn(&mut State) -> bool>)
    }

    fn prepare_board_rebuild_beside(&mut self, change: BoardChange, beside: &mut Option<impl FnOnce(&mut State) -> bool>) -> Option<Rebuild> {
        let in_background = self.waker.is_some() && self.first_frame && (!tools::any_active(self) || tools::route::rebuilds_beside(self));
        if in_background && self.rebuilding.is_some() {
            self.board_waiting = Some(self.board_waiting.take().unwrap_or(BoardChange::None).and(change));
            return None;
        }
        self.finish_board_rebuild();
        let board = &self.ghost_board().or_else(|| self.engine.as_ref().and_then(|e| e.design().board.as_ref()).map(|(_, board)| board.clone()))?;
        let (drawing_sheet, file_name) = self.engine.as_ref().map(pcb::board_page_source).unwrap_or_default();
        let a = &self.appearance;
        let visibility = Visibility { layers: visible_layers(&self.doc.layers), hidden_elements: a.hidden.iter().copied().filter(|&layer| layer != kelvin_engine::settings::layer_ids::LAYER_RATSNEST).collect() };
        let active_layer = i32::from(self.doc.active_layer.0);
        let view = ViewOptions { visibility, active_layer, palette: self.ui.layer_colors.board(self.theme.c.appearance), high_contrast: a.high_contrast, flipped: a.flipped, display: self.board_display_options(), opacity: a.opacities(), hi_contrast_factor: 1.0 - self.ui.common.appearance_hicontrast_dimming_factor, theme: self.board_theme(), drawing_sheet, file_name, stepped_alphas: self.pcb.as_ref().map(|pcb| pcb.stepped_alphas()).unwrap_or_default(), ..ViewOptions::default() };
        let rules = self.ratsnest_rules();
        let hidden_nets = self.hidden_net_codes();
        let emphasis = self.board_emphasis();
        if in_background {
            let board = board.clone();
            let carried = self.returned.as_mut().and_then(|returned| returned.carried.take()).filter(|carried| carried.change == change && std::sync::Arc::ptr_eq(&carried.board, &board));
            let mut connected = None;
            let carry = match carried {
                Some(carried) => {
                    if let Some(beside) = beside.take() {
                        beside(self);
                    }
                    connected = carried.connected;
                    carried.carry
                }
                None => {
                    let mut scene = std::mem::replace(&mut self.canvases[BOARD].scene, Scene::new([0.0; 3]));
                    let pcb = self.pcb.take();
                    let (pcb, carry) = std::thread::scope(|scope| {
                        let carrying = scope.spawn(|| carry_over(pcb, &mut scene, &board, &change, |_, _| {}));
                        if let Some(beside) = beside.take() {
                            beside(self);
                        }
                        carrying.join().expect("the carry of the shown board ends")
                    });
                    self.pcb = pcb;
                    self.canvases[BOARD].scene = scene;
                    carry
                }
            };
            let canvas = &mut self.canvases[BOARD];
            let job = Rebuild { snapshot: board, view, viewport: canvas.viewport(), carry, connected, rules, hidden_nets, emphasis, uploaded: canvas.scene.clone(), stager: canvas.stager.clone() };
            self.connecting = None;
            return Some(job);
        }
        let canvas = &mut self.canvases[BOARD];
        let carried = match (change, self.pcb.take()) {
            (BoardChange::Items(ids), Some(mut old)) => {
                let carry = old.carry(board, &ids, &mut canvas.scene).unwrap_or_else(|| old.hand_over(&mut canvas.scene, board, &ids));
                drop_later(old);
                Some(carry)
            }
            (_, old) => {
                drop_later(old);
                None
            }
        };
        let (mut pcb, mut scene) = Pcb::rebuilt(board, view, canvas.viewport(), carried);
        pcb.hide_nets(&mut scene, hidden_nets);
        drop_later(std::mem::replace(&mut canvas.scene, scene));
        self.pcb = Some(Box::new(pcb));
        self.connecting = Some(spawn_connectivity(board.clone(), self.waker.clone()));
        if let Some(engine) = &self.engine {
            engine.prepare_board_lookups_later();
        }
        self.read_layer_alphas();
        self.mark_board();
        None
    }

    fn board_change(&self, diff: &Diff) -> BoardChange {
        self.engine.as_ref().map_or(BoardChange::None, |engine| board_change(engine, diff))
    }

    fn sheet_paths(&self) -> Vec<String> {
        self.sheets.as_ref().map(|s| s.entries.iter().map(|e| e.path.clone()).collect()).unwrap_or_default()
    }

    pub(crate) fn rebuild_sheet(&mut self) {
        let mut displaced = false;
        if let Some(sheets) = self.sheets.as_mut() {
            sheets.forget_visits();
            displaced = std::mem::take(&mut sheets.displaced);
        }
        if displaced {
            self.restore_sheet_view();
        }
        self.paint_sheet();
    }

    fn paint_sheet(&mut self) {
        if self.ghost() {
            return;
        }
        let (Some(engine), Some(sheets)) = (&self.engine, self.sheets.as_mut()) else { return };
        if engine.design().schematic.is_none() {
            return;
        }
        let zoom = self.canvases[SHEET].points_per_nm;
        sheets.pixels_per_point = self.canvases[SHEET].pixels_per_point;
        let prepared = self.returned.as_mut().and_then(|returned| returned.sheet.as_mut()).filter(|sheet| sheet.zoom == zoom).and_then(|sheet| sheet.scene.take());
        self.canvases[SHEET].scene = match prepared {
            Some(scene) => scene,
            None => sheet_scene(sheets, engine.design(), engine.project.as_ref(), zoom, sheet_colors(self.ui.layer_colors, &self.theme.c, self.ui.user_theme.as_deref()), &self.ui.eeschema),
        };
        self.emphasize();
    }

    pub fn go_to_sheet(&mut self, index: usize) {
        self.navigate(|sheets| sheets.go(index));
    }

    fn show_sheet(&mut self) {
        hierarchy::reveal_current(self);
        self.arrive_at_sheet();
        self.doc.selection = None;
        let mut ids = std::sync::Arc::unwrap_or_clone(std::mem::take(&mut self.selected));
        if self.ui.view == View::Schematic && let Some(sheets) = &self.sheets {
            let parts = sheets.sub_selected(&ids);
            ids.retain(|id| parts.contains(id) || sheets.items.iter().any(|item| item.uuid == *id));
        }
        self.set_selection(ids);
    }

    fn navigate(&mut self, step: impl FnOnce(&mut Sheets) -> bool) {
        if tools::moving(self) {
            tools::selection_tool(self);
        }
        let left = self.sheet_view();
        if self.sheets.as_mut().is_some_and(step) {
            if let (Some((file, view)), Some(sheets)) = (left, self.sheets.as_mut()) {
                sheets.views.insert(file, view);
            }
            self.show_sheet();
        }
    }

    pub(crate) fn probing(&self) -> bool {
        tools::probing(self)
    }

    pub(crate) fn tuning(&self) -> bool {
        tools::tuning(self)
    }

    fn copper(&self) -> Vec<LayerId> {
        self.doc.layers.iter().map(|l| l.id).filter(|id| id.is_copper()).collect()
    }

    fn step_layer(&mut self, delta: isize) {
        let copper = self.copper();
        if copper.is_empty() {
            return;
        }
        let i = copper.iter().position(|&l| l == self.doc.active_layer).unwrap_or(0) as isize;
        self.doc.active_layer = copper[(i + delta).rem_euclid(copper.len() as isize) as usize];
    }

    fn travel_to_component(&mut self, index: usize, animate: bool) {
        let Some(component) = self.doc.components.get(index) else { return };
        let ids: HashSet<Kiid> = component.symbols.iter().map(|r| r.id).chain(component.footprint_id).collect();
        let sheet = component.symbols.iter().map(|r| r.sheet).find(|&k| self.sheets.as_ref().is_some_and(|s| s.current == k)).or(component.symbols.first().map(|r| r.sheet));
        if self.ui.view == View::Schematic && component.symbols.is_empty() && self.board_drawn() {
            self.ui.view = View::Board;
        }
        if let (View::Schematic, Some(sheet)) = (self.ui.view, sheet) {
            self.go_to_sheet(sheet);
        }
        self.set_selection(ids);
        self.probe_other = true;
        self.start_cross_flash();
        match self.selection_bounds() {
            Some((lo, hi)) => self.go_to(lo, hi, animate),
            None => self.cross_probe(animate),
        }
    }

    pub fn area(&self) -> keymap::Area {
        if self.ds.is_some() {
            return keymap::Area::DrawingSheet;
        }
        if self.manager.shown {
            return keymap::Area::Manager;
        }
        match self.ui.view {
            View::Board => keymap::Area::Board,
            View::Schematic => keymap::Area::Schematic,
            View::Gerber => keymap::Area::Gerber,
            View::Board3d => keymap::Area::Viewer3d,
            View::Footprint => keymap::Area::Board,
            View::Symbol => keymap::Area::Symbol,
        }
    }

    pub(crate) fn set_view(&mut self, view: View) {
        if self.ui.view == view {
            return;
        }
        let split_open = self.split.on; whats_new::withdraw(self);
        workspace::split::on_view_chosen(self, view);
        tools::close_cards(self);
        tools::selection_tool(self);
        self.idle_units[self.ui.view as usize] = (self.doc.cursor.units, self.imperial_unit);
        (self.doc.cursor.units, self.imperial_unit) = self.idle_units[view as usize];
        self.ui.view = view; self.size_new_canvas();
        if split_open { workspace::split::view_changed(self); }
        self.checks_follow_view(view);
        self.ui.marquee = None;
        let marked = std::mem::take(&mut self.probe_other);
        let probe = marked && (!workspace::split::stored_both(self) || self.split.linked) && (!matches!(view, View::Schematic | View::Board) || self.cross_probing().cross_probing_on_selection);
        if probe && view == View::Schematic {
            self.go_to_selected_sheet();
        }
        let mut ids = std::sync::Arc::unwrap_or_clone(std::mem::take(&mut self.selected));
        if marked && !probe {
            ids.clear();
        }
        self.set_selection(ids);
        if probe {
            self.cross_probe(false);
        }
        if view == View::Schematic {
            self.restore_remote_panel();
        }
    }

    pub(crate) fn editor_units(&self, view: View) -> Units {
        if view == self.ui.view { self.doc.cursor.units } else { self.idle_units[view as usize].0 }
    }

    pub(crate) fn engine_apply(&mut self, call: Call) -> Result<Option<(String, usize)>, String> {
        self.engine_apply_calls(&[call], false)
    }

    pub(crate) fn engine_apply_with(&mut self, call: Call, append_undo: bool) -> Result<Option<(String, usize)>, String> {
        self.engine_apply_calls(&[call], append_undo)
    }

    pub(crate) fn engine_apply_all(&mut self, calls: &[Call]) -> Result<Option<(String, usize)>, String> {
        self.engine_apply_calls(calls, false)
    }

    fn engine_apply_calls(&mut self, calls: &[Call], append_undo: bool) -> Result<Option<(String, usize)>, String> {
        let command = self.engine_command(calls, append_undo)?;
        let Some(engine) = self.engine.as_mut() else { return Ok(None) };
        let started = std::time::Instant::now();
        let applied = command.run(engine);
        eprintln!("kelvin: engine command {:.1} ms on the frame ({})", started.elapsed().as_secs_f64() * 1000.0, calls.first().map_or("", |call| call.command.as_str()));
        self.engine_applied(calls, applied)
    }

    fn engine_command(&mut self, calls: &[Call], append_undo: bool) -> Result<engine_away::EngineCommand, String> {
        tools::cancel_rotate(self);
        self.finish_edit();
        if let Some(why) = self.board_lock() {
            return Err(why.to_owned());
        }
        tools::autoroute_repair::prepare(self,calls);
        self.last_added.clear();
        let auto_fill = self.ui.pcbnew.editing_auto_fill_zones && self.ui.view != View::Footprint;
        let sent: Vec<Call> = calls
            .iter()
            .map(|call| match call.command.as_str() {
                "item.rotate" | "field.set" | "symbol.set_unit" if !self.ui.eeschema.autoplace_fields_enable => {
                    let mut args = call.args.clone();
                    args["autoplace_fields"] = false.into();
                    Call { command: call.command.clone(), args }
                }
                "item.align" | "item.align_to_grid" | "label.convert" if self.ui.view == View::Schematic && call.args.get("grid_current").is_none() => {
                    Call { command: call.command.clone(), args: tools::grid::with_sheet_grids(self, call.args.clone()) }
                }
                _ => call.clone(),
            })
            .collect();
        Ok(engine_away::EngineCommand {
            sent,
            append_undo,
            free_pads: self.ui.pcbnew.editing_allow_free_pads,
            autoplace: (self.ui.eeschema.autoplace_fields_allow_rejustify, self.ui.eeschema.autoplace_fields_align_to_grid),
            fills: auto_fill && !calls.iter().any(|call| call.command.starts_with("zone.fill") || call.command == "zone.unfill" || call.command == "zone.merge_filled"),
        })
    }

    fn engine_applied(&mut self, calls: &[Call], applied: Result<kelvin_engine::core::Applied, kelvin_engine::core::BatchError>) -> Result<Option<(String, usize)>, String> {
        match applied {
            Ok(applied) if applied.diff.is_empty() => {
                self.last_changed = 0;
                self.last_output = applied.output.first().cloned().unwrap_or_default();
                if let [call] = calls
                    && let Some(title) = words::no_op_title(&call.command).filter(|_| call.args["dry_run"] != true)
                {
                    self.say(feedback::Kind::HiddenEdit { undo: false }, title, words::NOTHING_CHANGED);
                }
                Ok(None)
            }
            Ok(applied) => {
                self.last_output = applied.output.first().cloned().unwrap_or_default();
                self.last_added = applied.diff.added.iter().filter_map(|change| kelvin_engine::kiid::Kiid::parse(&change.id)).collect();
                repeat::remember(self, calls, &applied.diff);
                if calls.iter().any(|call| call.command == "board.update_from_schematic") {
                    self.updated_footprints = self.last_added.clone();
                }
                let count = applied.diff.removed.len() + applied.diff.modified.len() + applied.diff.added.len();
                self.last_changed = count;
                self.refresh_later(applied.diff);
                tools::autoroute_repair::committed(self);
                Ok(Some((applied.description, count)))
            }
            Err(error) => Err(self.command_error_words(&error.command, &error.error)),
        }
    }

    pub(crate) fn start_pick(&mut self, item: bool, x: &'static str, y: &'static str, then: Option<(&'static str, &'static str)>) {
        tools::start_pick(self, item, x, y, then);
    }

    pub(crate) fn start_pick_member(&mut self) {
        tools::start_pick_member(self);
    }

    pub(crate) fn start_move_at_origin(&mut self) {
        tools::start_move_at_origin(self);
    }

    pub(crate) fn place_updated_footprints(&mut self) {
        let new = std::mem::take(&mut self.updated_footprints);
        let Some((_, board)) = self.engine.as_ref().and_then(|engine| engine.design().board.as_ref()) else { return };
        let added: std::collections::HashSet<_> = board.footprints.iter().map(|footprint| footprint.uuid).filter(|id| new.contains(id)).collect();
        if added.is_empty() {
            return;
        }
        self.set_view(View::Board);
        self.set_selection(added);
        let [width, height] = self.canvases[BOARD].viewport();
        self.ui.pointer.get_or_insert([width as f32 / 2.0, height as f32 / 2.0]);
        self.start_move_at_origin();
    }

    pub(crate) fn engine_call(&mut self, call: Call) {
        let blocks = call.command.starts_with("design_block.");
        let name = call.command.clone();
        let is_apply_layout = call.command == "design_block.apply_layout";
        if !blocks && !is_apply_layout && self.send_call_away(&call) {
            return;
        }
        let applied = self.engine_apply(call);
        if blocks {
            design_blocks::reload(self);
        }
        if is_apply_layout {
            return self.apply_layout_summary(applied);
        }
        self.say_applied(&[name.as_str()], applied);
    }

    fn apply_layout_summary(&mut self, applied: Result<Option<(String, usize)>, String>) {
        let output = std::mem::take(&mut self.last_output);
        let message = match &applied {
            Err(error) => confirm::html_lines(error),
            Ok(_) if output["failures"].as_array().is_some_and(|failures| !failures.is_empty()) || output["skipped"].as_u64().unwrap_or(0) > 0 || output["groups"].as_u64().unwrap_or(0) > 1 => confirm::apply_layout_html(&output),
            Ok(_) => String::new(),
        };
        if message.is_empty()
            && let Ok(Some((description, count))) = &applied
        {
            self.say(feedback::Kind::HiddenEdit { undo: true }, description.clone(), format!("{count} {} changed.", if *count == 1 { "item" } else { "items" }));
        }
        if !message.is_empty() {
            confirm::html_message_box(self, "Apply Design Block Layout", &message);
        }
    }

    pub(crate) fn history_apply(&mut self, redo: bool) -> Result<String, &'static str> {
        self.history_ready()?;
        let Some(engine) = self.engine.as_mut() else { return Err("No project is open.") };
        let applied = if redo { engine.redo() } else { engine.undo() };
        self.history_applied(applied)
    }

    fn history_ready(&mut self) -> Result<(), &'static str> {
        tools::cancel_rotate(self);
        self.finish_edit();
        if let Some(why) = self.board_lock() {
            return Err(why);
        }
        Ok(())
    }

    fn history_applied(&mut self, applied: Option<kelvin_engine::core::Applied>) -> Result<String, &'static str> {
        let Some(applied) = applied else { return Err("The history has no step in that direction.") };
        self.refresh_later(applied.diff);
        Ok(applied.description)
    }

    fn history(&mut self, redo: bool) {
        if (!redo && self.restore_marker()) || self.send_history_away(redo) {
            return;
        }
        let applied = self.history_apply(redo);
        self.say_history(redo, applied);
    }

    fn revert(&mut self) {
        if !self.engine.as_ref().is_some_and(plot::unsaved) {
            self.say(feedback::Kind::Info, "Nothing to revert", "The project has no unsaved changes.");
            return;
        }
        let name = workspace::opened_file(self).and_then(|file| file.file_name().map(|name| name.to_string_lossy().into_owned())).unwrap_or_else(|| self.doc.project.clone());
        confirm::confirm_revert(self, &format!("Revert \"{name}\" to the last saved state?"), |s, ok| {
            if !ok {
                return;
            }
            s.keep_view = Some(s.ui.view);
            s.reopen();
            s.say(feedback::Kind::HiddenEdit { undo: false }, "Reverted", "The project is back to its last saved version.");
        });
    }

    fn expand_all_libraries(&mut self, expand: bool) {
        if chooser::expand_all(self, expand) {
            return;
        }
        match self.ui.view {
            View::Symbol => self.expand_all_symbol_libraries(expand),
            View::Footprint => self.expand_all_footprint_libraries(expand),
            View::Schematic => hierarchy::expand_all(self, expand),
            _ => {}
        }
    }

    fn set_layer_palette(&mut self, palette: LayerPalette) {
        if self.ui.view == View::Gerber && self.gerbview.settings.base.params.appearance_color_theme == "_builtin_classic" {
            self.gerbview.settings.base.params.appearance_color_theme = "_builtin_default".into();
        }
        self.ui.layer_colors = palette;
        self.rebuild_sheet();
        self.rebuild_symbol(false);
        self.show_layers();
        self.sync_gerber_theme();
    }

    pub fn run(&mut self, a: Action) {
        if !crate::ai_switch::visible(self, a) || self.tour_refuses(a) {
            return;
        }
        let before = self.ui.common.input_hotkey_feedback.then(|| status_flash::shown(self));
        self.ui.feedback.command = keymap::action_id(a); self.run_unflashed(a);
        if let Some(before) = before {
            status_flash::note(self, &before);
        }
    }

    fn run_unflashed(&mut self, a: Action) {
        if tools::rotate_swallows(self, a) {
            return;
        }
        if self.vcs.compare.is_some() {
            if a != Action::QuitEditor {
                return;
            }
            self.compare_close();
        }
        if self.ds.is_some() && drawing_sheet_editor::run(self, a) {
            return;
        }
        if a == Action::RouteAutoroute { workspace::split::focus(self, View::Board); }
        let view = self.ui.view.canvas();
        if self.ui.view == View::Footprint && (tools::pad_action(self, a) || tools::draw_action(self, a)) {
            return;
        }
        if (self.ui.view == View::Board && (tools::draw_action(self, a) || tools::route_action(self, a))) || (self.ui.view == View::Schematic && tools::sheet_draw_action(self, a)) {
            return;
        }
        if (self.ui.view == View::Gerber && self.gerbview_takes(a)) || (self.ui.view == View::Board3d && self.run_3d(a)) {
            return;
        }
        if self.toggle_appearance(a) {
            return;
        }
        if matches!(a, Action::Properties | Action::Copy | Action::Cut | Action::Delete) {
            tools::edit_keys::target(self);
        }
        match a {
            Action::Find
                if (self.ui.view == View::Schematic && self.sheets.is_some())
                    || (self.ui.view == View::Board && self.engine.as_ref().is_some_and(|engine| engine.design().board.is_some())) =>
            {
                find_bar::open(self);
            }
            Action::Palette | Action::Find => {
                self.ui.palette_open = !self.ui.palette_open || a == Action::Find;
                self.ui.query = TextEdit::new(if a == Action::Find { "@" } else { "" });
                self.ui.palette_index = 0;
                crate::dialogs::remember(self);
                self.palette.form = None;
            }
            Action::TogglePanels => dock::toggle_focus(self, dock::via_of(self)),
            Action::ToggleLayers => dock::toggle(self, dock::Side::Left, dock::via_of(self)),
            Action::ToggleInspector => dock::toggle(self, dock::Side::Right, dock::via_of(self)),
            Action::Properties if self.ui.view == View::Symbol => {
                if !crate::dialogs::sch::pin_properties::open(self) {
                    crate::dialogs::sch::lib_shape_properties::open(self);
                }
            }
            Action::Properties => {
                let dialog = self.doc.selection.as_ref().and_then(|selection| selection.actions.iter().copied().find(|action| action.is_properties_dialog()));
                if let Some(action) = dialog {
                    self.item_action(action);
                } else if !self.shown_selection().is_empty() {
                    dock::set_open(self, dock::Side::Right, true, dock::Via::Key);
                    self.ui.focus_properties = true;
                }
            }
            Action::ToggleChecks => {
                let opened = dock::toggle_checks(self);
                if opened && self.checks.running.is_none() {
                    match self.ui.view {
                        View::Board => self.show_checker(checks::Checker::Design),
                        View::Schematic => self.show_checker(checks::Checker::Electrical),
                        _ => {}
                    }
                }
            }
            Action::RunErc => self.run_erc(),
            Action::UseFootprintDefault => footprint_offer::use_default(self),
            Action::CancelCheck => self.cancel_check(),
            Action::CancelAutoplace => self.cancel_autoplace(),
            Action::StopPlugin => {
                self.stop_plugin();
            }
            Action::PrevMarker => self.step_marker(false),
            Action::NextMarker => self.step_marker(true),
            Action::ExcludeMarker => checks::edit::exclude_selected(self),
            Action::HighlightNet => self.highlight_net_under_pointer(),
            Action::ClearHighlight => self.clear_highlight(), Action::Focus(lens) => self.set_lens(lens),
            Action::HighlightNetSelection => self.highlight_net_selection(),
            Action::ToggleNetHighlight => self.toggle_net_highlight(),
            Action::ToggleLastNetHighlight => self.toggle_last_net_highlight(),
            Action::ShowRatsnest => self.toggle_ratsnest(),
            Action::RatsnestMode => self.cycle_ratsnest_mode(),
            Action::RatsnestCurved => self.toggle_curved_ratsnest(),
            Action::NetColorMode => self.cycle_net_color_mode(),
            Action::LocalRatsnest => tools::start_local_ratsnest(self),
            Action::DeleteTool => tools::start_delete_tool(self),
            Action::AppendBoard => self.request_append_board(),
            Action::RepairBoard => self.repair_board(),
            Action::RepairFootprint => self.repair_footprint(),
            Action::Migrate3DModels => crate::dialogs::open(self, &crate::dialogs::pcb::MIGRATE_3D_MODELS),
            Action::AutoplaceSelected => self.autoplace(true),
            Action::AutoplaceOffboard => self.autoplace(false),
            Action::ShowNetInRatsnest => self.net_in_ratsnest(false),
            Action::HideNetInRatsnest => self.net_in_ratsnest(true),
            Action::ToggleHierarchy => dock::toggle(self, dock::Side::Left, dock::via_of(self)),
            Action::ToggleNetNavigator => net_navigator::toggle(self),
            Action::ToggleNetInspector => net_inspector::toggle(self),
            Action::ToggleSearch => search_pane::toggle(self),
            Action::ToggleLeftDock => dock::toggle(self, dock::Side::Left, dock::via_of(self)),
            Action::ToggleBottomDock => dock::toggle(self, dock::Side::Bottom, dock::via_of(self)),
            Action::ShowAllBoardLayers => layers_panel::layer_menu::pick(self, layers_panel::layer_menu::LayerPick::ShowAll),
            Action::LayerPresetSwitcher => layers_panel::presets::open_switcher(self),
            Action::ViewportSwitcher => layers_panel::viewports::open_switcher(self),
            Action::V3dPresetSwitcher => self.open_switcher_3d(false),
            Action::V3dViewportSwitcher => self.open_switcher_3d(true),
            Action::SchHighlightNet => sch_highlight::highlight_net_under_pointer(self),
            Action::SchHighlightNets => tools::start_highlight_nets(self),
            Action::SchClearHighlight => sch_highlight::clear(self),
            Action::FindNetInNavigator => net_navigator::find_net(self),
            Action::NextNetItem => net_navigator::step(self, true),
            Action::PreviousNetItem => net_navigator::step(self, false),
            Action::ToggleDesignBlocks => design_blocks::toggle(self),
            Action::AssignFootprints => self.open_footprint_assignment(),
            Action::PageSettings => {
                palette::open_form(self, if self.ui.view == View::Schematic { "schematic.set_page_settings" } else { "board.set_page_settings" });
                self.ui.palette_open = true;
                palette::form::check(self);
            }
            Action::SymbolAddToSchematic => {
                if let Some(lib_id) = self.symbol_editor.open.clone()
                    && self.sheets.is_some()
                {
                    self.set_view(View::Schematic);
                    tools::start_symbol_place(self, lib_id, false);
                }
            }
            Action::SymbolNewSymbol => crate::dialogs::sch::new_symbol::open(self),
            Action::SymbolSaveLibraryAs => {
                palette::open_form(self, "symbol_library.save_as");
                self.ui.palette_open = true;
                palette::form::check(self);
            }
            Action::Swap if self.ui.view == View::Symbol => {
                self.symbol_edit_selection("lib_item.swap", json!({}));
            }
            Action::Swap => {
                let ids: Vec<String> = self.shown_selection().iter().map(Kiid::to_string).collect();
                if ids.len() > 1 {
                    self.engine_call(Call { command: "item.swap".into(), args: json!({ "ids": ids }) });
                }
            }
            Action::SymbolPreviousUnit => self.step_symbol_unit(-1),
            Action::SymbolNextUnit => self.step_symbol_unit(1),
            Action::SymbolShowHiddenPins | Action::SymbolShowHiddenFields => {
                let prefs = &mut self.ui.symbol_editor;
                let flag = if a == Action::SymbolShowHiddenPins { &mut prefs.show_hidden_lib_pins } else { &mut prefs.show_hidden_lib_fields };
                *flag = !*flag;
                crate::dialogs::save_app_settings(new_symbol_editor_settings, &self.ui.symbol_editor);
                self.rebuild_symbol(false);
            }
            Action::SymbolShowElectricalTypes => {
                self.symbol_editor.hide_electrical_types = !self.symbol_editor.hide_electrical_types;
                self.ui.symbol_editor.show_pin_electrical_type = !self.symbol_editor.hide_electrical_types;
                crate::dialogs::save_app_settings(new_symbol_editor_settings, &self.ui.symbol_editor);
                self.rebuild_symbol(false);
            }
            Action::SymbolShowPinNumbers => self.symbol_editor.pin_numbers_forced = !self.symbol_editor.pin_numbers_forced,
            Action::SymbolPreviousSymbol => self.step_symbol(-1),
            Action::SymbolNextSymbol => self.step_symbol(1),
            Action::SymbolSyncedPins => self.symbol_editor.synced_pins = Some(!self.synced_pins_on()),
            Action::LibraryTreeToggle | Action::LibraryTreeHide => dock::toggle(self, dock::Side::Left, dock::via_of(self)),
            Action::LibraryTreeSearch => {
                dock::set_open(self, dock::Side::Left, true, dock::Via::Key);
                if self.ui.view == View::Footprint {
                    self.footprint_editor.focus = true;
                } else {
                    self.symbol_editor.focus = true;
                }
            }
            Action::LibraryPin | Action::LibraryUnpin => {
                let pinned = a == Action::LibraryPin;
                if self.ui.view == View::Footprint {
                    self.footprint_pin_library(pinned);
                } else {
                    self.symbol_pin_library(pinned);
                }
            }
            Action::NewTab | Action::NextTab | Action::PreviousTab | Action::SplitView | Action::FocusLeftHalf | Action::FocusRightHalf | Action::SplitViewModel | Action::SplitSchematic3d | Action::SwapSplitSides | Action::ToggleSplitLink | Action::SplitWithSchematic | Action::SplitWithBoard | Action::SplitWith3d | Action::CloseSplit | Action::FullWidthPane | Action::ToggleBoardCheck | Action::ToggleBom | Action::CopyCircuit | Action::PasteCircuit => workspace::run(self, a),
            Action::ViewBoard => self.set_view(View::Board),
            Action::ViewSchematic => self.set_view(View::Schematic),
            Action::FootprintEditor => self.show_footprint_editor(),
            Action::ExportFootprint if self.ui.view == View::Footprint => self.footprint_editor.export_requested = true,
            Action::InsertFootprint if self.ui.view == View::Footprint => self.save_footprint_to_board(true),
            Action::ImportSheetGraphics => self.open_sheet_import(),
            Action::SyncSheetPins => sheet_sync::open_selected(self),
            Action::SyncAllSheetsPins => sheet_sync::open_all(self),
            Action::SymbolEditor => self.show_symbol_editor(),
            Action::EditLibFpInFpEditor => self.edit_library_footprint(),
            Action::EditLibSymbol => self.edit_library_symbol(),
            Action::GroupEnter => self.enter_group(),
            Action::GroupLeave => self.leave_group(true),
            Action::ClearSelection => tools::cancel(self),
            Action::Measure => tools::start_measure(self),
            Action::DrawMicrowaveLine => tools::start_microwave_line(self),
            Action::SelectionTool if self.ui.view == View::Gerber => self.run_gerbview(Action::SelectionTool),
            Action::SelectionTool => tools::selection_tool(self),
            Action::SelectRect => tools::set_lasso_mode(self, false),
            Action::SelectLasso => tools::set_lasso_mode(self, true),
            Action::SelectNet => tools::select_net(self),
            Action::SelectConnection => tools::select_connection(self),
            Action::BoardEdit(edit) => tools::edit_keys::run(self, edit),
            Action::SelectNode => tools::select_node(self),
            Action::RepeatItem if self.ui.view == View::Symbol => self.symbol_repeat_pin(),
            Action::RepeatItem => repeat::repeat(self),
            Action::SelectOnSchematic | Action::SelectOnPcb if self.shown_selection().is_empty() => {}
            Action::SelectOnSchematic => self.set_view(View::Schematic),
            Action::SelectOnPcb => self.set_view(View::Board),
            Action::SelectSameSheet => tools::select_same_sheet(self),
            Action::DeselectNet => tools::deselect_net(self),
            Action::SelectUnconnected => tools::select_unconnected(self),
            Action::GrabUnconnected => tools::grab_unconnected(self),
            Action::SelectionFilter => tools::toggle_filter(self),
            Action::Move => tools::start_move(self),
            Action::MoveIndividually => tools::start_move_individually(self),
            Action::MoveWithReference => tools::start_reference(self, false),
            Action::CopyWithReference => tools::start_reference(self, true),
            Action::Command(id) => self.run_kicad_action(id),
            Action::Skip => tools::skip(self),
            Action::PlacePin => tools::start_symbol_draw(self, tools::SymbolDrawKind::Pin),
            Action::SymbolRectangle if self.ui.view == View::Schematic => tools::start_sheet_draw(self, tools::SheetDrawKind::Rectangle),
            Action::SymbolCircle if self.ui.view == View::Schematic => tools::start_sheet_draw(self, tools::SheetDrawKind::Circle),
            Action::SymbolArc if self.ui.view == View::Schematic => tools::start_sheet_draw(self, tools::SheetDrawKind::Arc),
            Action::SymbolRectangle => tools::start_symbol_draw(self, tools::SymbolDrawKind::Rectangle),
            Action::SymbolCircle => tools::start_symbol_draw(self, tools::SymbolDrawKind::Circle),
            Action::SymbolArc => tools::start_symbol_draw(self, tools::SymbolDrawKind::Arc),
            Action::SymbolLines => tools::start_symbol_draw(self, tools::SymbolDrawKind::Polyline),
            Action::SymbolPolygon => tools::start_symbol_draw(self, tools::SymbolDrawKind::Polygon),
            Action::SymbolTextBox => tools::start_symbol_draw(self, tools::SymbolDrawKind::TextBox),
            Action::SymbolAnchor => tools::start_symbol_draw(self, tools::SymbolDrawKind::Anchor),
            Action::PlaceText => tools::start_symbol_draw(self, tools::SymbolDrawKind::Text),
            Action::DragKeep => tools::start_drag(self),
            Action::UnfoldBus => chooser::open_unfold(self),
            Action::PlaceDesignBlock => chooser::open_blocks(self, false),
            Action::PlaceLinkedDesignBlock => design_blocks::place_linked(self),
            Action::EditDesignBlockProperties => palette::open_form(self, "design_block.set_properties"),
            Action::DrawSheetFromBlock => chooser::open_blocks(self, true),
            Action::DrawBezier if self.ui.view == View::Symbol => tools::start_symbol_draw(self, tools::SymbolDrawKind::Bezier),
            Action::DrawBezier => tools::start_sheet_draw(self, tools::SheetDrawKind::Bezier),
            Action::DrawTextBox => tools::start_sheet_draw(self, tools::SheetDrawKind::TextBox),
            Action::DrawTable => tools::start_sheet_draw(self, tools::SheetDrawKind::Table),
            Action::DrawRuleArea => tools::start_sheet_draw(self, tools::SheetDrawKind::RuleArea),
            Action::PlaceImage => tools::start_sheet_draw(self, tools::SheetDrawKind::Image),
            Action::ImportSheet => tools::request_sheet_file(self, false),
            Action::DrawSheetFromFile => tools::request_sheet_file(self, true),
            Action::PlaceClassLabel => tools::start_sheet_draw(self, tools::SheetDrawKind::ClassLabel),
            Action::PlaceSheetPin => tools::start_sheet_draw(self, tools::SheetDrawKind::SheetPin),
            Action::PlaceNextUnit => tools::start_next_unit(self),
            Action::PlaceSymbol | Action::PlacePower if self.ui.common.input_immediate_actions => chooser::open(self, a == Action::PlacePower),
            Action::PlaceSymbol => tools::start_sheet_draw(self, tools::SheetDrawKind::Symbol),
            Action::PlaceSchText => tools::start_sheet_draw(self, tools::SheetDrawKind::Text),
            Action::DrawSheet => tools::start_sheet_draw(self, tools::SheetDrawKind::Sheet),
            Action::PlaceBusEntry => tools::start_sheet_draw(self, tools::SheetDrawKind::BusEntry),
            Action::PlacePower => tools::start_sheet_draw(self, tools::SheetDrawKind::Power),
            Action::DrawWires => tools::start_sheet_draw(self, tools::SheetDrawKind::Wire),
            Action::DrawBuses => tools::start_sheet_draw(self, tools::SheetDrawKind::Bus),
            Action::DrawGraphicLines => tools::start_sheet_draw(self, tools::SheetDrawKind::Line),
            Action::PlaceJunction => tools::start_sheet_draw(self, tools::SheetDrawKind::Junction),
            Action::PlaceNoConnect => tools::start_sheet_draw(self, tools::SheetDrawKind::NoConnect),
            Action::PlaceLabel => tools::start_sheet_draw(self, tools::SheetDrawKind::Label),
            Action::PlaceGlobalLabel => tools::start_sheet_draw(self, tools::SheetDrawKind::GlobalLabel),
            Action::PlaceHierLabel => tools::start_sheet_draw(self, tools::SheetDrawKind::HierLabel),
            Action::SheetUndoSegment => self.run(Action::Delete),
            Action::SheetPosture | Action::SheetDeleteLastPoint | Action::SheetCloseOutline => {}
            Action::AnnotateAuto => self.ui.eeschema.annotation_automatic = !self.ui.eeschema.annotation_automatic,
            Action::DrillOrigin => tools::start_drill_origin(self),
            Action::GridSetOrigin => tools::start_grid_origin(self),
            Action::ZoomTool => tools::start_zoom_area(self),
            Action::GridResetOrigin => tools::reset_grid_origin(self),
            Action::DrillResetOrigin => tools::set_drill_origin(self, kelvin_engine::geom::V2::ZERO),
            Action::MagneticSnapActiveLayer | Action::MagneticSnapAllLayers | Action::MagneticSnapToggle => self.change_snap_mode(a),
            Action::CycleArcEditMode => tools::cycle_arc_edit_mode(self),
            Action::ArcKeepCenter => tools::set_arc_edit_mode(self, 0),
            Action::ArcKeepEndpoint => tools::set_arc_edit_mode(self, 1),
            Action::ArcKeepRadius => tools::set_arc_edit_mode(self, 2),
            Action::BoardLineModeFree | Action::BoardLineMode90 | Action::BoardLineMode45 | Action::BoardLineModeNext => self.change_angle_snap_mode(a),
            Action::LineModeFree | Action::LineMode90 | Action::LineMode45 | Action::LineModeNext => {
                let mode = match a {
                    Action::LineModeFree => 0,
                    Action::LineMode90 => 1,
                    Action::LineMode45 => 2,
                    _ => (self.ui.eeschema.drawing_line_mode + 1) % 3,
                };
                self.ui.eeschema.drawing_line_mode = mode;
                tools::refresh_sheet_draw(self);
            }
            Action::Rotate | Action::RotateCw | Action::MirrorH | Action::MirrorV if self.ui.view == View::Schematic => {
                let ids: Vec<String> = self.shown_selection().iter().map(Kiid::to_string).collect();
                if !ids.is_empty() {
                    let (command, extra) = match a {
                        Action::Rotate => ("item.rotate", json!({ "clockwise": false })),
                        Action::RotateCw => ("item.rotate", json!({ "clockwise": true })),
                        Action::MirrorH => ("item.mirror", json!({ "flip": "left_right" })),
                        _ => ("item.mirror", json!({ "flip": "top_bottom" })),
                    };
                    if !tools::turn(self, command, extra.clone()) {
                        let mut args = extra;
                        args["ids"] = json!(ids);
                        self.engine_call(Call { command: command.into(), args });
                    }
                }
            }
            Action::Rotate | Action::RotateCw | Action::MirrorH | Action::MirrorV if self.ui.view == View::Symbol => {
                let (command, extra) = match a {
                    Action::Rotate => ("lib_item.rotate", json!({ "direction": "ccw" })),
                    Action::RotateCw => ("lib_item.rotate", json!({ "direction": "cw" })),
                    Action::MirrorH => ("lib_item.mirror", json!({ "flip": "left_right" })),
                    _ => ("lib_item.mirror", json!({ "flip": "top_bottom" })),
                };
                if !tools::turn(self, command, extra.clone()) {
                    self.symbol_edit_selection(command, extra);
                }
            }
            Action::View3d if self.ui.view == View::Board3d => self.set_view(View::Board),
            Action::View3d => self.show_3d_view(),
            Action::ExportIdf | Action::ExportHyperlynx | Action::ExportVrml | Action::ExportSpecctraDsn => self.export_board(a),
            Action::GenerateGerbers => self.generate_gerbers(),
            Action::GenerateDrill | Action::GeneratePosition => self.fab_board(a),
            Action::GenerateD356 | Action::GenerateReport | Action::GeneratePcbBom | Action::ExportGencad | Action::ExportCmp => self.board_outputs(a),
            Action::ExportIpc2581 | Action::ExportOdb => self.board_files(a),
            Action::ExportStep => self.export_3d_model(),
            Action::CollectModels => self.collect_3d_models(),
            Action::Plot => self.plot(),
            Action::Print => self.print(),
            Action::GenerateBom => self.generate_bom(),
            Action::ExportNetlist => self.export_netlist(),
            Action::GenerateBomLegacy => self.open_bom_dialog(),
            Action::ImportNonKicadSchematic => self.import_non_kicad_schematic(),
            Action::OpenNonKicadBoard => self.open_non_kicad_board(),
            Action::SelectAll => {
                let ids = match (self.ui.view, &self.sheets) {
                    (View::Symbol, _) => self.symbol_editor.parts.iter().map(|p| p.id).collect(),
                    (View::Board | View::Footprint | View::Schematic, _) => {
                        let everything = tools::Area::Rect { lo: V2::new(i32::MIN, i32::MIN), hi: V2::new(i32::MAX, i32::MAX), touching: false };
                        tools::editor(self).area(self, &everything).into_iter().collect()
                    }
                    _ => self.doc.components.iter().filter_map(|c| c.footprint_id).collect(),
                };
                self.set_selection(ids);
            }
            Action::UnselectAll => self.set_selection(HashSet::new()),
            Action::HelpOnline | Action::GettingStarted | Action::GetInvolved | Action::Donate => self.open_help(a),
            Action::ReportBug => self.report_bug(),
            Action::Redo | Action::Cut | Action::Paste | Action::PasteSpecial if tools::moving(self) => bell::ring(),
            Action::Copy => self.request_clipboard(clipboard::Clip::Copy),
            Action::DrawSheetOnClipboard => self.request_clipboard(clipboard::Clip::SheetImage),
            Action::CopyAsText => self.request_clipboard(clipboard::Clip::CopyAsText),
            Action::Cut => self.request_clipboard(clipboard::Clip::Cut),
            Action::Paste => self.request_clipboard(clipboard::Clip::Paste),
            Action::PasteSpecial => self.request_clipboard(clipboard::Clip::PasteSpecial),
            Action::Delete if tools::moving(self) => tools::delete_moving(self),
            Action::Delete if self.ui.view == View::Symbol => {
                if self.symbol_edit_selection("lib_item.delete", json!({})) {
                    std::sync::Arc::make_mut(&mut self.selected).clear();
                }
            }
            Action::Delete => {
                let ids: Vec<String> = self.shown_selection().iter().map(Kiid::to_string).collect();
                if !ids.is_empty() {
                    std::sync::Arc::make_mut(&mut self.selected).clear();
                    let command = if self.ui.view == View::Footprint { "footprint_item.delete" } else { "item.delete" };
                    self.engine_call(Call { command: command.into(), args: json!({ "ids": ids }) });
                }
            }
            Action::Undo if tools::moving(self) => tools::cancel(self),
            Action::Undo => self.history(false),
            Action::Redo => self.history(true),
            Action::Save if self.ui.view == View::Footprint => self.save_open_footprint(),
            Action::Save if self.ui.view == View::Symbol => self.save_open_symbol(),
            Action::Save => project_less_save::save(self),
            Action::New => self.run(Action::NewProject),
            Action::Open => self.run(Action::OpenProject),
            Action::SaveAs => self.request_save_board(false),
            Action::SaveCopy => self.request_save_board(true),
            Action::QuitEditor => self.quit_editor(),
            Action::SaveAll => self.save_all(),
            Action::ShowSymbolBrowser if self.engine.is_some() => self.open_symbol_viewer(),
            Action::ShowFootprintBrowser if self.engine.is_some() => self.open_footprint_viewer(),
            Action::FootprintExportView if self.ui.view == View::Footprint => self.footprint_editor.view_png_requested = true,
            Action::FootprintExportView => self.say(feedback::Kind::Refusal { near: None }, "Export View as PNG", "Open a footprint in the footprint editor first."),
            Action::PreviousFootprint => self.iterate_footprint(-1),
            Action::NextFootprint => self.iterate_footprint(1),
            Action::FootprintAutoZoom => self.toggle_footprint_autozoom(),
            Action::FinishInteractive => tools::finish_interactive(self),
            Action::ExpandAll => self.expand_all_libraries(true),
            Action::CollapseAll => self.expand_all_libraries(false),
            Action::Revert => self.revert(),
            Action::ZoomFit => self.fit(self.ui.view, !self.ui.by_key),
            Action::ZoomRedraw => self.refresh(if self.ui.view == View::Board { BoardChange::Whole } else { BoardChange::None }),
            Action::ZoomFitObjects => self.zoom_to_objects(!self.ui.by_key),
            Action::ZoomSelection => self.zoom_to_selection(!self.ui.by_key),
            Action::ZoomIn | Action::ZoomOut | Action::V3dZoomInCenter | Action::V3dZoomOutCenter => self.zoom_by_step(a),
            Action::ToggleUnits => {
                self.doc.cursor.units = if self.doc.cursor.units == Units::Mm { self.imperial_unit } else { Units::Mm };
            }
            Action::InchUnits | Action::MilUnits | Action::MetricUnits => {
                let unit = match a {
                    Action::InchUnits => Units::Inch,
                    Action::MilUnits => Units::Mil,
                    _ => Units::Mm,
                };
                if unit != Units::Mm {
                    self.imperial_unit = unit;
                }
                self.doc.cursor.units = unit;
            }
            Action::ShowDatasheet => self.show_datasheet(),
            Action::ShowContextMenu => tools::show_context_menu(self),
            Action::CursorSmallCrosshairs => tools::set_cursor_mode(self, 0),
            Action::CursorFullCrosshairs => tools::set_cursor_mode(self, 1),
            Action::Cursor45Crosshairs => tools::set_cursor_mode(self, 2),
            Action::ToggleCursor => tools::toggle_cursor(self),
            Action::ToggleBoundingBoxes => tools::toggle_bounding_boxes(self),
            Action::TogglePolarCoords => match self.ui.view {
                View::Board => self.ui.pcbnew.editing_polar_coords ^= true,
                View::Footprint => self.ui.footprint_editor.editing_polar_coords ^= true,
                _ => {}
            },
            Action::ResetLocalCoordinates => {
                if self.ui.view != View::Board3d
                    && let Some(at) = tools::pointer_snapped(self)
                {
                    self.local_origins[self.ui.view.canvas()] = at;
                }
            }
            Action::ToggleGrid => tools::toggle_grid(self),
            Action::ToggleGridOverrides => tools::toggle_grid_overrides(self),
            Action::GridFast1 | Action::GridFast2 | Action::GridFastCycle => {
                let index = grid_slot(self.ui.view);
                let (first, second) = tools::window(self).map_or((0, 0), |window| (window.grid.fast_grid_1.max(0) as usize, window.grid.fast_grid_2.max(0) as usize));
                let target = match a {
                    Action::GridFast1 => first,
                    Action::GridFast2 => second,
                    _ if self.ui.grid[index] == first => second,
                    _ => first,
                };
                self.ui.grid[index] = target.min(self.ui.grids[index].len() - 1);
            }
            Action::PanUp | Action::PanDown | Action::PanLeft | Action::PanRight if self.ui.view != View::Board3d => {
                let step = 10.0 * self.grid() as f64 / tools::editor(self).nm_per_iu();
                let canvas = &mut self.canvases[view];
                let mirror = if canvas.scene.mirror { -1.0 } else { 1.0 };
                let (dx, dy) = match a {
                    Action::PanUp => (0.0, -step),
                    Action::PanDown => (0.0, step),
                    Action::PanLeft => (-mirror * step, 0.0),
                    _ => (mirror * step, 0.0),
                };
                canvas.jump_to(([canvas.center[0] + dx, canvas.center[1] + dy], canvas.points_per_nm));
            }
            Action::CursorStep(dx, dy, fast) if self.ui.view != View::Board3d => {
                tools::arrow_key(self, dx, dy, fast);
                let step = self.grid() as f64 / tools::editor(self).nm_per_iu() * if fast { 10.0 } else { 1.0 };
                let [width, height] = self.canvases[view].viewport();
                let point = self.ui.pointer.unwrap_or([width as f32 / 2.0, height as f32 / 2.0]);
                let mirror = if self.canvases[view].scene.mirror { -1.0 } else { 1.0 };
                let from = self.canvases[view].world_at([f64::from(point[0]), f64::from(point[1])]);
                let moved = V2::new((from[0] + mirror * f64::from(dx) * step).round() as i32, (from[1] + f64::from(dy) * step).round() as i32);
                self.ui.pointer = Some(tools::screen(self, moved));
                let to = tools::pointer_snapped(self).unwrap_or(moved);
                let mut at = tools::screen(self, to);
                if at[0] < 0.0 || at[1] < 0.0 || f64::from(at[0]) > width || f64::from(at[1]) > height {
                    let canvas = &mut self.canvases[view];
                    canvas.jump_to(([canvas.center[0] + mirror * f64::from(dx) * step, canvas.center[1] + f64::from(dy) * step], canvas.points_per_nm));
                    at = tools::screen(self, to);
                }
                self.place_pointer(at);
                self.tools.keyed = Some(at);
                tools::moved(self, at, &mut Tx::default());
            }
            Action::CursorClick | Action::CursorDblClick if self.ui.view != View::Board3d => tools::click_at_cursor(self, a == Action::CursorDblClick),
            Action::CenterOnCursor if self.ui.view != View::Board3d => {
                if let Some(at) = tools::pointer_snapped(self) {
                    let canvas = &mut self.canvases[view];
                    canvas.jump_to(([f64::from(at.x), f64::from(at.y)], canvas.points_per_nm));
                }
            }
            Action::CenterSelection if self.ui.view != View::Board3d => {
                if let Some((lo, hi)) = self.selection_bounds() {
                    let canvas = &mut self.canvases[view];
                    canvas.jump_to((
                        [(f64::from(lo.x) + f64::from(hi.x)) / 2.0, (f64::from(lo.y) + f64::from(hi.y)) / 2.0],
                        canvas.points_per_nm,
                    ));
                }
            }
            Action::GridNext | Action::GridPrev => {
                let n = self.ui.grids[view].len();
                let step = if a == Action::GridNext { 1 } else { n - 1 };
                self.ui.grid[view] = (self.ui.grid[view] + step) % n;
            }
            Action::LayerInner(n) => {
                let layer = LayerId(2 + 2 * n);
                if self.doc.active_layer != layer && self.copper().len() >= usize::from(n) + 2 {
                    self.doc.active_layer = layer;
                    self.layer_changed();
                }
            }
            Action::TrackLayerNext => self.change_track_layer(1),
            Action::TrackLayerPrev => self.change_track_layer(-1),
            Action::LayerNext | Action::LayerPrev | Action::LayerTop | Action::LayerBottom | Action::LayerToggle => {
                match a {
                    Action::LayerNext => self.step_layer(1),
                    Action::LayerPrev => self.step_layer(-1),
                    Action::LayerTop => self.doc.active_layer = LayerId::F_CU,
                    Action::LayerBottom => self.doc.active_layer = LayerId::B_CU,
                    _ => {
                        let pair = self.engine.as_ref().map(|engine| engine.route_layer_pairs().current_layer_pair());
                        let (top, bottom) = pair.map_or((LayerId::F_CU, LayerId::B_CU), |pair| (LayerId(pair.layer_a.0 as u8), LayerId(pair.layer_b.0 as u8)));
                        self.doc.active_layer = if self.doc.active_layer == top { bottom } else { top };
                    }
                }
                self.layer_changed();
            }
            Action::OpacityUp | Action::OpacityDown => {
                if self.rebuilding.is_some() {
                    self.finish_board_rebuild();
                }
                let layer = i32::from(self.doc.active_layer.0);
                let stepped = self.pcb.as_mut().is_some_and(|pcb| pcb.step_layer_alpha(&mut self.canvases[BOARD].scene, layer, a == Action::OpacityUp));
                if stepped {
                    self.read_layer_alphas();
                }
            }
            Action::CycleLayerColors => {
                let palettes = self.layer_palettes();
                let current = if self.ui.view == View::Gerber { self.gerber_palette() } else { self.ui.layer_colors };
                let i = palettes.iter().position(|&p| p == current).unwrap_or(0);
                self.set_layer_palette(palettes[(i + 1) % palettes.len()]);
                if self.ui.view != View::Gerber {
                    let name = self.ui.layer_colors.name();
                    self.say(feedback::Kind::Info, "Layer colors", format!("{name}. The interface colors stay the same."));
                }
            }
            Action::EnterSheet => {
                let target = match (&self.sheets, self.selected.iter().next()) {
                    (Some(sheets), Some(&id)) if self.selected.len() == 1 => sheets.child(id),
                    _ => None,
                };
                if let Some(index) = target {
                    self.go_to_sheet(index);
                }
            }
            Action::LeaveSheet | Action::SheetUp => {
                if let Some(index) = self.sheets.as_ref().and_then(Sheets::parent) {
                    self.go_to_sheet(index);
                }
            }
            Action::SheetBack => self.navigate(Sheets::back),
            Action::SheetForward => self.navigate(Sheets::forward),
            Action::SheetPrevious | Action::SheetNext => {
                let step = if a == Action::SheetNext { 1 } else { -1 };
                if let Some(index) = self.sheets.as_ref().and_then(|s| s.by_page(step)) {
                    self.go_to_sheet(index);
                }
            }
            Action::AcceptProposal if self.proposal_stale() => self.say(feedback::Kind::Refusal { near: None }, "This proposal no longer applies", "Dismiss it, or ask the agent to propose it again."),
            Action::AcceptProposal => self.settle_proposal(true),
            Action::AgentBar => agentbar::toggle(self), Action::AgentMode => agentbar::show_mode_menu(self), Action::WhatsNew => whats_new::open_list(self),
            Action::StopAgent => self.stop_agent(),
            Action::KeepAgentRun => self.keep_agent_run(),
            Action::UndoAgentRun => self.undo_agent_run(),
            Action::RejectProposal => self.settle_proposal(false),
            Action::ProjectManager
            | Action::NewProject
            | Action::CloneProject
            | Action::OpenProject
            | Action::CloseProject
            | Action::OpenDemoProject
            | Action::ArchiveProject
            | Action::UnarchiveProject
            | Action::BrowseProject
            | Action::NewJobset
            | Action::OpenJobset
            | Action::ManagerSymbolEditor
            | Action::ManagerFootprintEditor
            | Action::OpenTextEditor
            | Action::EditDrawingSheet
            | Action::EditSchematic
            | Action::EditPcb
            | Action::ManagerCalculator => crate::project_manager::run(self, a),
            Action::DrcRuleEditor => self.open_rule_editor(),
            Action::SymbolFieldsTable => self.open_fields_table(),
            Action::ShowSimulator => self.open_simulator(),
            Action::SimProbe => tools::start_probe(self),
            Action::SimTune => tools::start_tune(self),
            Action::SimNewTab => self.simulator_analysis_open(true),
            Action::ZoomInHorizontally => self.simulator_plot_zoom(true, false, true),
            Action::ZoomOutHorizontally => self.simulator_plot_zoom(true, false, false),
            Action::ZoomInVertically => self.simulator_plot_zoom(false, true, true),
            Action::ZoomOutVertically => self.simulator_plot_zoom(false, true, false),
            Action::ZoomUndo => self.simulator_zoom_undo(),
            Action::ZoomRedo => self.simulator_zoom_redo(),
            Action::SimEditAnalysis => self.simulator_analysis_open(false),
            Action::SimSaveWorkbook => self.simulator_save_workbook(),
            Action::SimSaveWorkbookAs => {
                if let Some(simulator) = self.simulator.as_mut() {
                    simulator.save_as_requested = true;
                }
            }
            Action::VersionControl | Action::LocalHistory | Action::RestoreLocalHistory => self.vcs_toggle(crate::vcs::Section::Changes),
            Action::RestoreDiscarded => self.restore_discarded(),
            Action::WorkLikeKicad => self.work_like(true, false),
            Action::WorkLikeKelvin => self.work_like(false, false),
            Action::SwitchKeymap => self.switch_keymap(),
            Action::RunDrc => self.run_drc(),
            Action::InspectClearance => self.inspect_clearance(),
            Action::InspectConstraints => self.inspect_constraints(),
            Action::DiffFootprint => self.diff_selected_footprint(),
            Action::BoardStatistics => self.open_board_statistics(),
            Action::EmbeddedFiles => self.open_embedded_files(),
            Action::ShowBusSyntaxHelp => self.show_bus_syntax_help(),
            Action::ConvertImage => self.open_image_converter(),
            Action::PluginContentManager => self.open_pcm(),
            Action::OpenPluginDirectory => self.open_plugin_directory(),
            Action::RefreshPlugins => self.refresh_plugins(),
            Action::ShowPythonConsole => self.toggle_python_console(),
            Action::ToggleRemoteSymbols => self.toggle_remote_panel(),
            Action::OpenPreferences => self.open_preferences(),
            Action::EditGrids => self.edit_grids(),
            Action::SelectLibTreeColumns => chooser_columns::open(self),
            Action::ManageSymbolLibraries => self.open_library_tables(kelvin_engine::library::LibraryKind::Symbol),
            Action::ManageFootprintLibraries => self.open_library_tables(kelvin_engine::library::LibraryKind::Footprint),
            Action::ManageDesignBlockLibraries => self.open_library_tables(crate::library_tables::TableKind::DesignBlock),
            Action::ConfigurePaths => self.open_configure_paths(),
            Action::EditAdvancedConfig => self.open_edit_advanced_config(),
            Action::ImportNetlist => crate::dialogs::open(self, &crate::dialogs::pcb::IMPORT_NETLIST),
            Action::UpdatePcbFromSchematic => crate::dialogs::open(self, &crate::dialogs::pcb::UPDATE_PCB),
            Action::UpdateSchematicFromPcb => crate::dialogs::open(self, &crate::dialogs::sch::UPDATE_FROM_PCB),
            Action::RescueSymbols => crate::dialogs::sch::open_rescue(self),
            Action::ToggleOverrideItemColors => self.toggle_override_item_colors(),
            Action::RemapSymbols => crate::dialogs::sch::open_remap(self),
            Action::DiffSymbol => self.diff_selected_symbol(),
            Action::ComingFromKicad => palette::hotkeys::open_differs(self), Action::TakeTour => self.start_tour(),
            Action::BringKicadSettingsAgain => self.open_first_run_again(),
            Action::KicadImport => self.open_kicad_import(),
            Action::ShowFirstRun => self.show_first_run(),
            Action::TurnAiOn => crate::ai_switch::set(self, true),
            Action::TurnAiOff => crate::ai_switch::set(self, false),
            Action::ConnectAgentOutside => self.open_connect_agents(),
            Action::Hotkeys => palette::hotkeys::open(self),
            Action::About => palette::about::open(self),
            Action::AppearanceLight => self.set_appearance_of_app(crate::theme::Appearance::Porcelain),
            Action::AppearanceDark => self.set_appearance_of_app(crate::theme::Appearance::Cold),
            Action::HighContrastToggle => self.toggle_high_contrast(),
            Action::HighContrastCycle => self.cycle_high_contrast(),
            Action::FlipBoard => self.flip_board(),
            Action::SketchPads
            | Action::SketchVias
            | Action::SketchTracks
            | Action::SketchGraphics
            | Action::SketchText
            | Action::ShowPadNumbers
            | Action::ZoneFilled
            | Action::ZoneOutline
            | Action::ZoneFractured
            | Action::ZoneTriangulated
            | Action::ZoneToggle => self.display_mode(a),
            Action::BoardSetup => self.open_setup(crate::setup::Kind::Board),
            Action::GridOrigin => crate::dialogs::open(self, &crate::dialogs::pcb::GRID_ORIGIN),
            Action::MoveExact => crate::dialogs::open(self, &crate::dialogs::pcb::MOVE_EXACT),
            Action::PositionRelative => crate::dialogs::open(self, &crate::dialogs::pcb::POSITION_RELATIVE),
            Action::InteractiveOffset => tools::start_offset(self),
            Action::CreateArray => crate::dialogs::open(self, &crate::dialogs::pcb::CREATE_ARRAY),
            Action::EditTextAndGraphics if self.ui.view == View::Footprint => crate::dialogs::open(self, &crate::dialogs::pcb::EDIT_TEXT_AND_GRAPHICS_FOOTPRINT),
            Action::EditTextAndGraphics => crate::dialogs::open(self, &crate::dialogs::pcb::EDIT_TEXT_AND_GRAPHICS),
            Action::DeleteItems => crate::dialogs::open(self, &crate::dialogs::pcb::DELETE_ITEMS),
            Action::SwapLayers => crate::dialogs::open(self, &crate::dialogs::pcb::SWAP_LAYERS),
            Action::EditTracksAndVias => crate::dialogs::open(self, &crate::dialogs::pcb::EDIT_TRACKS_AND_VIAS),
            Action::EditTeardrops => crate::dialogs::open(self, &crate::dialogs::pcb::TEARDROPS),
            Action::RemoveUnusedPads => crate::dialogs::open(self, &crate::dialogs::pcb::UNUSED_PADS),
            Action::UpdateFootprints => crate::dialogs::open(self, &crate::dialogs::pcb::UPDATE_FOOTPRINTS),
            Action::ChangeFootprints => crate::dialogs::open(self, &crate::dialogs::pcb::CHANGE_FOOTPRINTS),
            Action::FilterSelectedItems => crate::dialogs::open(self, &crate::dialogs::pcb::FILTER_SELECTION),
            Action::ConvertToZone => crate::dialogs::pcb::open_convert_to_zone(self),
            Action::ZoneManager => crate::dialogs::open(self, &crate::dialogs::pcb::ZONE_MANAGER),
            Action::GeneratorsManager => self.open_generators_dialog(),
            Action::Reannotate => crate::dialogs::open(self, &crate::dialogs::pcb::REANNOTATE),
            Action::FootprintAssociations => {
                crate::dialogs::open(self, &crate::dialogs::pcb::FOOTPRINT_ASSOCIATIONS);
                if self.palette.form.is_some() {
                    palette::form::apply(self);
                }
            }
            Action::CleanupGraphics if self.ui.view == View::Footprint => crate::dialogs::open(self, &crate::dialogs::pcb::CLEANUP_GRAPHICS_FOOTPRINT),
            Action::CleanupGraphics => crate::dialogs::open(self, &crate::dialogs::pcb::CLEANUP_GRAPHICS),
            Action::CleanupTracks => crate::dialogs::open(self, &crate::dialogs::pcb::CLEANUP_TRACKS_AND_VIAS),
            Action::OutsetItems => crate::dialogs::open(self, &crate::dialogs::pcb::OUTSET),
            Action::PushPadSettings => self.push_pad_settings(),
            Action::FootprintProperties => self.footprint_properties(),
            Action::FootprintChecker => self.footprint_checker(),
            Action::GetAndMoveFootprint => crate::dialogs::open(self, &crate::dialogs::pcb::GET_FOOTPRINT),
            Action::Annotate => crate::dialogs::open(self, &crate::dialogs::sch::ANNOTATE),
            Action::UpdateSymbols => crate::dialogs::open(self, &crate::dialogs::sch::UPDATE_SYMBOLS),
            Action::ChangeSymbols => crate::dialogs::open(self, &crate::dialogs::sch::CHANGE_SYMBOLS),
            Action::IncrementAnnotations => crate::dialogs::open(self, &crate::dialogs::sch::INCREMENT),
            Action::AssignNetclass | Action::BoardAssignNetclass => crate::dialogs::sch::assign_netclass::open(self),
            Action::SchEditTextAndGraphics => crate::dialogs::open(self, &crate::dialogs::sch::SCH_EDIT_TEXT_AND_GRAPHICS),
            Action::SymbolPinTable => self.open_pin_table(),
            Action::SymbolUpdateFields => crate::dialogs::sch::update_symbol_fields::open(self),
            Action::EditWithSymbolEditor => self.edit_schematic_symbol(),
            Action::SymbolChecker => self.open_symbol_checker(),
            Action::SymbolProperties => self.open_lib_properties(),
            Action::PadTable => self.open_pad_table(),
            Action::EditSymbolLibraryLinks => self.open_lib_links(),
            Action::SymbolLibraryFieldsTable => self.open_lib_fields(false),
            Action::SymbolRelatedLibraryFieldsTable => self.open_lib_fields(true),
            Action::GroupProperties => crate::dialogs::pcb::group_properties::open(self),
            Action::SymbolExportView => self.symbol_editor.view_png_requested = true,
            Action::SymbolExportSvg => self.symbol_editor.svg_requested = true,
            Action::SymbolImportSymbol => self.symbol_editor.import_requested = true,
            Action::FindAndReplace => find_bar::open_replacing(self),
            Action::FindNext if self.ui.view == View::Board => find_bar::step(self, true),
            Action::FindPrevious if self.ui.view == View::Board => find_bar::step(self, false),
            Action::FindNext => crate::dialogs::sch::find::next(self, false),
            Action::ReplaceAndFindNext => crate::dialogs::sch::find::replace_and_find_next(self),
            Action::ReplaceAll => crate::dialogs::sch::find::replace_all(self),
            Action::FindPrevious => crate::dialogs::sch::find::next(self, true),
            Action::FindNextMarker => crate::dialogs::sch::find::next_marker(self),
            Action::SchematicSetup => self.open_setup(crate::setup::Kind::Schematic),
            Action::DsInspector | Action::DsPreviewSettings | Action::DsNormalMode | Action::DsEditMode | Action::DsAppend => {}
            Action::ShowCalculator => {
                self.ui.palette_open = false;
                self.calculator = self.calculator.is_none().then(|| Box::new(crate::calculator::Calculator::new(None, false)));
            }
            gerber => self.run_gerbview(gerber),
        }
    }

    fn update_readouts(&mut self) {
        if self.ui.view == View::Board3d {
            self.read_3d_status();
            return;
        }
        let (index, unit_nm) = match self.ui.view {
            View::Board | View::Board3d => (BOARD, 1.0),
            View::Schematic => (SHEET, 100.0),
            View::Gerber => (GERBER, 10.0),
            View::Footprint => (FOOTPRINT, 1.0),
            View::Symbol => (SYMBOL, 100.0),
        };
        let canvas = &self.canvases[index];
        let units = self.doc.cursor.units;
        let cursor = match (self.ui.pointer, &self.opening) {
            (Some(p), opening) if matches!(opening, Opening::Ready) || self.ui.view == View::Gerber => {
                let w = canvas.world_at([f64::from(p[0]), f64::from(p[1])]);
                let mirror = if index == BOARD && self.appearance.flipped { -1.0 } else { 1.0 };
                let shown = self.display_origin_transforms();
                let [shown_x, shown_y] = shown.to_display_abs([w[0] * unit_nm * mirror, w[1] * unit_nm]);
                let (x, unit) = length(shown_x.round() as i64, units);
                let y = length(shown_y.round() as i64, units).0;
                let origin = self.local_origins[index];
                let polar = match self.ui.view {
                    View::Board => self.ui.pcbnew.editing_polar_coords,
                    View::Footprint => self.ui.footprint_editor.editing_polar_coords,
                    _ => false,
                };
                if polar {
                    let [dx, dy] = shown.to_display_rel([(w[0] - f64::from(origin.x)) * unit_nm * mirror, (w[1] - f64::from(origin.y)) * unit_nm]);
                    let theta = (-dy).atan2(dx).to_degrees();
                    format!("X {x}  Y {y}  {unit}  r {}  theta {}", length(dx.hypot(dy).round() as i64, units).0, model::angle_text(theta))
                } else if origin != V2::ZERO {
                    let [dx, dy] = shown.to_display_rel([(w[0] * unit_nm - f64::from(origin.x) * unit_nm) * mirror, w[1] * unit_nm - f64::from(origin.y) * unit_nm]);
                    format!("X {x}  Y {y}  {unit}  dx {}  dy {}", length(dx.round() as i64, units).0, length(dy.round() as i64, units).0)
                } else {
                    format!("X {x}  Y {y}  {unit}")
                }
            }
            _ => String::new(),
        };
        self.cursor.set(cursor);
        let one_to_one = POINTS_PER_INCH / 25.4e6 * unit_nm;
        self.zoom.set(format!("{:.0}%", canvas.points_per_nm / one_to_one * 100.0));
    }

    pub fn local_origin(&self) -> V2 {
        self.local_origins[self.ui.view.canvas()]
    }

    pub fn grid(&self) -> i64 {
        let index = grid_slot(self.ui.view);
        self.ui.grids[index].get(self.ui.grid[index]).copied().unwrap_or(0)
    }
}

pub use view_events::grid_slot;

pub fn after_frame(rt: &mut rune::Runtime<State>, adapter: u64) {
    let presses = rt.pressed_and_typed();
    let adapter_before = std::mem::replace(&mut rt.state.adapter, adapter);
    let covered = rt.state.cover_picture.is_some();
    frame_drawn(&mut rt.state, presses);
    let undrawn = matches!(&rt.state.opening, Opening::Loading { picture, .. } if picture.shown.is_some() && !picture.drawn);
    if undrawn && rt.elements().iter().any(|element| element.key.as_deref() == Some("first-picture")) {
        if let Opening::Loading { picture, .. } = &mut rt.state.opening {
            picture.drawn = true;
        }
        kelvin_engine::trace::mark("first picture: shown");
    }
    if adapter_before != adapter || (covered && rt.state.cover_picture.is_none()) {
        rt.invalidate();
    }
}

pub fn frame_drawn(s: &mut State, presses: u64) {
    let presses_before = std::mem::replace(&mut s.presses_seen, presses);
    match &mut s.opening {
        Opening::Ready => {}
        Opening::Loading { picture, .. } => {
            picture.presses.get_or_insert(presses);
            return;
        }
        _ => return,
    }
    if let Some(pcb) = s.pcb.as_mut() {
        pcb.start_pick_fill();
    }
    if s.canvases[BOARD].drawn_whole {
        s.cover_picture = None;
    }
    let untouched = s.ui.view == View::Board && s.selected.is_empty() && s.engine.as_ref().is_some_and(|engine| engine.modified().is_empty());
    let applied = s.connecting.is_none() && s.rebuilding.is_none() && s.board_waiting.is_none();
    match &mut s.canvases[BOARD].capture {
        Some(capture) if untouched && capture.presses.unwrap_or(presses_before) == presses => {
            capture.presses = Some(presses);
            capture.settled = applied;
        }
        capture => *capture = None,
    }
    if s.first_frame {
        return;
    }
    s.first_frame = true;
    kelvin_engine::cache::release_writes();
    #[cfg(feature = "mem-probe")]
    crate::kprobe::first_full_frame();
    if let Some(started) = STARTED.get() {
        eprintln!("kelvin: first full frame {:.0} ms after start, board upload {:.1} ms", started.elapsed().as_secs_f64() * 1000.0, s.canvases[BOARD].timing.upload_cpu_ms);
        kelvin_engine::trace::mark("first full frame");
    }
}

fn key_beside_rebuild(s: &State, ev: &KeyEvent, tx: &Tx) -> bool {
    if s.tools.active.is_some() {
        return false;
    }
    let shown_board_current = || match (&s.pcb, s.engine.as_ref().and_then(|e| e.design().board.as_ref())) {
        (Some(pcb), Some((_, board))) if s.ui.view == View::Board => match s.shown_selection()[..] {
            [] => false,
            _ if pcb.indexes_board(board) => true,
            [id] => pcb::top_level(board, id) && s.selected.iter().all(|&other| other == id || s.doc.components.iter().any(|c| c.symbols.iter().any(|r| r.id == other))),
            _ => false,
        },
        _ => false,
    };
    let mut candidates = s.keymap.actions(ev, tx, s.area());
    if s.tools.active.is_none() {
        candidates.retain(|action| !matches!(action, Action::RouteUndoSegment | Action::DrawDeleteLastPoint));
    }
    if candidates.first() == Some(&Action::Delete) {
        candidates.truncate(1);
    }
    match candidates.as_slice() {
        [Action::Undo | Action::Redo] => true,
        [Action::HighContrastToggle | Action::HighContrastCycle | Action::LayerNext | Action::LayerPrev | Action::LayerTop | Action::LayerBottom] => s.ui.view == View::Board,
        [action] => edit_tail::defers(*action) && shown_board_current(),
        _ => false,
    }
}

pub fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if s.end_intro() {
        return true;
    }
    if !modal_open(s) && !s.confirm.is_open() && let Some(taken) = crate::vcs::compare::on_key(s, ev, tx) {
        return taken;
    }
    if palette::menu::bar_key(s, ev, tx) || s.tour_escapes(ev, tx) { return true; }
    s.finish_edit();
    if !key_beside_rebuild(s, ev, tx) {
        s.finish_board_rebuild();
    }
    if confirm::on_key(s, ev, tx) || crate::footprint_assignment::view::on_key(s, ev, tx) {
        return true;
    }
    if s.first_run.is_some() {
        return crate::first_run::on_key(s, ev, tx);
    }
    if s.ui.feedback.history_open && ev.key == rune::Key::Escape {
        history::close(s);
        return true;
    }
    if viewer3d::switcher::on_key(s, ev, tx) || crate::simulator::keys::full_view(s, ev, tx) || attach::show::on_key(s, ev, tx) {
        return true;
    }
    if let Some(calculator) = s.calculator.as_mut() {
        if ev.key != rune::Key::Escape {
            return false;
        }
        if calculator.menu.take().is_none() && !calculator.standalone {
            s.calculator = None;
        }
        return true;
    }
    let modal = modal_open(s);
    if ev.key == rune::Key::Escape && !modal && !s.ui.palette_open && s.native.running() {
        s.cancel_plugin_run();
        return true;
    }
    if ev.key == rune::Key::Escape && !modal && !s.ui.palette_open && s.tour.is_none() && tx.focused().is_some_and(|key| !key.starts_with("canvas")) && let Some(canvas) = canvas_key(s) {
        tx.focus(canvas, tx.focus_visible());
        return true;
    }
    let plain_tab = ev.key == rune::Key::Tab && !ev.mods.ctrl && !ev.mods.alt && !ev.mods.cmd;
    let tab_is_a_tool_key = s.tools.active.is_some()
        || s.appearance.switcher.is_some()
        || (s.ui.view == View::Schematic && s.net_navigator.is_some())
        || (ev.mods.shift && s.ui.view == View::Board && !layers_panel::viewports::mru(s).is_empty());
    if plain_tab && (!tab_is_a_tool_key || tx.focused().is_some_and(|key| !key.starts_with("canvas"))) {
        return false;
    }
    s.auto_repeat.released();
    if !palette::blocks_canvas_keys(s, tx) && !modal {
        if ev.key != rune::Key::Escape && s.auto_repeat.stale(&ev.key, tools::now_ms() as i64) { return true; }
        if crate::embed::comment_key(s, ev) || tools::on_key(s, ev, tx) { return true; }
    }
    let mut candidates = s.keymap.actions(ev, tx, s.area());
    candidates.retain(|action| crate::ai_switch::visible(s, *action));
    let Some(a) = candidates.iter().copied().find(|a| palette::disabled(s, &palette::Target::Command(*a)).is_none()).or_else(|| candidates.first().copied()) else { return false };
    if candidates.contains(&Action::Undo) && crate::dialogs::pcb::footprint_checker::restore_deleted(s) { return true; }
    if (palette::blocks_canvas_keys(s, tx) && a != Action::Palette) || modal { return false; }
    tx.instant();
    let idle = s.tools.active.is_none();
    s.ui.action_by_key = true;
    s.run_deferred(a);
    s.ui.action_by_key = false;
    if idle {
        tools::prime(s, tx);
    }
    tools::hint::watch(s);
    if s.edit_tail.is_some() || s.away.is_some() {
        tx.live_only();
    }
    true
}

fn board_only(engine: &Engine, diff: &Diff) -> bool {
    let design = engine.design();
    let Some(_) = &design.board else { return false };
    let name = design.name(DocId::Board);
    diff.added.iter().chain(&diff.removed).chain(&diff.modified).all(|change| change.document == name)
}

fn board_change(engine: &Engine, diff: &Diff) -> BoardChange {
    let design = engine.design();
    let Some(_) = &design.board else { return BoardChange::None };
    let name = design.name(DocId::Board);
    let project = engine.project.as_ref().and_then(|project| project.path.file_name()).map(|name| name.to_string_lossy().into_owned());
    let all = || diff.added.iter().chain(&diff.removed).chain(&diff.modified);
    if !all().any(|change| change.document == name || project.as_deref() == Some(change.document.as_str())) {
        return BoardChange::None;
    }
    if project.as_deref().is_some_and(|project| all().any(|change| change.document == project)) {
        return BoardChange::Whole;
    }
    let ids: Option<Vec<Kiid>> = all().filter(|change| change.document == name).map(|change| Kiid::parse(&change.id)).collect();
    ids.map_or(BoardChange::Whole, BoardChange::Items)
}

fn built_document(engine: &Engine, paths: &[String], shown: Option<&kelvin_engine::pcb::board::Board>, components: Vec<model::ComponentEntry>, nets: Vec<model::NetEntry>, classes: &mut Option<model::NetClassCache>) -> (Document, Option<std::sync::Arc<kelvin_engine::pcb::board::Board>>) {
    let board_now = engine.design().board_snapshot();
    let (kept, kept_nets) = match (shown, &board_now) {
        (Some(old), Some(new)) => (model::kept_components(old, new, components), model::kept_nets(old, new, nets)),
        _ => (None, None),
    };
    (Document::from_engine_keeping(engine, paths, kept, kept_nets, classes), board_now)
}

fn fresh_sheets(old: &mut Sheets, schematic: &kelvin_engine::sch::hierarchy::Schematic, project: Option<&kelvin_engine::project::Project>) -> Sheets {
    let mut fresh = Sheets::new(schematic, project);
    let path = &old.entries[old.current].path;
    let kept = fresh.entries.iter().position(|e| e.path == *path);
    fresh.current = kept.unwrap_or(0);
    fresh.displaced = old.displaced || kept.is_none();
    if fresh.entries == old.entries {
        fresh.back = std::mem::take(&mut old.back);
        fresh.forward = std::mem::take(&mut old.forward);
    }
    fresh.markers = std::mem::take(&mut old.markers);
    fresh.status_text = old.status_text.take();
    fresh.bus_members = old.bus_members;
    fresh.views = std::mem::take(&mut old.views);
    fresh.pixels_per_point = old.pixels_per_point;
    fresh.highlight(schematic, std::mem::take(&mut old.highlighted));
    fresh.set_operating_points(schematic, std::mem::take(&mut old.op_values));
    fresh
}

fn sheet_scene(sheets: &mut Sheets, design: &kelvin_engine::core::Design, project: Option<&kelvin_engine::project::Project>, zoom: f64, colors: Vec<(i32, Color4d)>, eeschema: &EeschemaSettings) -> Scene {
    sheets.zoom = zoom;
    let file = project.and_then(|project| project.schematic_drawing_sheet_file.clone());
    if file != sheets.drawing_sheet_file {
        sheets.drawing_sheet = design.drawing_sheet.clone();
        sheets.drawing_sheet_file = file;
    }
    sheets.build(design, colors, eeschema)
}

fn carry_over(mut pcb: Option<Box<Pcb>>, scene: &mut Scene, board: &std::sync::Arc<kelvin_engine::pcb::board::Board>, change: &BoardChange, carried: impl FnOnce(&mut Pcb, &mut Scene)) -> (Option<Box<Pcb>>, Option<pcb::Carry>) {
    if let Some(old) = &pcb {
        old.stop_fill();
    }
    let carry = match (change, pcb.as_mut()) {
        (BoardChange::Items(ids), Some(old)) => old.carry(board, ids, scene),
        _ => None,
    };
    match (carry, pcb) {
        (Some(carry), mut old) => {
            if let Some(shown) = old.as_mut() {
                carried(shown, scene);
            }
            (old, Some(carry))
        }
        (None, Some(mut old)) => {
            let carry = match change {
                BoardChange::Items(ids) => Some(old.hand_over(scene, board, ids)),
                _ => {
                    old.hide_removed(scene, board);
                    None
                }
            };
            carried(&mut old, scene);
            drop_later(old);
            (None, carry)
        }
        (None, None) => (None, None),
    }
}

pub fn poll(s: &mut State, now: f64, tx: &mut Tx) -> bool {
    let compared = s.compare_tick(now, tx);
    poll_shell(s, now, tx) || compared
}

pub(crate) fn scroll_settings(s: &State) -> kelvin_app::canvas::Scroll {
    stage::scroll(s)
}

fn poll_shell(s: &mut State, now: f64, tx: &mut Tx) -> bool {
    if s.ds.is_some() {
        return drawing_sheet_editor::poll(s, now, tx);
    }
    crate::intro::poll(s, now, tx);
    let first_run = crate::first_run::poll(s, now, tx);
    let restyled = s.follow_system_appearance();
    s.ui.now = now;
    let sliding = dock::poll(s, now);
    if s.engine_running() {
        s.hand_shown_board_over();
        let shown = s.show_first_sheet();
        frame::sync_window(s, tx, now);
        return shown;
    }
    native_menu::refresh(s);
    let queued = s.next_step.is_some();
    if s.run_queued() {
        return true;
    }
    let toasts_before = (s.ui.toasts.len(), s.ui.next_toast);
    let finished = (s.take_engine_back() || s.finish_edit()) | queued | leaving::after_the_command(s);
    let opened = s.take_opened(now);
    if opened {
        tx.animated();
    }
    let connected = s.take_rebuilt() | s.take_connected() | s.take_libraries() | s.take_part() | tools::select::take_pick(s, tx) | tools::take_courtyards(s);
    s.take_preferences_reveal(tx);
    if let Some(point) = s.pointer_warp.take() {
        tx.warp_pointer(point);
    }
    if let Some(clipped) = s.canvases.iter_mut().find_map(|c| c.timing.clipped.take()) {
        s.say(feedback::Kind::Info, "Layer too large to draw", format!("Layer {} holds {} primitives; the GPU draws the first {}.", clipped.layer, clipped.primitives, clipped.room));
    }
    let copied = s.take_clipboard(tx) | s.take_footprint_export(tx) | s.take_workbook_save_as(tx) | s.take_symbol_svg(tx) | s.take_symbol_import(tx) | s.take_symbol_view_png(tx) | s.take_footprint_view_png(tx) | s.take_append_board(tx) | s.take_migrate_3d_file(tx) | s.take_datasheet_choice(tx) | s.take_save_board(tx) | tools::take_sheet_file(s, tx) | drawing_sheet_editor::take_save_as(s, tx);
    let checked = s.take_check(tx) | s.take_simulation(tx) | s.take_footprints(tx) | s.take_autoplace(tx);
    let versioned = s.take_saved() | s.poll_backup() | s.vcs_take() | s.vcs_tick() | s.autosave_tick(now) | find_bar::poll(s) | s.take_zone_fill() | s.poll_after_edit() | s.catch_up_sheet_emphasis() | tools::take_autoroute(s) | s.poll_stand_in_note() | s.poll_lens() | workspace::poll(s, now) | tour::poll(s, now, tx);
    let asked = crate::project_manager::poll(s, now, tx) | s.take_python_check() | palette::form_export::poll(s) | print_board::take_printers(s) | crate::pcm_dialog::poll(s) | crate::update_notice::poll(&mut s.updates) | crate::update_notice::announce(s) | whats_new::poll(s, tx) | crate::connect_agents::poll(s) | first_run | restyled | crate::remote_symbols::poll(s) | crate::remote_panel::poll(s);
    let built = s.take_3d_build(now) | s.take_studio_capture() | s.take_stock_models() | s.take_footprint_3d(now) | s.take_3d_export(tx) | s.take_models_browse(tx) | s.take_3d_scene_aim() | s.take_3d_scene_viewports() | s.step_3d_camera(now, tx);
    let gerbers = s.take_gerbers(tx) | s.track_measure() | crate::navlib::poll(s);
    let called = s.agent_events() | agentbar::poll(s) | palette::report::poll(s) | s.plugins_poll() | s.take_plugin_run() | s.take_api() | crate::embed::poll(s, now, tx) | s.take_console_output();
    let toasts_expired = feedback::poll(s, now, tx) | crate::receipt::poll(s, now, tx);
    s.update_readouts();
    let panned = stage::step_auto_pan(s, now, tx);
    let flashed = s.tick_cross_flash(now) | status_flash::tick(s, now, tx);
    let detailed = s.sync_vertex_pane() | s.repaint_board_detail() | s.repaint_gerber_detail() | s.repaint_sheet_detail();
    let tooled = tools::poll(s, now, tx);
    let ticked = match (s.doc.agent.session.as_mut(), s.agents.sessions.last()) {
        (Some(session), Some(last)) => {
            let elapsed = (now - last.2).max(0.0) as u32;
            std::mem::replace(&mut session.elapsed_s, elapsed) != elapsed
        }
        _ => false,
    };
    let inspected = s.commit_blurred(tx) | s.simulator_commit_blurred();
    chooser::reveal(s, tx);
    s.reveal_footprint(tx);
    s.reveal_symbol(tx);
    s.reveal_library_row(tx);
    s.reveal_assignment(tx);
    s.reveal_footprint_viewer(tx);
    s.reveal_symbol_viewer(tx);
    s.reveal_select_model(tx);
    if std::mem::take(&mut s.ui.focus_properties)
        && let Some(first) = s.editable().into_iter().next()
    {
        tx.focus_when_shown(inspector::cell_key(&first), true);
    }
    if toasts_expired || toasts_before != (s.ui.toasts.len(), s.ui.next_toast) || tools::autoroute_running(s) {
        tx.animated();
    }
    frame::sync_window(s, tx, now); whats_new::finish(s, tx);
    finished || opened || connected || copied || checked || versioned || asked || built || called || ticked || detailed || tooled || flashed || gerbers || toasts_expired || inspected || sliding || panned
}

fn chrome_stop(region: El, rank: i32) -> El {
    region.tab_index(rank).preserve_focus_on_press(true)
}

pub(super) fn canvas_key(s: &State) -> Option<String> {
    (s.ui.view != View::Board3d).then(|| format!("canvas{}", s.ui.view.canvas()))
}

pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    if s.ds.is_some() {
        return drawing_sheet_editor::view(s, cx);
    }
    s.reduced_motion.set(cx.is_reduced_motion());
    crate::theme::motion::set_reduced(cx.is_reduced_motion());
    let system_dark = cx.system_dark();
    if s.system_dark.replace(Some(system_dark)) != Some(system_dark)
        && s.follow_system
        && let Some(waker) = &s.waker
    {
        waker();
    }
    cx.help_look(crate::theme::help_look(&s.theme));
    cx.web_focus();
    cx.focus_ring(2.0, 1.0, s.theme.c.focus_ring);
    if !modal_open(s) && !s.confirm.is_open() && let Some(compare) = crate::vcs::compare::view(s, cx) {
        return compare;
    }
    let [window_w, window_h] = cx.layout_size("shell").unwrap_or([1440.0, 900.0]);
    if s.first_run.is_some() {
        return crate::first_run::root(s, [window_w, window_h], cx.is_reduced_motion());
    }
    let (width, height) = cx.viewport();
    let frame = frame::Frame::of(s, [width, height]);
    let e = space::EDGE;
    let simulator_over = s.simulator.as_ref().is_some_and(|simulator| simulator.expanded);
    let mut root = el().key("shell").w_full().h_full().fill(s.theme.c.ground).accepts_files(os_open::accepts_drop).on_drop_files(|s: &mut State, files, _| s.dropped_files(files)).on_window_focus(stage::window_focus).children((!s.manager.shown).then(|| stage::view(s, &frame, cx.env().scale)));
    let welcome = crate::project_manager::welcome_shown(s);
    let manager = (s.manager.shown && !welcome).then(|| crate::project_manager::view(s, [window_w, window_h]));
    if welcome {
        root = root.child(chrome_stop(crate::project_manager::welcome::view(s, [window_w, window_h]), 1));
    } else if manager.is_some() {
        root = root.children(manager);
    } else {
        root = root
            .children(dock::left(s, &frame).map(|l| l.tab_index(4)))
            .children(dock::right(s, &frame).map(|r| r.tab_index(6)))
            .children(dock::bottom(s, &frame).map(|b| b.tab_index(7)))
            .children(dock::splitters(s, &frame))
            .children(workspace::bom::view(s).map(|b| chrome_stop(frame.pin_in_focus(s, row().key("bom-row").justify_center().child(b), None, Some(e), Some(frame::ABOVE_PALETTE), Some(e)), 7)));
    }
    if !welcome {
        root = root.child(titlebar::view(s, cx, &frame));
    }
    let strips = !s.manager.shown && !welcome;
    let mut free_notices = col().key("free-notices").gap(8.0).items_center();
    let mut has_notice = false;
    if strips && !agentbar::occupies_palette(s) && window_w < titlebar::NARROW && s.agents.run_card.is_none() && s.doc.agent.proposal.is_none()
        && let Some(session) = &s.doc.agent.session
    {
        free_notices = free_notices.child(agent::presence(s, session).fill(s.theme.c.panel));
        has_notice = true;
    }
    if let Some(bar) = find_bar::view(s, &frame) {
        free_notices = free_notices.child(bar.tab_index(2));
        has_notice = true;
    }
    if !workspace::split::showing_both(s) && !s.manager.shown {
        if let Some(badge) = workspace::sync::view(s) {
            free_notices = free_notices.child(row().key("sync-row").justify_center().child(badge));
            has_notice = true;
        }
    }
    if let Some(panel) = autoplace::panel(s) {
        free_notices = free_notices.child(row().key("autoplace").justify_center().child(panel));
        has_notice = true;
    }
    let strips = strips && !agentbar::occupies_palette(s);
    root.children(strips.then(|| symbol_editor::tool_strip(s, &frame)).flatten().map(|strip| chrome_stop(strip, 2)))
        .children(strips.then(|| sheet_strip::row_of(s, &frame)).flatten().map(|strip| chrome_stop(strip, 2)))
        .children(strips.then(|| board_strip::row_of(s, &frame)).flatten().map(|strip| chrome_stop(strip, 2)))
        .children(strips.then(|| gerbview::strip::row_of(s, &frame)).flatten().map(|strip| chrome_stop(strip, 2)))
        .children(strips.then(|| viewer3d::strip::row_of(s, &frame)).flatten().map(|strip| chrome_stop(strip, 2)))
        .children(has_notice.then(|| frame.pin_in_focus(s, free_notices, Some(workspace::split::pane_top(s)), Some(0.0), None, Some(0.0)))).children(tour::margin(s, &frame))
        .children(agentbar::layer(s, &frame, cx.layout_size("free-notices").filter(|_| has_notice)))
        .children(history::popover(s, &frame).map(|p| chrome_stop(p, 7))).children(whats_new::line(s, &frame)).children(whats_new::list(s, frame.free()))
        .child(frame.pin_in_free(col().key("notices").gap(8.0).items_end().children(crate::support::card(s)).child(toasts::view(s)), None, Some(e), Some(frame::ABOVE_PALETTE), None))
        .children((!welcome).then(|| chrome_stop(rail::view(s, &frame), 8)))
        .children(tools::layer(s))
        .children(s.calculator.as_ref().map(|calculator| crate::calculator::view(s, calculator, cx.layout_size("shell").unwrap_or([1280.0, window_h]))))
        .children(s.ui.palette_open.then(|| palette::view(s, window_h))).children(tour::leave_over(s))
        .children(chooser::view(s, window_h))
        .children(sheet_pin::view(s, cx.layout_size("shell").unwrap_or([1440.0, window_h])))
        .children(sheet_sync::view(s, cx.layout_size("shell").unwrap_or([1440.0, window_h])))
        .children(palette::menu::view(s, cx.layout_size("shell").unwrap_or([1440.0, window_h]), s.palette.menu.as_ref().and_then(|menu| menu.anchor).and_then(|key| cx.layout(key))).filter(|_| !simulator_over))
        .children(inspector::overlay(s))
        .children(checks::overlay(s))
        .children(layers_panel::colors::overlay(s))
        .children(viewer3d::appearance::overlay(s))
        .children(background_jobs::overlay(s))
        .children(crate::update_notice::card(s))
        .children(s.setup.as_ref().filter(|_| !s.confirm.is_open()).map(|d| crate::setup::view(s, d, cx.layout_size("shell").unwrap_or([1280.0, window_h]))))
        .children(crate::project_manager::prompt(s))
        .children(s.rule_editor.as_ref().map(|e| crate::setup::rule_editor::view(s, e, cx.layout_size("shell").unwrap_or([1280.0, window_h]))))
        .children(s.fields_table.as_ref().map(|t| crate::fields_table::view(s, t, cx.layout_size("shell").unwrap_or([1280.0, window_h]))))
        .children(s.pin_table.as_ref().map(|t| crate::pin_table::view(s, t, cx.layout_size("shell").unwrap_or([1280.0, window_h]))))
        .children(s.symbol_checker.as_ref().map(|t| crate::symbol_checker::view(s, t, cx.layout_size("shell").unwrap_or([1280.0, window_h]))))
        .children(s.lib_properties.as_ref().map(|p| crate::lib_properties::view(s, p, cx.layout_size("shell").unwrap_or([1280.0, window_h]))))
        .children(s.pad_table.as_ref().map(|t| crate::pad_table::view(s, t, cx.layout_size("shell").unwrap_or([1280.0, window_h]))))
        .children(s.fp_fields.as_ref().map(|t| crate::fp_fields::view(s, t, cx.layout_size("shell").unwrap_or([1280.0, window_h]))))
        .children(s.lib_links.as_ref().map(|t| crate::lib_links::view(s, t, cx.layout_size("shell").unwrap_or([1280.0, window_h]))))
        .children(s.lib_fields.as_ref().map(|t| crate::lib_fields::view(s, t, cx.layout_size("shell").unwrap_or([1280.0, window_h]))))
        .children(s.simulator.as_ref().filter(|simulator| simulator.expanded).map(|_| crate::simulator::view(s, cx.layout_size("shell").unwrap_or([1280.0, window_h]))))
        .children(palette::menu::view(s, cx.layout_size("shell").unwrap_or([1440.0, window_h]), s.palette.menu.as_ref().and_then(|menu| menu.anchor).and_then(|key| cx.layout(key))).filter(|_| simulator_over))
        .children(s.embedded_files.as_ref().map(|p| crate::embedded_files::view(s, p, cx.layout_size("shell").unwrap_or([1280.0, window_h]))))
        .children(s.generators_dialog.as_ref().map(|p| crate::generators_dialog::view(s, p, cx.layout_size("shell").unwrap_or([1280.0, window_h]))))
        .children(s.database_settings.as_ref().map(|p| crate::database_settings::view(s, p, cx.layout_size("shell").unwrap_or([1280.0, window_h]))))
        .children(s.board_statistics.as_ref().map(|p| crate::board_statistics::view(s, p, cx.layout_size("shell").unwrap_or([1280.0, window_h]))))
        .children(s.syntax_help.as_ref().map(|p| crate::syntax_help::view(s, p, cx.layout_size("shell").unwrap_or([1280.0, window_h]))))
        .children(s.image_converter.as_ref().map(|p| crate::image_converter::view(s, p, cx.layout_size("shell").unwrap_or([1280.0, window_h]))))
        .children(s.pcm.as_ref().map(|p| crate::pcm_dialog::view(s, p, cx.layout_size("shell").unwrap_or([1280.0, window_h]))))
        .children(s.remote_symbols.as_ref().map(|p| crate::remote_symbols::view(s, p, cx.layout_size("shell").unwrap_or([1280.0, window_h]))))
        .children(s.check_job.as_ref().map(|p| crate::check_job::view(s, p, cx.layout_size("shell").unwrap_or([1280.0, window_h]))))
        .children(s.render_job.as_ref().map(|p| crate::render_job::view(s, p, cx.layout_size("shell").unwrap_or([1280.0, window_h]))))
        .children(s.job_settings.as_ref().map(|p| crate::job_settings::view(s, p, cx.layout_size("shell").unwrap_or([1280.0, window_h]))))
        .children(s.destination_dialog.as_ref().map(|p| crate::destination_dialog::view(s, p, cx.layout_size("shell").unwrap_or([1280.0, window_h]))))
        .children(s.preferences.as_ref().filter(|_| s.pcm.is_none()).map(|p| crate::preferences::view(s, p, cx.layout_size("shell").unwrap_or([1280.0, window_h]))))
        .children(crate::preferences::picker_overlay(s, cx.layout_size("shell").unwrap_or([1280.0, window_h])))
        .children(viewer3d::export_dialog::view(s, cx.layout_size("shell").unwrap_or([1280.0, window_h])))
        .children(viewer3d::models_panel::view(s, cx.layout_size("shell").unwrap_or([1280.0, window_h])))
        .children(viewer3d::select_model::view(s, cx.layout_size("shell").unwrap_or([1280.0, window_h])))
        .children(viewer3d::switcher::view(s))
        .children(s.library_tables.as_ref().filter(|_| s.database_settings.is_none()).map(|p| crate::library_tables::view(s, p, cx.layout_size("shell").unwrap_or([1280.0, window_h]))))
        .children(s.assign.as_ref().map(|_| crate::footprint_assignment::view(s, cx.layout_size("shell").unwrap_or([1280.0, window_h]))))
        .children(s.footprint_viewer.as_ref().map(|_| crate::footprint_viewer::view(s, cx.layout_size("shell").unwrap_or([1280.0, window_h]))))
        .children(s.symbol_viewer.as_ref().map(|_| crate::symbol_viewer::view(s, cx.layout_size("shell").unwrap_or([1280.0, window_h]))))
        .children(s.configure_paths.as_ref().map(|p| crate::configure_paths::view(s, p, cx.layout_size("shell").unwrap_or([1280.0, window_h]))))
        .children(s.edit_advanced_config.as_ref().map(|p| crate::advanced_config_dialog::view(s, p, cx.layout_size("shell").unwrap_or([1280.0, window_h]))))
        .children(s.bom_dialog.as_ref().map(|d| crate::bom_dialog::view(s, d, cx.layout_size("shell").unwrap_or([1280.0, window_h]))))
        .children(s.sim_model_dialog.as_ref().map(|d| crate::sim_model_dialog::view(s, d, cx.layout_size("shell").unwrap_or([1280.0, window_h]))))
        .children(confirm::view(s, cx.layout_size("shell").unwrap_or([1280.0, window_h])))
        .children(crate::report_dialog::view(s, cx.layout_size("shell").unwrap_or([1280.0, window_h])))
        .children(s.ui.control_states.then(|| states_scene::view(s)))
        .children(crate::intro::view(s, cx.is_reduced_motion()))
}

fn sheet_tool(s: &mut State, kind: tools::SheetDrawKind, points: &[(i32, i32)], cursor: (i32, i32), anchored: bool) {
    s.set_view(View::Schematic);
    tools::sheet_draw_scene(s, kind, points, cursor, anchored);
}

fn select_footprints(s: &mut State, references: &[&str]) {
    s.set_view(View::Board);
    let Some((_, board)) = s.engine.as_ref().and_then(|e| e.design().board.as_ref()) else { return };
    s.selected = std::sync::Arc::new(board.footprints.iter().filter(|f| references.contains(&f.reference())).map(|f| f.uuid).collect());
}

fn dialog_scene(s: &mut State, action: Action, typed: &[(&str, &str)], switched: &[&'static str]) {
    select_footprints(s, &["U1", "U2"]);
    fill_dialog(s, action, typed, switched);
}

fn repeat_layout_scene(s: &mut State) {
    multichannel_scene(s, "pcbnew.Multichannel.repeatLayout", true);
}

fn generate_rule_areas_scene(s: &mut State) {
    multichannel_scene(s, "pcbnew.Multichannel.generatePlacementRuleAreas", false);
}

fn multichannel_scene(s: &mut State, action: &'static str, select_reference: bool) {
    let source = std::path::Path::new(crate::test_ref::corpus("kicad/qa/data/pcbnew/issue21184"));
    let dir = std::env::temp_dir().join(format!("kelvin-scene-repeat-layout-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    for name in ["issue21184.kicad_pcb", "issue21184.kicad_pro", "issue21184.kicad_sch", "Test.kicad_sch"] {
        let _ = std::fs::copy(source.join(name), dir.join(name));
    }
    let Ok(opened) = open::open(&dir.join("issue21184.kicad_pro"), s.look(), None) else { return };
    s.install(opened);
    s.set_view(View::Board);
    let reference = s.engine.as_ref().and_then(|engine| engine.design().pcb().zones.iter().find(|zone| zone.is_rule_area && zone.name == "Test1").map(|zone| zone.uuid));
    s.set_selection(reference.into_iter().filter(|_| select_reference).collect());
    s.run(Action::Command(action));
    let _ = std::fs::remove_dir_all(&dir);
}

fn board_tools_flyout_scene(s: &mut State) {
    s.set_view(View::Board);
    palette::menu::toggle_flyout(s, "board-tool-more", &board_strip::BOARD_FLYOUT[..]);
    if let Some(menu) = s.palette.menu.as_mut() {
        menu.open = Some(6);
    }
}

fn sheet_tools_flyout_scene(s: &mut State) {
    s.set_view(View::Schematic);
    palette::menu::toggle_flyout(s, "sch-tool-more", &sheet_strip::SHEET_FLYOUT[..]);
    if let Some(menu) = s.palette.menu.as_mut() {
        menu.open = Some(8);
    }
}

fn filter_selection_scene(s: &mut State) {
    let ids: std::collections::HashSet<_> = s.engine.as_ref().and_then(|e| e.design().board.as_ref()).map(|(_, board)| {
        let track = board.tracks.iter().find_map(|item| match item {
            kelvin_engine::pcb::track::BoardTrack::Track(track) => Some(track.uuid),
            _ => None,
        });
        board.footprints.first().map(|f| f.uuid).into_iter().chain(track).chain(board.zones.first().map(|z| z.uuid)).collect()
    }).unwrap_or_default();
    s.set_view(View::Board);
    s.set_selection(ids);
    s.run(Action::FilterSelectedItems);
    if let Some(form) = s.palette.form.as_mut() {
        form.toggle("tracks", false);
        let dialog = form.dialog.expect("a dialog form");
        (dialog.changed)(form, "tracks");
        palette::form::check(s);
    }
}

fn convert_zone_scene(s: &mut State) {
    inspector::scene(s, "zone", false);
    s.run(Action::ConvertToZone);
    if let Some(form) = s.palette.form.as_mut() {
        form.choose("strategy", "bounding_hull");
        form.fill("gap", "0.5");
        let dialog = form.dialog.expect("a dialog form");
        (dialog.changed)(form, "strategy");
        palette::form::check(s);
    }
}

fn overlapping_zones(s: &mut State) {
    s.set_view(View::Board);
    let Some((at, nets)) = s.engine.as_ref().and_then(|e| e.design().board.as_ref()).and_then(|(_, board)| {
        let nets: Vec<String> = board.nets.iter().filter(|net| !net.is_empty()).take(2).cloned().collect();
        board.footprints.first().map(|f| (f.pos, nets))
    }) else {
        return;
    };
    let [first, second] = nets.as_slice() else { return };
    let corner = |dx: i32, dy: i32| json!([at.x + dx * 1_000_000, at.y + dy * 1_000_000]);
    let zones = [("Top supply", "F.Cu", first, 0, 0), ("Bottom supply", "B.Cu", second, 5, 4), ("Top return", "F.Cu", second, 9, -3), ("Bottom return", "B.Cu", first, -4, 7)];
    for (name, layer, net, dx, dy) in zones {
        let points = json!([corner(dx - 8, dy - 8), corner(dx + 8, dy - 8), corner(dx + 8, dy + 8), corner(dx - 8, dy + 8)]);
        s.engine_call(Call { command: "board.add_zone".into(), args: json!({ "layer": layer, "points": points, "net": net, "name": name }) });
    }
    let all: std::collections::HashSet<_> = s.engine.as_ref().and_then(|e| e.design().board.as_ref()).map(|(_, board)| board.zones.iter().map(|zone| zone.uuid).collect()).unwrap_or_default();
    s.set_selection(all);
    s.zoom_to_selection(false);
}

pub(crate) fn rule_area_scene(s: &mut State, placement: bool) {
    s.set_view(View::Board);
    let Some(at) = s.engine.as_ref().and_then(|e| e.design().board.as_ref()).and_then(|(_, board)| board.footprints.first().map(|f| f.pos)) else { return };
    let corner = |dx: i32, dy: i32| json!([at.x + dx, at.y + dy]);
    let points = json!([corner(-6_000_000, -6_000_000), corner(6_000_000, -6_000_000), corner(6_000_000, 6_000_000), corner(-6_000_000, 6_000_000)]);
    s.engine_call(Call { command: "board.add_rule_area".into(), args: json!({ "layer": "F.Cu", "points": points, "name": "Keepout" }) });
    if placement {
        let assignment = json!({ "component_class": "Power", "conditions": [{ "type": "REFERENCE", "primary": "U1" }] });
        s.engine_call(Call { command: "component_classes.set".into(), args: json!({ "assignments": [assignment] }) });
    }
    let Some(area) = s.engine.as_ref().and_then(|e| e.design().board.as_ref()).and_then(|(_, board)| board.zones.iter().rev().find(|zone| zone.is_rule_area).map(|zone| zone.uuid)) else { return };
    s.set_selection(std::iter::once(area).collect());
    s.zoom_to_selection(false);
    s.item_action(model::ItemAction::RuleAreaProperties);
    if let (true, Some(form)) = (placement, s.palette.form.as_mut()) {
        form.choose("placement", "component_class");
        form.fill("component_class", "Power");
        let dialog = form.dialog.expect("a dialog form");
        (dialog.changed)(form, "placement");
        palette::form::check(s);
    }
}

fn sch_dialog_scene(s: &mut State, action: Action, typed: &[(&str, &str)], switched: &[&'static str]) {
    s.set_view(View::Schematic);
    fill_dialog(s, action, typed, switched);
}

fn pick_scene(s: &mut State, done: bool) {
    s.set_view(View::Board);
    dialog_scene(s, Action::CreateArray, &[], &["kind", "full_circle"]);
    let Some(at) = s.engine.as_ref().and_then(|e| e.design().board.as_ref()).and_then(|(_, board)| board.footprints.iter().find(|f| f.reference() == "U1").map(|f| f.pos)) else { return };
    (crate::dialogs::pcb::CREATE_ARRAY.buttons[0].press)(s);
    tools::pick_hover(s, at);
    if done {
        tools::pick_click(s, at);
    }
}

fn find_replace_scene(s: &mut State, find: &str, step: &str) {
    s.set_view(View::Schematic);
    s.run(Action::FindAndReplace);
    if let Some(bar) = s.find_bar.as_mut() {
        bar.edit = TextEdit::new(find);
        bar.replace = TextEdit::new("BAT54");
    }
    match step {
        "idle" => {}
        "found" => find_bar::search(s, true),
        _ => find_bar::replace(s, true),
    }
}

fn fill_dialog(s: &mut State, action: Action, typed: &[(&str, &str)], switched: &[&'static str]) {
    s.run(action);
    let Some(form) = s.palette.form.as_mut() else { return };
    for (name, text) in typed {
        form.fill(name, text);
    }
    for name in switched {
        if let Some(field) = form.fields.iter_mut().find(|f| f.def.name == *name) {
            match &mut field.input {
                palette::form::Input::Toggle(on) => *on = Some(true),
                palette::form::Input::Choice(index) => *index = Some(1),
                palette::form::Input::Text(_) | palette::form::Input::Many(_) => {}
            }
            let dialog = form.dialog.expect("a dialog form");
            (dialog.changed)(form, name);
        }
    }
    palette::form::check(s);
}

fn select_first_component(s: &mut State) {
    let current = s.sheets.as_ref().map_or(0, |x| x.current);
    let found = s.doc.components.iter().position(|c| c.symbols.iter().any(|r| r.sheet == current));
    if let Some(index) = found {
        s.travel_to_component(index, false);
    }
}

pub(crate) fn modal_open(s: &State) -> bool {
    s.setup.is_some() || s.manager.prompt.is_some() || s.rule_editor.is_some() || s.fields_table.is_some() || s.pin_table.is_some() || s.symbol_checker.is_some() || s.lib_properties.is_some() || s.pad_table.is_some() || s.fp_fields.is_some() || s.lib_links.is_some() || s.lib_fields.is_some() || s.simulator.as_ref().is_some_and(|simulator| simulator.expanded) || s.board_statistics.is_some() || s.embedded_files.is_some() || s.database_settings.is_some() || s.syntax_help.is_some() || s.image_converter.is_some() || s.pcm.is_some() || s.remote_symbols.is_some() || s.check_job.is_some() || s.render_job.is_some() || s.job_settings.is_some() || s.destination_dialog.is_some() || s.preferences.is_some() || s.library_tables.is_some() || s.configure_paths.is_some() || s.edit_advanced_config.is_some() || s.bom_dialog.is_some() || s.sim_model_dialog.is_some() || s.assign.is_some() || s.footprint_viewer.is_some() || s.symbol_viewer.is_some() || s.viewer3d.export_dialog.is_some() || s.viewer3d.models_panel.is_some()
}
