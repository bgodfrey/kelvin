use std::borrow::Cow;

use rune::{Color, Cursor, El, GrowthSpec, Key, SurfaceFit, col, edit_access, el, row, text, text_input};

use super::super::chrome::{self, Cut, Weight};
use super::super::{PARTS_FOOTPRINT, PARTS_SYMBOL, State};
use super::{PartsPanel, PreviewStage, Source, Stage, TILE_H, TILE_W, edited, escape_clears, go_page, grouped, model_key, open_row, reload_catalogs, request_model_3d, retry, retry_preview, select_category, select_row, set_source, submit};
use super::{online, page_count};
use crate::theme::{radius, space, step, text as ty};
use kelvin_app::canvas::CANVAS_MARK;

const COLUMNS: [(&str, Option<f32>); 7] = [("Part", None), ("Number", Some(84.0)), ("Package", Some(104.0)), ("Manufacturer", Some(120.0)), ("Price", Some(76.0)), ("Stock", Some(88.0)), ("Library", Some(64.0))];
const PREVIEW_COLUMN_W: f32 = 2.0 * TILE_W + step::S1H + 2.0 * step::S2;

pub(super) fn view(s: &State) -> Option<El> {
    let panel = s.parts_panel.as_ref()?;
    let c = &s.theme.c;
    let mut main = col()
        .key("parts-panel-main")
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .min_h(0.0)
        .child(options(s, panel))
        .child(header(s));
    if !panel.rows.is_empty() {
        if let Some(banner) = status(s, panel) {
            main = main.child(banner);
        }
    }
    main = main.child(results(s, panel)).child(footer(s, panel));
    let body = row()
        .key("parts-panel-body")
        .w_full()
        .h_full()
        .min_h(0.0)
        .child(categories(s, panel))
        .child(main)
        .child(preview(s, panel));
    Some(chrome::panel(c).key("parts-panel").w_full().h_full().child(chrome::face(body, "parts-panel-face").pb(step::S1)))
}

fn options(s: &State, panel: &PartsPanel) -> El {
    let c = &s.theme.c;
    let kit = &s.theme.kit;
    let all = chrome::button(kit, "parts-source-all", "All", if panel.source == Source::All { Weight::Primary } else { Weight::Secondary }).on_press(|s: &mut State| set_source(s, Source::All));
    let reel = chrome::button(kit, "parts-source-partreel", "PartReel", if panel.source == Source::Reel { Weight::Primary } else { Weight::Secondary }).on_press(|s: &mut State| set_source(s, Source::Reel));
    let mall = chrome::button(kit, "parts-source-mall", "LCSC Mall", if panel.source == Source::Mall { Weight::Primary } else { Weight::Secondary }).on_press(|s: &mut State| set_source(s, Source::Mall));
    let eda = chrome::button(kit, "parts-source-eda", "LCEDA", if panel.source == Source::Eda { Weight::Primary } else { Weight::Secondary }).on_press(|s: &mut State| set_source(s, Source::Eda));
    let placeholder = match panel.source {
        Source::Mall => "Search LCSC Mall, or choose a category",
        Source::Eda => "Search LCEDA devices, at least 2 characters",
        Source::All => "Search LCSC and PartReel, at least 2 characters",
        Source::Reel => "Search PartReel, at least 2 characters",
    };
    let input = text_input(&panel.query, ty::BODY)
        .color(c.ink)
        .key("parts-panel-search")
        .label("Search online parts")
        .single_line()
        .grow(1.0)
        .min_w(0.0)
        .placeholder(placeholder, c.ink_muted)
        .caret(c.accent, c.text_selection)
        .on_edit(edit_access(|s: &mut State| &mut s.parts_panel.as_mut().expect("the panel is open while its input shows").query))
        .on_input_change(|s: &mut State, tx| edited(s, tx))
        .on_input_key(|s: &mut State, ev, tx| match ev.key {
            Key::Down => {
                step_cursor(s, 1, tx);
                true
            }
            Key::Up => {
                step_cursor(s, -1, tx);
                true
            }
            Key::Enter => {
                tx.instant();
                tx.blur();
                submit(s);
                true
            }
            _ => false,
        });
    row()
        .key("parts-panel-options")
        .h(space::CONTROL)
        .px(step::S2)
        .items_center()
        .gap(step::S1H)
        .child(all)
        .child(mall)
        .child(eda)
        .child(reel)
        .child(el().grow(1.0).h(space::ROW_H).px(space::ROW_PAD).items_center().radius(radius::ROW).fill(c.well).child(input))
}

fn step_cursor(s: &mut State, by: i32, tx: &mut rune::Tx) {
    let next = {
        let Some(panel) = s.parts_panel.as_ref() else { return };
        if panel.rows.is_empty() {
            return;
        }
        let last = panel.rows.len() - 1;
        (panel.cursor as i32 + by).clamp(0, last as i32) as usize
    };
    select_row(s, next);
    tx.scroll_into_view(format!("parts-panel-row-{next}"));
}

fn category_row(s: &State, key: &str, label: &str, id: Option<i64>, selected: bool, expanded: bool) -> El {
    let c = &s.theme.c;
    let display = label.to_owned();
    let press_label = label.to_owned();
    let arrow = id.map(|_| chrome::disclosure(c, expanded));
    row()
        .key(key.to_owned())
        .h(space::RAIL_H)
        .px(step::S1H)
        .gap(step::S1)
        .items_center()
        .radius(radius::ROW)
        .fill(if selected { c.accent_wash } else { Color::TRANSPARENT })
        .hover(if selected { c.accent_wash } else { c.hover })
        .press(c.pressed)
        .cursor(Cursor::Pointer)
        .focus_selected(selected)
        .label(format!("Category {}", press_label.clone()))
        .on_press(move |s: &mut State| select_category(s, id, press_label.clone()))
        .child(el().w(step::S3).center().children(arrow))
        .child(el().grow(1.0).min_w(0.0).child(Cut::Tail.text(display).font(ty::LABEL).color(c.ink)))
}

fn sub_category_row(s: &State, node: &super::CatalogNode, selected: bool) -> El {
    let c = &s.theme.c;
    let label = node.name.clone();
    let press_label = node.name.clone();
    let id = node.id;
    row()
        .key(format!("parts-subcategory-{id}"))
        .h(space::FIELD_H)
        .px(step::S1H)
        .gap(step::S1)
        .items_center()
        .radius(radius::ROW)
        .fill(if selected { c.accent_wash } else { Color::TRANSPARENT })
        .hover(if selected { c.accent_wash } else { c.hover })
        .press(c.pressed)
        .cursor(Cursor::Pointer)
        .focus_selected(selected)
        .label(format!("Category {}", press_label.clone()))
        .on_press(move |s: &mut State| select_category(s, Some(id), press_label.clone()))
        .child(el().w(step::S4))
        .child(el().grow(1.0).min_w(0.0).child(Cut::Tail.text(label).font(ty::LABEL).color(c.ink_muted)))
}

fn note(s: &State, message: &str) -> El {
    row().key("parts-categories-note").px(step::S2).py(step::S1H).child(text(message.to_owned()).font(ty::LABEL).color(s.theme.c.ink_muted).wrap())
}

fn categories(s: &State, panel: &PartsPanel) -> El {
    let c = &s.theme.c;
    let mut list = col().key("parts-categories-list").w_full().gap(step::HAIR).px(step::S1H).py(step::S1);
    list = list.child(category_row(s, "parts-category-all", "All", None, panel.catalog.is_none(), false));
    for node in &panel.catalogs {
        let selected = panel.catalog == Some(node.id);
        let expanded = panel.expanded == Some(node.id);
        list = list.child(category_row(s, &format!("parts-category-{}", node.id), &node.name, Some(node.id), selected, expanded));
        if expanded {
            for child in &node.children {
                list = list.child(sub_category_row(s, child, panel.catalog == Some(child.id)));
            }
        }
    }
    let mut content = col().key("parts-categories-content").w_full().gap(step::HALF).child(list);
    match &panel.catalogs_state {
        None | Some(super::CatalogState::Loading) => content = content.child(note(s, "Loading categories\u{2026}")),
        Some(super::CatalogState::Failed(message)) => content = content.child(
            col()
                .key("parts-categories-failed")
                .px(step::S2)
                .py(step::S1H)
                .gap(step::S1H)
                .child(text(message.clone()).font(ty::LABEL).color(c.error).wrap())
                .child(chrome::button(&s.theme.kit, "parts-categories-retry", "Try again", Weight::Secondary).on_press(|s: &mut State| reload_catalogs(s))),
        ),
        Some(super::CatalogState::Ready) if panel.catalogs.is_empty() => content = content.child(note(s, "No categories.")),
        _ => {}
    }
    col()
        .key("parts-categories")
        .w(168.0)
        .h_full()
        .min_h(0.0)
        .border_sides([0.0, 0.5, 0.0, 0.0], c.rule)
        .child(row().key("parts-categories-heading").h(space::ROW_H).px(step::S3).items_center().child(text("Categories").font(ty::LABEL_STRONG).color(c.ink_muted)))
        .child(chrome::scrolled(col().key("parts-categories-scroll").w_full().grow(1.0).min_h(0.0)).child(content))
}

fn slot(width: Option<f32>) -> El {
    match width {
        Some(points) => el().w(points).min_w(0.0),
        None => el().grow(1.0).min_w(0.0),
    }
}

fn header(s: &State) -> El {
    let c = &s.theme.c;
    let mut line = row().key("parts-panel-header").h(space::ROW_H).px(space::ROW_PAD).gap(step::S2).items_center();
    for (name, width) in COLUMNS {
        let right = matches!(name, "Price" | "Stock");
        let label = text(name).font(ty::LABEL_STRONG).color(c.ink_muted);
        let cell = match (width, right) {
            (Some(points), true) => row().w(points).justify_end().child(label),
            (Some(points), false) => el().w(points).min_w(0.0).child(label),
            _ => el().grow(1.0).min_w(0.0).child(label),
        };
        line = line.child(cell);
    }
    line
}

fn cell(text_value: String, ink: Color, font: rune::TextStyle, how: Cut) -> El {
    match how {
        Cut::Middle => Cut::Middle.text(text_value).font(font).color(ink),
        Cut::Tail => Cut::Tail.text(text_value).font(font).color(ink),
        Cut::Head => Cut::Head.text(text_value).font(font).color(ink),
    }
}

fn row_line(s: &State, at: usize) -> El {
    let c = &s.theme.c;
    let Some(panel) = s.parts_panel.as_ref() else { return el() };
    let Some(found) = panel.rows.get(at) else { return el() };
    let lit = at == panel.cursor;
    let price = match found.price {
        Some(price) => crate::shell::workspace::bom::price_text(price),
        None => "\u{2014}".to_owned(),
    };
    let stock = match found.stock {
        Some(stock) => grouped(stock),
        None => "\u{2014}".to_owned(),
    };
    let library = if found.library_class.is_empty() { "\u{2014}".to_owned() } else { found.library_class.clone() };
    let mut line = row()
        .key(format!("parts-panel-row-{at}"))
        .h(space::ROW_H)
        .px(space::ROW_PAD)
        .gap(step::S2)
        .items_center()
        .radius(radius::ROW)
        .fill(if lit { c.accent_wash } else { Color::TRANSPARENT })
        .hover(if lit { c.accent_wash } else { c.hover })
        .press(c.pressed)
        .cursor(Cursor::Pointer)
        .focus_selected(lit)
        .label(format!("{} {}, {}", online::number_label(&found.number), found.title, found.package))
        .on_press(move |s: &mut State| select_row(s, at))
        .on_double_press(move |s: &mut State| open_row(s, at));
    for (name, width) in COLUMNS {
        let cell_el = match name {
            "Part" => slot(width).child(cell(found.title.clone(), c.ink, if lit { ty::LABEL_STRONG } else { ty::LABEL }, Cut::Middle)),
            "Number" => slot(width).child(cell(online::number_label(&found.number).to_owned(), c.ink, ty::FIGURE, Cut::Tail)),
            "Package" => slot(width).child(cell(found.package.clone(), c.ink_muted, ty::LABEL, Cut::Tail)),
            "Manufacturer" => slot(width).child(cell(found.manufacturer.clone(), c.ink_muted, ty::LABEL, Cut::Tail)),
            "Price" => row().w(width.unwrap_or(76.0)).justify_end().child(cell(price.clone(), c.ink, ty::FIGURE, Cut::Tail)),
            "Stock" => row().w(width.unwrap_or(88.0)).justify_end().child(cell(stock.clone(), if found.stock == Some(0) { c.warning } else { c.ink }, ty::FIGURE, Cut::Tail)),
            _ => slot(width).child(cell(library.clone(), c.ink_muted, ty::LABEL, Cut::Tail)),
        };
        line = line.child(cell_el);
    }
    line
}

fn row_key(_: &State, at: usize) -> Cow<'_, str> {
    Cow::Owned(format!("parts-panel-row-{at}"))
}

fn results(s: &State, panel: &PartsPanel) -> El {
    if panel.rows.is_empty() {
        status(s, panel).unwrap_or_else(|| el().grow(1.0).min_h(0.0))
    } else {
        let rows = col().key("parts-panel-rows").growth(GrowthSpec::default()).virtual_rows(panel.rows.len(), space::ROW_H, row_key, row_line);
        chrome::scrolled(col().key("parts-panel-list").w_full().grow(1.0).min_h(0.0)).child(rows)
    }
}

fn idle_hint(panel: &PartsPanel) -> String {
    match panel.source {
        Source::Mall => "Type at least 2 characters to search LCSC Mall, or choose a category.".to_owned(),
        Source::Eda => "Type at least 2 characters to search the LCEDA library.".to_owned(),
        Source::All => "Type at least 2 characters to search LCSC and PartReel together.".to_owned(),
        Source::Reel => "Type at least 2 characters to search PartReel, a community library.".to_owned(),
    }
}

fn status(s: &State, panel: &PartsPanel) -> Option<El> {
    let c = &s.theme.c;
    let message = |value: String, color: Color| {
        row().key("parts-panel-status").w_full().grow(1.0).min_h(space::ROW_H * 2.0).px(step::S3).gap(step::S2).items_center().role("status").child(text(value).font(ty::LABEL).color(color).wrap().grow(1.0).min_w(0.0))
    };
    match &panel.stage {
        Stage::Idle => Some(message(idle_hint(panel), c.ink_muted)),
        Stage::Waiting => Some(message(match panel.source { Source::Mall => "Searching LCSC Mall\u{2026}".to_owned(), Source::Eda => "Searching LCEDA\u{2026}".to_owned(), Source::All => "Searching LCSC and PartReel\u{2026}".to_owned(), Source::Reel => "Searching PartReel\u{2026}".to_owned() }, c.ink_muted)),
        Stage::Found if !panel.rows.is_empty() => panel.source_note.clone().map(|note| message(note, c.warning)),
        Stage::Found if panel.rows.is_empty() => {
            let query = panel.query.text.trim().to_owned();
            let wording = if query.is_empty() {
                format!("No devices in {}.", if panel.catalog_name.is_empty() { "this category".to_owned() } else { panel.catalog_name.clone() })
            } else {
                format!("No devices match \u{201c}{query}\u{201d}.")
            };
            Some(message(wording, c.ink_muted).child(chrome::button(&s.theme.kit, "parts-panel-clear", "Clear search", Weight::Secondary).on_press(escape_clears)))
        }
        Stage::Failed { message: text_value, .. } => Some(
            row()
                .key("parts-panel-status")
                .w_full()
                .grow(1.0)
                .min_h(space::ROW_H * 2.0)
                .px(step::S3)
                .gap(step::S2)
                .items_center()
                .role("status")
                .child(text(text_value.clone()).font(ty::LABEL).color(c.error).wrap().grow(1.0).min_w(0.0))
                .child(chrome::button(&s.theme.kit, "parts-panel-retry", "Try again", Weight::Secondary).on_press(retry)),
        ),
        Stage::Importing(number) => Some(message(format!("Importing {} from {}\u{2026}", online::part_name(number), online::source_name(number)), c.ink_muted)),
        Stage::Imported(summary) => Some(message(summary.clone(), c.ink_muted)),
        _ => None,
    }
}

fn footer(s: &State, panel: &PartsPanel) -> El {
    let c = &s.theme.c;
    let pages = page_count(panel);
    let count = if panel.total == 0 { "No devices".to_owned() } else { format!("{} devices", grouped(panel.total)) };
    row()
        .key("parts-panel-footer")
        .h(space::ROW_H)
        .px(space::ROW_PAD)
        .gap(step::S2)
        .items_center()
        .border_sides([0.5, 0.0, 0.0, 0.0], c.rule)
        .child(text(count).font(ty::FIGURE).color(c.ink_muted))
        .child(el().grow(1.0))
        .child(chrome::button_if(&s.theme.kit, "parts-panel-prev", "Previous", Weight::Secondary, panel.page > 1).on_press(|s: &mut State| go_page(s, -1)))
        .child(text(format!("{} / {}", panel.page, pages)).font(ty::FIGURE).color(c.ink))
        .child(chrome::button_if(&s.theme.kit, "parts-panel-next", "Next", Weight::Secondary, panel.page < pages).on_press(|s: &mut State| go_page(s, 1)))
}

fn tile_hint(panel: &PartsPanel, what: &str) -> String {
    if panel.preview.stage == PreviewStage::Waiting {
        return "Loading\u{2026}".to_owned();
    }
    if matches!(panel.preview.stage, PreviewStage::Failed(_)) {
        return "Unavailable".to_owned();
    }
    if panel.preview.stage == PreviewStage::Empty {
        return "Select a part".to_owned();
    }
    match what {
        "3D" => "No 3D model".to_owned(),
        "Photo" if panel.photo_job.is_some() => "Loading\u{2026}".to_owned(),
        "Photo" => "No photo".to_owned(),
        _ => "Unavailable".to_owned(),
    }
}

fn tile(s: &State, key: &str, label: &str, content: Option<El>, hint: String) -> El {
    let c = &s.theme.c;
    let well = match content {
        Some(content) => row().key(format!("{key}-well")).w(TILE_W).h(TILE_H).radius(radius::ROW).fill(c.well).child(content),
        None => row().key(format!("{key}-well")).w(TILE_W).h(TILE_H).radius(radius::ROW).fill(c.well).center().child(text(hint).font(ty::LABEL).color(c.ink_muted)),
    };
    col().key(key.to_owned()).gap(step::HALF).child(text(label.to_owned()).font(ty::LABEL_STRONG).color(c.ink_muted)).child(well)
}

fn model_tile(s: &State, panel: &PartsPanel) -> El {
    let c = &s.theme.c;
    let viewer = &s.viewer3d.preview;
    let requested = panel.preview.three_d && panel.preview.model_requested;
    let mine = requested && viewer.lib_id == model_key(&panel.preview.number);
    if mine && viewer.built.is_some() {
        return tile(s, "parts-preview-3d", "3D", Some(crate::shell::viewer3d::preview::slot()), String::new());
    }
    let failed = mine.then(|| viewer.failed.clone()).flatten();
    let loading = panel.model_job.is_some() || mine && viewer.building();
    let hint = if panel.preview.stage == PreviewStage::Waiting {
        "Loading\u{2026}".to_owned()
    } else if matches!(panel.preview.stage, PreviewStage::Failed(_)) {
        "Unavailable".to_owned()
    } else if panel.preview.stage == PreviewStage::Empty {
        "Select a part".to_owned()
    } else if !panel.preview.three_d {
        "No 3D model".to_owned()
    } else if loading {
        "Loading 3D\u{2026}".to_owned()
    } else {
        "Click to preview 3D".to_owned()
    };
    let well = row().key("parts-preview-3d-well").w(TILE_W).h(TILE_H).radius(radius::ROW).fill(c.well).center();
    let well = if let Some(message) = failed {
        well.child(
            col()
                .key("parts-preview-3d-failed")
                .w_full()
                .px(step::S1H)
                .gap(step::S1H)
                .items_center()
                .child(text(message).font(ty::LABEL).color(c.error).wrap())
                .child(chrome::button(&s.theme.kit, "parts-preview-3d-retry", "Try again", Weight::Secondary).on_press(|s: &mut State| request_model_3d(s))),
        )
    } else if panel.preview.three_d && !loading && panel.preview.stage == PreviewStage::Ready {
        well.hover(c.hover)
            .press(c.pressed)
            .cursor(Cursor::Pointer)
            .role("button")
            .label("Preview 3D model")
            .on_press(|s: &mut State| request_model_3d(s))
            .child(text(hint).font(ty::LABEL).color(c.ink_muted))
    } else {
        well.child(text(hint).font(ty::LABEL).color(c.ink_muted))
    };
    col().key("parts-preview-3d").gap(step::HALF).child(text("3D").font(ty::LABEL_STRONG).color(c.ink_muted)).child(well)
}

fn preview(s: &State, panel: &PartsPanel) -> El {
    let c = &s.theme.c;
    let selected = panel.rows.get(panel.cursor);
    let place = chrome::button_if(&s.theme.kit, "parts-panel-place", "Place", Weight::Primary, selected.is_some() && panel.import_job.is_none()).on_press(|s: &mut State| {
        let at = s.parts_panel.as_ref().map_or(0, |panel| panel.cursor);
        open_row(s, at);
    });
    let header = row()
        .key("parts-preview-header")
        .h(space::ROW_H)
        .px(step::S2)
        .gap(step::S1H)
        .items_center()
        .child(place);
    let symbol_content = panel.preview.shown_symbol.then(|| rune::effect(CANVAS_MARK + PARTS_SYMBOL as u32).w_full().h_full());
    let footprint_content = panel.preview.shown_footprint.then(|| rune::effect(CANVAS_MARK + PARTS_FOOTPRINT as u32).w_full().h_full());
    let photo_content = panel.preview.photo.as_ref().map(|pixels| el().key("parts-preview-photo-img").w_full().h_full().pixels_fit(pixels, SurfaceFit::Fit));
    let grid = col()
        .key("parts-preview-grid")
        .gap(step::S1H)
        .child(
            row()
                .gap(step::S1H)
                .child(tile(s, "parts-preview-symbol", "Symbol", symbol_content, tile_hint(panel, "Symbol")))
                .child(tile(s, "parts-preview-footprint", "Footprint", footprint_content, tile_hint(panel, "Footprint"))),
        )
        .child(
            row()
                .gap(step::S1H)
                .child(tile(s, "parts-preview-photo", "Photo", photo_content, tile_hint(panel, "Photo")))
                .child(model_tile(s, panel)),
        );
    let mut details = col().key("parts-preview-details").w_full().gap(step::HALF);
    if let Some(found) = selected {
        details = details.child(text(format!("{} {}", online::number_label(&found.number), found.title)).font(ty::LABEL_STRONG).color(c.ink).wrap());
        if !found.package.is_empty() {
            details = details.child(text(found.package.clone()).font(ty::LABEL).color(c.ink_muted).wrap());
        }
    }
    match &panel.preview.stage {
        PreviewStage::Waiting => details = details.child(text("Loading preview\u{2026}".to_owned()).font(ty::LABEL).color(c.ink_muted)),
        PreviewStage::Failed(message) => {
            details = details.child(text(message.clone()).font(ty::LABEL).color(c.error).wrap());
            details = details.child(chrome::button(&s.theme.kit, "parts-preview-retry", "Try again", Weight::Secondary).on_press(|s: &mut State| retry_preview(s)));
        }
        PreviewStage::Ready => {
            if !panel.preview.notes.is_empty() {
                details = details.child(text(panel.preview.notes.join(" ")).font(ty::LABEL).color(c.ink_muted).wrap());
            }
        }
        PreviewStage::Empty => {
            if selected.is_some() {
                details = details.child(text("No preview available.".to_owned()).font(ty::LABEL).color(c.ink_muted));
            }
        }
    }
    col()
        .key("parts-panel-preview")
        .w(PREVIEW_COLUMN_W)
        .h_full()
        .min_h(0.0)
        .border_sides([0.0, 0.0, 0.0, 0.5], c.rule)
        .child(header)
        .child(chrome::scrolled(col().key("parts-preview-scroll").w_full().grow(1.0).min_h(0.0)).child(col().key("parts-preview-body").w_full().gap(step::S2).px(step::S2).py(step::S1H).child(grid).child(details)))
}
