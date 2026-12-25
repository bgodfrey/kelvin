// Port of KiCad 10.0.8 common/widgets/panel_design_block_chooser.cpp over the engine's design block queries: the
// library tree with its search and the actions of the design block panel.

use kelvin_engine::kiid::Kiid;
use kelvin_app::canvas::CANVAS_MARK;
use rune::{Color, Cursor, El, TextEdit, col, edit_access, el, row, spacer, text, text_input};
use serde_json::{Value, json};

use super::chrome::{Cut, face, group_label, icon_button};
use super::keymap::Action;
use super::palette;
use super::{PREVIEW, State, View, icons, tools};
use crate::theme::{motion, radius, space, text as ty};
use crate::shell::feedback::Kind;

pub const WIDTH: f32 = super::hierarchy::WIDTH;
const VISIBLE_ROWS: f32 = 9.0;
const PREVIEW_H: f32 = 160.0;
const WIDE_W: f32 = WIDTH - 2.0 * 8.0;
const BUTTON_W: f32 = (WIDE_W - 4.0) / 2.0;

pub struct Panel {
    pub filter: TextEdit,
    pub libraries: Vec<String>,
    pub blocks: Vec<Block>,
    pub selected: Option<String>,
    pub drawn: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub id: String,
    pub library: String,
    pub name: String,
    pub description: String,
    pub keywords: String,
    pub has_schematic: bool,
    pub has_board: bool,
}

impl Panel {
    fn shown(&self) -> impl Iterator<Item = &Block> {
        let wanted = self.filter.text.trim().to_lowercase();
        self.blocks.iter().filter(move |block| [&block.name, &block.library, &block.description, &block.keywords].iter().any(|field| field.to_lowercase().contains(&wanted)))
    }

    fn recent<'a>(&'a self, history: &'a [String]) -> Vec<&'a Block> {
        let shown: Vec<&Block> = self.shown().collect();
        history.iter().filter_map(|id| shown.iter().copied().find(|block| &block.id == id)).collect()
    }

    pub fn block(&self) -> Option<&Block> {
        self.selected.as_ref().and_then(|id| self.blocks.iter().find(|block| &block.id == id))
    }
}

const HISTORY: usize = 7;
const RECENT: &str = "Recently Used";

pub fn toggle(s: &mut State) {
    if let Some(panel) = s.design_blocks.take() {
        s.tools.design_block_search = panel.filter.text.clone();
        return;
    }
    if s.engine.is_none() {
        return;
    }
    s.design_blocks = Some(Box::new(Panel { filter: TextEdit::new(&s.tools.design_block_search), libraries: Vec::new(), blocks: Vec::new(), selected: None, drawn: false }));
    reload(s);
}

pub fn reload(s: &mut State) {
    let Some(engine) = s.engine.as_ref() else { return };
    let libraries = engine.query("design_block.libraries", &json!({})).ok();
    let list = engine.query("design_block.list", &json!({})).ok();
    let Some(panel) = s.design_blocks.as_mut() else { return };
    let text = |entry: &Value, key: &str| entry[key].as_str().unwrap_or_default().to_owned();
    panel.libraries = libraries.iter().flat_map(|reply| reply["libraries"].as_array().into_iter().flatten()).map(|entry| text(entry, "nickname")).collect();
    panel.blocks = list
        .iter()
        .flat_map(|reply| reply["blocks"].as_array().into_iter().flatten())
        .map(|entry| Block {
            id: text(entry, "id"),
            library: text(entry, "library"),
            name: text(entry, "name"),
            description: text(entry, "description"),
            keywords: text(entry, "keywords"),
            has_schematic: entry["has_schematic"] == true,
            has_board: entry["has_board"] == true,
        })
        .collect();
    if panel.block().is_none() {
        panel.selected = None;
    }
    let selected = panel.selected.clone();
    draw_preview(s, selected);
}

fn draw_preview(s: &mut State, id: Option<String>) {
    let on_board = s.ui.view == View::Board;
    let wanted = id.filter(|id| s.design_blocks.as_ref().is_some_and(|panel| panel.blocks.iter().any(|block| &block.id == id && if on_board { block.has_board } else { block.has_schematic })));
    let drawn = super::chooser::draw_block_preview(s, wanted);
    if let Some(panel) = s.design_blocks.as_mut() {
        panel.drawn = drawn;
    }
}

fn select(s: &mut State, id: &str) {
    if let Some(panel) = s.design_blocks.as_mut() {
        panel.selected = Some(id.to_owned());
    }
    draw_preview(s, Some(id.to_owned()));
}

fn open_command(s: &mut State, command: &str, presets: &[(&str, String)]) {
    palette::open_form(s, command);
    let Some(form) = s.palette.form.as_mut() else { return };
    for (name, value) in presets {
        form.fill(name, value);
    }
    s.ui.palette_open = true;
    palette::form::check(s);
}

fn current_sheet(s: &State) -> Option<String> {
    s.sheets.as_ref().and_then(|sheets| sheets.entries.get(sheets.current)).map(|entry| entry.path.clone())
}

fn library_for_save(s: &State) -> Option<String> {
    let panel = s.design_blocks.as_ref()?;
    panel.block().map(|block| block.library.clone()).or_else(|| panel.libraries.first().cloned())
}

fn place(s: &mut State, sheet: bool) {
    let Some(id) = s.design_blocks.as_ref().and_then(|panel| panel.block()).map(|block| block.id.clone()) else { return };
    tools::selection_tool(s);
    if s.ui.view == View::Board {
        tools::start_board_block(s, id, false);
    } else {
        tools::start_block(s, id, sheet);
    }
}

fn linked_group(s: &State) -> Option<Kiid> {
    if s.ui.view == View::Schematic {
        return linked_sheet_group(s);
    }
    let board = s.board()?;
    let [only] = s.shown_selection()[..] else { return None };
    board.groups.iter().find(|group| group.uuid == only && group.lib_id.is_some()).map(|group| group.uuid)
}

pub(super) fn has_linked_group(s: &State) -> bool {
    linked_group(s).is_some()
}

fn linked_sheet_group(s: &State) -> Option<Kiid> {
    use kelvin_engine::sch::screen::SchItem;
    let group = s.selected_group()?;
    let design = s.engine.as_ref()?.design();
    let (doc, _) = design.find_one(group).ok()?;
    design.screen(doc).items.iter().find_map(|item| match item {
        SchItem::Group(found) if found.uuid == group && found.design_block.is_some() => Some(group),
        _ => None,
    })
}

pub(super) fn place_linked(s: &mut State) {
    let Some(group) = linked_group(s) else { return };
    tools::selection_tool(s);
    if s.ui.view == View::Schematic {
        tools::start_linked_sheet_block(s, group.to_string());
    } else {
        tools::start_board_block(s, group.to_string(), true);
    }
}

fn save_to_linked(s: &mut State) {
    let Some(group) = linked_group(s) else { return };
    open_command(s, "design_block.save_to_linked", &[("group", group.to_string())]);
}

fn save(s: &mut State, command: &str) {
    let Some(library) = library_for_save(s) else {
        s.say(Kind::Refusal { near: None }, "No design block library", "Create a design block library first.");
        return;
    };
    let mut presets = vec![("library", library)];
    if command == "design_block.save_sheet" {
        presets.extend(current_sheet(s).map(|sheet| ("sheet", sheet)));
    }
    open_command(s, command, &presets);
}

fn update(s: &mut State, command: &str) {
    let Some(id) = s.design_blocks.as_ref().and_then(|panel| panel.block()).map(|block| block.id.clone()) else { return };
    let mut presets = vec![("block", id)];
    if command == "design_block.update_from_sheet" {
        presets.extend(current_sheet(s).map(|sheet| ("sheet", sheet)));
    }
    open_command(s, command, &presets);
}

pub(crate) fn selected_block(s: &State) -> Option<String> {
    s.design_blocks.as_ref().and_then(|panel| panel.block()).map(|block| block.id.clone())
}

fn properties(s: &mut State) {
    let Some(id) = s.design_blocks.as_ref().and_then(|panel| panel.block()).map(|block| block.id.clone()) else { return };
    crate::dialogs::pcb::design_block_properties::open(s, &id);
}

fn act_on_block(s: &mut State, command: &str) {
    let Some(id) = s.design_blocks.as_ref().and_then(|panel| panel.block()).map(|block| block.id.clone()) else { return };
    open_command(s, command, &[("block", id)]);
}

fn block_row(s: &State, block: &Block, group: &str) -> El {
    let c = &s.theme.c;
    let lit = s.design_blocks.as_ref().is_some_and(|panel| panel.selected.as_deref() == Some(block.id.as_str()));
    let (id, placed) = (block.id.clone(), block.id.clone());
    row().key(format!("design-block{group}-{}", block.id))
        .h(space::ROW_H)
        .pl(16.0)
        .pr(space::ROW_PAD)
        .gap(8.0)
        .items_center()
        .radius(radius::ROW)
        .fill(if lit { c.accent_wash } else { Color::TRANSPARENT })
        .motion(motion::FAST)
        .cursor(Cursor::Pointer)
        .role("button")
        .label(format!("Design block {}", block.name))
        .on_press(move |s: &mut State| select(s, &id))
        .on_double_press(move |s: &mut State| double_press(s, &placed))
        .child(Cut::Middle.text(block.name.clone()).font(if lit { ty::LABEL_STRONG } else { ty::LABEL }).color(c.ink).min_w(0.0).grow(1.0))
}

fn double_press(s: &mut State, id: &str) {
    select(s, id);
    let placeable = s.design_blocks.as_ref().and_then(|panel| panel.block()).is_some_and(|block| if s.ui.view == View::Board { block.has_board } else { block.has_schematic });
    if placeable {
        place(s, false);
        s.tools.design_block_history.retain(|known| known != id);
        s.tools.design_block_history.insert(0, id.to_owned());
        s.tools.design_block_history.truncate(HISTORY);
    }
}

fn tree(s: &State, panel: &Panel) -> El {
    let c = &s.theme.c;
    let shown: Vec<&Block> = panel.shown().collect();
    let filtering = !panel.filter.text.trim().is_empty();
    let mut list = col().key("design-blocks-list").px(4.0).pb(4.0);
    let recent = panel.recent(&s.tools.design_block_history);
    if !recent.is_empty() {
        list = list.child(group_label(c, RECENT)).children(recent.into_iter().map(|block| block_row(s, block, "-recent")));
    }
    for library in &panel.libraries {
        let mine: Vec<&&Block> = shown.iter().filter(|block| &block.library == library).collect();
        if filtering && mine.is_empty() {
            continue;
        }
        list = list.child(group_label(c, &format!("{library} \u{b7} {}", mine.len()))).children(mine.into_iter().map(|block| block_row(s, block, "")));
    }
    let note = match (panel.libraries.is_empty(), shown.is_empty(), filtering) {
        (true, _, _) => Some("No design block library exists yet.".to_owned()),
        (false, true, true) => Some(format!("No design block matches \u{201c}{}\u{201d}.", panel.filter.text.trim())),
        (false, true, false) => Some("The libraries hold no design block. Save a sheet or a selection as one.".to_owned()),
        _ => None,
    };
    list = list.children(note.map(|note| col().px(12.0).py(8.0).child(text(note).font(ty::LABEL).color(c.ink_muted).wrap())));
    crate::shell::chrome::scrolled(list.max_h(space::ROW_H * VISIBLE_ROWS + 40.0))
}

fn detail(s: &State, panel: &Panel) -> Option<El> {
    let c = &s.theme.c;
    let block = panel.block()?;
    let kinds = match (block.has_schematic, block.has_board) {
        (true, true) => "Schematic and layout",
        (true, false) => "Schematic",
        (false, true) => "Layout",
        (false, false) => "Empty",
    };
    let line = |value: &str| text(value.to_owned()).font(ty::LABEL).color(c.ink_muted).wrap();
    Some(
        col()
            .key("design-block-detail")
            .px(12.0)
            .py(8.0)
            .gap(2.0)
            .border_sides([0.5, 0.0, 0.0, 0.0], c.rule)
            .children((if s.ui.view == View::Board { block.has_board } else { block.has_schematic }).then(|| {
                el().key("design-block-preview")
                    .w_full()
                    .h(PREVIEW_H)
                    .mb(6.0)
                    .radius(radius::ROW)
                    .fill(c.well)
                    .clip_rounded(radius::ROW)
                    .children(panel.drawn.then(|| rune::effect(CANVAS_MARK + PREVIEW as u32).w_full().h_full()))
            }))
            .child(text(block.id.clone()).font(ty::LABEL_STRONG).color(c.ink).wrap())
            .children((!block.description.is_empty()).then(|| line(&block.description)))
            .children((!block.keywords.is_empty()).then(|| line(&format!("Keywords: {}", block.keywords))))
            .child(line(kinds)),
    )
}

fn button(s: &State, key: &str, label: &str, enabled: bool, press: impl Fn(&mut State) + 'static) -> El {
    sized_button(s, key, label, enabled, BUTTON_W, press)
}

fn sized_button(s: &State, key: &str, label: &str, enabled: bool, width: f32, press: impl Fn(&mut State) + 'static) -> El {
    let button = super::chrome::button_if(&s.theme.kit, format!("design-blocks-{key}"), label, super::chrome::Weight::Secondary, enabled).w(width);
    if enabled { button.on_press(move |s: &mut State| press(s)) } else { button.help(why_not(s, key)) }
}

fn why_not(s: &State, key: &str) -> &'static str {
    match key {
        "place" => "Choose a design block that has a layout for this view.",
        "place-sheet" if s.ui.view == View::Board => "Place as sheet works on the schematic.",
        "place-sheet" => "Choose a design block that has a schematic.",
        "place-linked" | "save-linked" => "Select a group that is linked to a design block.",
        "save-selection" if s.design_blocks.as_ref().is_some_and(|panel| panel.libraries.is_empty()) => "Create a design block library first.",
        "save-selection" => "Select items on the canvas first.",
        "save-sheet" | "save-board" => "Create a design block library first.",
        "update-selection" => "Choose a design block and select items first.",
        _ => "Choose a design block first.",
    }
}

pub(crate) fn create_library(s: &mut State) {
    let path = s.engine.as_ref().and_then(|engine| engine.project.as_ref()).map(|project| project.dir().join("Blocks.kicad_blocks").to_string_lossy().into_owned()).unwrap_or_else(|| "Blocks.kicad_blocks".to_owned());
    open_command(s, "design_block.create_library", &[("path", path)]);
}

fn actions(s: &State, panel: &Panel) -> El {
    let chosen = panel.block().is_some();
    let on_board = s.ui.view == View::Board;
    let has_library = !panel.libraries.is_empty();
    let placeable = panel.block().is_some_and(|block| if on_board { block.has_board } else { block.has_schematic });
    let linked = linked_group(s).is_some();
    let selected = !s.shown_selection().is_empty();
    let pair = |left: El, right: El| row().gap(4.0).child(left).child(right);
    let save_here = if on_board {
        button(s, "save-board", "Save board", has_library, |s| save(s, "design_block.save_board"))
    } else {
        button(s, "save-sheet", "Save sheet", has_library, |s| save(s, "design_block.save_sheet"))
    };
    let update_here = if on_board {
        sized_button(s, "update-board", "Update from board", chosen, WIDE_W, |s| update(s, "design_block.update_from_board"))
    } else {
        sized_button(s, "update-sheet", "Update from current sheet", chosen, WIDE_W, |s| update(s, "design_block.update_from_sheet"))
    };
    let place_sheet = button(s, "place-sheet", "Place as sheet", !on_board && placeable, |s| place(s, true));
    let library_button = if has_library {
        sized_button(s, "new-library", "New library", true, WIDE_W, |s| open_command(s, "design_block.create_library", &[]))
    } else {
        super::chrome::button_if(&s.theme.kit, "design-blocks-new-library", "Create library\u{2026}", super::chrome::Weight::Primary, true).w(WIDE_W).on_press(|s: &mut State| create_library(s))
    };
    col()
        .key("design-block-actions")
        .padding(8.0)
        .gap(4.0)
        .border_sides([0.5, 0.0, 0.0, 0.0], s.theme.c.rule)
        .children((!has_library).then(|| text("Create a design block library to save a block.").font(ty::LABEL).color(s.theme.c.ink_muted)))
        .child(pair(button(s, "place", "Place", placeable, |s| place(s, false)), place_sheet))
        .child(pair(button(s, "place-linked", "Place linked", linked, place_linked), save_here))
        .child(pair(button(s, "save-selection", "Save selection", has_library && selected, |s| save(s, "design_block.save_selection")), button(s, "properties", "Properties", chosen, properties)))
        .child(update_here)
        .child(sized_button(s, "update-selection", "Update from selection", chosen && selected, WIDE_W, |s| update(s, "design_block.update_from_selection")))
        .child(sized_button(s, "save-linked", "Save group to its linked block", linked, WIDE_W, save_to_linked))
        .child(pair(
            button(s, "delete", "Delete", chosen, |s| act_on_block(s, "design_block.delete")),
            el().w(BUTTON_W),
        ))
        .child(library_button)
}

pub fn view(s: &State) -> Option<El> {
    let panel = s.design_blocks.as_ref()?;
    let c = &s.theme.c;
    let header = row()
        .h(space::CONTROL)
        .pl(12.0)
        .pr(4.0)
        .gap(2.0)
        .items_center()
        .child(text("Design Blocks").font(ty::LABEL_STRONG).color(c.ink))
        .child(text(panel.blocks.len().to_string()).font(ty::FIGURE).color(c.ink).ml(6.0))
        .child(spacer())
        .child(
            icon_button(c, "design-blocks-hide".into(), &icons::PANEL_HIDE, space::ROW_H, false)
                .label("Hide Design Blocks")
                .help("Hide Design Blocks")
                .on_press(|s: &mut State| s.run(Action::ToggleDesignBlocks)),
        );
    let filter = text_input(&panel.filter, ty::LABEL).color(c.ink)
        .key("design-blocks-filter")
        .label("Filter design blocks")
        .single_line()
        .min_w(0.0)
        .placeholder("Search design blocks", c.ink_muted)
        .caret(c.accent, c.accent_wash)
        .on_edit(edit_access(|s: &mut State| &mut s.design_blocks.as_mut().expect("the panel is open while its input shows").filter));
    Some(
        super::chrome::panel(c)
            .key("design-blocks")
            .w_full()
            .child(face(col(), "design-blocks-face").child(header).child(col().px(8.0).pb(4.0).child(row().h(space::CONTROL - 8.0).px(8.0).items_center().radius(radius::ROW).fill(c.well).child(filter.grow(1.0)))).child(tree(s, panel)).children(detail(s, panel)).child(actions(s, panel))),
    )
}

fn second_block(s: &mut State) {
    let symbols: Vec<String> = s.engine.as_ref().and_then(|engine| {
        let design = engine.design();
        let schematic = design.schematic.as_ref()?;
        let sheets = s.sheets.as_ref()?;
        Some(sheets.screen(schematic).items.iter().filter_map(|item| match item {
            kelvin_engine::sch::screen::SchItem::Symbol(symbol) => Some(symbol.uuid.to_string()),
            _ => None,
        }).take(3).collect())
    }).unwrap_or_default();
    if symbols.len() < 3 {
        eprintln!("kelvin: scene set-up sheet-design-blocks: the sheet holds fewer than three symbols to save");
        return;
    }
    s.run_command("design_block.save_selection", json!({ "ids": symbols, "library": "Blocks", "name": "Programmer", "description": "The first three symbols of the programmer", "keywords": "pic programmer", "overwrite": true }));
}

pub fn scene(s: &mut State) {
    super::chooser::make_blocks(s);
    second_block(s);
    toggle(s);
    if s.design_blocks.as_ref().is_some_and(|panel| panel.blocks.is_empty()) {
        eprintln!("kelvin: scene set-up sheet-design-blocks: the Blocks library holds no design block");
    }
    let first = s.design_blocks.as_ref().and_then(|panel| panel.blocks.first()).map(|block| block.id.clone());
    if let Some(id) = first {
        select(s, &id);
    }
}

pub fn properties_scene(s: &mut State) {
    scene(s);
    properties(s);
    for (name, value) in [("Manufacturer", "Acme"), ("Voltage", "5 V"), ("Package", "DIP")] {
        (crate::dialogs::pcb::DESIGN_BLOCK_PROPERTIES.buttons[0].press)(s);
        if let Some(form) = s.palette.form.as_mut() {
            form.fill("edit_name", name);
            form.fill("edit_value", value);
        }
        crate::shell::palette::form::changed(s, "edit_name");
    }
}

pub fn board_scene(s: &mut State) {
    super::chooser::make_blocks(s);
    s.set_view(View::Board);
    for (command, args) in [
        ("design_block.save_board", json!({ "library": "Blocks", "name": "Programmer", "description": "The whole programmer board", "keywords": "pic programmer", "overwrite": true })),
        ("design_block.save_board", json!({ "library": "Blocks", "name": "Sockets", "description": "The sockets of the programmer", "keywords": "socket connector", "overwrite": true })),
    ] {
        s.run_command(command, args);
    }
    toggle(s);
    select(s, "Blocks:Programmer");
}

pub fn board_ghost_scene(s: &mut State) {
    board_scene(s);
    place(s, false);
    super::tools::move_board_block(s, [640.0, 420.0]);
}


pub fn recent_scene(s: &mut State) {
    super::chooser::make_blocks(s);
    second_block(s);
    toggle(s);
    let ids: Vec<String> = s.design_blocks.as_ref().map(|panel| panel.blocks.iter().map(|block| block.id.clone()).collect()).unwrap_or_default();
    s.tools.design_block_history = ids.iter().rev().take(2).cloned().collect();
    if let Some(id) = ids.first() {
        select(s, id);
    }
}
