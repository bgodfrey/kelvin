// Port of KiCad 10.0.8 common/dialogs/dialog_rc_job_base.cpp and pcbnew/dialogs/dialog_board_stats_job_base.cpp (the layout of the constructors) in Kelvin's look.

use rune::{El, col, row, text};
use rune_kit::{Checkbox, SegmentedControl, TextInput};

use super::{CheckJob, FORMATS, Kind, UNITS};
use crate::shell::State;
use crate::shell::chrome::group_label;
use crate::shell::dialog_shell::{Body, Footer, Primary, Spec, Width, dialog};
use crate::theme::{Colors, space, text as ty};

const ROW_H: f32 = 28.0;
const LABEL_W: f32 = 120.0;
const WIDTH: f32 = 520.0;

fn line(c: &Colors, label: &str, control: El) -> El {
    row().min_h(ROW_H + 8.0).px(space::ROW_PAD).gap(8.0).items_center().child(text(label.to_owned()).font(ty::LABEL).color(c.ink).w(LABEL_W)).child(control)
}

fn check(p: &CheckJob, label: &'static str, key: &'static str, on: bool, toggle: fn(&mut CheckJob)) -> El {
    row().px(space::ROW_PAD).min_h(ROW_H + 2.0).items_center().child(Checkbox::new(on).label(label).on_toggle(move |s: &mut State| s.check_job_set(toggle)).build(&p.kit).key(key))
}

fn rules_check(p: &CheckJob, c: &Colors) -> Vec<El> {
    let mut rows = vec![
        group_label(c, "Include in the report"),
        check(p, "Errors", "check-errors", p.errors, |p| p.errors = !p.errors),
        check(p, "Warnings", "check-warnings", p.warnings, |p| p.warnings = !p.warnings),
    ];
    if !p.errors && !p.warnings {
        rows.push(row().px(space::ROW_PAD).pb(4.0).child(text("Nothing is included, so the report stays empty.").font(ty::MICRO).color(c.ink_muted)));
    }
    rows.push(group_label(c, "When the check runs"));
    rows.push(check(p, "Fail the job when violations are found", "check-fail", p.fail_on_violations, |p| p.fail_on_violations = !p.fail_on_violations));
    if p.kind == Kind::Drc {
        rows.push(check(p, "Report all errors for each track", "check-all-track", p.all_track_errors, |p| p.all_track_errors = !p.all_track_errors));
        rows.push(check(p, "Test for parity between PCB and schematic", "check-parity", p.parity, |p| p.parity = !p.parity));
        rows.push(check(p, "Refill all zones before performing DRC", "check-refill", p.refill_zones, |p| p.refill_zones = !p.refill_zones));
        if p.refill_zones {
            rows.push(check(p, "Save the board with refilled zones", "check-save", p.save_board, |p| p.save_board = !p.save_board));
        }
    }
    rows
}

fn statistics(p: &CheckJob, c: &Colors) -> Vec<El> {
    vec![
        group_label(c, "What counts"),
        check(p, "Subtract holes from board area", "check-holes-board", p.subtract_board, |p| p.subtract_board = !p.subtract_board),
        check(p, "Subtract holes from copper areas", "check-holes-copper", p.subtract_copper, |p| p.subtract_copper = !p.subtract_copper),
        check(p, "Exclude footprints with no pads", "check-no-pads", p.exclude_without_pads, |p| p.exclude_without_pads = !p.exclude_without_pads),
    ]
}

pub fn view(s: &State, p: &CheckJob, window: [f32; 2]) -> El {
    let c = &s.theme.c;
    let title = p.kind.title();
    let output = TextInput::new(&p.output).width(None).label("Output file").text_style(ty::LABEL).height(ROW_H + 4.0).on_edit(|s: &mut State| &mut s.check_job.as_mut().expect("open").output).build(&p.kit).key("check-output");
    let format = SegmentedControl::new(&FORMATS, Some(p.format)).label("Format").width(Some(180.0)).on_pick(|s: &mut State, at, _| s.check_job_format(at)).build(&p.kit).key("check-format");
    let units = SegmentedControl::new(if p.kind == Kind::Stats { &UNITS[..2] } else { &UNITS[..] }, Some(p.units)).label("Units").width(Some(240.0)).on_pick(|s: &mut State, at, _| s.check_job_set(move |p| p.units = at)).build(&p.kit).key("check-units");
    let rest = if p.kind == Kind::Stats { statistics(p, c) } else { rules_check(p, c) };
    let content = col()
        .w_full()
        .child(line(c, "Output file", output.grow(1.0).min_w(0.0)))
        .child(crate::job_settings::path_hint(c))
        .child(line(c, "Format", format))
        .child(line(c, "Units", units))
        .children(rest);
    let spec = Spec {
        key: "check-job",
        scrim: "check-scrim",
        content: "check-job-content",
        width: Width::Fixed(WIDTH),
        ..crate::dialogs::sheet_spec(title, State::check_job_close)
    };
    let footer = Footer::Actions {
        summary: None,
        error: false,
        extra: Vec::new(),
        cancel: Some(("Cancel", State::check_job_close)),
        primary: Primary::Ready { key: "check-ok".to_owned(), label: "Save job settings".to_owned(), press: State::check_job_ok },
    };
    dialog(s, window, spec, Body::Scroll(content), footer)
}
