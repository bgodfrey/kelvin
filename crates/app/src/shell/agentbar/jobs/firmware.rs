use std::sync::mpsc::{Receiver, TryRecvError};

use kelvin_ax::firmware::{Startup, valid_port};
use rune::{El, TextEdit, auto_grow, col, edit_access, el, row, spacer, text, text_input};

use super::{Bot, State, background};
use crate::shell::chrome::{Weight, button, button_if, scrolled};
use crate::theme::{marks, radius, step, text as ty};

#[derive(Clone, Copy, PartialEq)]
enum Action {
    Check,
    Save,
    Upload,
}

struct Pending {
    action: Action,
    response: Receiver<Result<Startup, String>>,
}

#[derive(Default)]
pub(in crate::shell::agentbar) struct Task {
    owner: Option<(u64, u64)>,
    revision: u64,
    pending: Option<Pending>,
    program: Option<Startup>,
    problem: Option<String>,
    show_source: bool,
    confirm: Option<TextEdit>,
    turn: usize,
    uploaded: Option<String>,
}

fn task(s: &State) -> &Task { &s.agent_bar.jobs.firmware }
fn state(s: &mut State) -> &mut Task { &mut s.agent_bar.jobs.firmware }

fn active(s: &State) -> bool {
    s.engine.is_some() && s.agent_bar.history.active.bot == Bot::Firmware
}

fn owner(s: &State) -> (u64, u64) {
    (s.engine_nonce, s.agent_bar.history.active.id)
}

pub(super) fn has_result(s: &State) -> bool {
    active(s) && task(s).owner == Some(owner(s))
}

fn stale(s: &State) -> bool {
    s.engine.as_ref().is_none_or(|e| !e.modified().is_empty() || e.revision() != task(s).revision)
}

fn start(s: &mut State, action: Action) {
    if !active(s) || task(s).pending.is_some() { return; }
    let wake = s.waker.clone();
    let response = if action == Action::Check {
        let Some(engine) = s.engine.as_ref() else { return };
        let id = owner(s);
        let revision = engine.revision();
        let file = engine.project.as_ref().map(|p| p.path.clone());
        let saved = engine.modified().is_empty();
        let current = engine.aside();
        *state(s) = Task { owner: Some(id), revision, ..Task::default() };
        background(wake, move || {
            let file = file.ok_or("Open the project file with its schematic and board first.")?;
            if !saved { return Err("Save the design and check the pins again.".into()); }
            Startup::prepare(&file, &current)
        })
    } else {
        if !has_result(s) || stale(s) { return; }
        if action != Action::Upload && s.refused_view_only("Sketch not saved") { return; }
        let port = if action == Action::Upload {
            if task(s).turn != s.agent_bar.history.active.turns.len() { state(s).confirm = None; return; }
            if cfg!(test) || rune::is_headless() {
                state(s).problem = Some("Only a person in the desktop app can upload to a board.".into());
                return;
            }
            let Some(port) = task(s).confirm.as_ref().map(|edit| edit.text.trim().to_owned()).filter(|port| valid_port(port)) else { return };
            Some(port)
        } else { None };
        let Some(program) = state(s).program.take() else { return };
        background(wake, move || match port {
            Some(port) => {
                program.upload_to_uno(&port)?;
                Ok(program)
            }
            None => program.save(),
        })
    };
    let task = state(s);
    task.problem = None;
    task.pending = Some(Pending { action, response });
}

pub(super) fn poll(s: &mut State) -> bool {
    if task(s).owner.is_some_and(|(engine, _)| engine != s.engine_nonce || s.engine.is_none()) {
        *state(s) = Task::default();
        return true;
    }
    if task(s).confirm.is_some() && task(s).pending.is_none()
        && (!has_result(s) || task(s).turn != s.agent_bar.history.active.turns.len() || stale(s)) {
        state(s).confirm = None;
        return true;
    }
    let Some(pending) = &task(s).pending else { return false; };
    let result = match pending.response.try_recv() {
        Err(TryRecvError::Empty) => return false,
        Err(TryRecvError::Disconnected) => Err("The firmware task stopped. Check the pins again.".into()),
        Ok(result) => result,
    };
    let action = pending.action;
    let task = state(s);
    task.pending = None;
    match result {
        Err(error) => task.problem = Some(error),
        Ok(program) => {
            task.program = Some(program);
            if action == Action::Upload {
                task.uploaded = task.confirm.take().map(|port| port.text.clone());
            }
        }
    }
    true
}

pub(in crate::shell::agentbar) fn action(s: &State) -> Option<El> {
    if !active(s) { return None; }
    let title = if has_result(s) { "Check pins again" } else { "Build a startup test" };
    Some(button(&s.theme.kit, "firmware-build", title, Weight::Secondary)
        .help("Check an Uno R3 and Adafruit BME280 before compiling locally")
        .disabled(task(s).pending.is_some()).on_press(|s: &mut State| start(s, Action::Check)))
}

fn confirm(s: &State, edit: &TextEdit) -> El {
    let kit = &s.theme.kit;
    let c = &s.theme.c;
    let field = text_input(edit, ty::BODY).label("Uno USB serial port").key("firmware-port")
        .caret(c.ink, c.accent_wash).color(c.ink).single_line().on_edit(edit_access(|s: &mut State|
            s.agent_bar.jobs.firmware.confirm.as_mut().unwrap_or(&mut s.palette.spare)
        ));
    col().gap(step::S2)
        .child(text("This replaces the program on the connected Uno R3. Check the board and its USB port first.").font(ty::BODY).color(c.ink).wrap())
        .child(text("USB serial port").font(ty::BODY_MEDIUM).color(c.ink))
        .child(row().items_center().min_w(0.0).border(1.0, c.edge).radius(radius::BUTTON).padding(step::S2)
            .focus_within_ring(1.0, -1.0, c.accent).child(auto_grow(field, 1, 1).grow(1.0)))
        .child(text(if cfg!(target_os = "macos") { "For example, /dev/cu.usbmodem101" } else { "For example, /dev/ttyACM0" }).font(ty::LABEL).color(c.ink_muted))
        .child(row().items_center().gap(step::S2).flex_wrap()
            .child(button_if(kit, "firmware-confirm", "Replace Uno program", Weight::Primary, valid_port(edit.text.trim()))
                .on_press(|s: &mut State| start(s, Action::Upload)))
            .child(button(kit, "firmware-cancel", "Cancel", Weight::Secondary).on_press(|s: &mut State| state(s).confirm = None)))
}

fn wiring(s: &State) -> El {
    let c = &s.theme.c;
    let wires = [
        ("5 V", "Power", "VIN", 2),
        ("GND", "Ground", "GND", 6),
        ("A4", "Data", "SDA", 0),
        ("A5", "Clock", "SCL", 1),
    ];
    col().min_w(0.0).gap(step::S2).fill(c.well).radius(radius::CONTROL).padding(step::S3)
        .role("group").label("Checked wiring between the Uno and the sensor")
        .child(row().items_center().child(text("Uno R3").font(ty::LABEL_STRONG).color(c.ink))
            .child(spacer()).child(text("BME280 · 0x77").font(ty::LABEL_STRONG).color(c.ink)))
        .children(wires.map(|(from, purpose, to, mark)| {
            let wire = marks::bot(mark).mix(c.ink, 0.22);
            let terminal = || el().size(6.0, 6.0).radius(radius::FULL).border(1.5, wire);
            let trace = || el().h(1.0).grow(1.0).fill(wire.alpha(0.55));
            row().items_center()
                .child(text(from).font(ty::MONO).color(c.ink).w(39.0))
                .child(terminal()).child(trace())
                .child(row().w(79.0).justify_center().child(text(purpose).font(ty::LABEL).color(c.ink)))
                .child(trace()).child(terminal())
                .child(row().w(39.0).justify_end().child(text(to).font(ty::MONO).color(c.ink)))
        }))
}

fn preview(s: &State, program: &Startup) -> El {
    let c = &s.theme.c;
    let kit = &s.theme.kit;
    let task = task(s);
    let show = task.show_source;
    let mut panel = col().gap(step::S3).min_w(0.0)
        .child(text("Uno R3 · BME280 startup test").font(ty::HEADING).color(c.ink).wrap());
    if stale(s) {
        return panel.child(text("The design changed. Save it and check the pins again.").font(ty::BODY_MEDIUM).color(c.error).wrap()).children(action(s));
    }
    if task.confirm.is_none() && !show {
        panel = panel.child(wiring(s))
            .child(text("Watch the built-in LED on D13. Steady means the sensor took a reading. Flashing means the test failed. No light gives no result.")
                .font(ty::BODY).color(c.ink).wrap());
    }
    if let Some(port) = &task.uploaded {
        panel = panel.child(text(format!("Uploaded and verified on {port}. Check the LED on the board.")).font(ty::BODY_MEDIUM).color(c.ink).wrap_anywhere());
    }
    let status = if program.saved() { "Saved in firmware/" } else { "Built locally" };
    panel = panel.child(text(format!("{status} · {} bytes", program.program().image().len())).font(ty::BODY_MEDIUM).color(c.ink));
    if let Some(edit) = &task.confirm { return panel.child(confirm(s, edit)); }
    let mut buttons = row().items_center().gap(step::S2).flex_wrap();
    if program.saved() {
        buttons = buttons.child(button(kit, "firmware-upload", "Upload to Uno…", Weight::Primary).on_press_tx(|s: &mut State, tx| {
            state(s).turn = s.agent_bar.history.active.turns.len();
            state(s).confirm = Some(TextEdit::new(""));
            tx.focus_when_shown("firmware-port", true);
        })).child(button(kit, "firmware-folder", "Show files", Weight::Secondary).on_press(|s: &mut State| {
            if let Some(dir) = s.engine.as_ref().and_then(|engine| engine.project.as_ref()?.path.parent())
                && !cfg!(test) && !rune::is_headless() && !crate::project_manager::files::open_in_system(dir.join("firmware").as_os_str())
            { state(s).problem = Some("Could not open the firmware folder.".into()); }
        }));
    } else {
        buttons = buttons.child(button(kit, "firmware-save", "Save firmware", Weight::Primary)
            .help("Create firmware/ with the pin plan, source, binary and test guide")
            .on_press(|s: &mut State| start(s, Action::Save)));
    }
    panel.child(buttons.child(button(kit, "firmware-source", if show { "Hide source" } else { "View source" }, Weight::Secondary)
        .on_press(move |s: &mut State| state(s).show_source = !show)))
        .children(show.then(|| col().min_w(0.0).gap(step::S1)
            .child(text("startup.S").font(ty::LABEL_STRONG).color(c.ink))
            .child(scrolled(col().key("firmware-code").h(228.0).padding(step::S3).fill(c.well).radius(radius::CONTROL))
                .focusable(true).role("region").label("Startup assembly")
                .child(text(program.program().assembly()).font(ty::MONO).color(c.ink).wrap_anywhere().selectable(true)))))
}

pub(in crate::shell::agentbar) fn card(s: &State) -> Option<El> {
    if !active(s) { return None; }
    if !has_result(s) { return action(s); }
    let c = &s.theme.c;
    let task = task(s);
    let mut panel = col().key("firmware-summary").min_w(0.0).max_w(580.0).padding(step::S4).gap(step::S3)
        .radius(radius::PANEL).border(1.0, c.edge);
    if let Some(pending) = &task.pending {
        let title = match pending.action {
            Action::Check => "Checking the wiring and compiling the startup test…",
            Action::Save => "Saving the source, pin plan, binary and test guide…",
            Action::Upload => "Writing and verifying the program on the Uno…",
        };
        panel = panel.child(text(title).font(ty::BODY).color(c.ink).role("status").wrap());
    } else {
        if let Some(problem) = &task.problem {
            panel = panel.child(text(problem).font(ty::BODY).color(c.error).wrap_anywhere().selectable(true));
        }
        if let Some(program) = &task.program {
            panel = panel.child(preview(s, program));
        } else {
            panel = panel.child(text("The startup test supports an Uno R3 with the Adafruit BME280 breakout at 0x77.").font(ty::BODY).color(c.ink).wrap())
                .child(row().children(action(s)));
        }
    }
    if s.agent_bar.history.active.turns.is_empty() {
        Some(col().min_w(0.0).grow(1.0).justify_center().items_center().child(panel.w_full()))
    } else { Some(panel) }
}
