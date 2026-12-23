// Port of KiCad 10.0.8 pcbnew/tools/board_editor_control.cpp (BOARD_EDITOR_CONTROL::TogglePythonConsole) and scripting/kicad_pyshell/__init__.py (the shell of the PCB editor: the open board as `board`, the input line, the history, the output) as a panel over a Python process that runs `pcbnew._console`.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use rune::{El, Key, ScrollSpec, TextEdit, col, edit_access, row, text, text_input};

use super::chrome::{self, Weight, panel};
use super::console_syntax::{self, Palette};
use super::plugin_runner::package_folder;
use super::{State, View};
use crate::theme::{space, step, text as ty};

const TITLE: &str = "Scripting Console";
const PROMPT_MARK: char = '\u{1}';
const COMPLETE_MARK: char = '\u{2}';
const KEPT_LINES: usize = 2000;
const API_TIMEOUT_MS: &str = "10000";

struct Process {
    child: Child,
    stdin: ChildStdin,
    output: Receiver<String>,
}

#[derive(Default)]
pub struct Console {
    process: Option<Process>,
    pub lines: Vec<String>,
    pub edit: TextEdit,
    pub history: Vec<String>,
    recall: Option<usize>,
    pub prompt: String,
    pub ready: bool,
    completing: Option<String>,
    pub failure: Option<String>,
    pub details: bool,
}

pub(crate) fn failure_words(lines: &[String]) -> String {
    let missing = lines.iter().rev().find_map(|line| line.trim().strip_prefix("ModuleNotFoundError: No module named ").map(|name| name.trim_matches(['\'', '"']).to_owned()));
    match missing {
        Some(module) => format!("The Python console did not start: the Python package {module} is missing. Install it with pip install {module} in the interpreter of Preferences \u{203a} Plugins \u{203a} KiCad API, then open the console again."),
        None => "The Python console did not start. Check Path to Python interpreter in Preferences \u{203a} Plugins \u{203a} KiCad API, then open the console again.".to_owned(),
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn pump(stream: impl Read + Send + 'static, sender: std::sync::mpsc::Sender<String>, waker: Option<rune::Waker>) {
    std::thread::spawn(move || {
        for line in BufReader::new(stream).lines().map_while(Result::ok) {
            if sender.send(line).is_err() {
                return;
            }
            if let Some(waker) = &waker {
                waker();
            }
        }
        drop(sender);
        if let Some(waker) = waker {
            waker();
        }
    });
}

fn start(python: PathBuf, package: PathBuf, socket: Option<String>, waker: Option<rune::Waker>) -> Result<Process, String> {
    let mut command = Command::new(python);
    command
        .args(["-u", "-m", "pcbnew._console"])
        .env("PYTHONPATH", &package)
        .env("PYTHONIOENCODING", "utf-8")
        .env("KELVIN_API_TIMEOUT_MS", API_TIMEOUT_MS)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    kelvin_engine::offline::tell_child(&mut command);
    if let Some(socket) = socket {
        command.env("KICAD_API_SOCKET", socket);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    let mut child = command.spawn().map_err(|error| format!("Python did not start: {error}"))?;
    let (sender, output) = channel();
    pump(child.stdout.take().expect("the output is piped"), sender.clone(), waker.clone());
    pump(child.stderr.take().expect("the error output is piped"), sender, waker);
    let stdin = child.stdin.take().expect("the input is piped");
    Ok(Process { child, stdin, output })
}

impl Console {
    pub(super) fn running(&self) -> bool {
        self.process.is_some()
    }

    fn take_output(&mut self) -> bool {
        let mut changed = false;
        let drained = loop {
            let Some(process) = &self.process else { return false };
            let line = match process.output.try_recv() {
                Ok(line) => line,
                Err(TryRecvError::Empty) => break false,
                Err(TryRecvError::Disconnected) => break true,
            };
            changed = true;
            let line = line.trim_end_matches('\r');
            if let Some(prompt) = line.strip_prefix(PROMPT_MARK) {
                self.prompt = prompt.to_owned();
                self.ready = true;
            } else if let Some(found) = line.strip_prefix(COMPLETE_MARK) {
                self.complete_with(serde_json::from_str::<Vec<String>>(found).unwrap_or_default());
            } else {
                self.lines.push(line.to_owned());
            }
        };
        if drained && self.process.as_mut().is_some_and(|process| process.child.try_wait().is_ok_and(|status| status.is_some())) {
            self.process = None;
            if !self.ready && self.prompt.is_empty() {
                self.failure = Some(failure_words(&self.lines));
            }
            self.ready = false;
            self.lines.push("The Python process ended.".to_owned());
            changed = true;
        }
        let extra = self.lines.len().saturating_sub(KEPT_LINES);
        self.lines.drain(..extra);
        changed
    }

    fn submit(&mut self) {
        if !self.ready {
            return;
        }
        let Some(process) = &mut self.process else { return };
        let line = std::mem::replace(&mut self.edit, TextEdit::new("")).text.clone();
        self.lines.push(format!("{}{line}", self.prompt));
        if !line.trim().is_empty() && self.history.last() != Some(&line) {
            self.history.push(line.clone());
        }
        self.recall = None;
        self.ready = writeln!(process.stdin, "{line}").and_then(|()| process.stdin.flush()).is_err();
    }

    fn abandon_line(&mut self) -> bool {
        let line = self.edit.text.clone();
        if line.trim().is_empty() {
            return false;
        }
        if self.history.last() != Some(&line) {
            self.history.push(line);
        }
        self.edit = TextEdit::new("");
        self.recall = None;
        true
    }

    fn complete(&mut self) {
        if !self.ready || self.completing.is_some() {
            return;
        }
        let Some(process) = &mut self.process else { return };
        let word = completion_word(&self.edit.text).to_owned();
        if word.is_empty() {
            self.edit = TextEdit::new(format!("{}    ", self.edit.text));
            return;
        }
        if writeln!(process.stdin, "{COMPLETE_MARK}{word}").and_then(|()| process.stdin.flush()).is_ok() {
            self.completing = Some(word);
        }
    }

    fn complete_with(&mut self, found: Vec<String>) {
        let Some(word) = self.completing.take() else { return };
        let Some(first) = found.first() else { return };
        let shared = found.iter().fold(first.as_str(), |shared, name| &shared[..shared.chars().zip(name.chars()).take_while(|(a, b)| a == b).map(|(a, _)| a.len_utf8()).sum()]);
        let kept = &self.edit.text[..self.edit.text.len() - word.len()];
        if shared.len() > word.len() {
            self.edit = TextEdit::new(format!("{kept}{shared}"));
        }
        if found.len() > 1 {
            self.lines.push(found.join("  "));
        }
    }

    fn recall(&mut self, older: bool) {
        let next = match (self.recall, older) {
            (None, true) => self.history.len().checked_sub(1),
            (Some(at), true) => Some(at.saturating_sub(1)),
            (Some(at), false) => (at + 1 < self.history.len()).then_some(at + 1),
            (None, false) => return,
        };
        self.recall = next;
        self.edit = TextEdit::new(next.map_or("", |at| self.history[at].as_str()));
    }
}

fn completion_word(text: &str) -> &str {
    let start = text.rfind(|c: char| !(c.is_alphanumeric() || c == '_' || c == '.')).map_or(0, |at| at + text[at..].chars().next().map_or(1, char::len_utf8));
    &text[start..]
}

impl State {
    pub fn toggle_python_console(&mut self) {
        let python = self.python_interpreter();
        self.toggle_python_console_with(python);
    }

    fn toggle_python_console_with(&mut self, python: PathBuf) {
        if self.console.take().is_some() {
            if super::dock::bottom_tab(self) == super::dock::BottomTab::Console {
                let via = super::dock::via_of(self);
                super::dock::set_open(self, super::dock::Side::Bottom, false, via);
            }
            return;
        }
        let mut console = Console::default();
        if let Some(package) = package_folder() {
            match start(python, package, self.api_socket(), self.waker.clone()) {
                Ok(process) => console.process = Some(process),
                Err(message) => {
                    console.lines.push(message);
                    console.failure = Some(failure_words(&console.lines));
                }
            }
        }
        self.show_console(console);
    }

    fn show_console(&mut self, console: Console) {
        self.console = Some(Box::new(console));
        let via = super::dock::via_of(self);
        super::dock::open_tab(self, super::dock::BottomTab::Console, via);
    }

    pub fn take_console_output(&mut self) -> bool {
        self.console.as_mut().is_some_and(|console| console.take_output())
    }

    pub fn console_alive(&self) -> bool {
        self.console.as_ref().is_some_and(|console| console.running())
    }
}

fn on_key(s: &mut State, ev: &rune::KeyEvent, tx: &mut rune::Tx) -> bool {
    tx.instant();
    match ev.key {
        Key::Enter => s.console.as_mut().is_some_and(|console| {
            console.submit();
            true
        }),
        Key::Up | Key::Down => s.console.as_mut().is_some_and(|console| {
            console.recall(ev.key == Key::Up);
            true
        }),
        Key::Tab => s.console.as_mut().is_some_and(|console| {
            console.complete();
            true
        }),
        Key::Escape => s.console.as_mut().is_some_and(|console| console.abandon_line()),
        _ => false,
    }
}

pub fn view(s: &State) -> Option<El> {
    let console = s.console.as_deref().filter(|_| s.ui.view == View::Board)?;
    let c = &s.theme.c;
    if !console.running() && console.lines.is_empty() {
        return Some(
            panel(c)
                .key("console-panel")
                .w_full()
                .h_full()
                .padding(space::DIALOG_PAD)
                .gap(step::S1)
                .role("region")
                .label(TITLE)
                .child(text("Python scripting is not included in this build").font(ty::BODY_STRONG).color(c.ink).wrap())
                .child(text("Use a Kelvin build that includes pcbnew, or set KELVIN_PCBNEW_PATH to the folder containing the pcbnew package and restart Kelvin.").font(ty::LABEL).color(c.ink_muted).wrap()),
        );
    }
    let palette = Palette { keyword: c.accent, string: c.wire, number: c.warning, comment: c.ink_muted };
    let summary = console.failure.as_ref().map(|failure| {
        let toggle = chrome::button(&s.theme.kit, "console-details", if console.details { "Hide details" } else { "Details" }, Weight::Secondary)
            .on_press(|s: &mut State| {
                if let Some(console) = s.console.as_mut() {
                    console.details = !console.details;
                }
            });
        col().key("console-failure").px(12.0).pt(12.0).gap(8.0).child(text(failure.clone()).font(ty::BODY).color(c.ink).wrap()).child(row().child(toggle))
    });
    let shown_lines = if console.failure.is_some() && !console.details { &[][..] } else { &console.lines[..] };
    let output = col()
        .key("console-output")
        .role("log")
        .label("Console output")
        .grow(1.0)
        .min_h(0.0)
        .px(12.0)
        .py(8.0)
        .scroll(ScrollSpec { stick_bottom: true }).scroll_edge_fade(24.0)
        .children(shown_lines.iter().map(|line| {
            let echoed = line.starts_with(">>> ") || line.starts_with("... ");
            let shown = text(line.clone()).font(ty::MONO).color(c.ink).wrap_anywhere();
            if echoed { shown.spans(console_syntax::spans(&line[4..], &palette, 4)) } else { shown }
        }));
    let body = panel(c).key("console-panel").w_full().h_full().min_h(0.0).children(summary).child(output);
    if !console.running() {
        return Some(body);
    }
    let input = text_input(&console.edit, ty::MONO)
        .color(c.ink)
        .key("console-input")
        .label(TITLE)
        .single_line()
        .autofocus()
        .grow(1.0)
        .min_w(0.0)
        .caret(c.accent, c.accent_wash)
        .on_edit(edit_access(|s: &mut State| match s.console.as_mut().map(|console| &mut console.edit) {
            Some(edit) => edit,
            None => &mut s.palette.spare,
        }))
        .spans(console_syntax::spans(&console.edit.text, &palette, 0))
        .on_input_key(on_key);
    let line = row().h(32.0).px(12.0).gap(6.0).items_center().child(text(console.prompt.clone()).font(ty::MONO).color(c.accent)).child(input);
    Some(body.child(line))
}

pub fn scene(s: &mut State) {
    s.set_view(View::Board);
    s.show_console(Console::default());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_moves_a_typed_line_to_the_history_instead_of_dropping_it_and_leaves_an_empty_line_alone() {
        let mut console = Console { edit: TextEdit::new("board.GetFootprints()"), ..Console::default() };
        assert!(console.abandon_line());
        assert_eq!(console.history, ["board.GetFootprints()"]);
        assert!(console.edit.text.is_empty());
        assert!(!console.abandon_line());
    }

}
