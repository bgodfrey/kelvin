use kelvin_ax::bots::{Bot, Face};
use kelvin_engine::kiid::Kiid;
use rune::{Align, Color, Cursor, El, FileDialogOptions, FileDialogResult, Side, TextEdit, Tx, col, edit_access, el, icon, row, spacer, text, text_input};

use super::super::{Here, State, act, composer, faces};
use super::pieces::{Open, quiet, toggle};
use super::{bind, change, past};
use crate::shell::chrome::{Cut, Weight, button, disabled_with, pressable, surface};
use crate::shell::confirm::{self, Dialog, Reply};
use crate::shell::feedback::Kind;
use crate::shell::icons;
use crate::theme::{motion, radius, space, step, stroke, text as ty};

const FACE: f32 = 72.0;
const PREVIEW: f32 = 64.0;
const TARGET: f32 = 30.0;

fn last_worked(s: &State, bot: &Bot) -> (String, Color) {
    let c = &s.theme.c;
    let chats = || s.bots.chats.iter().filter(|chat| chat.bot == bot.id);
    if chats().any(|chat| chat.crew.for_person().is_some()) {
        return ("Needs you".into(), c.warning);
    }
    if let Some(lead) = chats().filter_map(|chat| chat.crew.lead()).find(|lead| super::super::busy(&lead.phase)) {
        let doing = if lead.doing.is_empty() { "Working".into() } else { lead.doing.clone() };
        return (doing, c.ink_muted);
    }
    let at = chats().map(super::super::last_at).max();
    (at.map_or_else(|| "Has not worked yet".into(), |at| format!("Last worked {}", past::ago(at).to_lowercase())), c.ink_muted)
}

fn name_field(s: &State, bot: &Bot) -> El {
    let c = &s.theme.c;
    let own = &s.bots.page;
    let value = if own.bound == bot.id { own.name.clone() } else { TextEdit::new(&bot.name) };
    let input = text_input(&value, ty::TITLE).single_line().key("bot-name").label("Name").color(c.ink)
        .placeholder("Name", c.ink_muted).caret(c.ink, c.accent_wash)
        .on_edit(edit_access(|s: &mut State| {
            bind(s);
            &mut s.bots.page.name
        }))
        .on_input_change(|s: &mut State, _| {
            let name = s.bots.page.name.text.trim().to_owned();
            if !name.is_empty() {
                change(s, |bot| bot.name = name);
            }
        });
    col().hover_group().min_w(0.0).gap(step::HALF)
        .child(input)
        .child(el().h(1.0).fill(c.edge).a11y_hidden().group_opacity(if value.focused { 1.0 } else { 0.0 }, 1.0))
}

pub(super) fn view(s: &State, bot: &Bot) -> El {
    let c = &s.theme.c;
    let (line, ink) = last_worked(s, bot);
    let face = pressable(el().key("page-face"), c).size(FACE, FACE).center().radius(radius::CONTROL)
        .fill(Color::TRANSPARENT).cursor(Cursor::Pointer).focusable(true).focus_ring(stroke::RING, 2.0, c.focus_ring)
        .role("button").label("Change face").help("Change face").expanded(s.bots.page.open == Some(Open::Face))
        .child(faces::face(s, &bot.id, FACE))
        .on_press(|s: &mut State| toggle(s, Open::Face));
    let maker = bot.made_by.as_deref().and_then(|maker| s.bots.bot(maker));
    let made = maker.map(|maker| {
        let (id, words) = (maker.id.clone(), format!("Made by {}", maker.name));
        row().ml(-step::S1).child(quiet(s, "page-maker", words.clone()).h(space::ICON_BUTTON).px(step::S1)
            .child(text(words).font(ty::LABEL).color(c.ink_muted))
            .on_press(move |s: &mut State| act::go(s, Here::Page(id.clone()))))
    });
    let id = bot.id.clone();
    row().items_center().gap(step::S4).min_w(0.0)
        .child(face)
        .child(col().grow(1.0).min_w(0.0).gap(step::S1)
            .child(name_field(s, bot))
            .child(Cut::Tail.text(line).font(ty::LABEL).color(ink).max_lines(1).min_w(0.0))
            .children(made))
        .child(button(&s.theme.kit, "page-message", "Message", Weight::Primary).h(space::PRIMARY_H)
            .on_press(move |s: &mut State| {
                let project = s.bots.bot(&id).and_then(|bot| bot.project.clone());
                act::open_bot(s, &id, project);
            }))
}

fn pick(s: &State, key: String, label: String, chosen: bool, face: impl Fn(&mut Face) + 'static) -> El {
    let c = &s.theme.c;
    pressable(el().key(key), c).size(TARGET, TARGET).center().radius(radius::BUTTON)
        .fill(if chosen { c.selected_wash } else { Color::TRANSPARENT }).cursor(Cursor::Pointer).focusable(true)
        .focus_ring(stroke::RING, 0.0, c.focus_ring).role("radio").label(&label).help(label).checked(chosen)
        .on_press(move |s: &mut State| {
            let Here::Page(id) = &s.bots.here else { return };
            let mut next = faces::chosen(s, id);
            face(&mut next);
            change(s, |bot| bot.face = Some(next));
        })
}

pub(super) fn chooser(s: &State, bot: &Bot) -> El {
    let c = &s.theme.c;
    let now = faces::chosen(s, &bot.id);
    let shape = faces::outline(s, &bot.id);
    let line = || row().justify_center().gap(step::HALF).focus_group();
    let outlines = line().label("Outline").children((0..faces::OUTLINES).map(|n| {
        pick(s, format!("face-outline-{n}"), format!("Outline {}", n + 1), shape == Some(n), move |face| face.outline = n as u8)
            .child(faces::outline_only(n, 22.0, c.ink_muted))
    }));
    let marks = [0, 1].map(|half| line().label("Mark").children((half * 6..half * 6 + 6).map(|n| {
        const NAMES: [&str; faces::MARKS] = ["Capacitor", "Resistor", "Amplifier", "Connector", "Coil", "Crystal", "Antenna", "Battery", "Switch", "Light", "Thermometer", "Wave"];
        pick(s, format!("face-mark-{n}"), NAMES[n].to_owned(), usize::from(now.mark) == n, move |face| face.mark = n as u8)
            .child(faces::mark_only(n, 24.0, c.ink))
    })));
    let colors = line().label("Color").children((0..faces::COLORS).map(|n| {
        const NAMES: [&str; faces::COLORS] = ["Green", "Blue", "Ochre", "Orange", "Violet", "Teal", "Slate"];
        let chosen = usize::from(now.color) == n;
        pick(s, format!("face-color-{n}"), NAMES[n].to_owned(), chosen, move |face| face.color = n as u8)
            .child(el().size(16.0, 16.0).radius(radius::FULL).fill(crate::theme::marks::bot(n)).a11y_hidden())
    }));
    surface(c).key("page-face-chooser").padding(step::S3).gap(step::S2).focus_group()
        .transition(motion::fade(motion::FAST, motion::FAST_EXIT))
        .anchored_fit("page-face", Side::Bottom, Align::Start, step::S1)
        .modal(true, |s: &mut State| s.bots.page.open = None)
        .child(row().justify_center().py(step::S2).key("page-face-preview").child(faces::face(s, &bot.id, PREVIEW)))
        .child(outlines)
        .children(marks)
        .child(colors)
}

pub(super) fn when(s: &State, bot: &Bot) -> El {
    let c = &s.theme.c;
    let choices = composer::ACCESS.iter().map(|&(on, name, words)| {
        let chosen = bot.full == on;
        pressable(col().key(format!("page-when-{on}")), c).grow(1.0).w(0.0).min_w(0.0).padding(step::S3).gap(step::S1).radius(radius::CONTROL)
            .fill(Color::TRANSPARENT).border(if chosen { stroke::RING } else { 0.5 }, if chosen { c.ink } else { c.edge })
            .cursor(Cursor::Pointer).focusable(true).focus_ring(stroke::RING, 2.0, c.focus_ring).role("radio").label(format!("{name}. {words}")).checked(chosen)
            .child(row().gap(step::S2).items_center()
                .child(text(name).font(ty::BODY_MEDIUM).color(c.ink).grow(1.0).min_w(0.0))
                .children(chosen.then(|| icon(&rune_kit::glyphs::CHECK_SMALL, 14.0).color(c.ink).a11y_hidden())))
            .child(composer::run(s, on))
            .child(text(words).font(ty::LABEL).color(c.ink_muted).wrap())
            .on_press(move |s: &mut State| change(s, |bot| bot.full = on))
    });
    col().gap(step::S3).min_w(0.0)
        .child(text("When it works").font(ty::BODY_MEDIUM).color(c.ink))
        .child(row().gap(step::S2).items_stretch().min_w(0.0).focus_group().children(choices))
}

fn fresh() -> String {
    format!("custom-{}", Kiid::random())
}

fn copy(s: &mut State, id: &str) {
    let Some(bot) = s.bots.bot(id) else { return };
    let copy = Bot { id: fresh(), name: format!("{} 2", bot.name), face: faces::copied(s, id), made_by: None, ..bot.clone() };
    let at = s.bots.order.iter().position(|known| known == id).map_or(s.bots.order.len(), |at| at + 1);
    s.bots.order.insert(at, copy.id.clone());
    let next = copy.id.clone();
    s.bots.bots.insert(next.clone(), copy);
    act::go(s, Here::Page(next));
}

fn share(s: &mut State, id: &str, tx: &mut Tx) {
    let Some(bot) = s.bots.bot(id).cloned() else { return };
    let Some(library) = s.agent_bar.home.as_ref().map(|home| home.library()) else {
        s.bots.page.problem = Some("Kelvin has no folder for bots yet.".into());
        return;
    };
    let options = FileDialogOptions { title: "Save a copy of this bot".into(), file_name: Some("Bot.kelvinbot".into()), ..Default::default() }.filter("Kelvin bot", &["kelvinbot"]);
    tx.save_file(options, move |s: &mut State, result: FileDialogResult, _: &mut Tx| {
        let problem = match result {
            Ok(Some(path)) => library.export(&bot, &path).err().map(|e| e.to_string()),
            Err(e) => Some(e.to_string()),
            Ok(None) => return,
        };
        match problem {
            Some(problem) => s.bots.page.problem = Some(problem),
            None => s.say(Kind::Info, "Bot saved", "The file includes the job and requested access."),
        }
    });
}

fn remove(s: &mut State, id: String) {
    let title = format!("Remove {}?", s.bots.name(&id));
    let dialog = Dialog::new(&title, "Its instructions and memory are removed. This cannot be undone.", move |s: &mut State, answer| {
        if answer.reply != Reply::Yes { return; }
        act::drop_bot(s, &id);
        act::go(s, Here::default());
    });
    confirm::show(s, dialog.buttons(&[(Reply::Yes, "Remove bot"), (Reply::Cancel, "Cancel")], Some(Reply::Cancel)).destructive(Reply::Yes));
}

fn restore(s: &mut State, id: String) {
    let title = format!("Restore the original {}?", s.bots.name(&id));
    let dialog = Dialog::new(&title, "Your changes to this bot are replaced.", move |s: &mut State, answer| {
        if answer.reply != Reply::Yes { return; }
        let Some(original) = Bot::stock().find(|bot| bot.id == id) else { return };
        s.bots.bots.insert(id.clone(), original);
        s.bots.page.bound.clear();
    });
    confirm::show(s, dialog.buttons(&[(Reply::Yes, "Restore"), (Reply::Cancel, "Cancel")], Some(Reply::Cancel)).destructive(Reply::Yes));
}

pub(super) fn end(s: &State, bot: &Bot) -> El {
    let c = &s.theme.c;
    let stock = Bot::stock().find(|stock| stock.id == bot.id);
    let action = |key: &'static str, glyph: &'static rune::Icon, label: &'static str| {
        quiet(s, key, label).child(icon(glyph, 14.0).color(c.ink_muted).a11y_hidden())
            .child(text(label).font(ty::BODY_MEDIUM).color(c.ink))
    };
    let (copying, sharing, removing) = (bot.id.clone(), bot.id.clone(), bot.id.clone());
    let last = match &stock {
        Some(original) => {
            let entry = action("page-restore", &icons::REFRESH, "Restore the original");
            if original == bot {
                disabled_with(entry, Some("This is the original"))
            } else {
                entry.on_press(move |s: &mut State| restore(s, removing.clone()))
            }
        }
        None => action("page-remove", &icons::REMOVE, "Remove").on_press(move |s: &mut State| remove(s, removing.clone())),
    };
    col().gap(step::S2)
        .children(s.bots.page.problem.as_ref().map(|problem| text(problem).font(ty::BODY).color(c.error).wrap()))
        .child(row().flex_wrap().gap(step::S2).items_center().ml(-step::S2)
            .child(action("page-copy", &icons::COPY, "Copy").on_press(move |s: &mut State| copy(s, &copying)))
            .children(stock.is_none().then(|| action("page-share", &icons::DOWNLOAD, "Share as file")
                .on_press_tx(move |s: &mut State, tx| share(s, &sharing, tx))))
            .child(last)
            .child(spacer()))
}
