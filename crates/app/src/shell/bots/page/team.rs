use kelvin_ax::bots::{Bot, Mate};
use rune_kit::Switch;
use rune::{El, LineCap, Shape, canvas, col, el, icon, row, text};

use super::super::picker::{self, Picking};
use super::super::{State, faces};
use super::pieces::{Open, heading, item, menu, quiet, toggle};
use super::change;
use crate::shell::chrome::{Cut, disabled_with, icon_button};
use crate::shell::icons;
use crate::theme::{marks, space, step, text as ty};

const ROW: f32 = 44.0;
const BUS: f32 = 14.0;
const INDENT: f32 = 44.0;
const BEND: f32 = 10.0;
const FACE: f32 = 28.0;
const NAME: f32 = 80.0;

fn trace(count: usize) -> El {
    let ink = marks::copper();
    let middle = |index: usize| ROW * index as f32 + ROW / 2.0;
    let last = middle(count - 1);
    let mut shape = Shape::new().line([BUS, 0.0], [BUS, last - BEND], 1.5, LineCap::Round, ink);
    for index in 0..count {
        let y = middle(index);
        shape = shape.stroke(vec![[BUS, y - BEND], [BUS + BEND, y], [INDENT - step::S1, y]], 1.5, ink)
            .fill((0..12).map(|n| {
                let angle = std::f32::consts::TAU * n as f32 / 12.0;
                [INDENT - step::S1 + 2.5 * angle.cos(), y + 2.5 * angle.sin()]
            }).collect::<Vec<_>>(), ink);
    }
    canvas(shape).size(INDENT, ROW * count as f32).absolute(0.0, 0.0).a11y_hidden()
}

fn mate_row(s: &State, mate: &Mate) -> El {
    let c = &s.theme.c;
    let id = mate.bot.clone();
    let name = s.bots.name(&id).to_owned();
    let most = mate.most;
    let step_to = |key: &'static str, glyph: &'static rune::Icon, label: &str, to: u8, enabled: bool| {
        let id = id.clone();
        let button = icon_button(c, format!("page-{key}-{id}"), glyph, space::ICON_BUTTON, false)
            .role("button").label(format!("{label} {name}")).help(label);
        if enabled {
            button.on_press(move |s: &mut State| change(s, |bot| {
                if let Some(mate) = bot.team.iter_mut().find(|mate| mate.bot == id) {
                    mate.most = to;
                }
            }))
        } else {
            disabled_with(button, None)
        }
    };
    let removing = id.clone();
    let remove = icon_button(c, format!("page-drop-{id}"), &rune_kit::glyphs::CLOSE, space::ICON_BUTTON, false)
        .role("button").label(format!("Remove {name} from the team")).help("Remove from the team")
        .on_press(move |s: &mut State| change(s, |bot| bot.team.retain(|mate| mate.bot != removing)));
    row().key(format!("page-team-{id}")).h(ROW).items_center().gap(step::S2).pl(INDENT).hover_group()
        .child(faces::face(s, &id, FACE))
        .child(Cut::Tail.text(name.clone()).font(ty::BODY_MEDIUM).color(c.ink).max_lines(1).grow(1.0).min_w(NAME))
        .child(row().key(format!("page-mate-{id}")).min_w(0.0).shrink().child(picker::button(s, Picking::Mate(id.clone()))))
        .child(row().items_center().gap(step::HALF)
            .child(step_to("fewer", &rune_kit::glyphs::DASH, "Fewer", most.saturating_sub(1), most > 1))
            .child(text(format!("up to {most}")).font(ty::FIGURE).color(c.ink))
            .child(step_to("more", &icons::PLUS, "More", most + 1, most < 6)))
        .child(el().group_opacity(0.0, 1.0).child(remove))
}

fn others<'a>(s: &'a State, bot: &'a Bot) -> impl Iterator<Item = &'a Bot> {
    s.bots.order.iter().filter_map(|id| s.bots.bot(id))
        .filter(move |other| other.id != bot.id && !bot.team.iter().any(|mate| mate.bot == other.id))
}

pub(super) fn adding(s: &State, bot: &Bot) -> El {
    menu(s, "page-mate-menu", "page-add-mate", 260.0, others(s, bot).map(|other| {
        let id = other.id.clone();
        item(s, format!("page-pick-{id}"), Some(faces::face(s, &id, 22.0)), &other.name, false)
            .on_press(move |s: &mut State| {
                s.bots.page.open = None;
                let id = id.clone();
                change(s, |bot| bot.team.push(Mate { bot: id, model: None, most: 1 }));
            })
    }))
}

pub(super) fn view(s: &State, bot: &Bot) -> El {
    let c = &s.theme.c;
    let add = quiet(s, "page-add-mate", "Add a bot").h(space::CONTROL).expanded(s.bots.page.open == Some(Open::Mate))
        .child(icon(&icons::PLUS, 14.0).color(c.ink_muted).a11y_hidden())
        .child(text("Add a bot").font(ty::BODY_MEDIUM).color(c.ink))
        .on_press(|s: &mut State| toggle(s, Open::Mate));
    col().gap(step::S2)
        .child(heading(s, "Team"))
        .children((!bot.team.is_empty()).then(|| col()
            .child(trace(bot.team.len()))
            .children(bot.team.iter().map(|mate| mate_row(s, mate)))))
        .child(row().ml(-step::S2).child(add))
        .child(row().pt(step::S2).items_center().justify_between().gap(step::S4).min_h(space::ICON_BUTTON)
            .child(text("May make bots").font(ty::BODY_MEDIUM).color(c.ink))
            .child(Switch::new(bot.makes).standard().label("May make bots").hide_label()
                .on_toggle(|s: &mut State| change(s, |bot| bot.makes = !bot.makes))
                .build(&s.theme.kit).key("page-makes")))
}
