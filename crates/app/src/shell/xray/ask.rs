use rune::{Cursor, El, col, el, row, text};
use rune_kit::Kit;

use super::super::State;
use super::super::chrome::{Cut, cut};
use super::emc;
use super::supply::names_a_connector;
use super::panel::{line, net_said, plain_button, question};
use crate::theme::{Colors, radius, space, step, text as ty};

pub(super) fn supply_question(s: &State, k: &Kit, c: &Colors) -> El {
    let Some(asking) = s.xray.asking.as_ref() else { return col() };
    let mut head = col()
        .key("xray-supply-question")
        .gap(step::S2)
        .px(step::S4)
        .py(step::S3)
        .child(text("Where does power come into this board?").font(ty::BODY_STRONG).color(c.ink).wrap())
        .child(line("X-ray follows the power from there to each part. Pick where it arrives, here or on the board.".to_string(), c));
    if asking.candidates.is_empty() {
        head = head.child(line("No place where power could come in was found. Click the part on the board that power arrives at.".to_string(), c));
    }
    let mut rows = col().key("xray-sources").px(step::S2).gap(step::S2).role("listbox").label("Where power comes in");
    let likely = asking.candidates.iter().any(|candidate| !candidate.socket);
    let shown = |index: usize, socket: bool| !socket || !likely || asking.elsewhere || asking.chosen == Some(index);
    let mut leaving = false;
    let mut others = false;
    for (index, candidate) in asking.candidates.iter().enumerate().filter(|(index, candidate)| shown(*index, candidate.socket)) {
        if candidate.socket && likely && !leaving {
            leaving = true;
            rows = rows.child(col().px(space::ROW_PAD).pt(step::S3).pb(step::S1).child(line("Power usually leaves through these".to_string(), c)));
        }
        if index > 0 && !candidate.socket && !names_a_connector(&candidate.part) && !others {
            others = true;
            rows = rows.child(col().px(space::ROW_PAD).pt(step::S3).pb(step::S1).child(line("Less likely: not a connector".to_string(), c)));
        }
        let picked = asking.chosen == Some(index);
        let net = net_said(s, &candidate.net);
        let shown_net = &net;
        let pins = candidate.pins.iter().map(|pin| pin.pad.as_str()).collect::<Vec<_>>().join(", ");
        rows = rows.child(
            col()
                .key(format!("xray-source-row-{index}"))
                .px(space::ROW_PAD)
                .py(step::S2)
                .gap(step::S1)
                .radius(radius::ROW)
                .border(1.0, c.rule)
                .fill(if picked { c.active } else { rune::Color::TRANSPARENT })
                .hover(c.hover)
                .press(c.pressed)
                .cursor(Cursor::Pointer)
                .role("option")
                .checked(picked)
                .label(format!("{}, net {net}, pins {pins}: {}", candidate.part, candidate.why))
                .focusable(true)
                .on_press(move |s: &mut State| s.choose_supply(index))
                .child(
                    row()
                        .gap(step::S2)
                        .items_center()
                        .child(text(&candidate.part).font(ty::LABEL_STRONG).color(c.ink))
                        .child(cut(text(shown_net.clone()).font(ty::LABEL).color(c.ink).shrink().min_w(0.0), shown_net, Cut::Tail))
                        .child(el().grow(1.0))
                        .child(cut(text(format!("pin {pins}")).font(ty::LABEL).color(c.ink).shrink().min_w(0.0), format!("pin {pins}"), Cut::Tail)),
                )
                .child(line(candidate.why.clone(), c)),
        );
        if picked {
            let asked = format!("How many volts come in at {} on {net}?", candidate.part);
            let mut form = col().gap(step::S2).px(space::ROW_PAD).pb(step::S3).child(question(s, k, c, asked, format!("volts-{index}"), format!("volts-source-{index}"), "", "V", |s| s.answer_supply()));
            if let Some(refused) = &s.xray.refused {
                form = form.child(text(refused).font(ty::LABEL).color(c.error).wrap().role("alert"));
            }
            rows = rows.child(form);
        }
    }
    let mut buttons = row().px(step::S4).py(step::S2).gap(step::S2);
    if asking.candidates.iter().enumerate().any(|(index, candidate)| !shown(index, candidate.socket)) {
        buttons = buttons.child(plain_button(k, "xray-elsewhere", "Power comes in somewhere else", |s| s.xray_elsewhere()));
    }
    if s.xray.base.as_ref().is_some_and(|base| !base.report.paths.is_empty()) {
        buttons = buttons.child(plain_button(k, "xray-back", "Back", |s| s.xray_stop_asking()));
    }
    col().child(head).child(rows).child(buttons).child(emc::section(s, k, c))
}
