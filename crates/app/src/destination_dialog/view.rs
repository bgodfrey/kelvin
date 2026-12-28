// Port of KiCad 10.0.8 kicad/dialogs/dialog_destination_base.cpp (the layout of the constructor) in Kelvin's look.

use kelvin_engine::jobs::jobset::DestinationType;
use rune::{El, col, edit_access, row, spacer, text, text_input};
use rune_kit::{Button, ButtonVariant, ControlSize, Checkbox, TextInput};

use super::DestinationDialog;
use crate::shell::State;
use crate::shell::dialog_shell::{Body, Footer, Primary, Spec, Width, dialog};
use crate::shell::path_field::{PathKind, path_field};
use crate::theme::{Colors, radius, text as ty};

const ROW_H: f32 = 28.0;
const LABEL_W: f32 = 130.0;

fn line(c: &Colors, label: &str, control: El) -> El {
    row().min_h(ROW_H + 8.0).px(20.0).gap(8.0).items_center().child(text(label).font(ty::LABEL).color(c.ink).w(LABEL_W)).child(control.grow(1.0).min_w(0.0))
}

fn form(s: &mut State) -> &mut DestinationDialog {
    s.destination_dialog.as_mut().expect("open")
}

fn dest_path(s: &mut State) -> &mut rune::TextEdit {
    &mut form(s).path
}

fn jobs(p: &DestinationDialog, c: &Colors) -> El {
    let mut rows = crate::shell::chrome::scrolled(col().key("destination-jobs").h(180.0)).border(0.5, c.edge).radius(radius::ROW).px(8.0).py(4.0);
    for (at, (_, label, on)) in p.jobs.iter().enumerate() {
        rows = rows.child(row().min_h(ROW_H).items_center().child(Checkbox::new(*on).label(label).on_toggle(move |s: &mut State| s.destination_set(move |p| p.jobs[at].2 = !p.jobs[at].2)).build(&p.kit).key(format!("destination-job-{at}"))));
    }
    if p.jobs.is_empty() {
        rows = rows.child(row().min_h(ROW_H).items_center().child(text("This jobset has no job.").font(ty::LABEL).color(c.ink_muted)));
    }
    row().px(20.0).py(4.0).gap(8.0).child(text("Include jobs").font(ty::LABEL).color(c.ink).w(LABEL_W)).child(rows.grow(1.0).min_w(0.0))
}

pub fn view(s: &State, p: &DestinationDialog, window: [f32; 2]) -> El {
    let c = &s.theme.c;
    let title = p.title();
    let description = TextInput::new(&p.description).width(None).label("Description").text_style(ty::LABEL).height(ROW_H + 4.0).on_edit(|s: &mut State| &mut form(s).description).build(&p.kit).key("destination-description");
    let path = text_input(&p.path, ty::LABEL).color(c.ink)
        .key("destination-path")
        .label("Destination path")
        .single_line()
        .grow(1.0)
        .min_w(0.0)
        .caret(c.accent, c.text_selection)
        .on_edit(edit_access(dest_path))
        .on_input_change(|s: &mut State, _| s.destination_set(|p| p.relative = None));
    let kind = if p.destination.destination_type == DestinationType::Folder { PathKind::Folder } else { PathKind::Save };
    let path = path_field(c, "destination-path", path, &p.path, kind, dest_path, State::destination_browse);
    let path_label = if p.destination.destination_type == DestinationType::Archive { "ZIP file" } else { "Folder" };
    let relative = p.relative.is_some().then(|| {
        let yes = Button::new("Use relative path").variant(ButtonVariant::Neutral).control_size(ControlSize::Regular).on_press(|s: &mut State| s.destination_use_relative(true)).build(&p.kit).key("destination-relative-yes");
        let no = Button::new("Use absolute path").variant(ButtonVariant::Neutral).control_size(ControlSize::Regular).on_press(|s: &mut State| s.destination_use_relative(false)).build(&p.kit).key("destination-relative-no");
        col().key("destination-relative").px(20.0).py(4.0).gap(8.0).child(text("Use a path relative to the project folder?").font(ty::LABEL).color(c.ink)).child(row().gap(8.0).child(spacer()).child(no).child(yes))
    });
    let content = col()
        .w_full()
        .child(line(c, "Description", description))
        .child(line(c, path_label, path))
        .children(p.relative.as_ref().map(|value| line(c, "Relative path", text(value).font(ty::LABEL).color(c.ink).wrap_anywhere())))
        .children(relative)
        .child(jobs(p, c));
    let spec = Spec {
        key: "destination",
        scrim: "destination-scrim",
        content: "destination-content",
        role: "dialog",
        title,
        subject: None,
        width: Width::Fixed(640.0),
        height_hint: None,
        top: None,
        click_outside: false,
        close: Some(State::destination_close),
    };
    let primary = if p.path.text.trim().is_empty() {
        Primary::Blocked { key: "destination-ok".to_owned(), label: "Save destination".to_owned(), reason: "Output path cannot be empty.".to_owned() }
    } else {
        Primary::Ready { key: "destination-ok".to_owned(), label: "Save destination".to_owned(), press: State::destination_ok }
    };
    let footer = Footer::Actions {
        summary: p.error.clone(),
        error: p.error.is_some(),
        extra: Vec::new(),
        cancel: Some(("Cancel", State::destination_close)),
        primary,
    };
    dialog(s, window, spec, Body::Scroll(content), footer)
}
