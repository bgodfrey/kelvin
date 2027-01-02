use kelvin_engine::core::{Call, find_command};

use crate::shell::{State, View};

use super::form::{Field, Input, Outcome};
use crate::shell::feedback::Kind;

pub fn open_form(s: &mut State, name: &str) {
    s.palette.form_from_list = false;
    if name == "board.stretch" && s.ui.view == View::Board {
        crate::shell::tools::start_stretch(s);
        return;
    }
    if let Some(dialog) = crate::dialogs::Dialog::of_command(name) {
        crate::dialogs::open(s, dialog);
        return;
    }
    let Some(command) = find_command(name) else { return };
    let form = super::form::Form::new(s, command);
    super::change_form(s, |s| s.palette.form = Some(form));
    super::form::check(s);
}

pub(super) fn searches_long(command: &str) -> bool {
    matches!(command, "board.escape" | "board.match_lengths" | "board.route_pairs")
}

pub(super) fn write_on_apply(command: &str, fields: &mut [Field]) {
    if searches_long(command) && let Some(preview) = fields.iter_mut().find(|field| field.def.name == "preview") {
        preview.input = Input::Toggle(Some(false));
    }
}

pub(super) fn send_checked(s: &mut State, call: Call, then_steps: impl FnOnce(&mut State) + 'static) {
    let Some(form) = s.palette.form.as_mut() else { return };
    let migration = call.command == crate::dialogs::sch::MIGRATE_BUSES.command && form.dialog.is_some();
    if !migration && form.dialog.is_some_and(|dialog| dialog.modeless && !dialog.beside) {
        s.engine_call(call);
        return then_steps(s);
    }
    form.applying = true;
    let (form_name, form_title, dialog_command) = (form.name, form.title, form.dialog.map(|dialog| dialog.command));
    let fab_rows = (call.command == "fab.apply_house").then(|| call.args.clone());
    let silk = (call.command == "board.tidy_silkscreen" && call.args["apply"] != true).then(|| call.clone());
    let then_ok = move |s: &mut State| {
        if migration {
            if same_form(s, form_name, form_title) && let Some(form) = s.palette.form.as_mut() {
                form.applying = false;
                crate::dialogs::sch::bus_migration::applied(s);
            }
            return;
        }
        if same_form(s, form_name, form_title) {
            crate::dialogs::remember(s);
            super::change_form(s, |s| {
                s.palette.form = None;
                s.ui.palette_open = false;
            });
        }
        then_steps(s);
        if let Some(args) = fab_rows {
            super::fab_report::show(s, args);
        }
        if let Some(call) = silk {
            silk_preview(s, call);
        }
    };
    let then_failed = move |s: &mut State, error: String| {
        let message = crate::dialogs::refusal_words(dialog_command, error.clone());
        if same_form(s, form_name, form_title)
            && let Some(form) = s.palette.form.as_mut()
        {
            form.applying = false;
            form.outcome = Outcome::Failed(message);
        }
        s.say(Kind::Refusal { near: None }, "Not done", error);
    };
    if call.command.starts_with("design_block.") {
        let applied = s.engine_apply(call.clone());
        crate::shell::design_blocks::reload(s);
        return match applied {
            Ok(applied) => {
                let name = call.command;
                s.say_applied(&[name.as_str()], Ok(applied));
                then_ok(s)
            }
            Err(error) => then_failed(s, error),
        };
    }
    let mut calls = vec![call];
    calls.extend(crate::dialogs::pcb::zone_manager::renames(form));
    s.engine_send_checked(calls, then_ok, then_failed);
}

fn silk_preview(s: &mut State, mut call: Call) {
    use crate::shell::confirm::{self, Dialog, Reply};
    use kelvin_engine::pcb::units::{IU_PER_MM, format_g};
    let moves = s.last_output["moves"].as_array().map(Vec::as_slice).unwrap_or_default();
    let mut lines = Vec::new();
    for row in moves {
        let mut shift = Vec::new();
        for (axis, negative, positive) in [(1usize, "up", "down"), (0, "left", "right")] {
            let delta = row["to"][axis].as_f64().unwrap_or_default() - row["from"][axis].as_f64().unwrap_or_default();
            if delta != 0.0 {
                shift.push(format!("{} mm {}", format_g(delta.abs() / IU_PER_MM, 3), if delta < 0.0 { negative } else { positive }));
            }
        }
        lines.push(format!("{}: {} → {}", row["reference"].as_str().unwrap_or_default(), row["why"].as_str().unwrap_or_default(), shift.join(", ")));
    }
    for row in s.last_output["stays"].as_array().into_iter().flatten() {
        lines.push(format!("{}: {}", row["reference"].as_str().unwrap_or_default(), row["why"].as_str().unwrap_or_default()));
    }
    if lines.is_empty() {
        return s.say(Kind::Info, "Tidy silkscreen", "No reference labels need moving.");
    }
    let html = confirm::html_lines(&lines.join("\n"));
    if moves.is_empty() {
        return confirm::html_message_box(s, "Tidy silkscreen", &html);
    }
    let dialog = Dialog::new("Tidy silkscreen", "", move |s, answer| {
        if answer.reply == Reply::Ok {
            call.args["apply"] = true.into();
            s.engine_call(call);
        }
    }).html(&html).buttons(&[(Reply::Ok, "Apply"), (Reply::Cancel, "Cancel")], Some(Reply::Ok));
    confirm::show(s, dialog);
}

fn same_form(s: &State, name: &'static str, title: &'static str) -> bool {
    s.palette.form.as_ref().is_some_and(|form| form.name == name && form.title == title)
}

pub fn scene_applying(s: &mut State) {
    s.set_view(crate::shell::View::Board);
    crate::shell::select_footprints(s, &["U1"]);
    crate::dialogs::open(s, &crate::dialogs::pcb::BOARD_FOOTPRINT_PROPERTIES);
    if let Some(form) = s.palette.form.as_mut() {
        form.applying = true;
    }
}
