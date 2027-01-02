use rune::{Color, Cursor, Cx, El, el, icon, row, text};

use super::chrome::{Cut, disabled_with, icon_button};
use super::frame::{BAR_H, Frame};
use super::keymap::{Action, alt_name};
use super::model::Severity;
use super::open::Opening;
use super::palette::menu::Menu;
use super::{State, View, agent, checks, hud, icons, project_menu, workspace};
use crate::theme::{Colors, motion, radius, size, space, step, text as ty};

const ITEM_Y: f32 = (BAR_H - space::ROW_H) / 2.0;
const GAP: f32 = 8.0;
pub(super) const NARROW: f32 = 1100.0;
const TITLE_MIN: f32 = 84.0;
const TITLE_CHAR_W: f32 = 8.0;
const TITLE_CHROME_W: f32 = 56.0;
const RIGHT_UNMEASURED: f32 = 400.0;
const TOGGLE_BESIDE_TITLE: f32 = space::ROW_H + 8.0;
const OPEN_TOGGLE_INSET: f32 = 36.0;
const SPLIT_ANCHOR: &str = "view-split";

pub fn mac_titlebar() -> rune::Titlebar {
    rune::Titlebar::new(BAR_H).traffic_lights(20.0, 19.0)
}

pub fn leading(cx: &Cx<State>) -> f32 {
    cx.chrome_insets().leading
}

const MENU_UNMEASURED: f32 = 76.0;

fn menu_w(cx: &Cx<State>) -> f32 {
    cx.layout_size(super::palette::menubar::BUTTON).map_or(MENU_UNMEASURED, |[w, _]| w)
}

fn lead_start(cx: &Cx<State>) -> f32 {
    if cfg!(target_os = "macos") { (leading(cx) + 4.0).max(space::EDGE) } else { space::EDGE + menu_w(cx) + 4.0 }
}

fn bare_title_x(cx: &Cx<State>, menu: bool) -> f32 {
    if cfg!(target_os = "macos") { (leading(cx) + 12.0).max(space::EDGE) } else if menu { lead_start(cx) } else { space::EDGE }
}

fn band(c: &Colors, left: f32) -> El {
    el().key("titlebar")
        .pin(Some(left), Some(0.0), Some(0.0), None)
        .h(BAR_H)
        .fill(c.panel)
        .border_sides([0.0, 0.0, 0.5, 0.0], c.rule)
        .window_drag()
}

fn stop(control: El, rank: i32) -> El {
    control.tab_index(rank).preserve_focus_on_press(true)
}

fn toggle(s: &State, key: &str, glyph: &'static rune::Icon, name: &str, on: bool, action: Action, off: Option<&'static str>) -> El {
    let c = &s.theme.c;
    let button = icon_button(c, key.into(), glyph, space::ROW_H, on).fill(Color::TRANSPARENT).role("switch").label(name).checked(on);
    match off {
        Some(reason) => disabled_with(button, Some(reason)),
        None => {
            let help = match (action, on) {
                (Action::ToggleLeftDock, true) => s.tr("Hide Sidebar"),
                (Action::ToggleInspector, true) => s.tr("Hide Properties"),
                _ => s.tr(&s.keymap.binding(action).name),
            };
            button.help(help).help_keys(s.keymap.caps(action)).on_press_tx(move |s: &mut State, tx| {
                tx.instant();
                super::dock::run_by_key(s, tx.by_keys(), action);
            })
        }
    }
}

fn sidebar(s: &State, frame: &Frame) -> El {
    let reason = (!super::dock::has_content(s, super::dock::Side::Left)).then_some("This view has no sidebar");
    toggle(s, "bar-sidebar", &icons::SIDEBAR, "Sidebar", frame.sidebar > 0.0, Action::ToggleLeftDock, reason)
}

fn title_button(s: &State, room: f32) -> El {
    let c = &s.theme.c;
    let list = workspace::tabs(s);
    let name = list.iter().find(|tab| tab.active).map_or_else(|| "Kelvin".to_owned(), |tab| tab.title.clone());
    let name_chars = name.chars().count();
    let others = || list.iter().filter(|tab| !tab.active);
    let proposal = others().any(|tab| tab.agent.is_some());
    let stale = workspace::shared::changed(s);
    let attention = if list.iter().any(|tab| tab.changed_on_disk) {
        Some(c.warning)
    } else {
        (proposal || others().any(|tab| tab.unsaved)).then(|| if proposal { c.accent } else { c.ink_muted })
    };
    let edited = hud::unsaved(s);
    let open = s.palette.menu.as_ref().is_some_and(|menu| menu.anchor == Some(project_menu::ANCHOR));
    let chevron = el()
        .ml(-4.0)
        .child(icon(&icons::CHEVRON_DOWN, 12.0).color(c.ink_muted))
        .children(attention.map(|fill| el().key("project-attention").absolute(9.0, -2.0).size(size::DOT, size::DOT).radius(radius::FULL).fill(fill).a11y_hidden()));
    let mut button = row()
        .key(project_menu::ANCHOR)
        .h(space::ROW_H)
        .max_w(room)
        .px(4.0)
        .gap(GAP)
        .items_center()
        .radius(radius::ROW)
        .fill(if open { c.selected_wash } else { Color::TRANSPARENT })
        .hover(c.hover)
        .press(c.pressed)
        .cursor(Cursor::Pointer)
        .motion(motion::FAST)
        .role("button")
        .label(if stale { format!("{name}, changed on disk, review saved project") } else if edited { format!("{name}, edited, switch project") } else { format!("{name}, switch project") })
        .help(if stale { "Changed on disk. Open the project menu to reload." } else { "Switch project" })
        .on_press_tx(|s: &mut State, tx| {
            tx.instant();
            project_menu::toggle(s);
        })
        .child(Cut::Middle.text(name).font(ty::BODY_STRONG).color(c.ink).min_w(0.0).shrink())
        .children(super::layouts::shared_sheet(s).filter(|sheet| (name_chars + sheet.chars().count()) as f32 * TITLE_CHAR_W + TITLE_CHROME_W * if edited { 2.0 } else { 1.0 } <= room).map(|sheet| Cut::Middle.text(sheet).font(ty::BODY).color(c.ink_muted).min_w(0.0).shrink()))
        .child(chevron)
        .children(edited.then(|| {
            if room < TITLE_MIN + TITLE_CHROME_W {
                el().key("title-edited").size(size::DOT, size::DOT).radius(radius::FULL).fill(c.ink_muted).help("Edited")
            } else {
                text("Edited").font(ty::BODY).color(c.ink_muted)
            }
        }));
    if list.len() > 1 {
        button = button.help_keys(s.keymap.caps(Action::NextTab));
    }
    button
}

fn home_button(c: &Colors) -> El {
    row()
        .key(project_menu::ANCHOR)
        .h(space::ROW_H)
        .px(4.0)
        .gap(GAP)
        .items_center()
        .radius(radius::ROW)
        .hover(c.hover)
        .press(c.pressed)
        .cursor(Cursor::Pointer)
        .motion(motion::FAST)
        .role("button")
        .label("Kelvin, back to the start")
        .on_press(|s: &mut State| crate::project_manager::welcome::open(s))
        .child(text("Kelvin").font(ty::BODY_STRONG).color(c.ink))
}

fn mark(severity: Severity, count: usize, c: &Colors) -> El {
    row().gap(step::S1H).items_center().child(checks::severity_mark(severity, c)).child(text(count.to_string()).font(ty::FIGURE).color(c.ink))
}

fn checks_button(s: &State, window_w: f32) -> El {
    let c = &s.theme.c;
    let live = matches!(s.ui.view, View::Board | View::Schematic) && matches!(s.opening, Opening::Ready);
    let status = if s.checks.running.is_some() {
        Some("Running")
    } else if s.checks.problem.as_ref().is_some_and(|p| p.checker == s.checks.shown) {
        Some("Incomplete")
    } else if matches!(s.checks.finished(), Some((_, true))) {
        Some("Cancelled")
    } else if s.checks_out_of_date() {
        Some("Out of date")
    } else if !s.checks.ran() {
        Some("Not checked yet")
    } else {
        None
    };
    let counted = s.checks.badges().filter(|_| live && status.is_none()).map(|badges| (badges[0].0, badges[1].0));
    let label = match counted {
        Some((errors, warnings)) => format!("Checks, {errors} errors, {warnings} warnings"),
        None => format!("Checks, {}", status.unwrap_or("Unavailable")),
    };
    let button = row()
        .key("checks")
        .h(space::ROW_H)
        .pl(8.0)
        .pr(step::S2H)
        .gap(GAP)
        .items_center()
        .min_w(if s.tour.is_some() { 120.0 } else { 0.0 })
        .radius(radius::CHIP)
        .fill(if live && super::dock::checks_open(s) && !s.xray_open() { c.active } else { Color::TRANSPARENT })
        .role("button")
        .label(label)
        .children(super::tour::Cue::Checks.mark(s))
        .child(icon(&icons::CHECKS, 16.0).color(c.ink_muted))
        .children((counted.is_none() || window_w >= 720.0).then(|| text("Checks").font(ty::BODY_MEDIUM).color(c.ink)))
        .children(counted.filter(|(errors, warnings)| errors + warnings > 0).map(|(errors, warnings)| row().gap(GAP).items_center().children((errors > 0).then(|| mark(Severity::Error, errors, c))).children((warnings > 0).then(|| mark(Severity::Warning, warnings, c)))));
    if !live {
        return disabled_with(button, Some("Checks run on the board and the schematic"));
    }
    let button = button
        .hover(c.hover)
        .press(c.pressed)
        .cursor(Cursor::Pointer)
        .motion(motion::FAST)
        .on_press_tx(|s: &mut State, tx| {
            tx.instant();
            super::dock::run_by_key(s, tx.by_keys(), Action::ToggleChecks);
        });
    let mut help = s.action_name(Action::ToggleChecks);
    if let Some(status) = status {
        help.push_str(" · ");
        help.push_str(status);
    }
    button.help(help).help_keys(s.keymap.caps(Action::ToggleChecks))
}

pub(super) fn toggle_split_menu(s: &mut State) {
    if s.palette.menu.as_ref().is_some_and(|menu| menu.anchor == Some(SPLIT_ANCHOR)) {
        s.palette.menu = None;
        return;
    }
    let rows = super::palette::menubar::split_rows(s);
    if !rows.is_empty() {
        s.palette.menu = Some(Menu { at: [0.0, 0.0], rows, open: None, open_sub: None, clear: None, anchor: Some(SPLIT_ANCHOR) });
    }
}

fn split_control(s: &State, frame: &Frame) -> Option<El> {
    if !workspace::split::possible(s) || s.bom_shown() {
        return None;
    }
    let c = &s.theme.c;
    let narrow = workspace::split::stored_both(s) && frame.free()[2] < super::dock::SPLIT_MIN_CANVAS_W;
    let active = workspace::split::active(s);
    let help = if narrow {
        "Too narrow for two editors. Make the window wider."
    } else if active {
        "Show one editor"
    } else {
        "Show two editors side by side"
    };
    let main = icon_button(c, "view-split-toggle".into(), &icons::SPLIT, space::ICON_BUTTON, active)
        .role("switch")
        .label("Split view")
        .checked(active)
        .help(help)
        .help_keys(s.keymap.caps(Action::SplitView))
        .on_press_tx(|s: &mut State, tx| {
            tx.instant();
            super::dock::run_by_key(s, tx.by_keys(), Action::SplitView);
        })
        .on_secondary_press(|s: &mut State, _, _| toggle_split_menu(s));
    let menu = if active { "Split view options" } else { "Choose the second editor" };
    let chevron = row()
        .key("view-split-menu")
        .w(step::S6)
        .h(space::ICON_BUTTON)
        .center()
        .radius(radius::BUTTON)
        .hover(c.hover)
        .press(c.pressed)
        .cursor(Cursor::Pointer)
        .motion(motion::FAST)
        .role("button")
        .label(menu)
        .help(menu)
        .on_press(|s: &mut State| toggle_split_menu(s))
        .on_secondary_press(|s: &mut State, _, _| toggle_split_menu(s))
        .child(icon(&icons::CHEVRON_DOWN, 12.0).color(c.ink_muted));
    Some(row().key(SPLIT_ANCHOR).h(space::ROW_H).gap(space::STRIP_GAP).items_center().child(main).child(chevron))
}

fn right_cluster(s: &State, window_w: f32, editing: bool, frame: &Frame) -> El {
    let touring = s.tour.is_some();
    let presence = s.doc.agent.session.as_ref().filter(|_| editing && !touring && !super::agentbar::tasks::shown(s) && !super::agentbar::occupies_palette(s) && window_w >= NARROW).map(|session| agent::presence(s, session));
    stop(row().key("bar-right"), 3)
        .pin(None, Some(ITEM_Y), Some(space::EDGE), None)
        .h(space::ROW_H)
        .gap(4.0)
        .items_center()
        .children(presence)
        .children(crate::ai_switch::agent_mode(s).then(|| super::agentbar::tasks::switch(s, window_w >= NARROW)))
        .children(split_control(s, frame).filter(|_| !touring))
        .child(hud::search_trigger(s).mr(4.0))
        .children((editing && super::dock::narrow(s) && super::dock::properties::docked(s)).then(|| {
            let on = frame.inspector > 0.0 && !super::dock::checks_open(s);
            toggle(s, "bar-inspector", &icons::INSPECTOR, "Properties", on, Action::ToggleInspector, None)
        }))
        .children(editing.then(|| checks_button(s, window_w)))
        .children(super::tour::leave_button(s))
}

pub fn view(s: &State, cx: &Cx<State>, frame: &Frame) -> El {
    let c = &s.theme.c;
    let window_w = cx.layout_size("shell").map_or(1440.0, |[w, _]| w);
    let editing = !s.manager.shown;
    let home = s.manager.shown && s.engine.is_none();
    let left = frame.sidebar;
    let local = |x: f32| x - left;
    let toggle_x = (left - OPEN_TOGGLE_INSET).max(lead_start(cx));
    let title_x = if editing { (left + 12.0).max(toggle_x + TOGGLE_BESIDE_TITLE) } else if left > 0.0 { left + 12.0 } else { bare_title_x(cx, !home) };
    let right_w = cx.layout_size("bar-right").map_or(RIGHT_UNMEASURED, |[w, _]| w);
    let switch_end = window_w - space::EDGE - right_w - GAP;
    let touring = s.tour.is_some();
    let lock = editing && !touring && s.view_only();
    let reserve = if lock { super::view_only::CHIP_W + GAP } else { 0.0 };
    let switch_start = title_x + TITLE_MIN + reserve + GAP;
    let full = hud::switch_w(s);
    let switch_w = if switch_end - switch_start >= full { full } else { hud::collapsed_w() };
    let switch_x = ((window_w - switch_w) / 2.0).clamp(switch_start, (switch_end - switch_w).max(switch_start));
    let room = if home { switch_end - title_x } else { switch_x - GAP - title_x };
    let title = if home {
        home_button(c)
    } else if touring {
        super::tour::title(s, room)
    } else {
        row().gap(GAP).items_center()
            .child(stop(title_button(s, (room - reserve).max(TITLE_MIN)), 1))
            .children(lock.then(|| stop(super::view_only::control(s), 1)))
    };
    let menu = (!cfg!(target_os = "macos") && !home && !touring).then(|| {
        let open = s.palette.menu.as_ref().is_some_and(|menu| menu.anchor == Some(super::palette::menubar::BUTTON));
        let button = row()
            .key(super::palette::menubar::BUTTON)
            .h(space::ROW_H)
            .px(8.0)
            .gap(step::S1H)
            .items_center()
            .radius(radius::ROW)
            .fill(if open { c.active } else { Color::TRANSPARENT })
            .hover(c.hover)
            .press(c.pressed)
            .cursor(Cursor::Pointer)
            .motion(motion::FAST)
            .role("button")
            .label("Menu")
            .help("Menu")
            .help_keys([alt_name()])
            .on_press(|s: &mut State| super::palette::menu::toggle_bar(s, None))
            .child(icon(&icons::MENU, 16.0).color(c.ink_muted))
            .child(text("Menu").font(ty::BODY_MEDIUM).color(c.ink));
        stop(button, 1).absolute(local(space::EDGE), ITEM_Y)
    });
    if let Some(product) = &s.product && editing {
        return band(c,0.).children(menu)
            .child(stop(title_button(s,room.max(TITLE_MIN)),1).absolute(lead_start(cx),ITEM_Y))
            .child(stop(row().key("bar-right").pin(None,Some(ITEM_Y),Some(space::EDGE),None).h(space::ROW_H).items_center().gap(step::S1)
                .child(hud::search_trigger(s))
                .child(super::agentbar::tasks::switch(s,window_w>=NARROW))
                .child(super::chrome::labeled_tool_button(c,"asm-checks".into(),&icons::CHECKS,"Checks",space::ROW_H*4.,!product.hide_checks)
                    .on_press(|s:&mut State|if let Some(p)=s.product.as_mut(){p.hide_checks=!p.hide_checks;})),3));
    }
    let sidebar = editing.then(|| stop(sidebar(s, frame), 1).absolute(local(toggle_x), ITEM_Y));
    band(c, left)
        .children(menu)
        .children(sidebar)
        .child(stop(title, 1).absolute(local(title_x), ITEM_Y))
        .children((!home).then(|| stop(hud::switch(s, switch_w), 1).absolute(local(switch_x), ITEM_Y)))
        .child(right_cluster(s, window_w, editing, frame))
}

pub fn plain(s: &State, cx: &Cx<State>, name: String, edited: bool) -> El {
    let c = &s.theme.c;
    let title = row()
        .key("bar-title")
        .h(space::ROW_H)
        .gap(GAP)
        .items_center()
        .child(text(name).font(ty::BODY_STRONG).color(c.ink))
        .children(edited.then(|| text("Edited").font(ty::BODY).color(c.ink_muted)));
    band(c, 0.0)
        .child(title.absolute(bare_title_x(cx, false), ITEM_Y))
        .child(stop(row().key("bar-right"), 3).pin(None, Some(ITEM_Y), Some(space::EDGE), None).h(space::ROW_H).child(hud::search_trigger(s)))
}
