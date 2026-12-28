use rune::{Cursor, El, col, row, text};
use rune_kit::Kit;

use super::super::State;
use super::panel::{line, plain_button};
use crate::theme::{Colors, radius, space, step, text as ty};

const MOST_ROWS: usize = 20;

pub(super) fn section(s: &State, k: &Kit, c: &Colors) -> El {
    let emc = &s.xray.emc;
    let said = match (emc.nets_checked, emc.findings.len()) {
        (0, _) => "Return paths (EMC): not checked".to_string(),
        (nets, 0) => format!("Return paths: nothing found on {nets} signal nets"),
        (_, 1) => "Return paths: 1 place to look at".to_string(),
        (_, many) => format!("Return paths: {many} places to look at"),
    };
    let mut body = col().key("xray-emc").gap(step::S2).px(step::S4).py(step::S3).border_sides([0.5, 0.0, 0.0, 0.0], c.rule).child(text(said).font(ty::LABEL_STRONG).color(c.ink).wrap());
    let toggle = if s.xray.show_emc { "Hide return paths" } else { "Show return paths" };
    body = body.child(row().child(plain_button(k, "xray-emc-toggle", toggle, |s| s.xray_toggle_emc())));
    if !s.xray.show_emc {
        return body;
    }
    if !emc.findings.is_empty() {
        let mut list = col().key("xray-emc-rows").role("listbox").label("Places where a return path is broken");
        for (at, finding) in emc.findings.iter().take(MOST_ROWS).enumerate() {
            let [x, y] = finding.at;
            list = list.child(
                col()
                    .key(format!("xray-emc-{at}"))
                    .min_h(space::ROW_H)
                    .py(step::S1)
                    .radius(radius::ROW)
                    .hover(c.hover)
                    .press(c.pressed)
                    .cursor(Cursor::Pointer)
                    .role("option")
                    .label(finding.said.clone())
                    .focusable(true)
                    .on_press(move |s: &mut State| s.xray_show_area([x, y, x, y]))
                    .child(text(finding.said.clone()).font(ty::LABEL).color(c.ink).wrap()),
            );
        }
        body = body.child(list);
    }
    if emc.findings.len() > MOST_ROWS {
        body = body.child(line(format!("{} more: run kelvin pcb xray with --json.", emc.findings.len() - MOST_ROWS), c));
    }
    body.children(emc.not_checked.iter().map(|why| line(why.clone(), c))).child(line(emc.basis.to_string(), c))
}
