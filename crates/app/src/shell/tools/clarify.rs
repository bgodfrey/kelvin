// Port of KiCad 10.0.8 common/tool/selection_tool.cpp SELECTION_TOOL::doSelectionMenu: the menu of the items under the
// cursor, the first nine numbered, "Select All" and "Show More Choices", with the pointed item brightened.

use rune::{Color, Cursor, El, Key, KeyEvent, col, el, row, spacer};

use super::super::chrome::{Cut, caps, surface};
use super::super::State;
use super::select::{Modifiers, Picked, apply};
use crate::shell::keymap::Action;
use crate::theme::{motion, radius, space, text as ty};
use kelvin_render::Emphasis;

const MAX_ITEMS: usize = 100;
const MENU_W: f32 = 320.0;
const VISIBLE_ROWS: f32 = 14.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Item(usize),
    All,
    More,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Then {
    Select,
    Delete,
}

pub struct Menu {
    pub at: [f32; 2],
    picked: Picked,
    mods: Modifiers,
    then: Then,
    pub pointed: Option<Choice>,
}

impl Menu {
    pub fn new(at: [f32; 2], picked: Picked, mods: Modifiers) -> Menu {
        Menu { at, picked, mods, pointed: None, then: Then::Select }
    }

    pub fn deleting(at: [f32; 2], picked: Picked, mods: Modifiers) -> Menu {
        Menu { at, picked, mods, pointed: None, then: Then::Delete }
    }

    fn count(&self) -> usize {
        self.picked.kept.len().min(MAX_ITEMS)
    }
}

fn point_at(s: &mut State, choice: Option<Choice>) {
    let Some(menu) = s.tools.select.clarify.as_mut() else { return };
    if menu.pointed == choice {
        return;
    }
    menu.pointed = choice;
    s.emphasize();
    let Some(menu) = &s.tools.select.clarify else { return };
    let handles: Vec<_> = match choice {
        Some(Choice::Item(k)) => menu.picked.kept[k].handles.clone(),
        Some(Choice::All) => menu.picked.kept.iter().flat_map(|c| c.handles.iter().copied()).collect(),
        _ => Vec::new(),
    };
    if handles.is_empty() {
        return;
    }
    let index = super::editor(s).canvas();
    let scene = &mut s.canvases[index].scene;
    for h in handles {
        scene.set_emphasis(h, Emphasis::Highlight);
    }
    scene.dim_normal = true;
}

fn choose(s: &mut State, choice: Choice) {
    let Some(menu) = s.tools.select.clarify.as_mut() else { return };
    match choice {
        Choice::More => {
            let more = std::mem::take(&mut menu.picked.more);
            menu.picked.kept.extend(more);
            menu.pointed = None;
            s.emphasize();
        }
        Choice::All | Choice::Item(_) => {
            let menu = s.tools.select.clarify.take().expect("the menu is open");
            let ids: Vec<_> = match choice {
                Choice::Item(k) => vec![menu.picked.kept[k].id],
                _ => menu.picked.kept.iter().map(|c| c.id).collect(),
            };
            apply(s, &ids, menu.mods);
            if menu.then == Then::Delete {
                s.run(Action::Delete);
            }
        }
    }
}

pub fn on_key(s: &mut State, ev: &KeyEvent) -> bool {
    let Some(menu) = &s.tools.select.clarify else { return false };
    let count = menu.count();
    let has_more = !menu.picked.more.is_empty();
    let order: Vec<Choice> = (0..count).map(Choice::Item).chain([Choice::All]).chain(has_more.then_some(Choice::More)).collect();
    let at = menu.pointed.and_then(|p| order.iter().position(|&c| c == p));
    match &ev.key {
        Key::Escape => {
            s.tools.select.clarify = None;
            s.emphasize();
        }
        Key::Text(t) => match t.to_ascii_lowercase().as_str() {
            "a" => choose(s, Choice::All),
            "m" if has_more => choose(s, Choice::More),
            digit => {
                if let Some(n) = digit.parse::<usize>().ok().filter(|&n| (1..=9).contains(&n) && n <= count) {
                    choose(s, Choice::Item(n - 1));
                }
            }
        },
        Key::Down => point_at(s, Some(order[at.map_or(0, |k| (k + 1) % order.len())])),
        Key::Up => point_at(s, Some(order[at.map_or(order.len() - 1, |k| (k + order.len() - 1) % order.len())])),
        Key::Enter => {
            if let Some(choice) = at.map(|k| order[k]) {
                choose(s, choice);
            }
        }
        _ => {}
    }
    true
}

fn entry(s: &State, choice: Choice, label: String, cap: Option<String>) -> El {
    let c = &s.theme.c;
    let pointed = s.tools.select.clarify.as_ref().is_some_and(|m| m.pointed == Some(choice));
    row()
        .key(format!("clarify-{choice:?}"))
        .h(space::ROW_H)
        .px(space::ROW_PAD)
        .gap(12.0)
        .items_center()
        .radius(radius::ROW)
        .fill(if pointed { c.hover } else { Color::TRANSPARENT })
        .motion(motion::FAST)
        .cursor(Cursor::Pointer)
        .role("menuitem")
        .on_hover_change(move |s: &mut State, inside, _| {
            let pointed = s.tools.select.clarify.as_ref().and_then(|m| m.pointed);
            if inside {
                point_at(s, Some(choice));
            } else if pointed == Some(choice) {
                point_at(s, None);
            }
        })
        .on_press(move |s: &mut State| choose(s, choice))
        .child(Cut::Tail.text(label).font(ty::LABEL).color(c.ink))
        .child(spacer())
        .children(cap.map(|k| caps(c, &[k])))
}

pub fn view(s: &State, menu: &Menu) -> El {
    let c = &s.theme.c;
    let count = menu.count();
    let items = col().children(menu.picked.kept.iter().take(count).enumerate().map(|(k, cand)| entry(s, Choice::Item(k), super::hover::track_label(s, cand.id).unwrap_or_else(|| cand.label.clone()), (k < 9).then(|| (k + 1).to_string()))));
    let items = if count as f32 > VISIBLE_ROWS { crate::shell::chrome::scrolled(items.max_h(space::ROW_H * VISIBLE_ROWS)) } else { items };
    let rows = (count as f32).min(VISIBLE_ROWS) + 1.0 + f32::from(!menu.picked.more.is_empty());
    let height = rows * space::ROW_H + 9.0 + 8.0;
    let canvas = super::editor(s).canvas();
    let [viewport_w, viewport_h] = s.canvases[canvas].viewport();
    let [left, top] = crate::shell::frame::canvas_origin(s, canvas);
    let x = left + menu.at[0].min(viewport_w as f32 - MENU_W - space::EDGE).max(space::EDGE);
    let y = top + menu.at[1].min(viewport_h as f32 - height - space::EDGE).max(space::EDGE);
    surface(c)
        .key("clarify")
        .pin(Some(x), Some(y), None, None)
        .w(MENU_W)
        .padding(4.0)
        .role("menu")
        .transition(motion::at_once())
        .child(items)
        .child(el().h(1.0).mx(space::ROW_PAD).my(4.0).fill(c.rule))
        .child(entry(s, Choice::All, "Select All".into(), Some("A".into())))
        .children((!menu.picked.more.is_empty()).then(|| entry(s, Choice::More, "Show More Choices\u{2026}".into(), Some("M".into()))))
}

pub fn highlight_scene(s: &mut State) {
    use kelvin_engine::pcb::text::FieldId;
    use kelvin_render::pcb::ItemId as Painted;

    s.ui.view = super::super::View::Board;
    let Some(board) = s.engine.as_ref().map(|engine| std::sync::Arc::new(engine.design().pcb())) else { return };
    for (f, footprint) in board.footprints.iter().enumerate() {
        let Some((k, field)) = footprint.fields.iter().enumerate().find(|(_, field)| field.id == FieldId::Reference && field.text.base.visible) else { continue };
        let centre = field.text.base.pos;
        s.canvases[super::super::BOARD].jump_to(([f64::from(centre.x), f64::from(centre.y)], 14.0 / 1_000_000.0));
        let accuracy = 3.0 * super::per_point(s);
        let on_a_stroke = (-40..=40).flat_map(|dx| (-10..=10).map(move |dy| centre + kelvin_engine::geom::V2::new(dx * 50_000, dy * 50_000))).find(|&at| {
            let under = super::board::under(s, at, accuracy);
            super::board::host(s).is_some_and(|host| under.iter().any(|hit| host.pcb.item_of(hit.0) == Some(Painted::FpField(f, k))))
        });
        let Some(at) = on_a_stroke else { continue };
        let picked = super::board::point(s, at, accuracy, Modifiers::default());
        let Some(choice) = picked.kept.iter().position(|candidate| candidate.id == field.text.uuid) else { continue };
        if picked.kept.len() < 2 {
            continue;
        }
        s.tools.select.clarify = Some(Menu::new(super::screen(s, at), picked, Modifiers::default()));
        point_at(s, Some(Choice::Item(choice)));
        return;
    }
}
