use crate::core::{ArgDef, ArgKind, COMMANDS, PROJECT_OPS, QUERIES, ROUTE_STEPS, VCS_COMMANDS, VCS_QUERIES};

use super::{Measure, measure, needs_plan};

#[derive(Clone, Copy, PartialEq)]
enum Form {
    Query,
    Apply,
    Plan,
    Route,
}

struct Found {
    form: Form,
    args: &'static [ArgDef],
}

fn found(name: &str) -> Option<Found> {
    let by_effects = |refused: bool, form: Form| if refused { Form::Plan } else { form };
    let query = QUERIES.iter().chain(VCS_QUERIES).find(|def| def.name == name).map(|def| Found {
        form: by_effects(needs_plan(def.name, def.effects, def.args), Form::Query),
        args: def.args,
    });
    query
        .or_else(|| {
            COMMANDS.iter().find(|def| def.name == name).map(|def| Found {
                form: by_effects(needs_plan(def.name, def.effects, def.args), Form::Apply),
                args: def.args,
            })
        })
        .or_else(|| {
            VCS_COMMANDS.iter().find(|def| def.name == name).map(|def| Found {
                form: Form::Plan,
                args: def.args,
            })
        })
        .or_else(|| {
            PROJECT_OPS.iter().find(|def| def.name == name).map(|def| Found {
                form: Form::Plan,
                args: def.args,
            })
        })
        .or_else(|| {
            ROUTE_STEPS.iter().find(|def| def.name == name).map(|def| Found {
                form: Form::Route,
                args: def.args,
            })
        })
}

pub fn invocation(name: &str) -> Option<String> {
    let found = found(name)?;
    let note = NOTES.iter().find(|(op, _)| *op == name).map_or_else(String::new, |(_, note)| format!(" // {note}"));
    if let Some((_, call)) = CALLS.iter().find(|(op, _)| *op == name) {
        return Some(format!("{call}{note}"));
    }
    let args = ARGS.iter().find(|(op, _)| *op == name).map_or_else(|| required(name, &found), |(_, args)| (*args).to_owned());
    let bare = args == "{}";
    let call = match found.form {
        Form::Query if bare => format!("kelvin.query({name:?})"),
        Form::Query => format!("kelvin.query({name:?}, {args})"),
        Form::Apply if runs_as_written(&args) && !args.contains("dry_run: true") && !args.contains("apply: false") => format!("kelvin.apply({name:?}, {args}, {{preview: true}})"),
        Form::Apply => format!("kelvin.apply({name:?}, {args})"),
        Form::Plan if bare => format!("do {{plan: [{{command: {name:?}}}]}}"),
        Form::Plan => format!("do {{plan: [{{command: {name:?}, args: {args}}}]}}"),
        Form::Route => format!("{} {args} // needs kelvin mcp --full-tools", name.replace('.', "_")),
    };
    Some(format!("{call}{note}"))
}

fn unquoted(text: &str) -> String {
    let mut quoted = false;
    text.chars()
        .map(|c| {
            quoted ^= c == '"';
            if quoted || c == '"' { ' ' } else { c }
        })
        .collect()
}

fn values(object: &str) -> impl Iterator<Item = String> {
    let parts: Vec<String> = unquoted(object).split([',', '{', '}', '[', ']', '(', ')']).map(|part| part.rsplit(':').next().unwrap_or_default().trim().to_owned()).collect();
    parts.into_iter()
}

fn runs_as_written(args: &str) -> bool {
    !values(args).any(|value| value.starts_with(|c: char| c.is_ascii_alphabetic()) && !["true", "false", "null", "mm"].contains(&value.as_str()))
}

const POLYGONS: [&str; 8] = [
    "board.add_zone",
    "board.add_rule_area",
    "board.add_polygon",
    "board.add_zone_cutout",
    "board.add_zone_similar",
    "rule_area.add",
    "board_item.set_vertices",
    "board.select_lasso",
];

fn required(name: &str, found: &Found) -> String {
    let script = matches!(found.form, Form::Query | Form::Apply);
    let coordinate = |axis: String| if script { format!("mm({axis})") } else { format!("{axis}_nm") };
    let pair = |at: &str| format!("[{}, {}]", coordinate(format!("x{at}")), coordinate(format!("y{at}")));
    let points = found.args.iter().filter(|def| def.required && def.kind == ArgKind::Point).count();
    let mut point = 0;
    let fields: Vec<String> = found
        .args
        .iter()
        .filter(|def| def.required)
        .map(|def| {
            let ident = match def.name {
                "package" => "package_id",
                "pixel" => "nm_per_pixel",
                other => other,
            };
            let value = match def.kind {
                _ if !def.values.is_empty() => format!("{:?}", def.values[0]),
                ArgKind::Bool => (!matches!(def.name, "clockwise" | "vertical")).to_string(),
                ArgKind::Point => {
                    point += 1;
                    pair(&if points > 1 { point.to_string() } else { String::new() })
                }
                ArgKind::Points => {
                    let count = if POLYGONS.contains(&name) { 3 } else { 2 };
                    format!("[{}]", (1..=count).map(|at| pair(&at.to_string())).collect::<Vec<_>>().join(", "))
                }
                ArgKind::Box => {
                    let (from, to) = (pair("1"), pair("2"));
                    format!("[{}, {}]", &from[1..from.len() - 1], &to[1..to.len() - 1])
                }
                ArgKind::Anchor if def.name == "at" => "pin".to_owned(),
                ArgKind::Anchor => format!("{ident}_pin"),
                ArgKind::Integer | ArgKind::Length if matches!(measure(name, def), Measure::Nm | Measure::Sch) => coordinate(ident.to_owned()),
                _ => ident.to_owned(),
            };
            if value == def.name { value } else { format!("{}: {value}", def.name) }
        })
        .collect();
    format!("{{{}}}", fields.join(", "))
}

const NOTES: &[(&str, &str)] = &[
    ("vcs.remove", "deletes all Git history of the project"),
    ("vcs.revert", "overwrites those files with HEAD"),
    ("vcs.reset_to_upstream", "discards local commits and changes"),
    ("board.merge_autorouted", "internal: fails unless a background autoroute is waiting"),
    ("zone.merge_filled", "internal: fails unless a background fill is waiting"),
    ("board.set_properties", "replaces every board property"),
    ("board.set_variants", "replaces every board variant"),
    ("board.set_footprint_models", "replaces every 3D model of the footprint"),
    ("symbol.set_footprint_defaults", "replaces every footprint default"),
    ("footprint.set_equivalence_files", "replaces the list of files"),
    ("lib_pin.import_table", "replaces all pins; mode: \"append\" adds"),
    ("sim.command_build", "fields as sim.command_form returns them"),
    ("sim.set_model", "session is {fields, stored} from sim.model_editor"),
    ("sim.set_library_model", "session is {fields, stored} from sim.library_model_editor"),
    ("item.add", "text is one item in KiCad file syntax, as the item query returns"),
    ("item.replace", "text is one item in KiCad file syntax, as the item query returns"),
];

const CALLS: &[(&str, &str)] = &[
    ("board.model3d", r#"kelvin.query("board.model3d", {detail: true, layers: ["TopCopper"]}) // without args: a bounded summary"#),
    (
        "predefined_sizes.set",
        r#"const sizes = kelvin.query("setup", {page: "predefined_sizes"}); kelvin.apply("predefined_sizes.set", {...sizes, track_widths: [...sizes.track_widths, mm(width)]})"#,
    ),
    (
        "component_classes.set",
        r#"const held = kelvin.query("setup", {page: "component_classes"}); kelvin.apply("component_classes.set", {...held, assignments: [...held.assignments, {component_class, match_all: true, conditions: [{type: "REFERENCE", primary: reference, secondary: ""}]}]})"#,
    ),
    (
        "net_classes.set",
        r#"const held = kelvin.query("setup", {page: "net_classes"}); kelvin.apply("net_classes.set", {...held, classes: [...held.classes, {name}]})"#,
    ),
    (
        "bus_aliases.set",
        r#"const {aliases} = kelvin.query("setup", {page: "bus_aliases"}); kelvin.apply("bus_aliases.set", {aliases: [...aliases, {name, members}]})"#,
    ),
    (
        "field_name_templates.set",
        r#"const {templates} = kelvin.query("setup", {page: "field_name_templates"}); kelvin.apply("field_name_templates.set", {templates: [...templates, {name, visible: false, url: false}]})"#,
    ),
    (
        "pin_map.set",
        r#"const {pin_map} = kelvin.query("setup", {page: "pin_map"}); pin_map[row][column] = pin_map[column][row] = level; kelvin.apply("pin_map.set", {pin_map})"#,
    ),
    (
        "tuning_profiles.set",
        r#"const {profiles} = kelvin.query("setup", {page: "tuning_profiles"}); kelvin.apply("tuning_profiles.set", {profiles: [...profiles, profile]})"#,
    ),
    (
        "layer_presets.set",
        r#"const {presets} = kelvin.query("setup", {page: "layer_presets"}); kelvin.apply("layer_presets.set", {presets: [...presets, preset]})"#,
    ),
    (
        "viewports_2d.set",
        r#"const {viewports_2d} = kelvin.query("setup", {page: "viewports"}); kelvin.apply("viewports_2d.set", {viewports: [...viewports_2d, {name, x: mm(x), y: mm(y), w: mm(width), h: mm(height)}]})"#,
    ),
    (
        "viewports_3d.set",
        r#"const {viewports_3d} = kelvin.query("setup", {page: "viewports"}); kelvin.apply("viewports_3d.set", {viewports: [...viewports_3d, viewport]})"#,
    ),
    (
        "custom_rules.set",
        r#"const rules = kelvin.query("setup", {page: "custom_rules"}); kelvin.apply("custom_rules.set", {text: rules.text + "\n" + rule})"#,
    ),
    (
        "board.set_enabled_layers",
        r#"const on = kelvin.query("setup", {page: "board_layers"}).layers.filter(l => l.enabled).map(l => l.id); kelvin.apply("board.set_enabled_layers", {layers: [...on, layer], copper_layers: on.filter(id => id.endsWith(".Cu")).length})"#,
    ),
    (
        "board.edit_footprint_fields",
        r#"const rows = kelvin.query("board.footprint_field_table", {footprint}).fields; rows[1].text = value; kelvin.apply("board.edit_footprint_fields", {footprint, rows})"#,
    ),
    (
        "footprint.edit_fields",
        r#"const rows = kelvin.query("footprint.field_table", {document}).fields; rows[1].text = value; kelvin.apply("footprint.edit_fields", {document, rows})"#,
    ),
    (
        "lib_symbol.pin_table_text",
        r#"const rows = kelvin.query("lib_symbol.pin_table", {library, symbol}).pins; kelvin.query("lib_symbol.pin_table_text", {library, symbol, rows})"#,
    ),
];

const ARGS: &[(&str, &str)] = &[
    ("annotation.increment", "{first}"),
    ("board.add_microwave_gap", "{at: [mm(x), mm(y)]}"),
    ("board.add_microwave_stub", "{at: [mm(x), mm(y)]}"),
    ("board.add_microwave_stub_arc", "{at: [mm(x), mm(y)]}"),
    ("board.add_via", "{at: [mm(x), mm(y)], net}"),
    ("board.generate_rule_areas", "{sheets}"),
    ("board.move_tuning_pattern", "{id, dx: mm(dx), dy: mm(dy)}"),
    ("board.set_title_block", r#"{revision: "B"}"#),
    ("board.stitch_vias", "{net}"),
    ("board_item.create_array", "{ids, nx, ny, dx: mm(dx), dy: mm(dy)}"),
    ("design_block.set_properties", "{block, description}"),
    ("item.repeat", "{ids}"),
    ("lib_symbol.export_svg", "{library, symbol, directory}"),
    ("lib_symbol.save_as", "{library, symbol, new_name}"),
    ("board.autoroute_accept", r#"{run_id, mode: "all"}"#),
    ("board.cleanup_graphics", "{delete_redundant: true, dry_run: true}"),
    ("board.cleanup_tracks_and_vias", "{dangling_tracks: true, dangling_vias: true, dry_run: true}"),
    ("board.optimize_tracks", r#"{nets: ["SDA", "SCL"], effort: "medium"}"#),
    ("board.delete_items", "{tracks: true}"),
    ("board.edit_table", "{id, row_lines: true}"),
    ("board.edit_barcode", "{id, text}"),
    ("board.edit_teardrops", r#"{action: "add"}"#),
    ("board.edit_text_and_graphics", "{filter_reference: reference, text_width: mm(width), text_height: mm(height)}"),
    ("board.edit_tracks_and_vias", "{filter_net: net, track_width: mm(width)}"),
    ("board.edit_zone", "{selection, clearance: mm(clearance)}"),
    ("board.exchange_footprints", r#"{mode: "change", match: "reference", pattern: reference, footprint}"#),
    ("board.patch_fields", "{changes: [{footprint, field, shown: false}]}"),
    ("board.place_footprint", "{footprint, at: [mm(x), mm(y)]}"),
    ("board.place_footprints", "{placements: [{id, at: [mm(x), mm(y)]}]}"),
    ("board.reannotate", "{dry_run: true}"),
    ("board.set_footprint_models", "{selection, models: [{filename}]}"),
    ("board.set_footprint_properties", "{selection, locked: true}"),
    ("board.set_page_settings", "{title}"),
    ("board.set_pad_properties", "{selection, hole_x: mm(diameter)}"),
    ("board.set_properties", "{properties: {[property]: value}}"),
    ("board.set_variants", "{variants: [{name, description}], current: name}"),
    ("board.set_embedded_files", r#"{files: [{name, type: "other", data, data_hash}]}"#),
    ("board.snap", "{point: [mm(x), mm(y)], layers: [layer], pixel: nm_per_pixel, grid: [mm(grid), mm(grid)]}"),
    ("board.swap_layers", "{map: {[from_layer]: to_layer}}"),
    ("board.tidy_silkscreen", "{apply: false}"),
    ("board.update_from_schematic", "{dry_run: true}"),
    ("board_defaults.set", "{silk_line_width: mm(width)}"),
    ("board_finish.set", "{finish}"),
    ("board_formatting.set", "{dash_ratio}"),
    ("board_group.set", "{id, name}"),
    ("board_item.duplicate", "{ids, dx: mm(dx), dy: mm(dy)}"),
    ("board_item.lock", r#"{ids, mode: "lock"}"#),
    ("board_item.move_exact", "{ids, dx: mm(dx), dy: mm(dy)}"),
    ("board_item.move_point", "{id, point, to: [mm(x), mm(y)]}"),
    ("board_item.offset", "{ids, dx: mm(dx), dy: mm(dy)}"),
    ("board_item.position_relative", r#"{ids, reference: "item", reference_item, dx: mm(dx), dy: mm(dy)}"#),
    ("board_item.set_track_via_properties", "{selection, width: mm(width)}"),
    ("board_layers.set", "{layers: [{id, enabled: true}]}"),
    ("board_stackup.impedance_targets", "{targets: [{netclass, ohms}]}"),
    ("board_stackup.set", "{copper_layers}"),
    ("bom_presets.set", "{bom_export_filename: filename}"),
    ("bus.unfold", "{bus, member, at: [mm(x1), mm(y1)], points: [[mm(x2), mm(y2)]]}"),
    ("calc.color_code", r#"{bands: ["Brown", "Black", "Red", "Gold"]}"#),
    ("calc.eseries", r#"{series: "E24"}"#),
    ("calc.resistor_combination", r#"{inputs: {target_ohm, series: "E24", excluded_ohm: []}}"#),
    ("calc.spacing_iec60664", r#"{inputs: {overvoltage_category: "OvII", rated_voltage_v}}"#),
    ("calc.spacing_ipc2221", "{inputs: {voltage_v}}"),
    ("constraints.set", "{min_clearance: mm(clearance)}"),
    ("drc_severities.set", r#"{severities: {[rule_key]: "warning"}}"#),
    ("ds_item.add", r#"{kind: "line", x: mm(x1), y: mm(y1), end_x: mm(x2), end_y: mm(y2)}"#),
    ("ds_item.delete", "{indexes: [index]}"),
    ("ds_item.move", "{indexes: [index], dx: mm(dx), dy: mm(dy)}"),
    ("ds_preview.set", "{title}"),
    ("erc_severities.set", r#"{severities: {[rule_key]: "warning"}}"#),
    ("fab.apply_house", r#"{stackup: "jlcpcb-4-7628", apply: false}"#),
    ("field.set", "{id, field, text}"),
    ("footprint.edit_pads", "{document, rows: [{number, x: mm(x), y: mm(y)}]}"),
    ("footprint.new", "{library, name}"),
    ("footprint.set_pad_properties", "{selection, hole_x: mm(diameter)}"),
    ("footprint.set_properties", "{document, description}"),
    ("footprint_item.duplicate", "{ids, dx: mm(dx), dy: mm(dy)}"),
    ("footprint_item.move", "{ids, dx: mm(dx), dy: mm(dy)}"),
    ("image.edit", "{ids, scale}"),
    ("item.drag", "{ids, dx: mm(dx), dy: mm(dy)}"),
    ("item.move", "{ids, dx: mm(dx), dy: mm(dy)}"),
    ("item.set_attribute", r#"{ids, attribute: "dnp", value: true}"#),
    ("label.convert", r#"{ids, kind: "global_label"}"#),
    ("lib_field.set", "{library, symbol, field, text}"),
    ("lib_item.delete", "{library, symbol, ids}"),
    ("lib_item.mirror", r#"{library, symbol, ids, flip: "left_right"}"#),
    ("lib_item.move", "{library, symbol, ids, dx: mm(dx), dy: mm(dy)}"),
    ("lib_item.rotate", "{library, symbol, ids}"),
    ("lib_pin.import_table", "{library, symbol, text}"),
    ("lib_pin.parse_table", "{library, symbol, text}"),
    ("lib_pin.set", "{library, symbol, id, name: pin_name}"),
    ("lib_shape.move_point", "{library, symbol, id, point, to: [mm(x), mm(y)]}"),
    ("lib_shape.set", "{library, symbol, id, stroke_width: mm(width)}"),
    ("lib_symbol.from_pins", r#"{library, name, footprint, pins: [{number, name: pin_name, type: "passive"}]}"#),
    ("lib_symbol.set_properties", "{library, symbol, keywords}"),
    ("mask_paste.set", "{solder_mask_expansion: mm(expansion)}"),
    ("net_classes.merge", "{classes: [{name, track_width: mm(width)}]}"),
    ("net_color.set", "{net, color}"),
    ("plot_settings.set", "{output_directory}"),
    ("project.set_ipc2581_bom", "{internal_id, mpn, mfg, distpn, dist, bom_rev}"),
    ("schematic.edit_text_and_graphics", "{filter_reference: reference, text_size: mm(size)}"),
    ("schematic.set_page_settings", "{title}"),
    ("schematic.update_from_board", "{dry_run: true}"),
    ("schematic_annotation.set", "{start_number}"),
    ("schematic_formatting.set", "{default_line_thickness: mm(width)}"),
    ("sch_item.move_point", "{id, point, to: [mm(x), mm(y)]}"),
    ("shape.add", r#"{kind: "rectangle", points: [[mm(x1), mm(y1)], [mm(x2), mm(y2)]]}"#),
    ("lib_shape.add", r#"{library, symbol, kind: "rectangle", points: [[mm(x1), mm(y1)], [mm(x2), mm(y2)]]}"#),
    ("sheet_pin.set", "{id, name}"),
    ("sim.run", r#"{command: ".op"}"#),
    ("sim.signals", r#"{command: ".op"}"#),
    ("sim.trace", r#"{command: ".op", signal}"#),
    ("sim.workbook_text", r#"{tabs: [{command: ".op", signals: []}]}"#),
    ("symbol.assign_footprints", "{assignments: [{reference, footprint}]}"),
    ("symbol.pin_display", "{id, numbers: false}"),
    ("symbol.set_footprint_defaults", "{defaults: {[lib_id]: footprint}}"),
    ("symbol.set_library_links", "{links: [{from: old_lib_id, to: new_lib_id}]}"),
    ("symbol.update", "{ids}"),
    ("table.edit", "{ids, row_lines: true}"),
    ("teardrops.set", "{round: {max_length: mm(length)}}"),
    ("text_variables.set", "{variables: {[variable]: value}}"),
    ("tuning_patterns.set", "{single_track: {spacing: mm(spacing)}}"),
    ("tuning_profile.calculate", r#"{target_impedance, signal_layer, solve: "width"}"#),
    ("variant.set_attribute", r#"{id, attribute: "dnp", value: true}"#),
    ("vcs.remove", "{delete_history}"),
    ("vcs.revert", "{paths}"),
    ("wire.break", "{ids, at: [mm(x), mm(y)]}"),
    ("wire.slice", "{ids, at: [mm(x), mm(y)]}"),
    ("zone.set_priorities", "{priorities: {[zone_id]: priority}}"),
    ("zone_hatch_offsets.set", "{layers: [{layer, offset: [mm(x), mm(y)]}]}"),
    ("route.drag", "{at: [x_nm, y_nm], items: item_ids}"),
    ("route.break_track", "{at: [x_nm, y_nm], item: item_id}"),
    ("route.set_magnetic", "{pads: true}"),
    ("route.set_settings", r#"{mode: "shove"}"#),
    ("route.set_sizes", r#"{choice: "custom", width: width_nm}"#),
    ("route.set_layer_pair", r#"{top: "F.Cu", bottom: "B.Cu"}"#),
    ("route.set_layer_pairs", "{pairs: [{top, bottom}]}"),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn names() -> Vec<&'static str> {
        let queries = QUERIES.iter().chain(VCS_QUERIES).map(|def| def.name);
        let changes = COMMANDS.iter().map(|def| def.name).chain(VCS_COMMANDS.iter().map(|def| def.name));
        queries.chain(changes).chain(PROJECT_OPS.iter().map(|def| def.name)).chain(ROUTE_STEPS.iter().map(|def| def.name)).collect()
    }

    fn code(call: &str) -> String {
        call.split(" // ").next().unwrap_or_default().to_owned()
    }

    fn argument_object(name: &str, call: &str) -> Option<String> {
        let tool = format!("{} ", name.replace('.', "_"));
        let openings = [format!("kelvin.apply({name:?}, "), format!("kelvin.query({name:?}, "), format!("command: {name:?}, args: "), tool];
        let start = openings.iter().find_map(|opening| call.rfind(opening.as_str()).map(|at| at + opening.len()))?;
        let mut depth = 0;
        for (at, c) in unquoted(&call[start..]).char_indices() {
            match c {
                '{' | '[' | '(' => depth += 1,
                '}' | ']' | ')' => depth -= 1,
                _ => {}
            }
            if depth == 0 {
                return Some(call[start..=start + at].to_owned());
            }
        }
        None
    }

    fn keys(object: &str) -> Vec<String> {
        let inner = &object[1..object.len() - 1];
        let (mut depth, mut start, mut found) = (0, 0, Vec::new());
        for (at, c) in unquoted(inner).char_indices().chain([(inner.len(), ',')]) {
            match c {
                '{' | '[' | '(' => depth += 1,
                '}' | ']' | ')' => depth -= 1,
                ',' if depth == 0 => {
                    let field = inner[start..at].trim();
                    if !field.is_empty() {
                        found.push(field.split(':').next().unwrap_or_default().trim().to_owned());
                    }
                    start = at + 1;
                }
                _ => {}
            }
        }
        found
    }

    #[test]
    fn every_call_takes_only_declared_arguments_and_all_required_ones() {
        let mut wrong = Vec::new();
        for name in names() {
            let found = found(name).expect("a registry name");
            let Some(call) = invocation(name) else {
                wrong.push(format!("{name}: no call"));
                continue;
            };
            let code = code(&call);
            let bare = unquoted(&code);
            for (open, close) in [('{', '}'), ('[', ']'), ('(', ')')] {
                if bare.matches(open).count() != bare.matches(close).count() {
                    wrong.push(format!("{name}: unbalanced {open}{close} in {call}"));
                }
            }
            let keys = argument_object(name, &code).map(|object| keys(&object)).unwrap_or_default();
            for key in keys.iter().filter(|key| !key.starts_with("...")) {
                if !found.args.iter().any(|def| def.name == key) {
                    wrong.push(format!("{name}: no argument {key} in {call}"));
                }
            }
            let spread = keys.iter().any(|key| key.starts_with("..."));
            for def in found.args.iter().filter(|def| def.required && !spread) {
                if !keys.iter().any(|key| key == def.name) {
                    wrong.push(format!("{name}: required {} missing in {call}", def.name));
                }
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    #[test]
    fn a_script_edit_that_runs_as_written_only_previews() {
        for name in names() {
            let call = invocation(name).expect("a call");
            let Some(object) = argument_object(name, &code(&call)).filter(|_| call.starts_with("kelvin.apply(")) else { continue };
            if runs_as_written(&object) {
                assert!(["preview: true", "dry_run: true", "apply: false"].iter().any(|safe| call.contains(safe)), "{call}");
            }
        }
    }

    #[test]
    fn no_supplied_value_is_a_reserved_word_or_a_script_global() {
        const TAKEN: [&str; 24] = [
            "class", "const", "default", "delete", "export", "extends", "function", "import", "in", "new", "package", "private", "public", "return", "static", "super", "switch", "this", "var", "void", "with", "kelvin", "toMm", "console",
        ];
        for name in names() {
            let call = invocation(name).expect("a call");
            let Some(object) = argument_object(name, &code(&call)) else { continue };
            for value in values(&object) {
                assert!(!TAKEN.contains(&value.as_str()), "{value} in {call}");
            }
        }
    }

    #[test]
    fn lengths_say_their_unit_in_each_form() {
        let call = |name: &str| invocation(name).expect("a call");
        assert_eq!(call("board.add_line"), r#"kelvin.apply("board.add_line", {layer, start: [mm(x1), mm(y1)], end: [mm(x2), mm(y2)]})"#);
        assert_eq!(call("board_item.fillet_tracks"), r#"kelvin.apply("board_item.fillet_tracks", {ids, radius: mm(radius)})"#);
        assert_eq!(call("sim.probe"), r#"do {plan: [{command: "sim.probe", args: {x: x_nm, y: y_nm}}]}"#);
        assert_eq!(call("route.move"), "route_move {at: [x_nm, y_nm]} // needs kelvin mcp --full-tools");
    }

    #[test]
    fn scripts_reads_and_barred_operations_each_get_their_own_form() {
        let call = |name: &str| invocation(name).expect("a call");
        assert_eq!(call("nets"), r#"kelvin.query("nets")"#);
        assert_eq!(call("zone.fill"), r#"kelvin.apply("zone.fill", {}, {preview: true})"#);
        assert_eq!(call("vcs.status"), r#"do {plan: [{command: "vcs.status"}]}"#);
        assert_eq!(call("project.lock"), r#"do {plan: [{command: "project.lock", args: {file}}]}"#);
        assert_eq!(call("pcm.install"), r#"do {plan: [{command: "pcm.install", args: {repository, package: package_id}}]}"#);
        assert_eq!(invocation("no.such_operation"), None);
    }
}
