// Port of KiCad 10.0.8 eeschema/sch_io/kicad_sexpr/sch_io_kicad_sexpr.cpp (Format, Format of a selection, and the save
// functions),
// common/page_info.cpp (PAGE_INFO::Format) and common/title_block.cpp (TITLE_BLOCK::Format).

use std::collections::BTreeMap;

use crate::kiid::Kiid;
use crate::sexpr::{FormatMode, Writer};

use super::common::{KiidPath, LineStyle, Stroke};
use super::embedded::{EmbeddedFiles, clear_embedded_fonts, write_embedded};
use super::field::{Field, FieldId, FieldParent};
use super::format::{format_angle, format_double, format_g};
use super::items::{Bitmap, BusEntry, Group, Junction, Line, LineLayer, NoConnect, RuleArea, Table, base64_encode};
use super::label::{Label, LabelKind, LabelShape, SpinStyle, spin_style};
use super::lib_symbol::LibSymbol;
use super::lib_write::save_symbol;
use super::screen::{PageInfo, PageType, SchItem, Screen, TitleBlock};
use super::sheet::{Sheet, SheetSide};
use super::symbol::{SYM_MIRROR_X, SYM_MIRROR_Y, SYM_ORIENT_90, SYM_ORIENT_180, SYM_ORIENT_270, Symbol, SymbolInstance};
use super::text::{Text, TextBox};
use super::write::{format_bool, iu, write_color, write_effects, write_fill, write_shape, write_stroke, xy};

#[derive(Debug, Clone, Default)]
pub struct SaveContext {
    pub ordinal_path: Option<KiidPath>,
    pub current_project_keys: Vec<Kiid>,
    pub project_name: String,
    pub sheet_paths: Vec<KiidPath>,
    pub root_page: Option<String>,
    pub embedded: Option<(bool, EmbeddedFiles)>,
    pub clipboard: Option<KiidPath>,
}

impl SaveContext {
    pub fn root(screen: &Screen) -> SaveContext {
        let root = KiidPath(vec![screen.uuid]);
        let mut sheet_paths = vec![root.clone()];
        sheet_paths.extend(screen.sheets().map(|sheet| KiidPath(vec![screen.uuid, sheet.uuid])));
        SaveContext {
            ordinal_path: Some(root),
            current_project_keys: vec![screen.uuid],
            project_name: String::new(),
            sheet_paths,
            root_page: screen.root_page.clone(),
            embedded: Some((screen.embedded_fonts.unwrap_or(false), screen.embedded_files.clone())),
            clipboard: None,
        }
    }

    fn is_current_project(&self, key: Kiid) -> bool {
        self.current_project_keys.contains(&key)
    }

    fn has_sheet_path(&self, path: &KiidPath) -> bool {
        self.sheet_paths.iter().any(|sheet| sheet == path)
    }

    fn has_parent_path(&self, path: &KiidPath) -> bool {
        self.sheet_paths.iter().any(|sheet| sheet.0.split_last().is_some_and(|(_, parent)| parent == path.0.as_slice()))
    }
}

pub fn write_schematic(screen: &Screen) -> String {
    write_screen(screen, &SaveContext::root(screen))
}

pub fn write_screen(screen: &Screen, ctx: &SaveContext) -> String {
    let written = screen_text(screen, ctx);
    match &screen.kicad11 {
        Some(origin) => origin.save(written, FormatMode::Normal),
        None => written,
    }
}

fn screen_text(screen: &Screen, ctx: &SaveContext) -> String {
    let mut w = Writer::new();
    w.open("kicad_sch");
    w.open("version").sym(&crate::backplane::schematic_file_version().to_string()).close();
    w.open("generator").string("eeschema").close();
    w.open("generator_version").string(crate::backplane::generator_version()).close();
    uuid(&mut w, screen.uuid);
    save_page_info(&mut w, &screen.page);
    save_title_block(&mut w, &screen.title_block);
    w.open("lib_symbols");
    for (name, symbol) in &screen.lib_symbols {
        save_symbol(&mut w, symbol, Some(name), None);
    }
    w.close();

    let mut items: Vec<&SchItem> = screen.items.iter().collect();
    items.sort_by_key(|item| (item.type_rank(), item.uuid()));
    for item in items {
        save_item(&mut w, item, ctx);
    }

    if let Some(page) = &ctx.root_page {
        w.open("sheet_instances");
        w.open("path").string("/");
        w.open("page").string(page).close();
        w.close();
        w.close();
    }
    if let Some((fonts_embedded, files)) = &ctx.embedded {
        format_bool(&mut w, "embedded_fonts", *fonts_embedded);
        let mut files = files.clone();
        if !fonts_embedded {
            clear_embedded_fonts(&mut files);
        }
        if !files.0.is_empty() {
            write_embedded(&mut w, &files, true);
        }
    }
    w.close();
    w.finish(FormatMode::Normal)
}

pub fn write_selection(items: &[&SchItem], lib_symbols: &BTreeMap<String, LibSymbol>, ctx: &SaveContext) -> String {
    let mut used: BTreeMap<String, &LibSymbol> = BTreeMap::new();
    for item in items {
        if let SchItem::Symbol(symbol) = item {
            let name = symbol.sch_symbol_library_name();
            if let Some(lib_symbol) = lib_symbols.get(&name) {
                used.insert(name, lib_symbol);
            }
        }
    }
    let mut w = Writer::new();
    if !used.is_empty() {
        w.open("lib_symbols");
        for (name, symbol) in used {
            save_symbol(&mut w, symbol, Some(&name), None);
        }
        w.close();
    }
    for item in items {
        save_item(&mut w, item, ctx);
    }
    w.finish(FormatMode::CompactTextProperties)
}

pub fn write_item(item: &SchItem, ctx: &SaveContext) -> String {
    let mut w = Writer::new();
    w.open("kicad_sch");
    save_item(&mut w, item, ctx);
    w.close();
    let text = w.finish(FormatMode::Normal);
    let mut lines: Vec<&str> = text.lines().collect();
    lines.remove(0);
    lines.pop();
    let mut out = String::with_capacity(text.len());
    for line in lines {
        out.push_str(line.strip_prefix('\t').unwrap_or(line));
        out.push('\n');
    }
    out
}

fn save_item(w: &mut Writer, item: &SchItem, ctx: &SaveContext) {
    match item {
        SchItem::Symbol(symbol) => save_sch_symbol(w, symbol, ctx),
        SchItem::Bitmap(bitmap) => save_bitmap(w, bitmap),
        SchItem::Sheet(sheet) => save_sheet(w, sheet, ctx),
        SchItem::Junction(junction) => save_junction(w, junction),
        SchItem::NoConnect(no_connect) => save_no_connect(w, no_connect),
        SchItem::BusEntry(entry) => save_bus_entry(w, entry),
        SchItem::Line(line) => save_line(w, line),
        SchItem::Shape(shape) => write_shape(w, shape, false),
        SchItem::RuleArea(area) => save_rule_area(w, area),
        SchItem::Text(text) => save_text(w, text),
        SchItem::Label(label) => save_label(w, label),
        SchItem::TextBox(text_box) => save_text_box(w, text_box, false),
        SchItem::Table(table) => save_table(w, table),
        SchItem::Group(group) => save_group(w, group),
    }
}

fn uuid(w: &mut Writer, id: Kiid) {
    w.open("uuid").string(&id.to_string()).close();
}

fn at(w: &mut Writer, position: crate::geom::V2, angle: Option<f64>) {
    w.open("at");
    xy(w, position, false);
    if let Some(angle) = angle {
        w.sym(&format_angle(angle));
    }
    w.close();
}

fn save_page_info(w: &mut Writer, page: &PageInfo) {
    w.open("paper").string(page.kind.name());
    if page.kind == PageType::User {
        w.sym(&format_double(page.width_mils * 25.4 / 1000.0));
        w.sym(&format_double(page.height_mils * 25.4 / 1000.0));
    }
    if page.kind != PageType::User && page.portrait {
        w.sym("portrait");
    }
    w.close();
}

fn save_title_block(w: &mut Writer, title_block: &TitleBlock) {
    if title_block.is_empty() {
        return;
    }
    w.open("title_block");
    for (key, value) in
        [("title", &title_block.title), ("date", &title_block.date), ("rev", &title_block.revision), ("company", &title_block.company)]
    {
        if !value.is_empty() {
            w.open(key).string(value).close();
        }
    }
    for (index, comment) in title_block.comments.iter().enumerate() {
        if !comment.is_empty() {
            w.open("comment").sym(&(index + 1).to_string()).string(comment).close();
        }
    }
    w.close();
}

fn save_sch_symbol(w: &mut Writer, symbol: &Symbol, ctx: &SaveContext) {
    let orientation = symbol.transform.orientation();
    let angle = match orientation & !(SYM_MIRROR_X | SYM_MIRROR_Y) {
        SYM_ORIENT_90 => 90.0,
        SYM_ORIENT_180 => 180.0,
        SYM_ORIENT_270 => 270.0,
        _ => 0.0,
    };
    w.open("symbol");
    if !symbol.lib_name.is_empty() {
        w.open("lib_name").string(&symbol.sch_symbol_library_name()).close();
    }
    w.open("lib_id").string(&symbol.lib_id.format()).close();
    at(w, symbol.position, Some(angle));
    if orientation & SYM_MIRROR_X != 0 {
        w.open("mirror").sym("x").close();
    } else if orientation & SYM_MIRROR_Y != 0 {
        w.open("mirror").sym("y").close();
    }

    let mut ordinal = SymbolInstance::new(KiidPath::default());
    ordinal.reference = symbol.prefix.clone();
    match &ctx.ordinal_path {
        Some(path) => {
            if let Some(instance) = symbol.instance(path) {
                ordinal = instance.clone();
            }
        }
        None => {
            if let Some(first) = symbol.instances.first() {
                ordinal = first.clone();
            }
        }
    }
    let unit = ctx.clipboard.as_ref().and_then(|relative| symbol.instance(relative)).map_or(ordinal.unit, |instance| instance.unit);
    w.open("unit").sym(&unit.to_string()).close();
    w.open("body_style").sym(&symbol.body_style.to_string()).close();
    format_bool(w, "exclude_from_sim", symbol.excluded_from_sim);
    format_bool(w, "in_bom", !symbol.excluded_from_bom);
    format_bool(w, "on_board", !symbol.excluded_from_board);
    format_bool(w, "in_pos_files", !symbol.excluded_from_pos_files);
    format_bool(w, "dnp", symbol.dnp);
    if symbol.fields_autoplaced {
        format_bool(w, "fields_autoplaced", true);
    }
    uuid(w, symbol.uuid);

    for field in symbol.ordered_fields() {
        let reference = match &ctx.clipboard {
            _ if field.id != FieldId::Reference || symbol.instances.is_empty() => None,
            None => Some(&ordinal.reference),
            Some(relative) => symbol.instance(relative).map(|instance| &instance.reference),
        };
        match reference {
            Some(reference) => {
                let mut field = field.clone();
                field.set_text(reference);
                save_field(w, &field, FieldParent::Symbol);
            }
            None => save_field(w, field, FieldParent::Symbol),
        }
    }

    for pin in &symbol.pins {
        w.open("pin").string(&pin.number);
        uuid(w, pin.uuid);
        if !pin.alt.is_empty() && pin.alt != pin.base_name {
            w.open("alternate").string(&pin.alt).close();
        }
        w.close();
    }

    if !symbol.instances.is_empty() {
        w.open("instances");
        let mut projects: std::collections::BTreeMap<Kiid, Vec<&SymbolInstance>> = std::collections::BTreeMap::new();
        for instance in &symbol.instances {
            let Some(&key) = instance.path.0.first() else { continue };
            if ctx.clipboard.is_none() && ctx.is_current_project(key) && !ctx.has_sheet_path(&instance.path) {
                continue;
            }
            projects.entry(key).or_default().push(instance);
        }
        for (key, mut instances) in projects {
            instances.sort_by(|a, b| a.path.cmp(&b.path));
            let project_name = if ctx.is_current_project(key) { &ctx.project_name } else { &instances[0].project_name };
            w.open("project").string(project_name);
            for instance in instances {
                let path = match &ctx.clipboard {
                    Some(relative) => instance.path.make_relative_to(relative),
                    None => instance.path.clone(),
                };
                w.open("path").string(&path.as_string());
                w.open("reference").string(&instance.reference).close();
                w.open("unit").sym(&instance.unit.to_string()).close();
                for (name, variant) in &instance.variants {
                    let differs = variant.dnp != symbol.dnp
                        || variant.excluded_from_bom != symbol.excluded_from_bom
                        || variant.excluded_from_sim != symbol.excluded_from_sim
                        || variant.excluded_from_board != symbol.excluded_from_board
                        || variant.excluded_from_pos_files != symbol.excluded_from_pos_files
                        || !variant.fields.is_empty();
                    if !differs {
                        continue;
                    }
                    w.open("variant");
                    w.open("name").string(name).close();
                    if variant.dnp != symbol.dnp {
                        format_bool(w, "dnp", variant.dnp);
                    }
                    if variant.excluded_from_sim != symbol.excluded_from_sim {
                        format_bool(w, "exclude_from_sim", variant.excluded_from_sim);
                    }
                    if variant.excluded_from_bom != symbol.excluded_from_bom {
                        format_bool(w, "in_bom", !variant.excluded_from_bom);
                    }
                    if variant.excluded_from_board != symbol.excluded_from_board {
                        format_bool(w, "on_board", !variant.excluded_from_board);
                    }
                    if variant.excluded_from_pos_files != symbol.excluded_from_pos_files {
                        format_bool(w, "in_pos_files", !variant.excluded_from_pos_files);
                    }
                    save_variant_fields(w, &variant.fields);
                    w.close();
                }
                w.close();
            }
            w.close();
        }
        w.close();
    }
    w.close();
}

fn save_variant_fields(w: &mut Writer, fields: &std::collections::BTreeMap<String, String>) {
    for (name, value) in fields {
        w.open("field");
        w.open("name").string(name).close();
        w.open("value").string(value).close();
        w.close();
    }
}

fn save_field(w: &mut Writer, field: &Field, parent: FieldParent) {
    w.open("property");
    if field.private {
        w.sym("private");
    }
    w.string(&field.canonical_name(parent));
    w.string(&field.text.text);
    at(w, field.text.pos, Some(field.text.angle));
    if !field.text.visible {
        format_bool(w, "hide", true);
    }
    format_bool(w, "show_name", field.show_name);
    format_bool(w, "do_not_autoplace", !field.can_autoplace);
    if !field.text.is_default_formatting() || field.text.size.y != super::common::default_text_size() {
        write_effects(w, &field.text);
    }
    w.close();
}

fn save_bitmap(w: &mut Writer, bitmap: &Bitmap) {
    w.open("image");
    at(w, bitmap.position, None);
    if bitmap.scale != 1.0 {
        w.open("scale").sym(&format_g(bitmap.scale, 6)).close();
    }
    uuid(w, bitmap.uuid);
    w.open("data");
    let encoded = base64_encode(&bitmap.data);
    for chunk in encoded.as_bytes().chunks(76) {
        w.string(std::str::from_utf8(chunk).expect("base64 is ASCII"));
    }
    w.close();
    w.close();
}

pub fn label_shape_token(shape: LabelShape) -> &'static str {
    match shape {
        LabelShape::Input => "input",
        LabelShape::Output => "output",
        LabelShape::Bidi => "bidirectional",
        LabelShape::TriState => "tri_state",
        LabelShape::Unspecified => "passive",
        LabelShape::Dot => "dot",
        LabelShape::Round => "round",
        LabelShape::Diamond => "diamond",
        LabelShape::Rectangle => "rectangle",
    }
}

fn escaped_utf8(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        if c == '"' || c == '\\' {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
    out
}

fn save_sheet(w: &mut Writer, sheet: &Sheet, ctx: &SaveContext) {
    w.open("sheet");
    at(w, sheet.position, None);
    w.open("size");
    xy(w, sheet.size, false);
    w.close();
    format_bool(w, "exclude_from_sim", sheet.excluded_from_sim);
    format_bool(w, "in_bom", !sheet.excluded_from_bom);
    format_bool(w, "on_board", !sheet.excluded_from_board);
    format_bool(w, "dnp", sheet.dnp);
    if sheet.fields_autoplaced {
        format_bool(w, "fields_autoplaced", true);
    }
    let mut stroke = Stroke::new(sheet.border_width, LineStyle::Solid);
    stroke.color = sheet.border_color;
    write_stroke(w, &stroke);
    w.open("fill");
    write_color(w, sheet.background_color);
    w.close();
    uuid(w, sheet.uuid);
    for field in &sheet.fields {
        save_field(w, field, FieldParent::Sheet);
    }
    for pin in &sheet.pins {
        let angle = match pin.side {
            SheetSide::Left => 180.0,
            SheetSide::Right => 0.0,
            SheetSide::Top => 90.0,
            SheetSide::Bottom => 270.0,
        };
        w.open("pin").raw(&escaped_utf8(&pin.text.text)).sym(label_shape_token(pin.shape));
        at(w, pin.text.pos, Some(angle));
        uuid(w, pin.uuid);
        write_effects(w, &pin.text);
        w.close();
    }

    let instances: Vec<_> = sheet.instances.iter().filter(|instance| !instance.path.0.is_empty()).collect();
    if !instances.is_empty() {
        w.open("instances");
        let mut last_project = Kiid::NIL;
        let mut in_project = false;
        let closes_project = |i: usize, last: Kiid| i + 1 == instances.len() || last != instances[i + 1].path.0[0];
        for (i, instance) in instances.iter().enumerate() {
            let key = instance.path.0[0];
            let current = ctx.is_current_project(key);
            if current && !ctx.has_parent_path(&instance.path) {
                if in_project && closes_project(i, last_project) {
                    w.close();
                    in_project = false;
                }
                continue;
            }
            if last_project != key {
                let name = if current { &ctx.project_name } else { &instance.project_name };
                last_project = key;
                w.open("project").string(name);
                in_project = true;
            }
            w.open("path").string(&instance.path.as_string());
            w.open("page").string(&instance.page_number).close();
            for (name, variant) in &instance.variants {
                let differs = variant.dnp != sheet.dnp
                    || variant.excluded_from_bom != sheet.excluded_from_bom
                    || variant.excluded_from_sim != sheet.excluded_from_sim
                    || !variant.fields.is_empty();
                if !differs {
                    continue;
                }
                w.open("variant");
                w.open("name").string(name).close();
                if variant.dnp != sheet.dnp {
                    format_bool(w, "dnp", variant.dnp);
                }
                if variant.excluded_from_sim != sheet.excluded_from_sim {
                    format_bool(w, "exclude_from_sim", variant.excluded_from_sim);
                }
                if variant.excluded_from_bom != sheet.excluded_from_bom {
                    format_bool(w, "in_bom", !variant.excluded_from_bom);
                }
                save_variant_fields(w, &variant.fields);
                w.close();
            }
            w.close();
            if in_project && closes_project(i, last_project) {
                w.close();
                in_project = false;
            }
        }
        w.close();
    }
    w.close();
}

fn save_junction(w: &mut Writer, junction: &Junction) {
    w.open("junction");
    at(w, junction.position, None);
    w.open("diameter");
    iu(w, junction.diameter);
    w.close();
    write_color(w, junction.color);
    uuid(w, junction.uuid);
    w.close();
}

fn save_no_connect(w: &mut Writer, no_connect: &NoConnect) {
    w.open("no_connect");
    at(w, no_connect.position, None);
    uuid(w, no_connect.uuid);
    w.close();
}

fn save_bus_entry(w: &mut Writer, entry: &BusEntry) {
    w.open("bus_entry");
    at(w, entry.position, None);
    w.open("size");
    xy(w, entry.size, false);
    w.close();
    write_stroke(w, &entry.stroke);
    uuid(w, entry.uuid);
    w.close();
}

fn save_rule_area(w: &mut Writer, area: &RuleArea) {
    w.open("rule_area");
    format_bool(w, "exclude_from_sim", area.excluded_from_sim);
    format_bool(w, "in_bom", !area.excluded_from_bom);
    format_bool(w, "on_board", !area.excluded_from_board);
    format_bool(w, "dnp", area.dnp);
    write_shape(w, &area.polyline, false);
    w.close();
}

fn save_line(w: &mut Writer, line: &Line) {
    w.open(match line.layer {
        LineLayer::Bus => "bus",
        LineLayer::Wire => "wire",
        LineLayer::Notes => "polyline",
    });
    w.open("pts");
    for point in [line.start, line.end] {
        w.open("xy");
        xy(w, point, false);
        w.close();
    }
    w.close();
    write_stroke(w, &line.stroke);
    uuid(w, line.uuid);
    w.close();
}

fn save_text(w: &mut Writer, text: &Text) {
    w.open("text").string(&text.text.text);
    format_bool(w, "exclude_from_sim", text.excluded_from_sim);
    at(w, text.text.pos, Some(text.text.angle));
    write_effects(w, &text.text);
    uuid(w, text.uuid);
    w.close();
}

fn save_label(w: &mut Writer, label: &Label) {
    let token = match label.kind {
        LabelKind::Local => "label",
        LabelKind::Global => "global_label",
        LabelKind::Hierarchical => "hierarchical_label",
        LabelKind::Directive => "netclass_flag",
    };
    w.open(token).string(&label.text.text);
    if label.kind == LabelKind::Directive {
        w.open("length");
        iu(w, label.pin_length);
        w.close();
    }
    if label.kind != LabelKind::Local {
        w.open("shape").sym(label_shape_token(label.shape)).close();
    }
    let angle = match spin_style(&label.text) {
        SpinStyle::Left | SpinStyle::Bottom => label.text.angle + 180.0,
        SpinStyle::Up | SpinStyle::Right => label.text.angle,
    };
    at(w, label.text.pos, Some(angle));
    if !label.fields.is_empty() && label.fields_autoplaced {
        format_bool(w, "fields_autoplaced", true);
    }
    write_effects(w, &label.text);
    uuid(w, label.uuid);
    let parent = if label.kind == LabelKind::Global { FieldParent::GlobalLabel } else { FieldParent::Label };
    for field in &label.fields {
        save_field(w, field, parent);
    }
    w.close();
}

fn save_text_box(w: &mut Writer, text_box: &TextBox, cell: bool) {
    w.open(if cell { "table_cell" } else { "text_box" }).string(&text_box.text.text);
    format_bool(w, "exclude_from_sim", text_box.excluded_from_sim);
    at(w, text_box.start, Some(text_box.text.angle));
    w.open("size");
    xy(w, text_box.end - text_box.start, false);
    w.close();
    w.open("margins");
    for margin in text_box.margins {
        iu(w, margin);
    }
    w.close();
    if let Some((columns, rows)) = text_box.span.filter(|_| cell) {
        w.open("span").sym(&columns.to_string()).sym(&rows.to_string()).close();
    }
    if !cell {
        write_stroke(w, &text_box.stroke);
    }
    write_fill(w, &text_box.fill);
    write_effects(w, &text_box.text);
    uuid(w, text_box.uuid);
    w.close();
}

fn save_table(w: &mut Writer, table: &Table) {
    w.open("table");
    w.open("column_count").sym(&table.column_count.to_string()).close();
    w.open("border");
    format_bool(w, "external", table.stroke_external);
    format_bool(w, "header", table.stroke_header_separator);
    if table.stroke_external || table.stroke_header_separator {
        write_stroke(w, &table.border_stroke);
    }
    w.close();
    w.open("separators");
    format_bool(w, "rows", table.stroke_rows);
    format_bool(w, "cols", table.stroke_columns);
    if table.stroke_rows || table.stroke_columns {
        write_stroke(w, &table.separators_stroke);
    }
    w.close();
    w.open("column_widths");
    for col in 0..table.column_count {
        iu(w, table.column_widths.get(&col).copied().unwrap_or(0));
    }
    w.close();
    w.open("row_heights");
    for row in 0..table.row_count() {
        iu(w, table.row_heights.get(&row).copied().unwrap_or(0));
    }
    w.close();
    uuid(w, table.uuid);
    w.open("cells");
    for cell in &table.cells {
        save_text_box(w, cell, true);
    }
    w.close();
    w.close();
}

fn save_group(w: &mut Writer, group: &Group) {
    if group.members.is_empty() {
        return;
    }
    w.open("group").string(&group.name);
    uuid(w, group.uuid);
    if let Some(lib_id) = &group.design_block {
        w.open("lib_id").raw(&format!("\"{}\"", lib_id.format())).close();
    }
    let mut members: Vec<String> = group.members.iter().map(Kiid::to_string).collect();
    members.sort();
    w.open("members");
    for member in &members {
        w.string(member);
    }
    w.close();
    w.close();
}
