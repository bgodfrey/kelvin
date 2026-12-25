use rune::{Color, Cursor, El, col, el, row, spacer, text};
use rune_kit::glyphs;

use super::super::chrome::{Cut, face, glide, hovered, icon_button, panel, swap, weighted};
use super::super::keymap::Action;
use super::super::layers_panel::disclosure;
use super::super::stage::{notice, slot};
use super::super::{GERBER, List, State, icons};
use super::Gerbview;
use super::roles::{Place, Role, Side};
use crate::theme::{Colors, motion, radius, space, text as ty};

pub const WIDTH: f32 = 240.0;
const MARK_W: f32 = 24.0;

fn color(g: &Gerbview, slot: usize) -> Color {
    let c = g.layer_color(slot);
    Color { r: rune::color::srgb_decode(c.r as f32), g: rune::color::srgb_decode(c.g as f32), b: rune::color::srgb_decode(c.b as f32), a: 1.0 }
}

fn mark(c: &Colors, color: Color, place: Place, core: Option<[bool; 2]>, visible: bool) -> El {
    let shape = match place {
        Place::Other => el().size(10.0, 10.0).radius(radius::MARK).fill(color),
        Place::Outline => el().size(10.0, 10.0).radius(radius::MARK).border(1.5, color),
        Place::Drill => el().size(10.0, 10.0).radius(radius::FULL).border(1.5, color),
        Place::TopCopper | Place::InnerCopper | Place::BottomCopper => el().w(MARK_W).h(4.0).radius(radius::MARK).fill(color),
        _ => el().w(MARK_W).h(2.0).radius(radius::MARK).fill(color),
    };
    let core = core.map(|[first, last]| {
        let half = space::ROW_H / 2.0;
        el().pin(Some(0.0), Some(if first { half } else { 0.0 }), Some(0.0), Some(if last { half } else { 0.0 })).fill(c.ink.alpha(0.06))
    });
    el().size(MARK_W, space::ROW_H).center().children(core).child(shape.opacity(if visible { 1.0 } else { 0.3 }).motion(motion::FAST))
}

fn layer_row(s: &State, slot: usize, role: &Role, core: Option<[bool; 2]>) -> El {
    let c = &s.theme.c;
    let g = &s.gerbview;
    let Some(file) = g.slots[slot] else { return el() };
    let visible = g.files[file].visible;
    let active = g.active == slot;
    let restored = g.restored.as_ref().is_some_and(|r| r.slot == Some(slot));
    let ink = if visible { c.ink } else { c.ink_muted };
    let eye = el().key(format!("gerber-eye{slot}"))
        .size(24.0, 24.0)
        .center()
        .radius(radius::TIP)
        .cursor(Cursor::Pointer)
        .hover(c.hover).press(c.pressed)
        .help(if visible { "Hide file" } else { "Show file" })
        .role("button")
        .label(format!("{} {}", if visible { "Hide" } else { "Show" }, role.name))
        .on_press(move |s: &mut State| s.show_gerber_file(file, !visible))
        .child(swap(&glyphs::EYE, &glyphs::EYE_OFF, !visible, 16.0, if visible { c.ink_muted } else { c.ink_muted.alpha(0.7) }));
    row().key(format!("gerber-layer{slot}"))
        .h(space::ROW_H)
        .pl(8.0)
        .pr(2.0)
        .gap(10.0)
        .items_center()
        .radius(radius::ROW)
        .fill(if restored { c.pressed } else if active { c.active } else { Color::TRANSPARENT })
        .border(0.5, if restored { c.ink_muted } else { Color::TRANSPARENT })
        .motion(motion::FAST)
        .cursor(Cursor::Pointer)
        .press(c.pressed)
        .help(format!("{}. Double click to show it alone.", g.display_name(slot, true)))
        .on_press(move |s: &mut State| s.activate_gerber_slot(slot))
        .on_double_press(move |s: &mut State| s.show_only_gerber_file(file))
        .child(mark(c, color(g, slot), role.place, core, visible))
        .child(weighted(&role.name, ty::LABEL, ty::LABEL_STRONG, active, ink).grow(1.0).min_w(0.0))
        .child(text(role.extension.clone()).font(ty::FIGURE).color(c.ink_muted.alpha(if visible { 1.0 } else { 0.7 })))
        .child(eye)
}

fn header(s: &State, c: &Colors) -> El {
    row().h(space::CONTROL)
        .pl(12.0)
        .pr(4.0)
        .items_center()
        .gap(8.0)
        .child(text("Gerber files").font(ty::LABEL_STRONG).color(c.ink))
        .child(text(s.gerbview.loaded().to_string()).font(ty::FIGURE).color(c.ink))
        .child(spacer())
        .child(
            icon_button(c, "gerber-layers-hide".into(), &icons::PANEL_HIDE, space::ROW_H, false)
                .help("Hide Layers")
                .help_keys(s.keymap.caps(Action::GerbToggleLayers))
                .on_press(|s: &mut State| s.run(Action::GerbToggleLayers)),
        )
}

fn sides(s: &State) -> El {
    let c = &s.theme.c;
    let chosen = s.gerbview.side();
    let cell = (WIDTH - 16.0) / Side::ALL.len() as f32;
    let at = chosen.and_then(|side| Side::ALL.iter().position(|each| *each == side));
    let mark = at.map(|at| el().key("gerber-side-mark").pin(Some(at as f32 * cell + 2.0), Some(2.0), None, Some(2.0)).w(cell - 4.0).radius(radius::ROW - 2.0).fill(c.active).motion(motion::AT_ONCE));
    let cells = Side::ALL.into_iter().map(|side| {
        let on = chosen == Some(side);
        el().key(format!("gerber-side-{}", side.name()))
            .w(cell)
            .h_full()
            .center()
            .cursor(Cursor::Pointer)
            .role("radio")
            .checked(on)
            .label(side.name())
            .help(side.help())
            .on_press_tx(move |s: &mut State, tx| {
                tx.instant();
                s.show_gerber_side(side);
            })
            .child(weighted(side.name(), ty::LABEL, ty::LABEL_STRONG, on, if on { c.ink } else { c.ink_muted }))
    });
    row().px(8.0).pb(4.0).child(row().key("gerber-sides").w(WIDTH - 16.0).h(space::ROW_H).radius(radius::ROW).fill(c.well).children(mark).children(cells))
}

fn value_row(s: &State, key: &str, label: &str, value: &str, strong: bool, help: &str, action: Action) -> El {
    let c = &s.theme.c;
    row().key(key.to_owned())
        .h(space::ROW_H)
        .px(8.0)
        .gap(8.0)
        .items_center()
        .radius(radius::ROW)
        .cursor(Cursor::Pointer)
        .hover(c.hover).press(c.pressed)
        .help(help.to_owned())
        .help_keys(s.keymap.caps(action))
        .on_press(move |s: &mut State| s.run(action))
        .child(text(label.to_owned()).font(ty::LABEL).color(c.ink_muted))
        .child(spacer())
        .child(text(value.to_owned()).font(ty::LABEL_STRONG).color(if strong { c.ink } else { c.ink_muted }))
}

fn toggle_row(s: &State, key: &str, label: &str, on: bool, action: Action) -> El {
    value_row(s, key, label, if on { "On" } else { "Off" }, on, "", action)
}

fn page_rows(s: &State) -> Vec<El> {
    let c = &s.theme.c;
    let g = &s.gerbview;
    let limits = match (g.page_limits, g.page_sheet) {
        (false, _) => "Off",
        (true, true) => "On",
        (true, false) => "On, no sheet",
    };
    let mut rows = vec![
        toggle_row(s, "gerber-page-sheet", "Page border", g.page_sheet, Action::GerbBorderTitleBlock),
        value_row(s, "gerber-page-limits", "Page limits", limits, g.page_limits && g.page_sheet, "Show the page border to see page limits.", Action::GerbPageLimits),
    ];
    if g.page_sheet {
        let sizes = [(Action::GerbPageFull, "Full"), (Action::GerbPageA4, "A4"), (Action::GerbPageA3, "A3"), (Action::GerbPageA2, "A2"), (Action::GerbPageA, "A"), (Action::GerbPageB, "B"), (Action::GerbPageC, "C")];
        rows.push(row().h(space::ROW_H).pl(8.0).items_center().child(text("Page size").font(ty::MICRO).color(c.ink_muted)));
        let chips = sizes.into_iter().map(|(action, label)| {
            let on = s.gerbview_checked(action) == Some(true);
            el().key(format!("gerber-page-size-{label}"))
                .h(24.0)
                .grow(1.0)
                .center()
                .radius(radius::ROW)
                .fill(if on { c.active } else { Color::TRANSPARENT })
                .border(0.5, if on { c.edge } else { c.rule })
                .hover(c.hover).press(c.pressed)
                .cursor(Cursor::Pointer)
                .focusable(true)
                .role("radio")
                .checked(on)
                .motion(motion::FAST)
                .help(super::page_label(super::page_size_of(action).expect("a page size action")))
                .on_press(move |s: &mut State| s.run(action))
                .child(text(label).font(ty::LABEL_STRONG).color(if on { c.ink } else { c.ink_muted }))
        });
        rows.push(row().h(space::ROW_H).px(4.0).gap(2.0).items_center().children(chips));
    }
    rows
}

fn highlight_row(s: &State) -> Option<El> {
    let c = &s.theme.c;
    let h = &s.gerbview.highlight;
    let what = [("Net", crate::shell::net_name::display_net(&h.net)), ("Component", h.component.clone()), ("Attribute", h.attribute.clone()), ("D code", if h.dcode > 0 { format!("D{}", h.dcode) } else { String::new() })];
    let shown: Vec<String> = what.into_iter().filter(|(_, v)| !v.is_empty()).map(|(k, v)| format!("{k} {v}")).collect();
    (!shown.is_empty()).then(|| {
        row().key("gerber-highlight")
            .h(space::ROW_H)
            .pl(8.0)
            .pr(2.0)
            .gap(8.0)
            .items_center()
            .child(text("Highlight").font(ty::LABEL).color(c.ink_muted))
            .child(el().grow(1.0).min_w(0.0).child(Cut::Middle.text(shown.join(", ")).font(ty::LABEL_STRONG).color(c.ink)))
            .child(icon_button(c, "gerber-highlight-clear".into(), &glyphs::CLOSE, 24.0, false).help("Clear Highlight").help_keys(s.keymap.caps(Action::GerbHighlightClear)).on_press(|s: &mut State| s.run(Action::GerbHighlightClear)))
    })
}

fn source_row(s: &State) -> Option<El> {
    let c = &s.theme.c;
    let g = &s.gerbview;
    let file = g.file_at(g.active)?;
    let name = std::path::Path::new(&file.name).file_name().map_or_else(|| file.name.clone(), |n| n.to_string_lossy().into_owned());
    Some(
        row().key("gerber-source")
            .h(space::ROW_H)
            .px(8.0)
            .gap(8.0)
            .items_center()
            .help(file.name.clone())
            .child(text("Source").font(ty::LABEL).color(c.ink_muted))
            .child(el().grow(1.0).min_w(0.0).child(Cut::Middle.text(name).font(ty::LABEL).color(c.ink))),
    )
}

fn dcode_row(s: &State) -> El {
    let open = s.gerbview.dcodes_open;
    value_row(s, "gerber-dcode-list", "D codes", if open { "Listed" } else { "Hidden" }, open, "List the D codes of the active layer.", Action::GerbShowDCodes)
}

fn options(s: &State) -> Vec<El> {
    let has_clear = s.gerbview.files.iter().any(|f| f.image.items.iter().any(|i| i.clear));
    std::iter::once(toggle_row(s, "gerber-dcode-labels", "D code labels", s.gerbview.show_dcodes, Action::GerbDcodeDisplay))
        .chain(has_clear.then(|| toggle_row(s, "gerber-ghost", "Ghost Negative Objects", s.gerbview.ghost, Action::GerbNegative)))
        .chain(page_rows(s))
        .collect()
}

pub fn view(s: &State, room: f32) -> El {
    let c = &s.theme.c;
    let g = &s.gerbview;
    let roles = g.roles();
    let hover = hovered(s, List::Gerbers);
    let stack = roles.iter().take_while(|(_, role)| role.place != Place::Other).count();
    let copper = |role: &Role| matches!(role.place, Place::TopCopper | Place::InnerCopper | Place::BottomCopper);
    let first = roles.iter().position(|(_, role)| copper(role));
    let last = roles.iter().rposition(|(_, role)| copper(role));
    let core = |index: usize| match (first, last) {
        (Some(first), Some(last)) if first != last && (first..=last).contains(&index) => Some([index == first, index == last]),
        _ => None,
    };
    let mut rows: Vec<El> = roles[..stack].iter().enumerate().map(|(index, (slot, role))| layer_row(s, *slot, role, core(index))).collect();
    if stack < roles.len() {
        if stack > 0 {
            rows.push(disclosure(s, "gerber-other", "Other", Some(roles.len() - stack), g.other_open, |s| s.gerbview.other_open = !s.gerbview.other_open));
        }
        let whole = g.other_open || stack == 0;
        rows.extend(roles[stack..].iter().filter(|(slot, _)| whole || *slot == g.active).map(|(slot, role)| layer_row(s, *slot, role, None)));
    }
    let count = rows.len();
    let switch = g.has_sides().then(|| sides(s));
    let options_open = g.options_open;
    let footer: Vec<El> = source_row(s)
        .into_iter()
        .chain(highlight_row(s))
        .chain(std::iter::once(dcode_row(s)))
        .chain(std::iter::once(disclosure(s, "gerber-options", "Display Options", None, options_open, |s| s.gerbview.options_open = !s.gerbview.options_open)))
        .chain(if options_open { options(s) } else { Vec::new() })
        .collect();
    let fixed = space::CONTROL + if switch.is_some() { space::ROW_H + 4.0 } else { 0.0 } + footer.len() as f32 * space::ROW_H + 8.0;
    let list = col().key("gerber-rows").px(4.0).pb(4.0).child(glide(List::Gerbers, hover, space::ROW_H, count, rows, c));
    let list = crate::shell::chrome::scrolled(list.max_h((room - fixed).max(space::ROW_H)));
    panel(c)
        .key("gerber-layers")
        .w_full()
        .h_full()
        .min_h(0.0)
        .child(face(col(), "gerber-layers-face").child(header(s, c)).children(switch).child(list).child(col().px(4.0).pb(4.0).border_sides([0.5, 0.0, 0.0, 0.0], c.rule).pt(4.0).children(footer)))
}

pub fn stage(s: &State) -> El {
    let content = if s.gerbers_loading() && s.gerbview.loaded() == 0 {
        notice(s, "gerber-notice", "Reading Gerber files".into(), "The plot and drill files load in the background.".into(), true)
    } else if s.gerbview.loaded() == 0 {
        notice(s, "gerber-notice", "No Gerber files are open".into(), "Drop Gerber, drill, job, or zip files here. Kelvin also opens them from its command line.".into(), false).child(
            crate::shell::chrome::button(&crate::theme::kit(&s.theme.c), "gerber-open", "Open Gerber Files…", crate::shell::chrome::Weight::Secondary)
                .on_press(|s: &mut State| s.run(Action::GerbOpenAutodetected))
                .mt(6.0),
        )
    } else {
        slot(s, GERBER)
    };
    let centered = s.gerbview.loaded() == 0;
    let area = el().key("gerber-stage").w_full().h_full().on_drop_files(|s: &mut State, files, _| s.drop_gerbers(files));
    let area = if centered { area.center().child(content) } else { area.child(content) };
    area.children(super::measure::overlay(s)).children(super::reload::notice(s))
}
