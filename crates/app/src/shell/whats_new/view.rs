use rune::{Color, El, Key, ScrollSpec, Tx, col, el, icon, row, spacer, text};
use rune_kit::glyphs;

use super::{BODY, Item, Notice, ROW, Resolved, close, open_list, resolve, settle};
use crate::shell::chrome::{self, Weight, caps, icon_button, surface};
use crate::shell::feedback::Kind;
use crate::shell::frame::{ABOVE_PALETTE, Frame};
use crate::shell::{View, icons};
use crate::shell::keymap::{Action, Scope, command_scope};
use crate::shell::palette::{self, Target};
use crate::shell::State;
use crate::theme::{radius, space, step, text as ty};

const WIDTH: f32 = 612.0;
const MARGIN_LEFT: f32 = 24.0;
const FADE: f32 = 24.0;
const THUMB_H: f32 = 28.0;

pub(in crate::shell) fn line(s: &State, frame: &Frame) -> Option<El> {
    let Notice::Shown { release, .. } = &s.whats_new else { return None };
    if s.whats_new_row() == 0.0 {
        return None;
    }
    let c = &s.theme.c;
    let words = format!("Kelvin {} is installed.", release.version);
    let sentence = text(words.clone()).font(ty::BODY).color(c.ink).min_w(0.0).shrink().truncate().help_when_truncated(words);
    let see = chrome::button(&s.theme.kit, "whats-new-open", "See what's new", Weight::Secondary).h(28.0).on_press_tx(|s: &mut State, tx: &mut Tx| {
        tx.instant();
        open_list(s);
    });
    let dismiss = icon_button(c, "whats-new-dismiss".to_owned(), &glyphs::CLOSE, space::ICON_BUTTON, false).label("Dismiss update notice").help("Dismiss").on_press_tx(|s: &mut State, tx: &mut Tx| {
        settle(s, Notice::Idle, Some(tx));
    });
    let strip = row().key("whats-new-row").role("status").h(ROW).px(MARGIN_LEFT).gap(12.0).items_center().fill(canvas_ground(s)).child(sentence).child(see).child(dismiss);
    Some(strip.pin(Some(frame.sidebar), Some(frame.below_tabs()), Some(frame.inspector), None))
}

pub(in crate::shell) fn canvas_ground(s: &State) -> Color {
    if s.ui.view == View::Board3d {
        return s.theme.c.ground;
    }
    let [r, g, b] = s.canvases[s.ui.view.canvas()].scene.background;
    let decode = rune::color::srgb_decode;
    Color { r: decode(r), g: decode(g), b: decode(b), a: 1.0 }
}

fn scope_words(scope: Scope) -> &'static str {
    match scope {
        Scope::Board | Scope::BoardOrGerber => "Open a board to use this command.",
        Scope::Schematic | Scope::Sheet | Scope::Symbol => "Open a schematic to use this command.",
        _ => "Switch editors to use this command.",
    }
}

pub(super) fn unavailable(s: &State, item: &Item) -> Option<String> {
    if item.view.as_deref() == Some("board") && (s.ui.view != View::Board || s.manager.shown || s.ds.is_some()) {
        return Some(scope_words(Scope::Board).to_owned());
    }
    match resolve(&item.action) {
        Resolved::Keymap(action) => {
            if !crate::ai_switch::visible(s, action) {
                return Some("AI is off. Turn it on first.".to_owned());
            }
            if action == Action::AgentMode && let Some(blocked) = crate::shell::agentbar::mode_menu_blocked(s) {
                return Some(blocked.to_owned());
            }
            let scope = s.keymap.binding(action).scope;
            if !scope.applies(s.area()) {
                return Some(scope_words(scope).to_owned());
            }
            palette::disabled(s, &Target::Command(action)).map(str::to_owned)
        }
        Resolved::Engine(name) => {
            let scope = kelvin_engine::core::find_command(name).map(command_scope).filter(|scope| *scope != Scope::Everywhere).or_else(|| name.starts_with("board.").then_some(Scope::Board));
            if let Some(scope) = scope.filter(|scope| !scope.applies(s.area())) {
                return Some(scope_words(scope).to_owned());
            }
            palette::disabled(s, &Target::Engine(name)).map(str::to_owned)
        }
        Resolved::Plugin(id) => {
            if !matches!(s.ui.view, crate::shell::View::Board | crate::shell::View::Schematic) {
                return Some("Open a board or schematic to use this command.".to_owned());
            }
            palette::disabled(s, &Target::Native(id)).map(str::to_owned)
        }
    }
}

fn try_it(s: &mut State, item: &'static Item, tx: &mut Tx) {
    if let Some(reason) = unavailable(s, item) {
        s.say(Kind::Refusal { near: None }, reason, "");
        return;
    }
    close(s);
    match resolve(&item.action) {
        Resolved::Keymap(action) => s.run(action),
        Resolved::Engine(name) => {
            s.ui.palette_open = true;
            palette::open_form(s, name);
            if let Some(key) = s.palette.form.as_ref().and_then(palette::form::Form::first_focus) {
                tx.focus_when_shown(key, false);
            }
        }
        Resolved::Plugin(id) => s.open_plugin(&id, tx),
    }
    if let Some(key) = &item.focus {
        let by_keys = tx.by_keys();
        tx.focus_when_shown(key, by_keys);
    }
}

fn item_row(s: &State, item: &'static Item, width: f32) -> El {
    let c = &s.theme.c;
    let keys = match resolve(&item.action) {
        Resolved::Keymap(found) => s.keymap.caps(found),
        _ => Vec::new(),
    };
    let reason = unavailable(s, item);
    let go = reason.is_none().then(|| {
        chrome::button(&s.theme.kit, format!("whats-new-try-{}", item.id), &item.button, Weight::Secondary)
            .label(format!("{} · {}", item.button, item.title))
            .on_press_tx(move |s: &mut State, tx: &mut Tx| try_it(s, item, tx))
    });
    let key = format!("whats-new-item-{}", item.id);
    let shortcut = (!keys.is_empty()).then(|| caps(c, &keys));
    let rotation = item.id == "rotate-by-angle";
    let demo = rotation || item.id == "optimize-tracks";
    if demo && s.whats_new_held.rotation == rotation {
        let (picture, controls) = if rotation {
            (super::dial::preview(s), super::dial::presets(s))
        } else {
            (super::dial::route(s), super::dial::comparison(s))
        };
        let copy = col().items_start().min_w(0.0).grow(1.0).gap(step::S2)
            .child(row().items_center().gap(step::S3).flex_wrap().child(text(item.title.clone()).font(ty::TITLE).color(c.ink).wrap()).children(shortcut))
            .child(text(item.sentence.clone()).font(ty::BODY).color(c.ink_muted).wrap())
            .child(controls)
            .children(go);
        let layout = if width >= 496.0 { row().items_center() } else { col().items_center() };
        return layout.key(key).gap(step::S4).pb(step::S4)
            .border_sides([0.0, 0.0, 0.5, 0.0], c.edge)
            .child(picture).child(copy);
    }
    let glyph = match item.id.as_str() {
        "auto-pan" => &icons::MOVE_RIGHT,
        "pad-exits" => &icons::PAD,
        "optimize-tracks" => &icons::ROUTE,
        "rotate-by-angle" => &icons::ROTATE_Z_CCW,
        "fabrication-notes" => &icons::PACKAGE,
        "trusted-agent" => &icons::RAYS,
        "manual" => &icons::SHEETS,
        "report-a-problem" => &icons::TEXT_BOX,
        "automatic-updates" => &icons::DOWNLOAD,
        "agent-chat" => &icons::SIDEBAR,
        "pcb-layouts" => &icons::LAYERS,
        "focus-lenses" => &icons::POWER,
        "price-tiers" => &icons::CHECKS,
        "t-teardrops" => &icons::JUNCTION,
        "split-plots" => &icons::SPLIT,
        "x-ray" => &icons::POWER,
        "chip-check" => &icons::CHECKS,
        "kicad-11" => &icons::SHEETS,
        "agent-simulation" => &icons::BEZIER,
        "whole-board-router" => &icons::ROUTE,
        "ribbon-routing" => &icons::BUS,
        "drag-parts" => &icons::PART,
        "opencode" => &icons::SIDEBAR,
        "work-together" => &icons::POINTER,
        "studio-stills" => &icons::CAMERA,
        "close-project" => &icons::CROSS_SMALL,
        "crosstalk" => &icons::BEZIER,
        "footprint-3d" => &icons::PART,
        "net-navigator" => &icons::ROUTE,
        "usage-data" => &icons::INSPECT,
        "edit-in-place" => &icons::TEXT_BOX,
        "find-similar" => &icons::SELECT,
        "part-zip" => &icons::PACKAGE,
        "signal-types" => &icons::ROUTE_PAIR,
        "compare-versions" => &icons::COLUMNS,
        "old-projects" => &icons::UNARCHIVE,
        "shortcut-sets" => &icons::COMMAND,
        _ => &icons::MARK,
    };
    let title = row().gap(step::S2).items_center().flex_wrap()
        .child(text(item.title.clone()).font(ty::BODY_STRONG).color(c.ink).wrap()).children(shortcut);
    let words = col().gap(step::HALF).grow(1.0).min_w(0.0)
        .child(title)
        .child(text(item.sentence.clone()).font(ty::LABEL).color(c.ink_muted).wrap());
    let preview = demo.then(|| chrome::button(&s.theme.kit, format!("preview-{}", item.id), "Preview", Weight::Secondary)
        .label(format!("Preview {}", item.title))
        .on_press_tx(move |s: &mut State, tx| {
            tx.instant();
            s.whats_new_held.rotation = rotation;
            let focus = if rotation { "preview-dial" } else if s.whats_new_held.optimized { "preview-after" } else { "preview-before" };
            tx.focus_when_shown(focus, tx.by_keys());
        }));
    let content = if width >= 440.0 { row().items_center() } else { col().items_start() };
    let line = row().key(key).gap(step::S3).py(step::S2H).items_start()
        .child(icon(glyph, 20.0).color(c.ink_muted))
        .child(content.grow(1.0).min_w(0.0).gap(step::S2).child(words).children(preview).children(go));
    match reason {
        Some(reason) if !demo => line.help(reason),
        _ => line,
    }
}

pub(in crate::shell) fn list(s: &State, free: [f32; 4]) -> Option<El> {
    let Notice::Listed { version, release } = &s.whats_new else { return None };
    let (version, release) = (*version, *release);
    let c = &s.theme.c;
    let [free_x, free_y, free_w, free_h] = free;
    let width = WIDTH.min((free_w - step::S6 * 2.0).max(240.0));
    let left = free_x + ((free_w - width) / 2.0).round();
    let room = (free_h - ABOVE_PALETTE - step::S6).max(160.0);
    let top = free_y + step::S3;
    let inset = if width >= 440.0 { step::S6 } else { step::S3 };
    let heading = row()
        .h(space::DIALOG_HEADER_H)
        .pl(inset).pr(step::S4)
        .gap(step::S2)
        .items_center()
        .child(text("What’s new").font(ty::HEADING).color(c.ink))
        .child(text(format!("Kelvin {version}")).font(ty::BODY).color(c.ink))
        .child(spacer())
        .child(icon_button(c, "whats-new-close".to_owned(), &glyphs::CLOSE, space::ICON_BUTTON, false).label("Close What's new").help("Close").on_press(|s: &mut State| close(s)));
    let rows = match release {
        Some(release) => {
            let mut items: Vec<_> = release.items.iter().collect();
            if s.whats_new_held.rotation {
                items.sort_by_key(|item| item.id != "rotate-by-angle");
            }
            col().px(inset).pb(step::S4).children(items.into_iter().map(|item| item_row(s, item, width)))
        }
        None => col().px(inset).pb(step::S4).child(text(format!("Kelvin {version} has no list of changes.")).font(ty::BODY).color(c.ink).wrap()),
    };
    let held = &s.whats_new_held;
    let (offset, thumb, shown) = (held.offset.clone(), held.thumb.clone(), held.shown.clone());
    let body = col()
        .key(BODY)
        .w_full()
        .max_h(room - space::DIALOG_HEADER_H)
        .scroll(ScrollSpec { stick_bottom: false })
        .scroll_edge_fade(FADE)
        .scroll_margin(FADE)
        .on_scroll_offset(move |at| {
            offset.set(at.offset[1]);
            let more = at.max[1] > 0.5;
            shown.set(if more { 1.0 } else { 0.0 });
            let travel = (at.viewport[1] - THUMB_H).max(0.0);
            thumb.set([0.0, if at.max[1] > 0.0 { at.offset[1] / at.max[1] * travel } else { 0.0 }]);
        })
        .child(rows);
    let indicator = el()
        .key("whats-new-more")
        .pin(None, Some(0.0), Some(3.0), None)
        .size(3.0, THUMB_H)
        .radius(radius::FULL)
        .fill(c.ink_muted.alpha(0.55))
        .live_offset(&held.thumb)
        .live_opacity(&held.shown);
    let card = surface(c)
        .key("whats-new-card")
        .w(width)
        .role("dialog")
        .label(format!("What's new in {version}"))
        .focusable(true)
        .autofocus()
        .on_key(|s: &mut State, ev, _| {
            let escape = ev.key == Key::Escape;
            if escape {
                close(s);
            }
            escape
        })
        .child(heading)
        .child(el().child(body).child(indicator));
    let card = card.pin(Some(left), Some(top), None, None);
    if s.manager.shown {
        let shade = el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).fill(c.scrim)
            .on_press(|s: &mut State| close(s));
        return Some(el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).child(shade).child(card));
    }
    Some(card)
}
