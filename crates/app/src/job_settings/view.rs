// Port of KiCad 10.0.8 kicad/dialogs/dialog_copyfiles_job_settings_base.cpp and dialog_executecommand_job_settings_base.cpp (the layout of the constructors) in Kelvin's look.

use crate::shell::chrome::Cut;
use rune::{Cursor, El, col, row, text};
use rune_kit::{Button, ButtonVariant, Checkbox, ControlSize, TextArea, TextInput};

use super::{JobSettings, Kind, RUNTIME_VALUE};
use crate::shell::State;
use crate::shell::dialog_shell::{Body, Footer, Primary, Spec, Width, dialog};
use crate::theme::{Colors, radius, space, text as ty};

const ROW_H: f32 = 28.0;
const LABEL_W: f32 = 110.0;

fn line(c: &Colors, label: &str, control: El) -> El {
    row().min_h(ROW_H + 8.0).px(20.0).gap(8.0).items_center().child(text(label.to_owned()).font(ty::LABEL).color(c.ink).w(LABEL_W)).child(control.grow(1.0).min_w(0.0))
}

fn check(p: &JobSettings, label: &'static str, key: &'static str, on: bool, toggle: fn(&mut JobSettings)) -> El {
    row().px(20.0).min_h(ROW_H + 2.0).items_center().child(Checkbox::new(on).label(label).on_toggle(move |s: &mut State| s.job_settings_set(toggle)).build(&p.kit).key(key))
}

pub(crate) fn path_hint(c: &Colors) -> El {
    text("${KIPRJMOD} is the project folder.").font(ty::LABEL).color(c.ink_muted).px(space::ROW_PAD)
}

fn input(p: &JobSettings, label: &'static str, key: &'static str, edit: &rune::TextEdit, second: bool) -> El {
    TextInput::new(edit).width(None).label(label).text_style(ty::LABEL).height(ROW_H + 4.0)
        .disabled(p.kind == Kind::Execute && !p.record_output)
        .on_edit(move |s: &mut State| {
            let p = form(s);
            p.second_field = second;
            p.active_field()
        })
        .on_change(move |s: &mut State, _| s.job_settings_changed(second))
        .build(&p.kit).key(key)
}

fn form(s: &mut State) -> &mut JobSettings {
    s.job_settings.as_mut().expect("open")
}

fn variables(p: &JobSettings, c: &Colors) -> El {
    let mut rows = crate::shell::chrome::scrolled(col().key("job-variables").h(220.0)).border(0.5, c.edge).radius(radius::ROW);
    rows = rows.child(row().h(ROW_H).px(10.0).gap(8.0).items_center().child(text("Name").font(ty::MICRO).color(c.ink_muted).w(240.0)).child(text("Value").font(ty::MICRO).color(c.ink_muted)));
    for (at, (name, value)) in p.variables.iter().enumerate() {
        let runtime = value == RUNTIME_VALUE;
        rows = rows.child(
            row().key(format!("job-variable-{at}"))
                .h(ROW_H)
                .px(10.0)
                .gap(8.0)
                .items_center()
                .hover(c.hover).press(c.pressed)
                .cursor(Cursor::Pointer)
                .focusable(true).role("button").label(format!("Insert {name}"))
                .on_press(move |s: &mut State| s.job_settings_use_variable(at))
                .child(Cut::Middle.text(name.clone()).font(ty::LABEL).color(c.ink).w(240.0))
                .child(Cut::Tail.text(value.clone()).font(if runtime { ty::MICRO } else { ty::LABEL }).color(c.ink_muted).grow(1.0).min_w(0.0)),
        );
    }
    let target = match p.kind {
        Kind::CopyFiles if p.second_field => "Destination",
        Kind::CopyFiles => "Source",
        Kind::Execute if p.second_field => "Output file",
        Kind::Execute => "Command",
    };
    col().px(20.0).pb(4.0).gap(4.0).child(text(format!("Insert a variable into {target}")).font(ty::LABEL).color(c.ink)).child(rows)
}

fn copy_files(p: &JobSettings, c: &Colors) -> Vec<El> {
    vec![
        line(c, "Source", input(p, "Source", "job-source", &p.source, false)),
        line(c, "Destination", input(p, "Destination", "job-dest", &p.dest, true)),
        check(p, "Generate error if no files copied", "job-generate-error", p.generate_error, |p| p.generate_error = !p.generate_error),
        check(p, "Overwrite files in destination", "job-overwrite", p.overwrite, |p| p.overwrite = !p.overwrite),
    ]
}

fn execute(p: &JobSettings, c: &Colors) -> Vec<El> {
    let command = TextArea::new(&p.command)
        .width(None)
        .label("Command")
        .rows(4)
        .on_edit(|s: &mut State| {
            let p = form(s);
            p.second_field = false;
            &mut p.command
        })
        .on_change(|s: &mut State, _| s.job_settings_command_changed())
        .build(&p.kit)
        .key("job-command");
    let output = input(p, "Output file", "job-output", &p.output, true);
    vec![
        row().px(20.0).py(4.0).gap(8.0).child(text("Command").font(ty::LABEL).color(c.ink).w(LABEL_W)).child(command.grow(1.0).min_w(0.0)),
        line(c, "Output file", output),
        check(p, "Record output messages", "job-record", p.record_output, |p| {
            p.record_output = !p.record_output;
            p.second_field = false;
        }),
        check(p, "Ignore non-zero exit code", "job-ignore", p.ignore_exit_code, |p| p.ignore_exit_code = !p.ignore_exit_code),
    ]
}

pub fn view(s: &State, p: &JobSettings, window: [f32; 2]) -> El {
    let c = &s.theme.c;
    let second = p.second_field;
    let edit = match (p.kind, second) {
        (Kind::CopyFiles, false) => &p.source,
        (Kind::CopyFiles, true) => &p.dest,
        (Kind::Execute, false) => &p.command,
        (Kind::Execute, true) => &p.output,
    };
    let completions = super::completions(edit, &p.variables);
    let completion_row = (!completions.is_empty()).then(|| {
        row().px(20.0).pl(20.0 + LABEL_W + 8.0).gap(4.0).flex_wrap().children(completions.into_iter().enumerate().map(|(at, (name, start))| {
            let label = name.clone();
            Button::new(label).variant(ButtonVariant::Neutral).control_size(ControlSize::Regular).on_press(move |s: &mut State| s.job_settings_complete(start, &name)).build(&p.kit).key(format!("job-complete-{at}"))
        }))
    });
    let mut body = if p.kind == Kind::Execute { execute(p, c) } else { copy_files(p, c) };
    if let Some(row) = completion_row {
        body.insert(1 + usize::from(second), row);
    }
    let error = p.error.clone().map(|message| row().px(20.0).py(4.0).child(text(message).font(ty::LABEL).color(c.error).wrap()));
    let content = col().w_full().child(path_hint(c)).children(body).children(error).child(variables(p, c));
    let spec = Spec {
        key: "job-settings",
        scrim: "job-settings-scrim",
        content: "job-settings-content",
        width: Width::Fixed(if p.kind == Kind::Execute { 760.0 } else { 560.0 }),
        ..crate::dialogs::sheet_spec(p.kind.title(), State::job_settings_close)
    };
    let footer = Footer::Actions {
        summary: None,
        error: false,
        extra: Vec::new(),
        cancel: Some(("Cancel", State::job_settings_close)),
        primary: Primary::Ready { key: "job-ok".to_owned(), label: "Save job settings".to_owned(), press: State::job_settings_ok },
    };
    dialog(s, window, spec, Body::Scroll(content), footer)
}
