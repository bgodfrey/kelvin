// Port of KiCad 10.0.8 pcbnew/board.cpp (ResolveTextVar, SetCurrentVariant, GetVariantDescription,
// SynchronizeProperties), pcbnew/footprint.cpp (ResolveTextVar), the GetShownText of pcbnew/pcb_text.cpp,
// pcb_field.cpp, pcb_textbox.cpp and pcb_tablecell.cpp, and the project half of LoadBoard in
// pcbnew/python/scripting/pcbnew_scripting_helpers.cpp.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::Path;

use crate::drawing_sheet::{Clock, PageInfo, ProjectVars};
use crate::font::get_font;
use crate::font::strings::{resolve_text_vars, restore_escaped_markers, unescape_string, ExpandFlags};
use crate::kiid::Kiid;
use crate::project::project_file::ProjectFile;
use crate::text_eval::vcs;

use super::board::Board;
use super::footprint::Footprint;
use super::item::Drawing;
use super::layer::PcbLayerId;
use super::net_settings::NetSettings;
use super::netclass::DEFAULT;
use super::table::Table;
use super::text::{Field, FieldId, Text};
use super::textbox::TextBox;
use super::textbox_geom::corners_in_sequence;

#[derive(Debug, Clone, Default)]
pub struct BoardProject {
    pub vars: ProjectVars,
    pub net_classes: HashMap<String, String>,
}

pub fn set_project(board: &mut Board, path: &Path) {
    set_project_from(board, path, None);
}

pub fn set_project_from(board: &mut Board, path: &Path, open: Option<&ProjectFile>) {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let project_path = path.with_extension("kicad_pro");
    let read = if open.is_some() {
        None
    } else {
        match fs::read_to_string(&project_path) {
            Ok(text) => ProjectFile::load(&text).ok(),
            Err(_) => {
                let legacy = project_path.with_extension("pro");
                fs::read_to_string(&legacy).ok().map(|text| ProjectFile::migrate_from_legacy(&text, &legacy))
            }
        }
    };
    let project_file = open.or(read.as_ref());
    let net_settings = NetSettings::load(project_file, &board.legacy);
    let effective: Vec<crate::pcb::netclass::NetClass> = board.nets.iter().map(|net| net_settings.effective_net_class(net)).collect();
    let net_classes = board.nets.iter().zip(&effective).map(|(net, class)| (net.clone(), class.name())).collect();
    let drills_of = |class: &crate::pcb::netclass::NetClass| (class.via_drill.value.or(net_settings.default_net_class.via_drill.value), class.uvia_drill.value.or(net_settings.default_net_class.uvia_drill.value));
    let mut project_via_drills = HashMap::new();
    let (via, uvia) = drills_of(&net_settings.default_net_class);
    if let (Some(via), Some(uvia)) = (via, uvia) {
        project_via_drills.insert(String::new(), (via, uvia));
    }
    for (net, class) in board.nets.iter().zip(&effective) {
        let (via, uvia) = drills_of(class);
        if let (Some(via), Some(uvia)) = (via, uvia) {
            project_via_drills.insert(net.clone(), (via, uvia));
        }
    }
    board.legacy.project_via_drills = project_via_drills;
    let vcs_hash = vcs::current_hash(&project_path, false);
    let vcs_short_hash = if vcs_hash == "no hash" { vcs_hash.clone() } else { vcs_hash[..8].to_string() };
    let vars = ProjectVars {
        name: project_path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default(),
        text_vars: project_text_vars(&path, project_file).into_iter().collect(),
        vcs_hash,
        vcs_short_hash,
    };
    board.file_name = path.to_string_lossy().into_owned();
    board.project = Some(BoardProject { vars, net_classes });
}

fn project_text_vars(board_path: &Path, project_file: Option<&ProjectFile>) -> BTreeMap<String, String> {
    match project_file {
        Some(file) => file.text_variables(),
        None => fs::read_to_string(board_path.with_extension("pro")).map(|text| legacy_text_vars(&text)).unwrap_or_default(),
    }
}

fn legacy_text_vars(text: &str) -> BTreeMap<String, String> {
    let mut entries = BTreeMap::new();
    let mut in_section = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            in_section = line == "[text_variables]";
        } else if let Some((key, value)) = line.split_once('=').filter(|_| in_section) {
            entries.insert(key.trim().to_string(), value.trim().to_string());
        }
    }
    let mut vars = BTreeMap::new();
    for index in 1.. {
        let Some(entry) = entries.get(&index.to_string()) else { break };
        if let [name, value] = entry.split(':').collect::<Vec<_>>()[..] {
            vars.insert(name.to_string(), value.to_string());
        }
    }
    vars
}

impl Board {
    pub fn synchronize_properties(&mut self) {
        if let Some(project) = &self.project {
            self.properties = project.vars.text_vars.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        }
    }

    pub fn sheet_page_info(&self) -> PageInfo {
        PageInfo::from_stored(&self.page)
    }
}

fn names_another_footprint(text: &str) -> bool {
    let unescaped = unescape_string(text);
    let text = unescaped.as_str();
    if !text.contains("${") {
        return false;
    }
    let mut open = 0;
    let mut rest = text;
    while let Some(next) = rest.chars().next() {
        if let Some(after) = rest.strip_prefix("${") {
            open += 1;
            rest = after;
            continue;
        }
        match next {
            '}' if open > 0 => open -= 1,
            ':' if open > 0 => return true,
            _ => {}
        }
        rest = &rest[next.len_utf8()..];
    }
    false
}

pub fn has_cross_references(board: &Board) -> bool {
    let drawing = |drawing: &Drawing| match drawing {
        Drawing::Text(text) => names_another_footprint(&text.base.text),
        Drawing::TextBox(textbox) => names_another_footprint(&textbox.text.text),
        Drawing::Table(table) => table.cells.iter().any(|cell| names_another_footprint(&cell.textbox.text.text)),
        Drawing::Dimension(dimension) => [Some(&dimension.prefix), Some(&dimension.suffix), dimension.override_text.as_ref(), Some(&dimension.text.base.text)].into_iter().flatten().any(|text| names_another_footprint(text)),
        Drawing::Barcode(barcode) => names_another_footprint(&barcode.text),
        _ => false,
    };
    let title = &board.title_block;
    let project = board.project.iter().flat_map(|project| project.vars.text_vars.values());
    [&title.title, &title.date, &title.revision, &title.company].into_iter().chain(&title.comments).chain(board.properties.values()).chain(project).any(|text| names_another_footprint(text))
        || board.drawings.iter().any(drawing)
        || board.footprints.iter().any(|footprint| {
            footprint.fields.iter().any(|field| names_another_footprint(&field.text.base.text))
                || footprint.variants.iter().flat_map(|variant| variant.fields.values()).any(|text| names_another_footprint(text))
                || footprint.drawings.iter().any(drawing)
        })
}

pub fn board_resolve(board: &Board, token: &mut String, depth: i32) -> bool {
    if let Some((reference, remainder)) = token.clone().split_once(':') {
        match Kiid::parse(reference).and_then(|id| board.footprints.iter().find(|fp| fp.uuid == id)) {
            Some(footprint) => {
                let mut resolved = remainder.to_string();
                if footprint_resolve(board, footprint, &mut resolved, depth + 1) {
                    *token = resolved;
                    return true;
                }
            }
            None => {
                let lower = reference.to_lowercase();
                *token = match board.footprints.iter().find(|fp| fp.reference().to_lowercase() == lower) {
                    Some(footprint) => {
                        let mut resolved = remainder.to_string();
                        if footprint_resolve(board, footprint, &mut resolved, depth + 1) {
                            resolved
                        } else {
                            format!("<Unresolved: {}:{remainder}>", footprint.reference())
                        }
                    }
                    None => format!("<Unknown reference: {reference}>"),
                };
                return true;
            }
        }
    }
    let project = board.project.as_ref().map(|project| &project.vars);
    let value = match token.as_str() {
        "FILENAME" => Some(Path::new(&board.file_name).file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default()),
        "FILEPATH" => Some(board.file_name.clone()),
        "VARIANT" => Some(board.current_variant.clone()),
        "VARIANT_DESC" => Some(board.get_variant_description(&board.current_variant).to_string()),
        "PROJECTNAME" => project.map(|project| project.name.clone()),
        _ => None,
    };
    if let Some(value) = value {
        *token = value;
        return true;
    }
    let var = token.clone();
    let clock = Clock::now();
    let no_project = ProjectVars::default();
    if board.title_block.text_var_resolver(token, project.unwrap_or(&no_project), &clock, ExpandFlags::default()) {
        return true;
    }
    if project.is_some_and(|project| project.text_var_resolver(token, &clock)) {
        return true;
    }
    match board.properties.get(&var) {
        Some(value) => {
            *token = value.clone();
            true
        }
        None => false,
    }
}

pub fn footprint_resolve(board: &Board, footprint: &Footprint, token: &mut String, depth: i32) -> bool {
    let mandatory = |id: FieldId| footprint.fields.iter().find(|field| field.id == id).map(|field| field_shown_text(board, footprint, field, depth + 1));
    match token.as_str() {
        "REFERENCE" => *token = mandatory(FieldId::Reference).unwrap_or_default(),
        "VALUE" => *token = mandatory(FieldId::Value).unwrap_or_default(),
        "LAYER" => *token = board.layer_name(footprint.layer),
        "FOOTPRINT_LIBRARY" => *token = footprint.fpid.library.clone(),
        "FOOTPRINT_NAME" => *token = footprint.fpid.item.clone(),
        pad_token if ["SHORT_NET_NAME(", "NET_NAME(", "NET_CLASS(", "PIN_NAME("].iter().any(|prefix| pad_token.starts_with(prefix)) => {
            let after = pad_token.split_once('(').map_or("", |(_, after)| after);
            let number = after.rsplit_once(')').map_or("", |(before, _)| before);
            let Some(pad) = footprint.pads.iter().find(|pad| pad.number == number) else {
                return board_resolve(board, token, depth + 1);
            };
            let net_name = board.net_name(pad.net);
            *token = if pad_token.starts_with("SHORT_NET_NAME") {
                net_name.rsplit('/').next().unwrap_or("").to_string()
            } else if pad_token.starts_with("NET_NAME") {
                net_name.to_string()
            } else if pad_token.starts_with("NET_CLASS") {
                board.project.as_ref().and_then(|project| project.net_classes.get(net_name)).map_or(DEFAULT.to_string(), String::clone)
            } else {
                pad.pin_function.clone()
            };
        }
        name => match footprint.fields.iter().find(|field| field.name() == name) {
            Some(field) => *token = field_shown_text(board, footprint, field, depth + 1),
            None => return board_resolve(board, token, depth + 1),
        },
    }
    true
}

fn resolve(board: &Board, footprint: Option<&Footprint>, layer: PcbLayerId, text: &str, depth: i32) -> String {
    let resolver = |token: &mut String| -> bool {
        if token == "LAYER" {
            *token = board.layer_name(layer);
            return true;
        }
        if footprint.is_some_and(|footprint| footprint_resolve(board, footprint, token, depth + 1)) {
            return true;
        }
        board_resolve(board, token, depth + 1)
    };
    let mut depth = depth;
    resolve_text_vars(text, Some(&resolver), &mut depth)
}

use crate::ctext::has_text_vars;

pub fn shown_text(board: &Board, footprint: Option<&Footprint>, text: &Text, depth: i32) -> String {
    let mut shown = unescape_string(&text.base.text);
    if has_text_vars(&shown) {
        shown = resolve(board, footprint, text.layer, &shown, depth);
    }
    restore_escaped_markers(&shown)
}

pub fn field_shown_text(board: &Board, footprint: &Footprint, field: &Field, depth: i32) -> String {
    let name = field.name();
    let variant_value = Some(&board.current_variant)
        .filter(|variant| !super::variants::is_default(variant))
        .and_then(|variant| footprint.variant(variant))
        .and_then(|variant| variant.fields.get(&name));
    let mut shown = unescape_string(variant_value.unwrap_or(&field.text.base.text));
    if has_text_vars(&shown) {
        shown = resolve(board, Some(footprint), field.text.layer, &shown, depth);
    }
    restore_escaped_markers(&shown)
}

fn linebreak(board: &Board, textbox: &TextBox, text: &str, pen_width: i32) -> String {
    let t = &textbox.text;
    let corners = corners_in_sequence(&textbox.shape, board.design.max_error, t.angle);
    let mut column_width = (corners[1] - corners[0]).euclidean_norm();
    if t.angle.0 == 0.0 || t.angle.0 == 180.0 {
        column_width -= textbox.margin_left + textbox.margin_right;
    } else {
        column_width -= textbox.margin_top + textbox.margin_bottom;
    }
    get_font(&t.font_name, t.bold, t.italic, &[]).linebreak_text(text, column_width, t.size, pen_width, t.bold, t.italic)
}

pub fn textbox_shown_text(board: &Board, footprint: Option<&Footprint>, textbox: &TextBox, depth: i32) -> String {
    let mut shown = unescape_string(&textbox.text.text);
    if has_text_vars(&shown) {
        shown = resolve(board, footprint, textbox.layer, &shown, depth);
    }
    restore_escaped_markers(&linebreak(board, textbox, &shown, textbox.text.stroke_width))
}

pub fn table_cell_shown_text(board: &Board, footprint: Option<&Footprint>, table: &Table, index: usize, depth: i32) -> String {
    let cell = &table.cells[index].textbox;
    let columns = table.col_count.max(1) as usize;
    let (row, column) = (index / columns, index % columns);
    let resolver = |token: &mut String| -> bool {
        match token.as_str() {
            "ROW" => *token = (row + 1).to_string(),
            "COL" => *token = (column + 1).to_string(),
            "ADDR" => *token = format!("{}{}", char::from(b'A' + (column % 26) as u8), row + 1),
            "LAYER" => *token = board.layer_name(cell.layer),
            _ => {
                return footprint.is_some_and(|footprint| footprint_resolve(board, footprint, token, depth + 1))
                    || board_resolve(board, token, depth + 1);
            }
        }
        true
    };
    let mut shown = unescape_string(&cell.text.text);
    if has_text_vars(&shown) {
        let mut depth = depth;
        shown = resolve_text_vars(&shown, Some(&resolver), &mut depth);
    }
    restore_escaped_markers(&linebreak(board, cell, &shown, cell.text.effective_pen_width()))
}
