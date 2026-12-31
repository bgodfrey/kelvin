use kelvin_ax::crew::{Choice, Message, Party};
use kelvin_ax::talk::Talk;
use rune::{El, col};

use super::FirstRun;
use super::view::choice;
use crate::shell::State;
use crate::shell::bots::{Asker, card};
use crate::theme::{Colors, motion, space, step};

pub(super) const LEVELS: [Talk; 3] = [Talk::New, Talk::Some, Talk::Expert];
const CARD_W: f32 = 460.0;
const LEAST_W: f32 = 340.0;

pub(crate) fn title(level: Talk) -> &'static str {
    match level {
        Talk::New => "I\u{2019}m new to it",
        Talk::Some => "I\u{2019}ve built a few boards",
        Talk::Expert => "I design electronics",
    }
}

fn words(level: Talk) -> &'static str {
    match level {
        Talk::New => "The real numbers, and what each one means for what you build.",
        Talk::Some => "Common terms. They ask when it changes the result.",
        Talk::Expert => "Architecture and trade-offs, with numbers and sources.",
    }
}

pub(crate) fn question(level: Talk) -> Message {
    let (text, why, first, second) = match level {
        Talk::New => (
            "The PIC needs 13 V for a moment each time it is programmed, and USB gives 5 V. Where should the 13 V come from?",
            "Without it the chip cannot be programmed.",
            ("Make it on the board", "You only need the USB cable. Adds 5 small parts, about $0.60."),
            ("Plug in a second supply", "Fewer parts on the board, but you need a 13 V adapter each time."),
        ),
        Talk::Some => (
            "The PIC needs 13 V (VPP) while it is programmed. Make it on the board?",
            "VBUS is 5 V, so 13 V needs a boost converter or its own input.",
            ("Boost converter from USB", "One cable. Adds 5 parts, about $0.60."),
            ("Separate 13 V input", "Fewer parts, needs a second supply."),
        ),
        Talk::Expert => (
            "VPP: 13 V at 50 mA, duty under 5 %. Boost from VBUS or an external rail?",
            "Ripple has to stay inside the VPP window of 12.75 to 13.25 V.",
            ("MT3608 boost, 4.7 \u{b5}H", "1.2 MHz, about 30 mV ripple with 22 \u{b5}F. 5 parts, $0.60."),
            ("External 13 V rail", "Lowest noise. Needs a jack, reverse protection and a fuse."),
        ),
    };
    let choice = |(label, effect): (&str, &str), advised| Choice { label: label.into(), effect: effect.into(), advised };
    Message { number: level as u64 + 1, from: Party::Bot("lead".into()), to: Party::Person, text: text.into(), ask: true, answers: None, about: Vec::new(), choices: vec![choice(first, true), choice(second, false)], why: why.into(), images: Vec::new(), on_behalf: None, passed: None }
}

pub(super) fn step(open: &FirstRun, c: &Colors) -> El {
    let choices = LEVELS.map(|level| {
        let key = match level {
            Talk::New => "first-run-talk-new",
            Talk::Some => "first-run-talk-some",
            Talk::Expert => "first-run-talk-expert",
        };
        choice(c, key, title(level), words(level), open.talk == level).on_press_tx(move |s: &mut State, tx| {
            s.first_run_talk(level);
            if motion::reduced() {
                tx.instant();
            }
        })
    });
    col().gap(step::S2H).role("radiogroup").label("How much electronics you know").children(choices)
}

pub(super) fn stage(s: &State, level: Talk, room: f32) -> Option<El> {
    let width = (room - 2.0 * space::EDGE).min(CARD_W);
    (width >= LEAST_W).then(|| {
        let chief = Asker { bot: "projects".into(), name: "Chief".into(), waiting: 0 };
        card(s, chief, &question(level), false).w(width)
    })
}
