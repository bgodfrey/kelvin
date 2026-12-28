use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use kelvin_engine::core::{FolderImport, altium_design, free_folder, import_any, import_folder, projects_in};
use kelvin_engine::import::check::{FactoryCheck, Verdict, check_board, check_import, old_files_in};
use rune::{Cursor, El, FileDialogOptions, Tx, row, text};

use super::State;
use super::feedback::Kind;
use crate::report_dialog::Report;
use crate::theme::{Colors, step, text as ty};

pub type Running = Receiver<Done>;

pub enum Done {
    Report(Report),
    Compared(PathBuf, Box<FactoryCheck>),
    Converted(PathBuf, Report),
}

fn plain(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

pub fn summary_lines(check: &FactoryCheck, source: &Path) -> Vec<String> {
    let mut lines: Vec<String> = check.summary.split_inclusive(". ").map(|sentence| plain(sentence.trim_end())).collect();
    if check.verdict == Verdict::Differences {
        lines.push(format!("<a href='$OLDFILES:{}'>Show in Checks</a>", source.display()));
    }
    lines
}

fn converted(done: &FolderImport) -> Vec<String> {
    let folder = done.into.file_name().unwrap_or_default().to_string_lossy();
    let mut lines = vec![format!("New projects are in {}.", plain(&folder)), "The old files were not changed.".to_owned()];
    for row in &done.rows {
        let target = row.project.as_ref().map(|project| format!("OPEN:{}", project.display())).unwrap_or_default();
        lines.push(format!("<a href='${target}'>{}|{}</a>", plain(&row.name), plain(&row.state)));
    }
    lines
}

pub(super) fn project_row(c: &Colors, name: &str, state: &str, target: &str) -> El {
    let line = row().key(format!("old-project-{name}"))
        .px(step::S2)
        .py(step::S2)
        .gap(step::S3)
        .child(text(name.to_owned()).font(ty::LABEL).color(c.ink).wrap().grow(1.0).shrink().min_w(0.0))
        .child(text(state.to_owned()).font(ty::LABEL).color(c.ink_muted).wrap().shrink());
    if target.is_empty() {
        return line;
    }
    let target = target.to_owned();
    line.hover(c.hover).press(c.pressed).cursor(Cursor::Pointer).role("button").label(format!("{name}, {state}. Open")).focusable(true).on_press(move |s: &mut State| super::checks::follow(s, &target))
}

fn start(s: &mut State, title: &'static str, said: String, work: impl FnOnce() -> Done + Send + 'static) {
    if s.manager.old_files.is_some() {
        s.say(Kind::Refusal { near: None }, title, "Wait for the running one to finish.");
        return;
    }
    s.say(Kind::Progress, title, said);
    let (send, done) = channel();
    s.manager.old_files = Some(done);
    let monitor = s.background_jobs.clone();
    let job = monitor.create(title);
    let waker = s.waker.clone();
    let run = move || {
        let _ = send.send(work());
        monitor.remove(&job);
        if let Some(waker) = waker {
            waker();
        }
    };
    if rune::is_headless() || cfg!(test) {
        run();
        take(s);
    } else {
        kelvin_engine::threads::run_on_thread_or_here("kelvin-old-files", run);
    }
}

pub fn take(s: &mut State) -> bool {
    let Some(done) = &s.manager.old_files else { return false };
    if super::workspace::busy(s) || s.tour.is_some() || s.first_run_working() {
        return false;
    }
    let done = match done.try_recv() {
        Ok(done) => done,
        Err(TryRecvError::Empty) => return false,
        Err(TryRecvError::Disconnected) => Done::Report(Report::html("Old files", vec!["Kelvin could not finish. Try again with fewer files.".to_owned()])),
    };
    s.manager.old_files = None;
    match done {
        Done::Report(report) => s.show_report(report),
        Done::Compared(board, check) if open_board(s).as_ref() == Some(&board) => super::checks::old_files::show(s, *check),
        Done::Compared(..) => s.say(Kind::Info, "Check old factory files", "Another board is open now, so the result was dropped."),
        Done::Converted(project, report) => {
            s.manager.converted = Some((project.clone(), report));
            crate::project_manager::open(s, &project, false);
            s.first_run_take_project(project);
        }
    }
    true
}

pub fn offer_altium(s: &mut State, source: &Path) {
    const TITLE: &str = "Convert Altium design";
    let source = std::path::absolute(source).unwrap_or_else(|_| source.to_path_buf());
    let opened = source.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let Some(source) = altium_design(&source) else {
        s.say(Kind::Refusal { near: None }, TITLE, format!("{opened} is not a file."));
        return;
    };
    let name = source.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let what = if name == opened {
        name
    } else {
        format!("{name}, the project that holds {opened},")
    };
    let into = free_folder(&source.with_extension(""));
    let question = format!("Convert {what} into a new KiCad project in {}? Kelvin edits the KiCad copy and does not write Altium files. The Altium files stay as they are.", into.display());
    super::confirm::show(s, super::confirm::Dialog::new(TITLE, &question, move |s, answer| {
        if answer.reply == super::confirm::Reply::Ok {
            convert_altium(s, source.clone(), into.clone());
        }
    }).icon(super::confirm::Icon::Question).buttons(&[(super::confirm::Reply::Ok, "Convert"), (super::confirm::Reply::Cancel, "Cancel")], Some(super::confirm::Reply::Ok)));
}

fn convert_altium(s: &mut State, source: PathBuf, into: PathBuf) {
    let name = source.file_name().unwrap_or_default().to_string_lossy().into_owned();
    start(s, "Convert Altium design", format!("Converting {name}."), move || {
        let project = into.join(source.file_name().unwrap_or_default()).with_extension("kicad_pro");
        match import_any(&source, &project, None, false, false) {
            Ok(imported) => {
                let folder = into.file_name().unwrap_or_default().to_string_lossy();
                let mut lines = vec![
                    format!("Converted {} into a KiCad project in {}.", plain(&name), plain(&folder)),
                    "Kelvin does not write Altium files. Your changes stay in the KiCad project.".to_owned(),
                    format!("{} was not changed. Check the design and its rules against it.", plain(&name)),
                ];
                lines.extend(imported["notes"].as_array().into_iter().flatten().filter_map(|note| note.as_str()).map(plain));
                Done::Converted(project, Report::html("Converted from Altium", lines))
            }
            Err(error) => Done::Report(Report::html("Convert Altium design", vec![plain(&error.to_string()), format!("{} was not changed.", plain(&name))])),
        }
    });
}

pub fn report_converted(s: &mut State) {
    let opened = s.engine.as_ref().and_then(|engine| engine.project.as_ref()).map(|project| project.path.clone());
    if let Some((_, report)) = s.manager.converted.take_if(|(project, _)| opened.as_ref() == Some(project)) {
        s.show_report(report);
    }
}

pub fn offer_folder(s: &mut State, folder: &Path) -> bool {
    let into = free_folder(folder);
    let count = projects_in(folder, &into).len();
    if count == 0 {
        return false;
    }
    let folder = folder.to_path_buf();
    let what = if count == 1 { "1 old project".to_owned() } else { format!("{count} old projects") };
    let question = format!("Convert {what} into {}? The old files stay as they are.", into.display());
    super::confirm::show(s, super::confirm::Dialog::new("Convert old projects", &question, move |s, answer| {
        if answer.reply == super::confirm::Reply::Ok {
            convert(s, folder.clone(), into.clone());
        }
    }).icon(super::confirm::Icon::Question).buttons(&[(super::confirm::Reply::Ok, "Convert"), (super::confirm::Reply::Cancel, "Cancel")], Some(super::confirm::Reply::Ok)));
    true
}

fn convert(s: &mut State, folder: PathBuf, into: PathBuf) {
    start(s, "Convert old projects", "Converting.".to_owned(), move || Done::Report(Report::html("Convert old projects", match import_folder(&folder, &into, |_| {}) {
        Ok(done) => converted(&done),
        Err(error) => vec![plain(&error.to_string())],
    })));
}

pub fn follow(s: &mut State, target: &str) {
    if let Some(project) = target.strip_prefix("OPEN:") {
        s.close_report();
        crate::project_manager::open(s, Path::new(project), false);
    } else if let Some(source) = target.strip_prefix("OLDFILES:") {
        s.close_report();
        let source = PathBuf::from(source);
        let Some(board) = open_board(s) else { return };
        start(s, "Check old factory files", "Comparing the saved board.".to_owned(), move || {
            let check = check_import(&source, &board, None);
            Done::Compared(board, Box::new(check))
        });
    }
}

fn open_board(s: &State) -> Option<PathBuf> {
    s.engine.as_ref().and_then(|engine| engine.design().board.as_ref().map(|(file, _)| file.clone()))
}

impl State {
    pub(crate) fn convert_old_projects(&mut self, tx: &mut Tx) {
        let options = FileDialogOptions { title: "Folder of Old Projects".into(), ..Default::default() };
        tx.open_folder(options, |s: &mut State, result, _| {
            if let Ok(Some(folder)) = result
                && !offer_folder(s, &folder)
            {
                s.say(Kind::Refusal { near: None }, "Convert old projects", "That folder holds no project that Kelvin can import.");
            }
        });
    }

    pub(crate) fn check_old_factory_files(&mut self, tx: &mut Tx) {
        let Some(board) = open_board(self) else {
            self.say(Kind::Refusal { near: None }, "Check old factory files", "Open a board first.");
            return;
        };
        let options = FileDialogOptions { title: "Folder With the Old Gerber and Drill Files".into(), directory: board.parent().map(Path::to_path_buf), ..Default::default() };
        tx.open_folder(options, move |s: &mut State, result, _| {
            let Ok(Some(folder)) = result else { return };
            let board = board.clone();
            start(s, "Check old factory files", "Comparing the saved board.".to_owned(), move || {
                let check = check_board(&board, &old_files_in(&folder));
                Done::Compared(board, Box::new(check))
            });
        });
    }
}

pub fn scene(s: &mut State) {
    s.set_view(super::View::Board);
    if let Some(folder) = std::env::var_os("KELVIN_OLD_PROJECTS").map(PathBuf::from) {
        match import_folder(&folder, &free_folder(&folder), &mut |_: &kelvin_engine::core::FolderRow| {}) {
            Ok(done) => s.show_report(Report::html("Convert old projects", converted(&done))),
            Err(error) => eprintln!("kelvin: scene set-up old-files-check: {error}"),
        }
        return;
    }
    let Some(folder) = std::env::var_os("KELVIN_OLD_FILES").map(PathBuf::from) else {
        eprintln!("kelvin: scene set-up old-files-check: KELVIN_OLD_FILES is not set");
        return;
    };
    let Some(board) = open_board(s) else { return };
    super::checks::old_files::show(s, check_board(&board, &old_files_in(&folder)));
}
