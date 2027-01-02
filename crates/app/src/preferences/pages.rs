// Port of KiCad 10.0.8 pcbnew/dialogs/panel_display_options.cpp, common/dialogs/panel_gal_options.cpp, pcbnew/dialogs/panel_pcbnew_display_origin.cpp, common/dialogs/panel_plugin_settings.cpp, common/dialogs/panel_packages_and_updates.cpp, common/dialogs/panel_maintenance.cpp, common/dialogs/panel_common_settings.cpp, common/dialogs/panel_mouse_settings.cpp, pcbnew/dialogs/panel_edit_options.cpp, eeschema/dialogs/panel_eeschema_display_options.cpp, eeschema/dialogs/panel_eeschema_editing_options.cpp, eeschema/dialogs/panel_simulator_preferences.cpp, eeschema/dialogs/panel_sym_display_options.cpp, eeschema/dialogs/panel_sym_editing_options.cpp, 3d-viewer/dialogs/panel_3D_display_options.cpp, 3d-viewer/dialogs/panel_3D_opengl_options.cpp and 3d-viewer/dialogs/panel_3D_raytracing_options.cpp: the controls of the pages of Preferences, each with the setting that it reads and writes.

use crate::shell::keymap::{alt_name, mod_name};
use crate::shell::toolbar_config::ToolbarEditor;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum File {
    Common,
    Pcbnew,
    Eeschema,
    SymbolEditor,
    Viewer3d,
    Gerbview,
    Kicad,
    FootprintEditor,
    DrawingSheetEditor,
}

impl File {
    pub fn of_toolbar(editor: ToolbarEditor) -> File {
        match editor {
            ToolbarEditor::Board => File::Pcbnew,
            ToolbarEditor::Footprint => File::FootprintEditor,
            ToolbarEditor::Schematic => File::Eeschema,
            ToolbarEditor::Gerber => File::Gerbview,
            ToolbarEditor::Viewer3d => File::Viewer3d,
            ToolbarEditor::SymbolEditor => File::SymbolEditor,
            ToolbarEditor::DrawingSheetEditor => File::DrawingSheetEditor,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Maintenance {
    ClearFileHistory,
    ClearDontShowAgain,
    ClearDialogState,
    ResetAll,
    DetectPython,
    BrowsePython,
    FirstRun,
    Again,
    RemoveImport,
    SaveReport,
}

pub type Options = &'static [(i64, &'static str)];
pub type Names = &'static [(&'static str, &'static str)];

pub enum Row {
    Group(&'static str),
    Note(&'static str),
    Check(&'static str, &'static str),
    Sketch(&'static str, usize),
    Inverted(&'static str, &'static str),
    Flag(&'static str, &'static str, i64),
    Pick(&'static str, &'static str, Options),
    Grid(&'static str, &'static str),
    Name(&'static str, &'static str, Names),
    Number { label: &'static str, path: &'static str, unit: &'static str, scale: f64, whole: bool, range: Option<(f64, f64)> },
    Swatch(&'static str, &'static str, [f64; 4]),
    Text(&'static str, &'static str),
    TextItems,
    Toolbars(ToolbarEditor),
    DataSources,
    FieldNames,
    Preset(&'static str, &'static [(&'static str, i64)]),
    Button(&'static str, Maintenance),
    LayerColors,
    SchematicColors,
    GerberColors,
    FootprintColors,
    SheetColors,
    GridList,
    LayerNames,
    PythonStatus,
    ApiStatus,
    ActionPlugins,
    Adapter,
    Appearance,
    KelvinUpdates,
    KelvinInstall,
    KelvinUsage,
    KelvinImprove,
    PointerHints,
    KelvinModelCache,
    MoveKeepsWires,
    WorkLike,
    Habit(&'static str, &'static str),
    Hotkeys,
}

pub struct Page {
    pub group: &'static str,
    pub title: &'static str,
    pub file: File,
    pub rows: &'static [Row],
}

const fn whole(label: &'static str, path: &'static str, unit: &'static str) -> Row {
    Row::Number { label, path, unit, scale: 1.0, whole: true, range: None }
}

const fn ranged_whole(label: &'static str, path: &'static str, unit: &'static str, min: f64, max: f64) -> Row {
    Row::Number { label, path, unit, scale: 1.0, whole: true, range: Some((min, max)) }
}

const fn ranged_real(label: &'static str, path: &'static str, unit: &'static str, min: f64, max: f64) -> Row {
    Row::Number { label, path, unit, scale: 1.0, whole: false, range: Some((min, max)) }
}

const fn real(label: &'static str, path: &'static str, unit: &'static str, scale: f64) -> Row {
    Row::Number { label, path, unit, scale, whole: false, range: None }
}

const GAL_GRID_GROUP: Row = Row::Group("Grid Display");
const GAL_GRID_STYLE: Row = Row::Pick("Style", "window.grid.style", &[(0, "Dots"), (1, "Lines"), (2, "Small crosses")]);
const GAL_GRID_THICKNESS: Row = ranged_real("Grid thickness", "window.grid.line_width", "pixels", 0.5, 10.0);
const GAL_GRID_SPACING: Row = ranged_whole("Minimum grid spacing", "window.grid.min_spacing", "pixels", 5.0, 200.0);
const GAL_GRID_SNAP: Row = Row::Pick("Snap to grid", "window.grid.snap", &[(0, "Always"), (1, "When grid shown"), (2, "Never")]);
const GAL_CURSOR_GROUP: Row = Row::Group("Cursor");
const GAL_CURSOR_STYLE: Row = Row::Pick("Crosshair style", "window.cursor.cross_hair_mode", &[(0, "Small crosshairs"), (1, "Full window crosshairs"), (2, "45 degree crosshairs")]);
const GAL_CURSOR_ALWAYS: Row = Row::Check("Always show crosshairs", "window.cursor.always_show_cursor");

const MODIFIERS: Options = &[(0, "None"), (307, alt_name()), (308, mod_name()), (306, "Shift")];
const ARC_EDIT: Options = &[(0, "Keep center, adjust radius"), (1, "Keep endpoints or direction of starting point"), (2, "Keep center and radius, adjust endpoints")];
const MAGNETIC: Options = &[(0, "Never"), (1, "When routing tracks"), (2, "Always")];
const DRAG_ACTION: Options = &[(2, "Pan"), (1, "Zoom"), (3, "None")];
const THEMES: Options = &[(0, "Light"), (1, "Dark"), (2, "Automatic")];

static COMMON: [Row; 34] = [
    Row::Group("Appearance"),
    Row::Appearance,
    Row::Group("Rendering Engine"),
    Row::Pick("Rendering engine", "graphics.canvas_type", &[(1, "Accelerated Graphics"), (2, "Fallback Graphics")]),
    Row::Pick("Antialiasing", "graphics.antialiasing_mode", &[(0, "No Antialiasing"), (1, "Fast Antialiasing"), (2, "High Quality Antialiasing")]),
    Row::Adapter,
    Row::Group("Helper Applications"),
    Row::Text("Text editor", "system.text_editor"),
    Row::Text("File manager", "system.file_explorer"),
    Row::Check("System default PDF viewer", "system.use_system_pdf_viewer"),
    Row::Text("Other", "system.pdf_viewer_name"),
    Row::Group("User Interface"),
    Row::Check("Show icons in menus", "appearance.use_icons_in_menus"),
    Row::Check("Show scrollbars in editors", "appearance.show_scrollbars"),
    Row::Check("Focus follows mouse between schematic and PCB editors", "input.focus_follow_sch_pcb"),
    Row::Check("Show popup indicator when toggling settings with hotkeys", "input.hotkey_feedback"),
    Row::Check("Use alternating row colors in tables", "appearance.grid_striping"),
    Row::Inverted("Disable custom cursors", "appearance.use_custom_cursors"),
    Row::Pick("Icon theme", "appearance.icon_theme", THEMES),
    Row::Pick("Toolbar icon size", "appearance.toolbar_icon_size", &[(16, "Small"), (24, "Normal"), (32, "Large")]),
    real("Canvas scale", "appearance.zoom_correction_factor", "", 1.0),
    real("High-contrast mode dimming factor", "appearance.hicontrast_dimming_factor", "%", 100.0),
    Row::Pick("App theme", "appearance.app_theme", THEMES),
    Row::Group("Editing"),
    Row::Check("Warp mouse to anchor of moved object", "input.warp_mouse_on_move"),
    Row::Inverted("First hotkey selects tool", "input.immediate_actions"),
    Row::Group("Session"),
    Row::Check("Remember open files for next project launch", "session.remember_open_files"),
    whole("File history size", "system.file_history_size", ""),
    Row::Group("Project Backup"),
    Row::Check("Automatically backup projects", "auto_backup.enabled"),
    Row::Pick("Format", "auto_backup.format", &[(0, "Incremental"), (1, "Zip archive")]),
    Row::Pick("Location", "auto_backup.location", &[(0, "Project folder"), (1, "User data folder")]),
    real("Maximum total backup size", "auto_backup.limit_total_size", "MB", 1.0 / 1_048_576.0),
];

const MOUSE_DEFAULTS: &[(&str, i64)] = &[
    ("input.scroll_modifier_zoom", 0),
    ("input.scroll_modifier_pan_h", 308),
    ("input.scroll_modifier_pan_v", 306),
    ("input.reverse_scroll_zoom", 0),
    ("input.reverse_scroll_pan_h", 0),
    ("input.horizontal_pan", 0),
];

const TRACKPAD_DEFAULTS: &[(&str, i64)] = &[
    ("input.scroll_modifier_zoom", 308),
    ("input.scroll_modifier_pan_h", 306),
    ("input.scroll_modifier_pan_v", 0),
    ("input.reverse_scroll_zoom", 0),
    ("input.reverse_scroll_pan_h", 0),
    ("input.horizontal_pan", 1),
];

static SPACEMOUSE: [Row; 7] = [
    Row::Group("Pan and Rotate"),
    ranged_whole("Rotation speed", "spacemouse.rotate_speed", "\u{d7}", 1.0, 10.0),
    Row::Check("Reverse rotation direction", "spacemouse.reverse_rotate"),
    ranged_whole("Pan speed", "spacemouse.pan_speed", "\u{d7}", 1.0, 10.0),
    Row::Check("Reverse vertical pan direction", "spacemouse.reverse_pan_y"),
    Row::Check("Reverse horizontal pan direction", "spacemouse.reverse_pan_x"),
    Row::Check("Reverse zoom direction", "spacemouse.reverse_zoom"),
];

static VERSION_CONTROL: [Row; 7] = [
    Row::Check("Enable Git tracking", "git.enableGit"),
    Row::Group("Remote Tracking"),
    ranged_whole("Update interval", "git.updatInterval", "minutes", 0.0, 60.0),
    Row::Group("Git Commit Data"),
    Row::Check("Use default values", "git.useDefaultAuthor"),
    Row::Text("Author name", "git.authorName"),
    Row::Text("Author e-mail", "git.authorEmail"),
];

static MOUSE: [Row; 26] = [
    Row::WorkLike,
    Row::Group("Pan and Zoom"),
    Row::Note("Mouse wheel: zoom speed and the scroll gestures on this page. Touchpad: two-finger scroll and steady zoom. A pinch zooms by the finger distance and ignores zoom speed."),
    Row::Check("Center and warp cursor on zoom", "input.center_on_zoom"),
    Row::Check("Automatically pan while moving object", "input.auto_pan"),
    Row::Check("Use zoom acceleration", "input.zoom_acceleration"),
    Row::Check("Automatic", "input.zoom_speed_auto"),
    ranged_whole("Zoom speed", "input.zoom_speed", "\u{d7}", 1.0, 10.0),
    ranged_whole("Auto pan speed", "input.auto_pan_acceleration", "\u{d7}", 1.0, 10.0),
    Row::Habit("Touchpad: two-finger scroll pans", "two_finger_pans"),
    Row::Habit("Steady zoom: 1.2\u{d7} per wheel notch, and the same scroll distance always zooms the same (acceleration is ignored)", "steady_zoom"),
    Row::Habit("Smooth panning and zoom", "smooth_motion"),
    Row::Group("Drag Gestures"),
    Row::Pick("Left button drag", "input.mouse_left", &[(0, "Draw selection rectangle"), (-1, "Drag selected objects; otherwise draw selection rectangle"), (-2, "Drag any object (selected or not)")]),
    Row::Pick("Middle button drag", "input.mouse_middle", DRAG_ACTION),
    Row::Pick("Right button drag", "input.mouse_right", DRAG_ACTION),
    Row::Pick("Pan on mouse movement with key", "input.motion_pan_modifier", MODIFIERS),
    Row::Group("Scroll Gestures"),
    Row::Pick("Zoom", "input.scroll_modifier_zoom", MODIFIERS),
    Row::Check("Reverse zoom", "input.reverse_scroll_zoom"),
    Row::Pick("Pan ↕", "input.scroll_modifier_pan_v", MODIFIERS),
    Row::Pick("Pan ↔", "input.scroll_modifier_pan_h", MODIFIERS),
    Row::Check("Reverse pan left/right", "input.reverse_scroll_pan_h"),
    Row::Check("Pan left/right with horizontal movement", "input.horizontal_pan"),
    Row::Preset("Reset to Mouse Defaults", MOUSE_DEFAULTS),
    Row::Preset("Reset to Trackpad Defaults", TRACKPAD_DEFAULTS),
];

static PCB_PLUGINS: [Row; 1] = [Row::ActionPlugins];

static PCB_EDITING: [Row; 23] = [
    Row::Group("Editing Options"),
    Row::Flag("Constrain actions to H, V, 45 degrees", "editing.pcb_angle_snap_mode", 1),
    real("Step for rotate commands", "editing.rotation_angle", "deg", 0.1),
    Row::Pick("Arc editing mode", "editing.arc_edit_mode", ARC_EDIT),
    Row::Pick("Track mouse-drag mode", "editing.track_drag_action", &[(0, "Move"), (1, "Drag (45 degree mode)"), (2, "Drag (free angle)")]),
    Row::Pick("Flip board items", "editing.flip_left_right", &[(1, "Left/right"), (0, "Top/bottom")]),
    Row::Check("Allow free pads", "editing.allow_free_pads"),
    Row::Group("Left Click Mouse Commands"),
    Row::Check("Highlight net (for pads/tracks)", "editing.ctrl_click_highlight"),
    Row::Group("Magnetic Points"),
    Row::Pick("Snap to pads", "editing.magnetic_pads", MAGNETIC),
    Row::Pick("Snap to tracks and vias", "editing.magnetic_tracks", MAGNETIC),
    Row::Pick("Snap to graphics", "editing.magnetic_graphics", &[(1, "Always"), (0, "Never")]),
    Row::Group("Ratsnest"),
    Row::Check("Always show selected ratsnest", "pcb_display.ratsnest_footprint"),
    Row::Check("Show ratsnest with curved lines", "pcb_display.ratsnest_curved"),
    real("Ratsnest line thickness", "pcb_display.ratsnest_thickness", "px", 1.0),
    Row::Group("Miscellaneous"),
    Row::Check("<ESC> clears net highlighting", "editing.esc_clears_net_highlight"),
    Row::Check("Show page limits", "pcb_display.show_page_borders"),
    Row::Check("Show courtyard collisions when moving/dragging", "editing.show_courtyard_collisions"),
    Row::Check("Automatically refill zones", "editing.auto_fill_zones"),
    Row::Check("Keep KiCad layer names when importing", "import.keep_kicad_layer_names"),
];

static SCH_DISPLAY: [Row; 37] = [
    Row::Group("Cross-probing"),
    Row::Check("Select/highlight objects corresponding to PCB selection", "cross_probing.on_selection"),
    Row::Check("Center view on cross-probed items", "cross_probing.center_on_items"),
    Row::Check("Zoom to fit cross-probed items", "cross_probing.zoom_to_fit"),
    Row::Check("Highlight cross-probed nets", "cross_probing.auto_highlight"),
    Row::Check("Flash cross-probed selection", "cross_probing.flash_selection"),
    Row::Group("Appearance"),
    Row::Text("Default font", "appearance.default_font"),
    Row::Check("Show hidden pins", "appearance.show_hidden_pins"),
    Row::Check("Show hidden fields", "appearance.show_hidden_fields"),
    Row::Check("Show directive labels", "appearance.show_directive_labels"),
    Row::Check("Show ERC errors", "appearance.show_erc_errors"),
    Row::Check("Show ERC warnings", "appearance.show_erc_warnings"),
    Row::Check("Show ERC exclusions", "appearance.show_erc_exclusions"),
    Row::Check("Mark items which are excluded from simulation", "appearance.mark_sim_exclusions"),
    Row::Check("Show operating-point voltages", "appearance.show_op_voltages"),
    Row::Check("Show operating-point currents", "appearance.show_op_currents"),
    Row::Check("Show pin alternate mode indicator icons", "appearance.show_pin_alt_icons"),
    Row::Check("Show page limits", "appearance.show_page_limits"),
    Row::Group("Selection & Highlighting"),
    Row::Check("Draw selected child items", "selection.draw_selected_children"),
    Row::Check("Fill selected shapes", "selection.fill_shapes"),
    whole("Selection thickness", "selection.thickness", "px"),
    Row::Note("(selection color can be edited in the \"Colors\" page)"),
    whole("Net collision marker width", "selection.drag_net_collision_width", "px"),
    whole("Highlight thickness", "selection.highlight_thickness", "px"),
    Row::Check("Highlight netclass colors", "selection.highlight_netclass_colors"),
    whole("Color highlight thickness", "selection.highlight_netclass_colors_thickness", "px"),
    real("Color highlight opacity", "selection.highlight_netclass_colors_alpha", "%", 100.0),
    GAL_GRID_GROUP,
    GAL_GRID_STYLE,
    GAL_GRID_THICKNESS,
    GAL_GRID_SPACING,
    GAL_GRID_SNAP,
    GAL_CURSOR_GROUP,
    GAL_CURSOR_STYLE,
    GAL_CURSOR_ALWAYS,
];

static SCH_EDITING: [Row; 24] = [
    Row::Group("Editing"),
    Row::Pick("Line drawing mode", "drawing.line_mode", &[(0, "Free Angle"), (1, "90 deg Angle"), (2, "45 deg Angle")]),
    Row::Pick("Arc editing mode", "editing.arc_edit_mode", ARC_EDIT),
    Row::Inverted("Mouse drag performs Drag (G) operation", "input.drag_is_move"),
    Row::MoveKeepsWires,
    Row::Check("Automatically start wires on unconnected pins", "drawing.auto_start_wires"),
    Row::Check("<ESC> clears net highlighting", "input.esc_clears_net_highlight"),
    Row::Check("Automatically annotate symbols", "annotation.automatic"),
    Row::Check("Allow unconstrained pin swaps", "input.allow_unconstrained_pin_swaps"),
    Row::Group("Defaults for New Objects"),
    Row::Swatch("Sheet border", "drawing.default_sheet_border_color", [0.5176, 0.0, 0.0, 1.0]),
    Row::Swatch("Sheet background", "drawing.default_sheet_background_color", [1.0, 1.0, 1.0, 0.0]),
    Row::Pick("Power Symbols", "drawing.new_power_symbols", &[(0, "Default"), (1, "Global"), (2, "Local")]),
    Row::Group("Symbol Field Automatic Placement"),
    Row::Check("Automatically place symbol fields", "autoplace_fields.enable"),
    Row::Check("Allow field autoplace to change justification", "autoplace_fields.allow_rejustify"),
    Row::Check("Always align autoplaced fields to the 50 mil grid", "autoplace_fields.align_to_grid"),
    Row::Group("Repeated Items"),
    whole("Horizontal pitch", "drawing.default_repeat_offset_x", "mils"),
    whole("Vertical pitch", "drawing.default_repeat_offset_y", "mils"),
    whole("Label increment", "drawing.repeat_label_increment", ""),
    Row::Group("Symbol Chooser"),
    Row::Check("Show footprint previews in Symbol Chooser", "appearance.footprint_preview"),
    Row::Check("Never show Rescue Symbols tool", "system.never_show_rescue_dialog"),
];

static SYM_DISPLAY: [Row; 13] = [
    Row::Group("Appearance"),
    Row::Check("Show hidden pins", "show_hidden_lib_pins"),
    Row::Check("Show hidden fields", "show_hidden_lib_fields"),
    Row::Check("Show pin electrical type", "show_pin_electrical_type"),
    Row::Check("Show pin alternate mode indicator icons", "show_pin_alt_icons"),
    GAL_GRID_GROUP,
    GAL_GRID_STYLE,
    GAL_GRID_THICKNESS,
    GAL_GRID_SPACING,
    GAL_GRID_SNAP,
    GAL_CURSOR_GROUP,
    GAL_CURSOR_STYLE,
    GAL_CURSOR_ALWAYS,
];

pub const THEME_FILES: &str = "_theme_files";

static SYM_COLORS: [Row; 2] = [
    Row::Check("Use schematic editor color theme", "use_eeschema_color_settings"),
    Row::Name("Use theme", "appearance.color_theme", &[("_builtin_default", "KiCad Default"), ("_builtin_classic", "KiCad Classic"), (THEME_FILES, "")]),
];

static SYM_EDITING: [Row; 11] = [
    Row::Group("Defaults for New Objects"),
    whole("Default line width", "defaults.line_width", "mils"),
    whole("Default text size", "defaults.text_size", "mils"),
    whole("Default pin length", "defaults.pin_length", "mils"),
    whole("Default pin name size", "defaults.pin_name_size", "mils"),
    whole("Default pin number size", "defaults.pin_num_size", "mils"),
    Row::Group("Repeated Items"),
    whole("Pin pitch", "repeat.pin_step", "mils"),
    whole("Label increment", "repeat.label_delta", ""),
    Row::Group("Editing"),
    Row::Check("Drag pins along with edges of rectangle", "drag_pins_along_with_edges"),
];

static PCB_DISPLAY: [Row; 26] = [
    Row::Group("Pads and Vias"),
    Row::Check("Use legacy colors for through vias", "pcb_display.pad_use_via_color_for_normal_th_padstacks"),
    Row::Check("Show pad numbers", "pcb_display.pad_numbers"),
    Row::Group("Clearance Outlines"),
    Row::Pick(
        "Tracks",
        "pcb_display.track_clearance_mode",
        &[(0, "Do not show clearances"), (1, "Show when routing"), (2, "Show when routing w/ via clearance at end"), (3, "Show when routing and editing"), (4, "Show always")],
    ),
    Row::Check("Show pad clearance", "pcb_display.pad_clearance"),
    Row::Group("Annotations"),
    Row::Pick("Net names", "pcb_display.net_names_mode", &[(0, "Do not show"), (1, "Show on pads"), (2, "Show on tracks"), (3, "Show on pads & tracks")]),
    Row::Group("Selection & Highlighting"),
    Row::Check("Show all fields when parent footprint is selected", "pcb_display.force_show_fields_when_fp_selected"),
    Row::Group("Cross-probing"),
    Row::Check("Select/highlight objects corresponding to schematic selection", "cross_probing.on_selection"),
    Row::Check("Center view on cross-probed items", "cross_probing.center_on_items"),
    Row::Check("Zoom to fit cross-probed items", "cross_probing.zoom_to_fit"),
    Row::Check("Highlight cross-probed nets", "cross_probing.auto_highlight"),
    Row::Check("Flash cross-probed selection", "cross_probing.flash_selection"),
    Row::Group("3D View"),
    Row::Check("Refresh 3D view automatically", "pcb_display.live_3d_refresh"),
    GAL_GRID_GROUP,
    GAL_GRID_STYLE,
    GAL_GRID_THICKNESS,
    GAL_GRID_SPACING,
    GAL_GRID_SNAP,
    GAL_CURSOR_GROUP,
    GAL_CURSOR_STYLE,
    GAL_CURSOR_ALWAYS,
];

static FP_DISPLAY: [Row; 8] = [
    GAL_GRID_GROUP,
    GAL_GRID_STYLE,
    GAL_GRID_THICKNESS,
    GAL_GRID_SPACING,
    GAL_GRID_SNAP,
    GAL_CURSOR_GROUP,
    GAL_CURSOR_STYLE,
    GAL_CURSOR_ALWAYS,
];

static FP_EDITING: [Row; 5] = [
    Row::Group("Editing Options"),
    Row::Flag("Constrain actions to H, V, 45 degrees", "editing.fp_angle_snap_mode", 1),
    real("Step for rotate commands", "editing.rotation_angle", "deg", 0.1),
    Row::Flag("Snap to pads", "editing.magnetic_pads", 2),
    Row::Check("Snap to graphics", "editing.magnetic_graphics"),
];

static FP_ORIGIN: [Row; 4] = [
    Row::Note("Coordinates use the PCB Editor’s display origin. These axes apply only to footprints."),
    Row::Group("Axes"),
    Row::Check("X axis increases left", "origin_invert_x_axis"),
    Row::Check("Y axis increases up", "origin_invert_y_axis"),
];

static FP_GRIDS: [Row; 13] = [
    Row::Group("Grids"),
    Row::GridList,
    Row::Grid("Current grid", super::grid_list::CURRENT),
    Row::Group("Fast Grid Switching"),
    Row::Grid("Grid 1", "window.grid.fast_grid_1"),
    Row::Grid("Grid 2", "window.grid.fast_grid_2"),
    Row::Group("Grid Overrides"),
    Row::Check("Override the grid of footprints and pads", "window.grid.override_connected"),
    Row::Grid("Footprints and pads", "window.grid.override_connected_idx"),
    Row::Check("Override the grid of text", "window.grid.override_text"),
    Row::Grid("Text", "window.grid.override_text_idx"),
    Row::Check("Override the grid of graphics", "window.grid.override_graphics"),
    Row::Grid("Graphics", "window.grid.override_graphics_idx"),
];

static PCB_COLORS: [Row; 1] = [Row::LayerColors];
static SCH_COLORS: [Row; 1] = [Row::SchematicColors];
static GERBER_THEME: [Row; 1] = [Row::GerberColors];
static EDITOR_THEME: [Row; 1] = [Row::FootprintColors];

static HOTKEYS: [Row; 1] = [Row::Hotkeys];

static DS_COLORS: [Row; 1] = [Row::SheetColors];

static PCB_ORIGIN: [Row; 6] = [
    Row::Group("Display Origin"),
    Row::Note("Choose where displayed coordinates start. Board items stay in place."),
    Row::Pick("Origin", "pcb_display.origin_mode", &[(0, "Page origin"), (1, "Drill/place file origin"), (2, "Grid origin")]),
    Row::Group("Axes"),
    Row::Check("X axis increases left", "pcb_display.origin_invert_x_axis"),
    Row::Check("Y axis increases up", "pcb_display.origin_invert_y_axis"),
];

const SIM_VERTICAL: Options = &[(0, "No action"), (1, "Left → right"), (2, "Right → left"), (3, "Up ↕ down"), (4, "Both axes"), (5, "Horizontal"), (6, "Vertical")];

const SIM_HORIZONTAL: Options = &[(0, "No action"), (1, "Left → right"), (5, "Horizontal")];

const SIM_MOUSE_DEFAULTS: &[(&str, i64)] = &[
    ("simulator.mouse_wheel_actions.vertical_unmodified", 4),
    ("simulator.mouse_wheel_actions.vertical_with_ctrl", 1),
    ("simulator.mouse_wheel_actions.vertical_with_shift", 3),
    ("simulator.mouse_wheel_actions.vertical_with_alt", 0),
    ("simulator.mouse_wheel_actions.horizontal", 0),
];

const SIM_TRACKPAD_DEFAULTS: &[(&str, i64)] = &[
    ("simulator.mouse_wheel_actions.vertical_unmodified", 3),
    ("simulator.mouse_wheel_actions.vertical_with_ctrl", 4),
    ("simulator.mouse_wheel_actions.vertical_with_shift", 1),
    ("simulator.mouse_wheel_actions.vertical_with_alt", 0),
    ("simulator.mouse_wheel_actions.horizontal", 1),
];

static SIMULATOR: [Row; 2] = [
    Row::Check("Use a white background for plots", "simulator.white_background"),
    Row::Note("Change simulator pan and zoom gestures in Mouse and Touchpad."),
];

pub(super) static SIM_GESTURES: [Row; 9] = [
    Row::Group("Simulator · Vertical scroll"),
    Row::Pick("No modifier", "simulator.mouse_wheel_actions.vertical_unmodified", SIM_VERTICAL),
    Row::Pick(mod_name(), "simulator.mouse_wheel_actions.vertical_with_ctrl", SIM_VERTICAL),
    Row::Pick("Shift", "simulator.mouse_wheel_actions.vertical_with_shift", SIM_VERTICAL),
    Row::Pick(alt_name(), "simulator.mouse_wheel_actions.vertical_with_alt", SIM_VERTICAL),
    Row::Group("Simulator · Horizontal scroll"),
    Row::Pick("Any", "simulator.mouse_wheel_actions.horizontal", SIM_HORIZONTAL),
    Row::Preset("Reset simulator for mouse", SIM_MOUSE_DEFAULTS),
    Row::Preset("Reset simulator for trackpad", SIM_TRACKPAD_DEFAULTS),
];

static PCB_GRIDS: [Row; 17] = [
    Row::Group("Grids"),
    Row::GridList,
    Row::Grid("Current grid", super::grid_list::CURRENT),
    Row::Group("Fast Grid Switching"),
    Row::Grid("Grid 1", "window.grid.fast_grid_1"),
    Row::Grid("Grid 2", "window.grid.fast_grid_2"),
    Row::Group("Grid Overrides"),
    Row::Check("Override the grid of footprints and pads", "window.grid.override_connected"),
    Row::Grid("Footprints and pads", "window.grid.override_connected_idx"),
    Row::Check("Override the grid of tracks", "window.grid.override_wires"),
    Row::Grid("Tracks", "window.grid.override_wires_idx"),
    Row::Check("Override the grid of vias", "window.grid.override_vias"),
    Row::Grid("Vias", "window.grid.override_vias_idx"),
    Row::Check("Override the grid of text", "window.grid.override_text"),
    Row::Grid("Text", "window.grid.override_text_idx"),
    Row::Check("Override the grid of graphics", "window.grid.override_graphics"),
    Row::Grid("Graphics", "window.grid.override_graphics_idx"),
];

static SCH_GRIDS: [Row; 15] = [
    Row::Group("Grids"),
    Row::GridList,
    Row::Grid("Current grid", super::grid_list::CURRENT),
    Row::Group("Fast Grid Switching"),
    Row::Grid("Grid 1", "window.grid.fast_grid_1"),
    Row::Grid("Grid 2", "window.grid.fast_grid_2"),
    Row::Group("Grid Overrides"),
    Row::Check("Override the grid of connected items", "window.grid.override_connected"),
    Row::Grid("Connected items", "window.grid.override_connected_idx"),
    Row::Check("Override the grid of wires", "window.grid.override_wires"),
    Row::Grid("Wires", "window.grid.override_wires_idx"),
    Row::Check("Override the grid of text", "window.grid.override_text"),
    Row::Grid("Text", "window.grid.override_text_idx"),
    Row::Check("Override the grid of graphics", "window.grid.override_graphics"),
    Row::Grid("Graphics", "window.grid.override_graphics_idx"),
];

static GERBVIEW_GRIDS: [Row; 6] = [
    Row::Group("Grids"),
    Row::GridList,
    Row::Grid("Current grid", super::grid_list::CURRENT),
    Row::Group("Fast Grid Switching"),
    Row::Grid("Grid 1", "window.grid.fast_grid_1"),
    Row::Grid("Grid 2", "window.grid.fast_grid_2"),
];

static DS_GRIDS: [Row; 11] = [
    Row::Group("Grids"),
    Row::GridList,
    Row::Grid("Current grid", super::grid_list::CURRENT),
    Row::Group("Fast Grid Switching"),
    Row::Grid("Grid 1", "window.grid.fast_grid_1"),
    Row::Grid("Grid 2", "window.grid.fast_grid_2"),
    Row::Group("Grid Overrides"),
    Row::Check("Override the grid of text", "window.grid.override_text"),
    Row::Grid("Text", "window.grid.override_text_idx"),
    Row::Check("Override the grid of graphics", "window.grid.override_graphics"),
    Row::Grid("Graphics", "window.grid.override_graphics_idx"),
];

static PLUGINS: [Row; 9] = [
    Row::Group("KiCad API"),
    Row::Note("The KiCad API lets plugins and other software on this computer connect to Kelvin."),
    Row::Check("Enable KiCad API", "api.enable_server"),
    Row::ApiStatus,
    Row::Group("Python Interpreter"),
    Row::Text("Path to Python interpreter", "api.interpreter_path"),
    Row::Button("Browse…", Maintenance::BrowsePython),
    Row::Button("Detect Automatically", Maintenance::DetectPython),
    Row::PythonStatus,
];

static VIEWER3D_GENERAL: [Row; 10] = [
    Row::Group("Render Options"),
    Row::Check("Clip silkscreen at via annuli", "render.clip_silk_on_via_annulus"),
    Row::Check("Clip silkscreen at solder mask edges", "render.subtract_mask_from_silk"),
    Row::Check("Show filled areas in zones", "render.show_zones"),
    Row::Check("Use bare copper color for unplated copper (slow)", "render.plated_and_bare_copper"),
    Row::Pick("Material properties", "render.material_mode", &[(0, "Realistic"), (1, "Solid colors"), (2, "CAD colors")]),
    Row::Group("Camera Options"),
    ranged_real("Rotation increment", "camera.rotation_increment", "deg", 0.0, 359.0),
    Row::Check("Redraw while moving", "camera.animation_enabled"),
    ranged_whole("Redraw speed", "camera.moving_speed_multiplier", "\u{d7}", 1.0, 5.0),
];

static VIEWER3D_OPENGL: [Row; 11] = [
    Row::Group("Rendering Options"),
    Row::Check("Show model bounding boxes", "render.opengl_show_model_bbox"),
    Row::Check("Show copper and tech layers thickness (slow)", "render.opengl_copper_thickness"),
    Row::Check("Highlight items on rollover", "render.opengl_highlight_on_rollover"),
    Row::Pick("Anti-aliasing", "render.opengl_AA_mode", &[(0, "Disabled"), (1, "2x"), (2, "4x"), (3, "8x")]),
    Row::Swatch("Selection color", "render.opengl_selection_color", [0.0, 1.0, 0.0, 1.0]),
    Row::Group("While Moving"),
    Row::Check("Disable anti-aliasing", "render.opengl_AA_disableOnMove"),
    Row::Check("Disable thickness", "render.opengl_thickness_disableOnMove"),
    Row::Check("Disable uVia holes", "render.opengl_vias_disableOnMove"),
    Row::Check("Disable all plated holes", "render.opengl_holes_disableOnMove"),
];

const GREY: [f64; 4] = [0.5, 0.5, 0.5, 1.0];

static VIEWER3D_RAYTRACING: [Row; 45] = [
    Row::Group("Rendering Options"),
    Row::Check("Procedural textures (slow)", "render.raytrace_procedural_textures"),
    Row::Check("Add floor (slow)", "render.raytrace_backfloor"),
    Row::Check("Anti-aliasing (slow)", "render.raytrace_anti_aliasing"),
    Row::Check("Screen space ambient occlusions and global illumination reflections (slow)", "render.raytrace_post_processing"),
    Row::Group("Shadows, Reflections, Refractions"),
    Row::Check("Shadows", "render.raytrace_shadows"),
    ranged_whole("Shadows: number of samples", "render.raytrace_nrsamples_shadows", "", 1.0, 64.0),
    real("Shadows: spread factor", "render.raytrace_spread_shadows", "%", 100.0),
    Row::Check("Reflections", "render.raytrace_reflections"),
    ranged_whole("Reflections: number of samples", "render.raytrace_nrsamples_reflections", "", 1.0, 32.0),
    real("Reflections: spread factor", "render.raytrace_spread_reflections", "%", 100.0),
    ranged_whole("Reflections: recursion level", "render.raytrace_recursivelevel_reflections", "", 1.0, 5.0),
    Row::Check("Refractions", "render.raytrace_refractions"),
    ranged_whole("Refractions: number of samples", "render.raytrace_nrsamples_refractions", "", 1.0, 5.0),
    real("Refractions: spread factor", "render.raytrace_spread_refractions", "%", 100.0),
    ranged_whole("Refractions: recursion level", "render.raytrace_recursivelevel_refractions", "", 1.0, 7.0),
    Row::Group("Lights Configuration"),
    Row::Swatch("Ambient camera light", "render.raytrace_lightColorCamera", GREY),
    Row::Swatch("Top light", "render.raytrace_lightColorTop", GREY),
    Row::Swatch("Bottom light", "render.raytrace_lightColorBottom", GREY),
    Row::Swatch("Light 1", "render.raytrace_lightColor.0", GREY),
    whole("Light 1 elevation", "render.raytrace_lightElevation.0", "deg"),
    whole("Light 1 azimuth", "render.raytrace_lightAzimuth.0", "deg"),
    Row::Swatch("Light 2", "render.raytrace_lightColor.1", GREY),
    whole("Light 2 elevation", "render.raytrace_lightElevation.1", "deg"),
    whole("Light 2 azimuth", "render.raytrace_lightAzimuth.1", "deg"),
    Row::Swatch("Light 3", "render.raytrace_lightColor.2", GREY),
    whole("Light 3 elevation", "render.raytrace_lightElevation.2", "deg"),
    whole("Light 3 azimuth", "render.raytrace_lightAzimuth.2", "deg"),
    Row::Swatch("Light 4", "render.raytrace_lightColor.3", GREY),
    whole("Light 4 elevation", "render.raytrace_lightElevation.3", "deg"),
    whole("Light 4 azimuth", "render.raytrace_lightAzimuth.3", "deg"),
    Row::Swatch("Light 5", "render.raytrace_lightColor.4", GREY),
    whole("Light 5 elevation", "render.raytrace_lightElevation.4", "deg"),
    whole("Light 5 azimuth", "render.raytrace_lightAzimuth.4", "deg"),
    Row::Swatch("Light 6", "render.raytrace_lightColor.5", GREY),
    whole("Light 6 elevation", "render.raytrace_lightElevation.5", "deg"),
    whole("Light 6 azimuth", "render.raytrace_lightAzimuth.5", "deg"),
    Row::Swatch("Light 7", "render.raytrace_lightColor.6", GREY),
    whole("Light 7 elevation", "render.raytrace_lightElevation.6", "deg"),
    whole("Light 7 azimuth", "render.raytrace_lightAzimuth.6", "deg"),
    Row::Swatch("Light 8", "render.raytrace_lightColor.7", GREY),
    whole("Light 8 elevation", "render.raytrace_lightElevation.7", "deg"),
    whole("Light 8 azimuth", "render.raytrace_lightAzimuth.7", "deg"),
];

const DIGITS: Options = &[(2, "2"), (3, "3"), (4, "4"), (5, "5"), (6, "6")];

static GERBVIEW_EXCELLON: [Row; 8] = [
    Row::Group("File Format"),
    Row::Pick("File units", "excellon_defaults.unit_mm", &[(0, "Inches"), (1, "mm")]),
    Row::Pick("Zero format", "excellon_defaults.lz_format", &[(0, "No leading zeros (TZ format)"), (1, "No trailing zeros (LZ format)")]),
    Row::Group("Coordinates Format"),
    Row::Pick("Format for mm, integer digits", "excellon_defaults.mm_integer_len", DIGITS),
    Row::Pick("Format for mm, mantissa digits", "excellon_defaults.mm_mantissa_len", DIGITS),
    Row::Pick("Format for inches, integer digits", "excellon_defaults.inch_integer_len", DIGITS),
    Row::Pick("Format for inches, mantissa digits", "excellon_defaults.inch_mantissa_len", DIGITS),
];

static GERBVIEW_DISPLAY: [Row; 16] = [
    Row::Group("Display Options"),
    Row::Check("Show D codes", "appearance.show_dcodes"),
    Row::Check("Show page limits", "appearance.show_page_limit"),
    Row::Sketch("Sketch flashed items", 0),
    Row::Sketch("Sketch lines", 1),
    Row::Sketch("Sketch polygons", 2),
    ranged_real("Forced opacity", "appearance.mode_opacity_value", "", 0.0, 1.0),
    Row::Name("Page size", "appearance.page_type", &[("GERBER", "Full size"), ("A4", "A4"), ("A3", "A3"), ("A2", "A2"), ("A", "A"), ("B", "B"), ("C", "C")]),
    GAL_GRID_GROUP,
    GAL_GRID_STYLE,
    GAL_GRID_THICKNESS,
    GAL_GRID_SPACING,
    GAL_GRID_SNAP,
    GAL_CURSOR_GROUP,
    GAL_CURSOR_STYLE,
    GAL_CURSOR_ALWAYS,
];

const UPDATES_NOTE: &str = "Kelvin checks for updates to the app itself. With automatic install on, it downloads a new version in the background and installs it when you restart.";

static PACKAGES: [Row; 17] = [
    Row::Group("Updates"),
    Row::KelvinUpdates,
    Row::KelvinInstall,
    Row::Note(UPDATES_NOTE),
    Row::Group("Usage data"),
    Row::KelvinUsage,
    Row::Note("Daily totals, how long you have used Kelvin and how well agents do. With this off, Kelvin still sends one anonymous count a day that says a copy is in use."),
    Row::KelvinImprove,
    Row::Note("Shares only how fast Kelvin runs, what fails and how setup went. Never your designs, file names or prompts."),
    Row::Group("Plugin and Content Manager"),
    Row::Check("Check for package updates on startup", "pcm.check_for_updates"),
    Row::Note("Package updates cover installed content from the Plugin and Content Manager."),
    Row::Group("Library Package Handling"),
    Row::Check("Automatically add installed libraries to global library table", "pcm.lib_auto_add"),
    Row::Check("Automatically remove uninstalled libraries", "pcm.lib_auto_remove"),
    Row::Text("Library nickname prefix", "pcm.lib_prefix"),
    Row::Note("Kelvin adds this prefix to installed library nicknames. For example, PCM_ turns MyLib into PCM_MyLib."),
];

static MAINTENANCE: [Row; 7] = [
    ranged_whole("3D cache file duration (0 turns the clearing off)", "system.clear_3d_cache_interval", "days", 0.0, 120.0),
    Row::KelvinModelCache,
    Row::Group("Reset"),
    Row::Button("Clear \"Open Recent\" History", Maintenance::ClearFileHistory),
    Row::Button("Reset \"Don't Show Again\" Dialogs", Maintenance::ClearDontShowAgain),
    Row::Button("Reset All Dialogs to Defaults", Maintenance::ClearDialogState),
    Row::Button("Reset All Program Settings to Defaults", Maintenance::ResetAll),
];

pub(super) const FP_LAYERS: Names = &[
    ("F.SilkS", "F.Silkscreen"),
    ("B.SilkS", "B.Silkscreen"),
    ("F.Fab", "F.Fab"),
    ("B.Fab", "B.Fab"),
    ("F.CrtYd", "F.Courtyard"),
    ("B.CrtYd", "B.Courtyard"),
    ("F.Cu", "F.Cu"),
    ("B.Cu", "B.Cu"),
    ("F.Adhes", "F.Adhesive"),
    ("B.Adhes", "B.Adhesive"),
    ("F.Paste", "F.Paste"),
    ("B.Paste", "B.Paste"),
    ("F.Mask", "F.Mask"),
    ("B.Mask", "B.Mask"),
    ("Dwgs.User", "User.Drawings"),
    ("Cmts.User", "User.Comments"),
    ("Eco1.User", "User.Eco1"),
    ("Eco2.User", "User.Eco2"),
];

const fn fp_line(label: &'static str, path: &'static str) -> Row {
    ranged_real(label, path, "mm", 0.000001, 100.0)
}

const fn fp_size(label: &'static str, path: &'static str) -> Row {
    ranged_real(label, path, "mm", 0.001, 250.0)
}

const fn fp_thickness(label: &'static str, path: &'static str) -> Row {
    ranged_real(label, path, "mm", 0.000001, 250.0)
}

static FP_LAYER_NAMES: [Row; 1] = [Row::LayerNames];

static FP_GRAPHICS_DEFAULTS: &[Row] = &[
    Row::Group("Default Properties for New Graphic Items"),
    Row::Group("Silk Layers"),
    fp_line("Line thickness", "design_settings.silk_line_width"),
    fp_size("Text width", "design_settings.silk_text_size_h"),
    fp_size("Text height", "design_settings.silk_text_size_v"),
    fp_thickness("Text thickness", "design_settings.silk_text_thickness"),
    Row::Check("Italic", "design_settings.silk_text_italic"),
    Row::Group("Copper Layers"),
    fp_line("Line thickness", "design_settings.copper_line_width"),
    fp_size("Text width", "design_settings.copper_text_size_h"),
    fp_size("Text height", "design_settings.copper_text_size_v"),
    fp_thickness("Text thickness", "design_settings.copper_text_thickness"),
    Row::Check("Italic", "design_settings.copper_text_italic"),
    Row::Group("Edge Cuts"),
    fp_line("Line thickness", "design_settings.edge_line_width"),
    Row::Group("Courtyards"),
    fp_line("Line thickness", "design_settings.courtyard_line_width"),
    Row::Group("Fab Layers"),
    fp_line("Line thickness", "design_settings.fab_line_width"),
    fp_size("Text width", "design_settings.fab_text_size_h"),
    fp_size("Text height", "design_settings.fab_text_size_v"),
    fp_thickness("Text thickness", "design_settings.fab_text_thickness"),
    Row::Check("Italic", "design_settings.fab_text_italic"),
    Row::Group("Other Layers"),
    fp_line("Line thickness", "design_settings.others_line_width"),
    fp_size("Text width", "design_settings.others_text_size_h"),
    fp_size("Text height", "design_settings.others_text_size_v"),
    fp_thickness("Text thickness", "design_settings.others_text_thickness"),
    Row::Check("Italic", "design_settings.others_text_italic"),
    Row::Group("Default Properties for New Dimension Objects"),
    Row::Pick("Units", "design_settings.dimensions.units", &[(0, "Inches"), (1, "Mils"), (2, "Millimeters"), (3, "Automatic")]),
    Row::Pick("Units format", "design_settings.dimensions.units_format", &[(0, "1234"), (1, "1234 mm"), (2, "1234 (mm)")]),
    Row::Pick("Precision", "design_settings.dimensions.precision", &[(0, "0"), (1, "0.0"), (2, "0.00"), (3, "0.000"), (4, "0.0000"), (5, "0.00000")]),
    Row::Check("Suppress trailing zeroes", "design_settings.dimensions.suppress_zeroes"),
    Row::Pick("Text position", "design_settings.dimensions.text_position", &[(0, "Outside"), (1, "Inline")]),
    Row::Check("Keep text aligned", "design_settings.dimensions.keep_text_aligned"),
    Row::Number { label: "Arrow length", path: "design_settings.dimensions.arrow_length", unit: "mm", scale: 1e-6, whole: false, range: None },
    Row::Number { label: "Extension line offset", path: "design_settings.dimensions.extension_offset", unit: "mm", scale: 1e-6, whole: false, range: None },
];

static FP_FIELD_DEFAULTS: &[Row] = &[
    Row::Group("Default Field Properties for New Footprints"),
    Row::Note("REF** marks an unassigned reference. After annotation, a resistor might be R12."),
    Row::Text("Reference designator", "design_settings.default_footprint_text_items.0.0"),
    Row::Check("Show reference designator", "design_settings.default_footprint_text_items.0.1"),
    Row::Name("Reference designator layer", "design_settings.default_footprint_text_items.0.2", FP_LAYERS),
    Row::Text("Value", "design_settings.default_footprint_text_items.1.0"),
    Row::Check("Show value", "design_settings.default_footprint_text_items.1.1"),
    Row::Name("Value layer", "design_settings.default_footprint_text_items.1.2", FP_LAYERS),
    Row::Group("Default Text Items for New Footprints"),
    Row::TextItems,
];

const fn toolbar_rows(editor: ToolbarEditor) -> [Row; 2] {
    [Row::Check("Customize toolbars", "appearance.custom_toolbars"), Row::Toolbars(editor)]
}

static TB_BOARD: [Row; 2] = toolbar_rows(ToolbarEditor::Board);
static TB_FOOTPRINT: [Row; 2] = toolbar_rows(ToolbarEditor::Footprint);
static TB_SCHEMATIC: [Row; 2] = toolbar_rows(ToolbarEditor::Schematic);
static TB_GERBER: [Row; 2] = toolbar_rows(ToolbarEditor::Gerber);
static TB_3D: [Row; 2] = toolbar_rows(ToolbarEditor::Viewer3d);
static TB_SYMBOL: [Row; 2] = toolbar_rows(ToolbarEditor::SymbolEditor);
static TB_SHEET: [Row; 2] = toolbar_rows(ToolbarEditor::DrawingSheetEditor);
static SCH_FIELD_NAMES: [Row; 1] = [Row::FieldNames];
static SCH_DATA_SOURCES: [Row; 1] = [Row::DataSources];

static FIRST_RUN: [Row; 6] = [
    Row::PointerHints,
    Row::Button("Show the first run screen", Maintenance::FirstRun),
    Row::Button("Bring in KiCad settings again", Maintenance::Again),
    Row::Button("Remove what was brought over", Maintenance::RemoveImport),
    Row::Button("Save my setup report…", Maintenance::SaveReport),
    Row::Note("The report is saved on this computer. Kelvin does not send it."),
];

pub static PAGES: [Page; 52] = [
    Page { group: "Common", title: "Common", file: File::Common, rows: &COMMON },
    Page { group: "Common", title: "Mouse and Touchpad", file: File::Common, rows: &MOUSE },
    Page { group: "Common", title: "Spacemouse", file: File::Common, rows: &SPACEMOUSE },
    Page { group: "Symbol Editor", title: "Display Options", file: File::SymbolEditor, rows: &SYM_DISPLAY },
    Page { group: "Symbol Editor", title: "Editing Options", file: File::SymbolEditor, rows: &SYM_EDITING },
    Page { group: "Symbol Editor", title: "Grids", file: File::SymbolEditor, rows: &SCH_GRIDS },
    Page { group: "Schematic Editor", title: "Display Options", file: File::Eeschema, rows: &SCH_DISPLAY },
    Page { group: "Schematic Editor", title: "Editing Options", file: File::Eeschema, rows: &SCH_EDITING },
    Page { group: "Schematic Editor", title: "Simulator", file: File::Eeschema, rows: &SIMULATOR },
    Page { group: "Schematic Editor", title: "Grids", file: File::Eeschema, rows: &SCH_GRIDS },
    Page { group: "PCB Editor", title: "Editing Options", file: File::Pcbnew, rows: &PCB_EDITING },
    Page { group: "PCB Editor", title: "Display Options", file: File::Pcbnew, rows: &PCB_DISPLAY },
    Page { group: "PCB Editor", title: "Origin & Axes", file: File::Pcbnew, rows: &PCB_ORIGIN },
    Page { group: "PCB Editor", title: "Grids", file: File::Pcbnew, rows: &PCB_GRIDS },
    Page { group: "3D Viewer", title: "General", file: File::Viewer3d, rows: &VIEWER3D_GENERAL },
    Page { group: "3D Viewer", title: "Realtime Renderer", file: File::Viewer3d, rows: &VIEWER3D_OPENGL },
    Page { group: "3D Viewer", title: "Raytracing Renderer", file: File::Viewer3d, rows: &VIEWER3D_RAYTRACING },
    Page { group: "Plugins", title: "KiCad API", file: File::Common, rows: &PLUGINS },
    Page { group: "Gerber Viewer", title: "Excellon Settings", file: File::Gerbview, rows: &GERBVIEW_EXCELLON },
    Page { group: "Gerber Viewer", title: "Display Options", file: File::Gerbview, rows: &GERBVIEW_DISPLAY },
    Page { group: "Gerber Viewer", title: "Grids", file: File::Gerbview, rows: &GERBVIEW_GRIDS },
    Page { group: "Footprint Editor", title: "Display Options", file: File::FootprintEditor, rows: &FP_DISPLAY },
    Page { group: "Footprint Editor", title: "Editing Options", file: File::FootprintEditor, rows: &FP_EDITING },
    Page { group: "Footprint Editor", title: "Origin & Axes", file: File::FootprintEditor, rows: &FP_ORIGIN },
    Page { group: "Footprint Editor", title: "Grids", file: File::FootprintEditor, rows: &FP_GRIDS },
    Page { group: "Footprint Editor", title: "Graphics Defaults", file: File::FootprintEditor, rows: FP_GRAPHICS_DEFAULTS },
    Page { group: "Footprint Editor", title: "User Layer Names", file: File::FootprintEditor, rows: &FP_LAYER_NAMES },
    Page { group: "Drawing Sheet Editor", title: "Display Options", file: File::DrawingSheetEditor, rows: &FP_DISPLAY },
    Page { group: "Drawing Sheet Editor", title: "Grids", file: File::DrawingSheetEditor, rows: &DS_GRIDS },
    Page { group: "Colors", title: "Drawing Sheet Editor", file: File::DrawingSheetEditor, rows: &DS_COLORS },
    Page { group: "Program", title: "Packages and Updates", file: File::Kicad, rows: &PACKAGES },
    Page { group: "Program", title: "Maintenance", file: File::Common, rows: &MAINTENANCE },
    Page { group: "Colors", title: "PCB Editor", file: File::Pcbnew, rows: &PCB_COLORS },
    Page { group: "Colors", title: "Symbol Editor", file: File::SymbolEditor, rows: &SYM_COLORS },
    Page { group: "PCB Editor", title: "Action Plugins", file: File::Pcbnew, rows: &PCB_PLUGINS },
    Page { group: "Colors", title: "Schematic Editor", file: File::Eeschema, rows: &SCH_COLORS },
    Page { group: "Colors", title: "Footprint Editor", file: File::FootprintEditor, rows: &EDITOR_THEME },
    Page { group: "Colors", title: "Gerber Viewer", file: File::Gerbview, rows: &GERBER_THEME },
    Page { group: "PCB Editor", title: "Toolbars", file: File::Pcbnew, rows: &TB_BOARD },
    Page { group: "Footprint Editor", title: "Toolbars", file: File::FootprintEditor, rows: &TB_FOOTPRINT },
    Page { group: "Schematic Editor", title: "Toolbars", file: File::Eeschema, rows: &TB_SCHEMATIC },
    Page { group: "Schematic Editor", title: "Field Name Templates", file: File::Eeschema, rows: &SCH_FIELD_NAMES },
    Page { group: "Schematic Editor", title: "Data Sources", file: File::Eeschema, rows: &SCH_DATA_SOURCES },
    Page { group: "Gerber Viewer", title: "Toolbars", file: File::Gerbview, rows: &TB_GERBER },
    Page { group: "3D Viewer", title: "Toolbars", file: File::Viewer3d, rows: &TB_3D },
    Page { group: "Footprint Editor", title: "Footprint Defaults", file: File::FootprintEditor, rows: FP_FIELD_DEFAULTS },
    Page { group: "Common", title: "Hotkeys", file: File::Common, rows: &HOTKEYS },
    Page { group: "Symbol Editor", title: "Toolbars", file: File::SymbolEditor, rows: &TB_SYMBOL },
    Page { group: "Drawing Sheet Editor", title: "Toolbars", file: File::DrawingSheetEditor, rows: &TB_SHEET },
    Page { group: "Common", title: "Version Control", file: File::Common, rows: &VERSION_CONTROL },
    Page { group: "Program", title: "First run", file: File::Common, rows: &FIRST_RUN },
    Page { group: "Common", title: crate::connect_agents::TITLE, file: File::Common, rows: &[] },
];

pub(crate) fn hidden(row: &Row) -> bool {
    matches!(row, Row::KelvinUpdates | Row::KelvinInstall) && kelvin_engine::flatpak::running()
}

pub(crate) fn note(text: &'static str) -> &'static str {
    if text == UPDATES_NOTE && kelvin_engine::flatpak::running() { "Flatpak updates Kelvin. Run flatpak update, or use your software center." } else { text }
}

pub fn page_index(title: &str) -> usize {
    PAGES.iter().position(|page| page.title == title).unwrap_or_else(|| panic!("no page {title}"))
}

impl Row {
    pub fn label(&self) -> Option<&'static str> {
        match self {
            Row::Group(_) | Row::Note(_) | Row::LayerColors | Row::SchematicColors | Row::GerberColors | Row::FootprintColors | Row::SheetColors | Row::GridList | Row::LayerNames | Row::PythonStatus | Row::ApiStatus | Row::ActionPlugins | Row::Toolbars(_) | Row::DataSources | Row::FieldNames | Row::Hotkeys => None,
            Row::WorkLike => Some("Work like KiCad / Work like Kelvin"),
            Row::Adapter => Some("Graphics adapter"),
            Row::Appearance => Some("Appearance"),
            Row::PointerHints => Some("Show hints beside the pointer"),
            Row::KelvinUpdates => Some("Check for Kelvin updates"),
            Row::KelvinInstall => Some("Install Kelvin updates automatically"),
            Row::KelvinUsage => Some("Share anonymous usage data"),
            Row::KelvinImprove => Some("Help improve Kelvin"),
            Row::KelvinModelCache => Some("Downloaded 3D models"),
            Row::MoveKeepsWires => Some(super::wires::LABEL),
            Row::TextItems => Some("Default text items for new footprints"),
            Row::Preset(label, _) | Row::Button(label, _) => Some(label),
            Row::Check(label, _) | Row::Sketch(label, _) | Row::Inverted(label, _) | Row::Flag(label, _, _) | Row::Pick(label, _, _) | Row::Grid(label, _) | Row::Name(label, _, _) | Row::Text(label, _) | Row::Swatch(label, _, _) | Row::Habit(label, _) => Some(label),
            Row::Number { label, .. } => Some(label),
        }
    }
}
