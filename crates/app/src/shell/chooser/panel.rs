use rune::{Cursor, El, Key, col, edit_access, el, icon, row, spacer, text, text_input};
use rune_kit::glyphs;
use kelvin_app::canvas::CANVAS_MARK;
use kelvin_engine::library::search::SearchHit;

use super::{Chooser, FILTER, PREVIEW_H, PREVIEW_W, close, footer, note, pick, show_3d, step, reveal, toggle_units, units_of};
use super::super::{PREVIEW, PREVIEW_FOOTPRINT, State};
use crate::theme::{motion, radius, space, step as spacing, text as ty};

const WIDTH: f32 = 560.0;
const WIDTH_WITH_PREVIEW: f32 = 820.0;
pub(super) const DOCK_W: f32 = 340.0;

pub(super) fn tall(s: &State) -> bool {
    s.ui.window_size[1] >= 776.0
}
const BODY_H: f32 = 420.0;
const CHOICE_H: f32 = 44.0;

fn rows(s: &State, chooser: &Chooser, room: f32) -> El {
    let c = &s.theme.c;
    let header_on = chooser.choices.is_empty() && crate::shell::chooser_columns::configurable(chooser) && !(chooser.hits.is_empty() && chooser.online.rows() > 0);
    let columns = crate::shell::chooser_columns::shown(s, chooser);
    let with_description = columns.iter().any(|name| name == "Description");
    let repeated = repeated_names(chooser);
    let fixed = chooser.choices.len().min(chooser.hits.len());
    let name_w = if chooser.docked() { 150.0 } else { 200.0 };
    let choices = (fixed > 0).then(|| col().key("chooser-choices").children((0..fixed).map(|i| choice_row(s, chooser, i))));
    let list = col().key("chooser-rows").growth(rune::GrowthSpec::default()).virtual_rows(chooser.hits.len() - fixed, space::ROW_H, move |_: &State, i| format!("chooser-row-{}", i + fixed).into(), move |s: &State, i| {
        let chooser = s.chooser.as_ref().expect("the chooser owns the list");
        let i = i + fixed;
        let hit = &chooser.hits[i];
        let c = &s.theme.c;
        let lit = i == chooser.cursor;
        let header = hit.lib_id.is_empty() && hit.library.is_empty() && chooser.tree();
        let library = (chooser.browsing() || chooser.grouped()) && hit.lib_id.is_empty() && !hit.library.is_empty();
        let member = chooser.browsing() && !library;
        let base = row()
            .key(format!("chooser-row-{i}"))
            .h(space::ROW_H)
            .px(8.0)
            .gap(8.0)
            .items_center()
            .radius(radius::ROW)
            .motion(motion::FAST)
            .cursor(Cursor::Pointer)
            .fill(if lit { c.accent_wash } else { rune::Color::TRANSPARENT })
            .hover(if lit { c.accent_wash } else { c.hover })
            .press(c.pressed)
            .focus_selected(lit)
            .label(hit.name.clone())
            .on_press_tx(move |s: &mut State, tx| {
                pick(s, Some(i));
                focus_canvas(s, tx);
            });
        let base = if chooser.browsing() { base.on_secondary_press(|s: &mut State, at, _| crate::shell::palette::menu::open_tree_menu(s, [at.x, at.y], None, None)) } else { base };
        if header {
            return base.cursor(Cursor::Default).child(el().grow(1.0).min_w(0.0).child(crate::shell::chrome::Cut::Middle.text(hit.name.clone()).font(ty::LABEL_STRONG).color(c.ink_muted)));
        }
        if library {
            let chevron = icon(if hit.pins == 1 { &glyphs::CHEVRON_DOWN } else { &glyphs::CARET_RIGHT }, 12.0).color(c.ink_muted);
            return base.expanded(hit.pins == 1).child(chevron).child(el().grow(1.0).min_w(0.0).child(crate::shell::chrome::Cut::Middle.text(hit.name.clone()).font(ty::LABEL_STRONG).color(c.ink)));
        }
        let units = if chooser.symbols() { s.engine.as_ref().map_or(0, |engine| units_of(engine.libraries(), hit)) } else { 0 };
        let lead = chooser.symbols().then(|| {
            let cell = el().w(16.0).h(16.0).center();
            if hit.unit > 0 {
                return el().w(16.0).h(16.0);
            }
            if units < 2 {
                return cell;
            }
            let (id, open) = (hit.lib_id.clone(), chooser.units_open.contains(&hit.lib_id));
            cell.key(format!("chooser-units-{i}")).cursor(Cursor::Pointer).role("button").label(if open { "Hide units" } else { "Show units" }).on_press(move |s: &mut State| toggle_units(s, &id)).child(icon(if open { &glyphs::CHEVRON_DOWN } else { &glyphs::CARET_RIGHT }, 12.0).color(c.ink_muted))
        });
        let count = (hit.pins > 0 && hit.unit == 0 && chooser.unfold.is_none() && chooser.blocks.is_none()).then(|| {
            el().w(56.0).justify_end().child(text(note::connections(chooser, hit.pins)).font(ty::FIGURE).color(c.ink))
        });
        base.pl(if member || chooser.grouped() { 28.0 } else { 8.0 })
            .children(lead)
            .child(el().w(if chooser.unfold.is_some() { 130.0 } else { name_w }).child(marked_name(&hit.name, &chooser.filter.text, c).font(if lit { ty::LABEL_STRONG } else { ty::LABEL }).truncate_middle().help_when_truncated(hit.name.clone())))
            .child(el().grow(1.0).min_w(0.0).child(crate::shell::chrome::Cut::Tail.text(if chooser.unfold.is_some() || (with_description && (member || !chooser.browsing())) { described(hit, repeated.contains(hit.name.as_str())) } else if member { String::new() } else { hit.library.clone() }).font(ty::LABEL).color(c.ink_muted)))
            .children(count)
    });
    let header = header_on.then(|| {
        let libraries = chooser.tree() && chooser.hits.iter().all(|hit| hit.lib_id.is_empty());
        let header = row().key("chooser-header").h(space::ROW_H).px(8.0).gap(8.0).items_center().on_secondary_press(|s: &mut State, at, _| crate::shell::chooser_columns::menu(s, [at.x, at.y])).child(el().w(name_w).child(text(if libraries { "Libraries" } else { "Item" }).font(ty::LABEL).color(c.ink_muted)));
        if with_description && !libraries { header.child(el().grow(1.0).min_w(0.0).child(text("Description").font(ty::LABEL).color(c.ink_muted))) } else { header.child(el().grow(1.0)) }
    });
    let viewport = crate::shell::chrome::scrolled(col().key("chooser-list").grow(1.0).min_h(0.0))
        .children(choices).child(list).children(crate::shell::chooser_online::section(s, chooser)).children(note::detail(s, chooser));
    col().grow(1.0).min_w(0.0).h(room).children(header).child(viewport)
}

fn choice_row(s: &State, chooser: &Chooser, i: usize) -> El {
    let c = &s.theme.c;
    let choice = &chooser.choices[i];
    let lit = i == chooser.cursor;
    let found = choice.availability == super::Availability::Checking || chooser.placeable(choice);
    let detail = &choice.label;
    let name = if found { choice.kind.name().to_owned() } else { format!("{} · unavailable locally", choice.kind.name()) };
    col()
        .key(format!("chooser-row-{i}"))
        .h(CHOICE_H)
        .px(8.0)
        .justify_center()
        .radius(radius::ROW)
        .motion(motion::FAST)
        .cursor(Cursor::Pointer)
        .fill(if lit { c.accent_wash } else { rune::Color::TRANSPARENT })
        .hover(if lit { c.accent_wash } else { c.hover })
        .press(c.pressed)
        .focus_selected(lit)
        .role("option")
        .label(format!("{name} {detail}"))
        .on_press_tx(move |s: &mut State, tx| {
            super::select_at(s, i);
            tx.focus(FILTER, false);
        })
        .on_double_press_tx(move |s: &mut State, tx| {
            pick(s, Some(i));
            focus_canvas(s, tx);
        })
        .child(text(name).font(ty::LABEL_STRONG).color(if found { c.ink } else { c.ink_muted }))
        .child(crate::shell::chrome::Cut::Tail.text(detail.clone()).font(ty::LABEL).color(c.ink_muted))
}

fn repeated_names(chooser: &Chooser) -> std::collections::HashSet<String> {
    let (mut seen, mut repeated) = (std::collections::HashSet::new(), std::collections::HashSet::new());
    if chooser.tree() || chooser.unfold.is_some() {
        return repeated;
    }
    for hit in chooser.hits.iter().filter(|hit| hit.unit == 0 && !hit.lib_id.is_empty()) {
        if !seen.insert(hit.name.as_str()) {
            repeated.insert(hit.name.clone());
        }
    }
    repeated
}

fn described(hit: &SearchHit, repeated: bool) -> String {
    match (repeated && !hit.library.is_empty(), hit.description.is_empty()) {
        (false, _) => hit.description.clone(),
        (true, true) => hit.library.clone(),
        (true, false) => format!("{}: {}", hit.library, hit.description),
    }
}

fn marks(name: &str, filter: &str) -> Vec<(usize, usize)> {
    let lowered = name.to_lowercase();
    if lowered.len() != name.len() {
        return Vec::new();
    }
    let mut marks: Vec<(usize, usize)> = filter.split_whitespace().map(str::to_lowercase).filter_map(|word| lowered.find(&word).map(|at| (at, at + word.len()))).collect();
    marks.sort_unstable();
    marks
}

fn marked_name(name: &str, filter: &str, c: &crate::theme::Colors) -> El {
    let spans = marks(name, filter).into_iter().map(|(start, end)| rune::Span { start: start as u32, end: end as u32, color: Some(c.accent), ..rune::Span::default() }).collect();
    rune::rich(name.to_owned(), spans).font(ty::LABEL).color(c.ink)
}

fn tab(key: &'static str, label: &'static str, on: bool, three: bool, c: &crate::theme::Colors) -> El {
    row().key(key)
        .h(24.0)
        .px(spacing::S2H)
        .items_center()
        .radius(radius::ROW)
        .fill(if on { c.active } else { rune::Color::TRANSPARENT })
        .border(0.5, if on { c.edge } else { c.rule })
        .hover(c.hover).press(c.pressed)
        .cursor(Cursor::Pointer)
        .focusable(true)
        .role("tab")
        .checked(on)
        .on_press_tx(move |s: &mut State, tx| {
            tx.instant();
            show_3d(s, three);
        })
        .child(text(label).font(ty::LABEL_STRONG).color(if on { c.ink } else { c.ink_muted }))
}

fn preview(s: &State, chooser: &Chooser) -> El {
    if let Some(online) = crate::shell::chooser_online::preview(s, chooser, PREVIEW_W, PREVIEW_H) {
        return online;
    }
    let c = &s.theme.c;
    if let Some(choice) = chooser.choice() {
        use kelvin_engine::library::LibraryKind;
        let missing = match choice.availability {
            super::Availability::MissingSymbol => Some((LibraryKind::Symbol, &choice.symbol, "Manage symbol libraries")),
            super::Availability::MissingFootprint => Some((LibraryKind::Footprint, &choice.footprint, "Manage footprint libraries")),
            _ => None,
        };
        if let Some((kind, id, label)) = missing {
            let manage = rune_kit::Button::new(label).variant(rune_kit::ButtonVariant::Neutral)
                .on_press(move |s: &mut State| {
                    if let Some(chooser) = &mut s.chooser {
                        chooser.resume_filter = true;
                    }
                    s.open_library_tables(kind);
                })
                .build(&s.theme.kit).key("chooser-manage-library");
            return col().w(300.0).gap(spacing::S2)
                .child(text(format!("Couldn’t load {id}.")).font(ty::LABEL).color(c.ink).wrap())
                .child(row().child(manage));
        }
    }
    let hit = chooser.hit();
    let preview3d = &s.viewer3d.preview;
    let shows_model = chooser.footprints && chooser.tab3d && preview3d.built.is_some() && hit.is_some_and(|hit| hit.lib_id == preview3d.lib_id);
    let none_selected = (chooser.footprints && !chooser.tab3d && !chooser.drawn && !chooser.footprint_status.is_empty()).then(|| text(chooser.footprint_status).font(ty::LABEL).color(c.ink_muted).wrap());
    let note = (chooser.footprints && chooser.tab3d && !shows_model).then(|| {
        let words = match (&preview3d.failed, preview3d.building()) {
            (Some(message), _) => message.clone(),
            (None, true) => "Building the 3D view".to_owned(),
            (None, false) => "Choose a footprint to see it in 3D".to_owned(),
        };
        text(words).font(ty::LABEL).color(c.ink_muted).wrap()
    });
    let tall = tall(s);
    let (w, h) = chooser.preview_size(tall);
    let well = el()
        .key("chooser-preview")
        .size(w as f32, h as f32)
        .radius(radius::ROW)
        .fill(c.well)
        .clip_rounded(radius::ROW)
        .center()
        .children(if chooser.tab3d && chooser.footprints { shows_model.then(crate::shell::viewer3d::preview::slot) } else { chooser.drawn.then(|| rune::effect(CANVAS_MARK + PREVIEW as u32).w_full().h_full()) })
        .children(note)
        .children(none_selected)
        .children((chooser.symbols() && !chooser.drawn && !chooser.symbol_status.is_empty()).then(|| text(chooser.symbol_status.clone()).font(ty::LABEL).color(c.ink_muted).wrap()));
    let footprint_well = (chooser.symbols() && s.ui.eeschema.appearance_footprint_preview && (!chooser.docked() || chooser.paired_preview() || !chooser.footprint.is_empty())).then(|| {
        let (w, h) = chooser.pad_size(tall);
        el().key("chooser-footprint-preview")
            .size(w as f32, h as f32)
            .radius(radius::ROW)
            .fill(c.well)
            .clip_rounded(radius::ROW)
            .center()
            .children(chooser.footprint_drawn.then(|| rune::effect(CANVAS_MARK + PREVIEW_FOOTPRINT as u32).w_full().h_full()))
            .children((!chooser.footprint_drawn && !chooser.footprint_status.is_empty()).then(|| text(chooser.footprint_status).font(ty::LABEL).color(c.ink_muted).wrap()))
    });
    let line = |label: &'static str, value: String| {
        col()
            .gap(spacing::HAIR)
            .child(text(label).font(ty::LABEL).color(c.ink_muted))
            .child(text(value).font(ty::LABEL).color(c.ink).wrap())
    };
    let tabs = chooser.footprints.then(|| {
        row().gap(spacing::S1H).child(tab("chooser-tab-2d", "Footprint", !chooser.tab3d, false, c)).child(tab("chooser-tab-3d", "3D", chooser.tab3d, true, c))
    });
    let preview = col().gap(4.0).children(tabs).child(well);
    if let Some(choice) = chooser.choice().filter(|_| chooser.paired_preview()) {
        let info = |name: &'static str, value: String| {
            row().gap(spacing::S2).items_center()
                .child(el().w(68.0).child(text(name).font(ty::LABEL).color(c.ink_muted)))
                .child(el().min_w(0.0).grow(1.0).child(crate::shell::chrome::Cut::Middle.text(value.clone()).font(ty::LABEL).color(c.ink).help_when_truncated(value)))
        };
        let identity = if chooser.footprints {
            info("Reference", crate::shell::tools::footprint_place::next_reference(s, choice.kind))
        } else {
            info("Symbol", choice.symbol.clone())
        };
        return col().key("chooser-detail").w(300.0).gap(spacing::S2)
            .child(if tall { col() } else { row() }.gap(spacing::S2).justify_center().child(preview).children(footprint_well))
            .child(identity)
            .children(choice.value.as_ref().map(|value| info("Value", value.clone())))
            .child(info("Footprint", choice.footprint.clone()));
    }
    let mut details = col().key("chooser-detail").gap(8.0).w(PREVIEW_W).child(preview).children(footprint_well);
    if let Some(hit) = hit.filter(|hit| !hit.lib_id.is_empty()) {
        let library = if hit.library.is_empty() { &hit.lib_id } else { &hit.library };
        let meta = if hit.pins == 0 { library.clone() } else { format!("{library} · {}", note::connections(chooser, hit.pins)) };
        details = details.child(col().gap(spacing::HAIR)
            .child(text(hit.name.clone()).font(ty::LABEL_STRONG).color(c.ink).wrap())
            .child(text(meta).help(hit.lib_id.clone()).font(ty::LABEL).color(c.ink_muted).wrap()));
        if let Some(value) = chooser.choice().filter(|_| !chooser.footprints).and_then(|choice| choice.value.clone()) {
            details = details.child(line("Value", value));
        }
        if !hit.description.is_empty() {
            details = details.child(line("Description", hit.description.clone()));
        }
        if !hit.keywords.is_empty() {
            details = details.child(line("Keywords", hit.keywords.clone()));
        }
        if !chooser.footprint.is_empty() {
            details = details.child(line("Footprint", chooser.footprint.clone()));
        }
    }
    details
}

pub(super) fn focus_canvas(s: &State, tx: &mut rune::Tx) {
    if s.chooser.is_none() && let Some(canvas) = crate::shell::canvas_key(s) {
        tx.instant();
        tx.focus(canvas, false);
    }
}

pub fn view(s: &State, window_h: f32) -> Option<El> {
    let chooser = s.chooser.as_ref()?;
    let c = &s.theme.c;
    let input = text_input(&chooser.filter, ty::BODY).color(c.ink)
        .key(FILTER)
        .label(if chooser.unfold.is_some() { "Filter members" } else if chooser.blocks.is_some() { "Filter design blocks" } else if chooser.footprints { "Filter footprints" } else { "Filter symbols" })
        .single_line()
        .autofocus()
        .grow(1.0)
        .min_w(0.0)
        .placeholder(if chooser.unfold.is_some() { "Filter members" } else if chooser.blocks.is_some() { "Search design blocks" } else if chooser.footprints { "Search footprints or paste an LCSC number" } else if chooser.power { "Search symbols" } else { "Search symbols or paste an LCSC number" }, c.ink_muted)
        .caret(c.accent, c.text_selection)
        .on_edit(edit_access(|s: &mut State| &mut s.chooser.as_mut().expect("the chooser is open while its input shows").filter))
        .on_input_change(super::lookup::input_changed)
        .on_input_key(|s: &mut State, ev, tx| match ev.key {
            Key::Down | Key::Up => { step(s, if ev.key == Key::Down { 1 } else { -1 }); reveal(s, tx); true }
            Key::Enter => {
                tx.instant();
                pick(s, None);
                focus_canvas(s, tx);
                true
            }
            Key::Escape => {
                tx.instant();
                if !crate::shell::chooser_online::cancel(s) { close(s); }
                focus_canvas(s, tx);
                true
            }
            _ => false,
        });
    let title = match (&chooser.unfold, &chooser.blocks, chooser.power) {
        (None, None, false) if chooser.docked() && !chooser.footprints => "Place symbol",
        (Some(_), _, _) => "Unfold from bus",
        (_, Some(blocks), _) if blocks.sheet => "Draw sheet from design block",
        (_, Some(_), _) => "Place design block",
        (None, None, _) if chooser.footprints => if chooser.for_field.is_some() { "Choose footprint" } else { "Place footprint" },
        (None, None, true) => "Choose Power Symbol",
        (None, None, false) => "Choose Symbol",
    };
    let loaded = chooser.grouped().then(|| {
        let digits = s.engine.as_ref().map_or(0, |engine| engine.libraries().listed_symbol_count()).to_string();
        text(format!("{} symbols", digits.as_bytes().rchunks(3).rev().map(|group| std::str::from_utf8(group).unwrap_or_default()).collect::<Vec<_>>().join(","))).font(ty::FIGURE).color(c.ink)
    });
    let block_footer = chooser.blocks.is_some() || chooser.unfold.is_some();
    let empty = chooser.blocks.is_some() && chooser.hits.is_empty() && chooser.filter.text.trim().is_empty();
    let inset = spacing::S3;
    let gap = spacing::S2;
    let fixed_h = 2.0 * inset + space::ROW_H + space::CONTROL + 2.0 * gap
        + if chooser.symbols() || block_footer { space::CONTROL + gap } else { 0.0 }
        + if empty { ty::LABEL.line_height + gap } else { 0.0 };
    let preferred = chooser.unfold.as_ref().map_or(BODY_H, |bus| ((bus.members.len() + 2) as f32 * space::ROW_H).min(BODY_H));
    let body_h = (window_h - 2.0 * space::EDGE - fixed_h).clamp(0.0, preferred);
    let field = row().h(space::CONTROL).px(8.0).gap(8.0).items_center().radius(radius::ROW).fill(c.well).child(icon(&glyphs::SEARCH, 14.0).color(c.ink_muted)).child(input);
    let window = rune::memo::layout_size("shell").unwrap_or([1440.0, window_h]);
    let sheet_w = (if chooser.unfold.is_some() { WIDTH } else { WIDTH_WITH_PREVIEW }).min(window[0] - 2.0 * space::EDGE);
    let columns = chooser.columns_open.then(|| crate::shell::chooser_columns::popover(s, chooser, window));
    let trigger = (chooser.choices.is_empty() && crate::shell::chooser_columns::configurable(chooser)).then(|| {
        crate::shell::chrome::icon_button(c, "chooser-columns-button".to_owned(), &crate::shell::icons::COLUMNS, space::ICON_BUTTON, chooser.columns_open)
            .label("Columns").expanded(chooser.columns_open).help("Choose columns").on_press(crate::shell::chooser_columns::open)
    });
    let dismiss = crate::shell::chrome::icon_button(c, "chooser-close".to_owned(), &glyphs::CLOSE, space::ICON_BUTTON, false)
        .label("Close").help("Close (Esc)").on_press(close);
    let head = row().h(space::ROW_H).pl(4.0).gap(8.0).items_center()
        .child(text(title).font(ty::BODY_STRONG).color(c.ink)).child(spacer()).children(loaded).children(trigger).child(dismiss);
    if chooser.for_field.is_some() {
        let trigger = s.palette.form.as_ref().and_then(|form| form.dialog)
            .and_then(|dialog| dialog.buttons.iter().position(|button| button.label == "Choose Footprint"))
            .and_then(|index| rune::memo::layout(&format!("dialog-button-{index}")))
            .or_else(|| s.fields_table.as_ref().and_then(|_| rune::memo::layout("fields-cell-tool")))
            .or_else(|| rune::memo::layout("dialog-more"))
            .or_else(|| rune::memo::layout("palette"));
        let width = WIDTH_WITH_PREVIEW.min(window[0] - 2.0 * space::EDGE);
        let height = 448.0_f32.min(window[1] - 2.0 * space::EDGE);
        let room = (height - fixed_h).max(0.0);
        let [x, y] = crate::shell::chooser_columns::placement(trigger, [width, height], window);
        let panel = col().key("chooser-popover").pin(Some(x), Some(y), None, None)
            .size(width, height).padding(inset).gap(gap)
            .fill(c.raised).radius(radius::SHEET).border(0.5, c.edge).shadow(24.0, 64.0, c.shadow)
            .role("region").label(title).child(head).child(field)
            .child(row().grow(1.0).min_h(0.0).gap(16.0).items_start()
                .child(rows(s, chooser, room))
                .child(crate::shell::chrome::scrolled(col().max_h(room)).child(preview(s, chooser))));
        return Some(el().key("chooser-popover-layer").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .modal(true, close).child(panel).children(columns));
    }
    if chooser.docked() {
        let canvas = rune::memo::layout(&format!("canvas{}", s.ui.view.canvas()));
        let top = canvas.map_or(space::HEADER_H, |rect| rect[1]);
        let height = canvas.map_or(window_h - top, |rect| rect[3]).clamp(0.0, (window_h - top).max(0.0));
        let footer_h = if chooser.show_units(s) { 3.0 * space::CONTROL + 2.0 * space::ROW_PAD } else { 2.0 * space::CONTROL + space::ROW_PAD };
        let spare = (height - 2.0 * inset - space::ROW_H - space::CONTROL - footer_h - 4.0 * gap).max(0.0);
        let preview_h = if chooser.hit().is_none() && !chooser.tab3d && crate::shell::chooser_online::selected(chooser).is_none() {
            0.0
        } else if chooser.choice().is_some_and(|part| matches!(part.availability, super::Availability::MissingSymbol | super::Availability::MissingFootprint)) {
            spare.min(92.0)
        } else if chooser.paired_preview() {
            let wanted = match (tall(s), chooser.footprints) {
                (true, true) => 338.0,
                (true, false) => 370.0,
                (false, true) => 228.0,
                (false, false) => 200.0,
            };
            (spare - 2.0 * CHOICE_H).clamp(0.0, wanted)
        } else {
            (spare * 0.55).min(spare - (2.0 * CHOICE_H).min(spare)).min(380.0)
        };
        let panel = col().key("chooser")
            .pin(None, Some(top), Some(0.0), None)
            .size(DOCK_W, height).hit().padding(inset).gap(gap)
            .fill(c.raised).border(0.5, c.edge)
            .role("region").label(title)
            .child(head)
            .child(field)
            .child(rows(s, chooser, spare - preview_h))
            .children((preview_h > 0.0).then(|| crate::shell::chrome::scrolled(col().h(preview_h).items_center()).child(preview(s, chooser))))
            .child(footer::dock_buttons(s, chooser));
        return Some(match columns {
            Some(columns) => el().key("chooser-dock").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).child(panel).child(columns),
            None => panel,
        });
    }
    let sheet = col()
        .key("chooser")
        .w(sheet_w).padding(inset).gap(gap)
        .fill(c.raised).radius(radius::SHEET).border(0.5, c.edge).shadow(24.0, 64.0, c.shadow)
        .role("dialog").label(title)
        .child(head)
        .child(field)
        .child(row().h(body_h).gap(16.0).items_start()
            .child(rows(s, chooser, body_h))
            .children(chooser.unfold.is_none().then(|| crate::shell::chrome::scrolled(col().max_h(body_h)).child(preview(s, chooser)))))
        .children(chooser.symbols().then(|| footer::buttons(s, chooser)))
        .children(block_footer.then(|| footer::block_footer(s, empty)));
    Some(
        el().key("chooser-scrim")
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .fill(c.scrim)
            .modal_tx(true, |s: &mut State, tx| {
                tx.instant();
                close(s);
            })
            .child(el().w_full().h_full().center().child(sheet)).children(columns),
    )
}
