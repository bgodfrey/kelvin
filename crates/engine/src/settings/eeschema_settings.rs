// Port of KiCad 10.0.8 eeschema/eeschema_settings.cpp.

use std::collections::BTreeMap;
use serde_json::Value;
use crate::settings_struct;
use super::color4d::Color4d;
use super::params::{Lambda, Param, ParamEnum, Point, Prefixed, Size};
use super::app_settings::{AppSettingsBase, WindowSettings};
use crate::project::json;
use super::app_settings::{migrate_fix_lib_tree_column_width, migrate_lib_tree_width};
use super::json_settings::{JsonSettings, SettingsLoc};

settings_struct! {
    pub struct EeschemaSettings {
        group base: AppSettingsBase = AppSettingsBase::new("eeschema"),
        group simulator_window: Prefixed<WindowSettings> = Prefixed::new("simulator.window", WindowSettings::new("eeschema", 500, 400)),
        group lib_view_window: Prefixed<WindowSettings> = Prefixed::new("lib_view.window", WindowSettings::new("eeschema", 500, 400)),
        param appearance_footprint_preview: bool = Param::new("appearance.footprint_preview", true),
        param appearance_print_sheet_reference: bool = Param::new("appearance.print_sheet_reference", true),
        param appearance_default_font: String = Param::text("appearance.default_font", "KiCad Font"),
        param appearance_show_hidden_pins: bool = Param::new("appearance.show_hidden_pins", false),
        param appearance_show_hidden_fields: bool = Param::new("appearance.show_hidden_fields", false),
        param appearance_show_directive_labels: bool = Param::new("appearance.show_directive_labels", true),
        param appearance_show_erc_warnings: bool = Param::new("appearance.show_erc_warnings", true),
        param appearance_show_erc_errors: bool = Param::new("appearance.show_erc_errors", true),
        param appearance_show_erc_exclusions: bool = Param::new("appearance.show_erc_exclusions", false),
        param appearance_mark_sim_exclusions: bool = Param::new("appearance.mark_sim_exclusions", true),
        param appearance_show_op_voltages: bool = Param::new("appearance.show_op_voltages", true),
        param appearance_show_op_currents: bool = Param::new("appearance.show_op_currents", true),
        param appearance_show_pin_alt_icons: bool = Param::new("appearance.show_pin_alt_icons", true),
        param appearance_show_illegal_symbol_lib_dialog: bool = Param::new("appearance.show_illegal_symbol_lib_dialog", true),
        param appearance_show_page_limits: bool = Param::new("appearance.show_page_limits", true),
        param appearance_show_sexpr_file_convert_warning: bool = Param::new("appearance.show_sexpr_file_convert_warning", true),
        param appearance_show_sheet_filename_case_sensitivity_dialog: bool = Param::new("appearance.show_sheet_filename_case_sensitivity_dialog", true),
        param aui_show_schematic_hierarchy: bool = Param::new("aui.show_schematic_hierarchy", true),
        param aui_hierarchy_panel_docked_width: i32 = Param::new("aui.hierarchy_panel_docked_width", -1),
        param aui_hierarchy_panel_docked_height: i32 = Param::new("aui.hierarchy_panel_docked_height", -1),
        param aui_hierarchy_panel_float_width: i32 = Param::new("aui.hierarchy_panel_float_width", -1),
        param aui_hierarchy_panel_float_height: i32 = Param::new("aui.hierarchy_panel_float_height", -1),
        param aui_design_blocks_show: bool = Param::new("aui.design_blocks_show", false),
        param aui_design_blocks_panel_docked_width: i32 = Param::new("aui.design_blocks_panel_docked_width", -1),
        param aui_design_blocks_panel_float_width: i32 = Param::new("aui.design_blocks_panel_float_width", -1),
        param aui_design_blocks_panel_float_height: i32 = Param::new("aui.design_blocks_panel_float_height", -1),
        param aui_remote_symbol_show: bool = Param::new("aui.remote_symbol_show", false),
        param aui_remote_symbol_panel_docked_width: i32 = Param::new("aui.remote_symbol_panel_docked_width", -1),
        param aui_remote_symbol_panel_float_width: i32 = Param::new("aui.remote_symbol_panel_float_width", -1),
        param aui_remote_symbol_panel_float_height: i32 = Param::new("aui.remote_symbol_panel_float_height", -1),
        param aui_schematic_hierarchy_float: bool = Param::new("aui.schematic_hierarchy_float", false),
        param aui_search_panel_height: i32 = Param::new("aui.search_panel_height", -1),
        param aui_search_panel_width: i32 = Param::new("aui.search_panel_width", -1),
        param aui_search_panel_dock_direction: i32 = Param::new("aui.search_panel_dock_direction", 3),
        param aui_show_search: bool = Param::new("aui.show_search", false),
        param aui_show_net_nav_panel: bool = Param::new("aui.show_net_nav_panel", false),
        param aui_float_net_nav_panel: bool = Param::new("aui.float_net_nav_panel", false),
        param aui_net_nav_panel_docked_size: Size = Param::new("aui.net_nav_panel_docked_size", Size { width: 120, height: -1 }),
        param aui_net_nav_panel_float_pos: Point = Param::new("aui.net_nav_panel_float_pos", Point { x: 50, y: 200 }),
        param aui_net_nav_panel_float_size: Size = Param::new("aui.net_nav_panel_float_size", Size { width: 200, height: 200 }),
        param aui_net_nav_search_mode_wildcard: bool = Param::new("aui.net_nav_search_mode_wildcard", true),
        param aui_show_properties: bool = Param::new("aui.show_properties", true),
        param aui_properties_panel_width: i32 = Param::new("aui.properties_panel_width", -1),
        param aui_properties_splitter_proportion: f32 = Param::new("aui.properties_splitter_proportion", 0.5f32),
        param autoplace_fields_enable: bool = Param::new("autoplace_fields.enable", true),
        param autoplace_fields_allow_rejustify: bool = Param::new("autoplace_fields.allow_rejustify", true),
        param autoplace_fields_align_to_grid: bool = Param::new("autoplace_fields.align_to_grid", true),
        param remote_symbols_destination_dir: String = Param::text("remote_symbols.destination_dir", "${KIPRJMOD}/RemoteLibrary"),
        param remote_symbols_library_prefix: String = Param::text("remote_symbols.library_prefix", "remote"),
        param remote_symbols_add_to_global_table: bool = Param::new("remote_symbols.add_to_global_table", false),
        param remote_symbols_last_used_provider_id: String = Param::text("remote_symbols.last_used_provider_id", ""),
        param remote_symbols_providers: Vec<Value> = Param::new("remote_symbols.providers", Vec::<Value>::new()),
        param drawing_default_bus_thickness: i32 = Param::new("drawing.default_bus_thickness", 12),
        param drawing_default_junction_size: i32 = Param::new("drawing.default_junction_size", 36),
        param drawing_pin_symbol_size: i32 = Param::new("drawing.pin_symbol_size", 25),
        param drawing_text_offset_ratio: f64 = Param::new("drawing.text_offset_ratio", 0.08),
        param drawing_default_line_thickness: i32 = Param::new("drawing.default_line_thickness", 6),
        param drawing_default_repeat_offset_x: i32 = Param::new("drawing.default_repeat_offset_x", 0),
        param drawing_default_repeat_offset_y: i32 = Param::new("drawing.default_repeat_offset_y", 100),
        param drawing_default_wire_thickness: i32 = Param::new("drawing.default_wire_thickness", 6),
        param drawing_default_text_size: i32 = Param::new("drawing.default_text_size", 50),
        param drawing_field_names: String = Param::text("drawing.field_names", ""),
        param drawing_line_mode: i32 = Param::new("drawing.line_mode", 1),
        param editing_arc_edit_mode: i32 = Param::new("editing.arc_edit_mode", 0),
        param drawing_auto_start_wires: bool = Param::new("drawing.auto_start_wires", true),
        param drawing_repeat_label_increment: i32 = Param::new("drawing.repeat_label_increment", 1),
        param drawing_default_sheet_border_color: Color4d = Param::new("drawing.default_sheet_border_color", Color4d::UNSPECIFIED),
        param drawing_default_sheet_background_color: Color4d = Param::new("drawing.default_sheet_background_color", Color4d::UNSPECIFIED),
        param drawing_new_power_symbols: i32 = ParamEnum::new("drawing.new_power_symbols", 0, 0, 2),
        param drawing_junction_size_choice: i32 = Param::new("drawing.junction_size_choice", 3),
        param drawing_hop_over_size_choice: i32 = Param::new("drawing.hop_over_size_choice", 0),
        param find_replace_search_all_fields: bool = Param::new("find_replace.search_all_fields", false),
        param find_replace_search_all_pins: bool = Param::new("find_replace.search_all_pins", false),
        param find_replace_search_current_sheet_only: bool = Param::new("find_replace.search_current_sheet_only", false),
        param find_replace_replace_references: bool = Param::new("find_replace.replace_references", false),
        param input_drag_is_move: bool = Param::new("input.drag_is_move", false),
        param input_allow_unconstrained_pin_swaps: bool = Param::new("input.allow_unconstrained_pin_swaps", false),
        param input_esc_clears_net_highlight: bool = Param::new("input.esc_clears_net_highlight", true),
        param selection_thickness: i32 = Param::new("selection.thickness", 3),
        param selection_highlight_thickness: i32 = Param::new("selection.highlight_thickness", 2),
        param selection_draw_selected_children: bool = Param::new("selection.draw_selected_children", true),
        param selection_fill_shapes: bool = Param::new("selection.fill_shapes", false),
        param selection_highlight_netclass_colors: bool = Param::new("selection.highlight_netclass_colors", false),
        param selection_highlight_netclass_colors_thickness: i32 = Param::new("selection.highlight_netclass_colors_thickness", 15).limits(0, 50),
        param selection_highlight_netclass_colors_alpha: f64 = Param::new("selection.highlight_netclass_colors_alpha", 0.6).limits(0.0, 1.0),
        param selection_drag_net_collision_width: i32 = Param::new("selection.drag_net_collision_width", 4).limits(1, 50),
        param annotation_automatic: bool = Param::new("annotation.automatic", true),
        param annotation_recursive: bool = Param::new("annotation.recursive", true),
        param annotation_regroup_units: bool = Param::new("annotation.regroup_units", false),
        param annotation_scope: i32 = Param::new("annotation.scope", 0).limits(0, 2),
        param annotation_options: i32 = Param::new("annotation.options", 0).limits(0, 2),
        param annotation_messages_filter: i32 = Param::new("annotation.messages_filter", -1),
        param bom_selected_plugin: String = Param::text("bom.selected_plugin", ""),
        param bom_plugins: Value = Lambda::new("bom.plugins", default_bom_plugins(), Value::clone, bom_plugins_from_json),
        param netlist_plugins: Value = Lambda::new("netlist.plugins", Value::Array(Vec::new()), Value::clone, netlist_plugins_from_json),
        param page_settings_export_paper: bool = Param::new("page_settings.export_paper", false),
        param page_settings_export_revision: bool = Param::new("page_settings.export_revision", false),
        param page_settings_export_date: bool = Param::new("page_settings.export_date", false),
        param page_settings_export_title: bool = Param::new("page_settings.export_title", false),
        param page_settings_export_company: bool = Param::new("page_settings.export_company", false),
        param page_settings_export_comment1: bool = Param::new("page_settings.export_comment1", false),
        param page_settings_export_comment2: bool = Param::new("page_settings.export_comment2", false),
        param page_settings_export_comment3: bool = Param::new("page_settings.export_comment3", false),
        param page_settings_export_comment4: bool = Param::new("page_settings.export_comment4", false),
        param page_settings_export_comment5: bool = Param::new("page_settings.export_comment5", false),
        param page_settings_export_comment6: bool = Param::new("page_settings.export_comment6", false),
        param page_settings_export_comment7: bool = Param::new("page_settings.export_comment7", false),
        param page_settings_export_comment8: bool = Param::new("page_settings.export_comment8", false),
        param page_settings_export_comment9: bool = Param::new("page_settings.export_comment9", false),
        param field_editor_field_widths: BTreeMap<String, i32> = Param::new("field_editor.field_widths", BTreeMap::<String, i32>::new()).clear_unknown_keys(),
        param field_editor_export_filename: String = Param::text("field_editor.export_filename", ""),
        param field_editor_selection_mode: i32 = Param::new("field_editor.selection_mode", 0),
        param field_editor_sash_pos: i32 = Param::new("field_editor.sash_pos", 400),
        param field_editor_variant_sash_pos: i32 = Param::new("field_editor.variant_sash_pos", 500),
        param field_editor_sidebar_collapsed: bool = Param::new("field_editor.sidebar_collapsed", false),
        param simulator_plot_panel_width: i32 = Param::new("simulator.plot_panel_width", 0),
        param simulator_plot_panel_height: i32 = Param::new("simulator.plot_panel_height", 0),
        param simulator_signal_panel_height: i32 = Param::new("simulator.signal_panel_height", 0),
        param simulator_cursors_panel_height: i32 = Param::new("simulator.cursors_panel_height", 0),
        param simulator_measurements_panel_height: i32 = Param::new("simulator.measurements_panel_height", 0),
        param simulator_white_background: bool = Param::new("simulator.white_background", false),
        param simulator_mouse_wheel_actions_vertical_unmodified: i32 = ParamEnum::new("simulator.mouse_wheel_actions.vertical_unmodified", 4, 0, 6),
        param simulator_mouse_wheel_actions_vertical_with_ctrl: i32 = ParamEnum::new("simulator.mouse_wheel_actions.vertical_with_ctrl", 1, 0, 6),
        param simulator_mouse_wheel_actions_vertical_with_shift: i32 = ParamEnum::new("simulator.mouse_wheel_actions.vertical_with_shift", 3, 0, 6),
        param simulator_mouse_wheel_actions_vertical_with_alt: i32 = ParamEnum::new("simulator.mouse_wheel_actions.vertical_with_alt", 0, 0, 6),
        param simulator_mouse_wheel_actions_horizontal: i32 = ParamEnum::new("simulator.mouse_wheel_actions.horizontal", 0, 0, 6),
        param symbol_chooser_sash_pos_h: i32 = Param::new("symbol_chooser.sash_pos_h", -1),
        param symbol_chooser_sash_pos_v: i32 = Param::new("symbol_chooser.sash_pos_v", -1),
        param symbol_chooser_width: i32 = Param::new("symbol_chooser.width", -1),
        param symbol_chooser_height: i32 = Param::new("symbol_chooser.height", -1),
        param symbol_chooser_sort_mode: i32 = Param::new("symbol_chooser.sort_mode", 0),
        param erc_crossprobe: bool = Param::new("ERC.crossprobe", true),
        param erc_scroll_on_crossprobe: bool = Param::new("ERC.scroll_on_crossprobe", true),
        param erc_show_all_errors: bool = Param::new("ERC.show_all_errors", false),
        param change_symbols_update_references: bool = Param::new("change_symbols.update_references", false),
        param change_symbols_update_values: bool = Param::new("change_symbols.update_values", false),
        param system_never_show_rescue_dialog: bool = Param::new("system.never_show_rescue_dialog", false),
        param lib_view_lib_list_width: i32 = Param::new("lib_view.lib_list_width", 150),
        param lib_view_cmp_list_width: i32 = Param::new("lib_view.cmp_list_width", 150),
        param lib_view_show_pin_electrical_type: bool = Param::new("lib_view.show_pin_electrical_type", true),
        param system_last_symbol_lib_dir: String = Param::text("system.last_symbol_lib_dir", ""),
    }
}

pub const EESCHEMA_SCHEMA_VERSION: i32 = 3;

pub fn new_eeschema_settings() -> JsonSettings<EeschemaSettings> {
    let mut settings = JsonSettings::new("eeschema", SettingsLoc::User, EESCHEMA_SCHEMA_VERSION);
    settings.register_migration(0, 1, migrate_bom_settings);
    settings.register_migration(1, 2, migrate_fix_lib_tree_column_width);
    settings.register_migration(2, 3, migrate_lib_tree_width);
    settings
}

fn default_bom_plugins() -> Value {
    plugins_from_json(&[
        serde_json::json!({"name": "bom_csv_grouped_extra", "path": "bom_csv_grouped_extra.py"}),
        serde_json::json!({"name": "bom_csv_grouped_by_value", "path": "bom_csv_grouped_by_value.py"}),
        serde_json::json!({"name": "bom_csv_grouped_by_value_with_fp", "path": "bom_csv_grouped_by_value_with_fp.py"}),
    ])
}

fn plugins_from_json(list: &[Value]) -> Value {
    Value::Array(
        list.iter()
            .filter_map(|entry| {
                let object = entry.as_object()?;
                let (name, path) = (object.get("name")?, object.get("path")?);
                let command = object.get("command").cloned().unwrap_or_else(|| Value::from(""));
                Some(serde_json::json!({"name": name, "path": path, "command": command}))
            })
            .collect(),
    )
}

fn bom_plugins_from_json(value: &Value) -> Value {
    match value.as_array() {
        Some(list) if list.is_empty() => default_bom_plugins(),
        Some(list) => plugins_from_json(list),
        None => default_bom_plugins(),
    }
}

fn netlist_plugins_from_json(value: &Value) -> Value {
    match value.as_array() {
        Some(list) => plugins_from_json(list),
        None => Value::Array(Vec::new()),
    }
}

enum Token {
    Left,
    Right,
    Word(String),
    Quoted(String),
}

fn tokenize(text: &str) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(&c) = chars.peek() {
        if c == '(' || c == ')' {
            chars.next();
            tokens.push(if c == '(' { Token::Left } else { Token::Right });
        } else if c == '"' {
            chars.next();
            let mut quoted = String::new();
            while let Some(c) = chars.next() {
                match c {
                    '"' => break,
                    '\\' => {
                        if let Some(escaped) = chars.next() {
                            quoted.push(match escaped {
                                'n' => '\n',
                                'r' => '\r',
                                't' => '\t',
                                other => other,
                            });
                        }
                    }
                    _ => quoted.push(c),
                }
            }
            tokens.push(Token::Quoted(quoted));
        } else if c.is_whitespace() {
            chars.next();
        } else {
            let mut word = String::new();
            while let Some(&c) = chars.peek() {
                if c.is_whitespace() || c == '(' || c == ')' {
                    break;
                }
                word.push(c);
                chars.next();
            }
            tokens.push(Token::Word(word));
        }
    }
    tokens
}

fn need_symbol_or_number(tokens: &mut impl Iterator<Item = Token>) -> Option<String> {
    match tokens.next()? {
        Token::Word(text) | Token::Quoted(text) => Some(text),
        Token::Left | Token::Right => None,
    }
}

fn need_right(tokens: &mut impl Iterator<Item = Token>) -> Option<()> {
    matches!(tokens.next()?, Token::Right).then_some(())
}

fn parse_generator(tokens: &mut impl Iterator<Item = Token>) -> Option<Value> {
    let path = need_symbol_or_number(tokens)?;
    let (mut name, mut command) = (String::new(), String::new());
    loop {
        match tokens.next() {
            None | Some(Token::Right) => break,
            Some(Token::Left) => {}
            Some(Token::Word(keyword)) if keyword == "cmd" => {
                command = need_symbol_or_number(tokens)?;
                need_right(tokens)?;
            }
            Some(Token::Word(keyword)) if keyword == "opts" => {
                let option = need_symbol_or_number(tokens)?;
                if let Some(nickname) = option.strip_prefix("nickname=") {
                    name = nickname.to_string();
                }
                need_right(tokens)?;
            }
            Some(_) => return None,
        }
    }
    Some(serde_json::json!({"name": name, "path": path, "command": command}))
}

fn parse_bom_plugins(text: &str) -> Option<Vec<Value>> {
    let mut tokens = tokenize(text).into_iter();
    let mut plugins = default_bom_plugins().as_array().cloned().unwrap_or_default();
    loop {
        let mut token = match tokens.next() {
            None | Some(Token::Right) => break,
            Some(token) => token,
        };
        if matches!(token, Token::Left) {
            match tokens.next() {
                Some(next) => token = next,
                None => break,
            }
        }
        if matches!(&token, Token::Word(keyword) if keyword == "plugin") {
            plugins.push(parse_generator(&mut tokens)?);
        }
    }
    Some(plugins)
}

fn migrate_bom_settings(internals: &mut Value) -> bool {
    let Some(text) = json::at(internals, "bom.plugins").and_then(Value::as_str).map(str::to_string) else {
        return false;
    };
    let Some(plugins) = parse_bom_plugins(&text) else {
        return false;
    };
    json::set(internals, "bom.plugins", Value::Array(plugins));
    true
}
