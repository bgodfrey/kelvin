use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use crate::layout::{self, AFTER_VARIABLE, Candidate, LAUNCH_VARIABLE, STATE};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Gui,
    Cli,
}

pub struct Limits {
    pub confirm: Duration,
    pub watch: bool,
}

pub const LIMITS: Limits = Limits { confirm: Duration::from_secs(120), watch: true };

const POLL: Duration = Duration::from_millis(100);
const WAIT: Duration = Duration::from_secs(30);

fn program(folder: &Path, role: Role) -> PathBuf {
    folder.join("bin").join(layout::program_name(if role == Role::Gui { "kelvin-app" } else { "kelvin" }))
}

fn spawn(folder: &Path, role: Role, args: &[OsString], watch: Option<&str>) -> std::io::Result<Child> {
    let mut command = Command::new(program(folder, role));
    command.args(args).env_remove(LAUNCH_VARIABLE).env_remove(AFTER_VARIABLE);
    if let Some(version) = watch {
        command.env(LAUNCH_VARIABLE, version);
    }
    if role == Role::Gui {
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0000_0008 | 0x0000_0200);
        }
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
    }
    command.spawn()
}

enum Watched {
    Confirmed,
    Alive,
    Forwarded,
    Finished(i32),
    Failed(String),
    Environment(String),
}

fn crashed(status: &std::process::ExitStatus) -> bool {
    status.code().is_none_or(|code| code < 0)
}

fn present(state: &Path, version: &str, kind: &str) -> bool {
    layout::marked(state, version, kind).unwrap_or(false)
}

fn supervise(state: &Path, version: &str, mut child: Child, limit: Duration) -> Watched {
    let started = Instant::now();
    loop {
        let waited = child.try_wait();
        if present(state, version, "ok") {
            return Watched::Confirmed;
        }
        match waited {
            Ok(Some(_)) if present(state, version, "forwarded") => return Watched::Forwarded,
            Ok(Some(status)) if present(state, version, "window") => return Watched::Failed(format!("it stopped before it drew its window ({status})")),
            Ok(Some(status)) if crashed(&status) => return Watched::Failed(format!("it stopped abnormally ({status})")),
            Ok(Some(status)) => return Watched::Finished(status.code().unwrap_or(1)),
            Ok(None) if started.elapsed() >= limit => return Watched::Alive,
            Ok(None) => std::thread::sleep(POLL),
            Err(error) => return Watched::Environment(format!("it cannot be watched: {error}")),
        }
    }
}

fn run_gui(state: &Path, all: &[Candidate], args: &[OsString], limits: &Limits) -> Result<i32, String> {
    let mut last = None;
    for (index, candidate) in all.iter().enumerate() {
        let version = &candidate.version;
        match candidate.standing {
            layout::Standing::Bad | layout::Standing::Unreadable => continue,
            standing if standing.known_good() || !limits.watch => match spawn(&candidate.folder, Role::Gui, args, None) {
                Ok(_) => return Ok(0),
                Err(error) => last = Some(format!("Kelvin {version} did not start: {error}")),
            },
            _ => {
                for kind in ["window", "forwarded"] {
                    let _ = layout::remove_mark(state, version, kind);
                }
                let watched = match spawn(&candidate.folder, Role::Gui, args, Some(version)) {
                    Ok(child) => supervise(state, version, child, limits.confirm),
                    Err(error) => Watched::Environment(format!("it cannot be started: {error}")),
                };
                match watched {
                    Watched::Confirmed | Watched::Alive | Watched::Forwarded => return Ok(0),
                    Watched::Finished(code) => return Ok(code),
                    Watched::Environment(reason) => last = Some(format!("Kelvin {version} did not start: {reason}")),
                    Watched::Failed(reason) => {
                        let reason = format!("Kelvin {version} did not open: {reason}");
                        if !all[index + 1..].iter().any(|older| older.standing.known_good()) {
                            return Err(reason);
                        }
                        if let Err(error) = layout::mark_bad(state, version, &reason) {
                            note_in(state, &format!("{reason}; and that could not be recorded: {error}"));
                        }
                        last = Some(reason);
                    }
                }
            }
        }
    }
    Err(last.unwrap_or_else(|| "no version of Kelvin can be started".to_owned()))
}

fn run_cli(state: &Path, all: &[Candidate], args: &[OsString]) -> Result<i32, String> {
    let mut last = None;
    let usable = |candidate: &&Candidate| !matches!(candidate.standing, layout::Standing::Bad | layout::Standing::Unreadable);
    let order = all.iter().filter(|candidate| candidate.standing.known_good()).chain(all.iter().filter(|candidate| candidate.standing == layout::Standing::Pending).filter(usable));
    for candidate in order {
        let _present = match layout::hold(state, &candidate.version, Duration::from_secs(2)) {
            Ok(file) => file,
            Err(error) => {
                last = Some(error);
                continue;
            }
        };
        match spawn(&candidate.folder, Role::Cli, args, None) {
            Ok(mut child) => return child.wait().map(|status| status.code().unwrap_or(1)).map_err(|error| error.to_string()),
            Err(error) => last = Some(format!("Kelvin {} did not start: {error}", candidate.version)),
        }
    }
    Err(last.unwrap_or_else(|| "no version of Kelvin can be started".to_owned()))
}

pub fn start(root: &Path, role: Role, args: &[OsString], limits: &Limits) -> Result<i32, String> {
    let all = layout::candidates(root);
    if all.is_empty() {
        return Err(format!("no version of Kelvin was found in {}", root.display()));
    }
    match role {
        Role::Gui => run_gui(&root.join(STATE), &all, args, limits),
        Role::Cli => run_cli(&root.join(STATE), &all, args),
    }
}

fn note_in(state: &Path, message: &str) {
    if let Some(root) = state.parent() {
        note(root, message);
    }
}

pub fn note(root: &Path, message: &str) {
    let state = root.join(STATE);
    if std::fs::create_dir_all(&state).is_err() {
        return;
    }
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(state.join("launcher.log")) {
        let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_secs());
        let _ = writeln!(file, "{at} {message}");
    }
}

pub fn limits_after(root: &Path, waiting_for: Option<&str>, wait: Duration) -> Limits {
    let mut limits = Limits { confirm: LIMITS.confirm, watch: true };
    if let Some(version) = waiting_for.filter(|version| crate::version::valid_version(version)) {
        limits.watch = layout::wait_gone(&root.join(STATE), version, wait);
        if !limits.watch {
            note(root, &format!("Kelvin {version} is still open; the new version starts without a watch"));
        }
    }
    limits
}

pub fn run(role: Role, show: impl Fn(&str)) -> i32 {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let exe = std::env::current_exe().map_err(|error| error.to_string());
    let outcome = exe.and_then(|exe| {
        let root = exe.parent().ok_or("the launcher has no folder")?.to_path_buf();
        let limits = limits_after(&root, std::env::var(AFTER_VARIABLE).ok().as_deref(), WAIT);
        start(&root, role, &args, &limits).inspect_err(|message| note(&root, message))
    });
    match outcome {
        Ok(code) => code,
        Err(message) => {
            eprintln!("kelvin: {message}");
            show(&message);
            1
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::layout::{Standing, confirm, hold, standing, write_mark};
    use std::os::unix::fs::PermissionsExt;

    const QUICK: Limits = Limits { confirm: Duration::from_millis(600), watch: true };

    struct Setup {
        root: PathBuf,
        report: PathBuf,
    }

    fn setup(name: &str) -> Setup {
        let root = std::env::temp_dir().join(format!("kelvin-launch-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join(STATE)).unwrap();
        let report = root.join("report");
        Setup { root, report }
    }

    fn script(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, format!("#!/bin/sh\n{text}\n")).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    impl Setup {
        fn state(&self) -> PathBuf {
            self.root.join(STATE)
        }

        fn version(&self, version: &str, marker: Option<&str>, gui: &str, cli: &str) {
            let folder = self.root.join(layout::app_folder_name(version));
            script(&folder.join("bin").join("kelvin-app"), gui);
            script(&folder.join("bin").join("kelvin"), cli);
            std::fs::write(folder.join("VERSION"), format!("{version}\n")).unwrap();
            std::fs::write(folder.join("KELVIN-PACKAGE"), "kelvin-package 1\n").unwrap();
            std::fs::write(folder.join("KELVIN-FILES"), "kelvin-files 2\n").unwrap();
            if let Some(marker) = marker {
                write_mark(&self.state(), version, marker, "").unwrap();
            }
        }

        fn mark(&self, version: &str, kind: &str) -> String {
            let path = layout::mark(&self.state(), version, kind);
            format!("mkdir -p '{}'; : > '{}'", path.parent().unwrap().display(), path.display())
        }

        fn started(&self) -> String {
            let started = Instant::now();
            while !self.report.exists() && started.elapsed() < Duration::from_secs(5) {
                std::thread::sleep(Duration::from_millis(20));
            }
            std::thread::sleep(Duration::from_millis(100));
            std::fs::read_to_string(&self.report).unwrap_or_default()
        }

        fn records(&self, version: &str) -> String {
            format!("echo \"{version} watch=$KELVIN_UPDATE_LAUNCH args=$*\" >> '{}'", self.report.display())
        }

        fn desktop(&self, version: &str, then: &str) -> String {
            format!("{}; {}; {then}", self.records(version), self.mark(version, "window"))
        }
    }

    #[test]
    fn a_version_that_was_never_installed_by_an_update_starts_at_once_with_the_arguments_and_without_a_watch() {
        let setup = setup("trusted");
        setup.version("0.2.1", None, &setup.records("0.2.1"), "exit 0");
        setup.version("0.2.0", None, &setup.records("0.2.0"), "exit 0");
        let code = start(&setup.root, Role::Gui, &["a b".into(), "c".into()], &QUICK).unwrap();
        assert_eq!((code, setup.started()), (0, "0.2.1 watch= args=a b c\n".to_owned()));
        let _ = std::fs::remove_dir_all(&setup.root);
    }

    #[test]
    fn a_version_that_the_launcher_starts_never_inherits_the_watch_or_the_wait_of_the_start_that_made_the_launcher() {
        let setup = setup("inherit");
        let echo = format!("echo \"watch=$KELVIN_UPDATE_LAUNCH after=$KELVIN_UPDATE_AFTER\" >> '{}'", setup.report.display());
        setup.version("0.2.1", None, &echo, "exit 0");
        unsafe {
            std::env::set_var(LAUNCH_VARIABLE, "0.2.1");
            std::env::set_var(AFTER_VARIABLE, "0.2.0");
        }
        let code = start(&setup.root, Role::Gui, &[], &QUICK).unwrap();
        unsafe {
            std::env::remove_var(LAUNCH_VARIABLE);
            std::env::remove_var(AFTER_VARIABLE);
        }
        assert_eq!((code, setup.started()), (0, "watch= after=\n".to_owned()));
        let _ = std::fs::remove_dir_all(&setup.root);
    }

    #[test]
    fn a_pending_version_is_started_under_watch_and_is_confirmed_by_the_first_frame_and_not_by_staying_alive() {
        let setup = setup("confirm");
        let state = setup.state();
        let ack = setup.desktop("0.2.1", &setup.mark("0.2.1", "ok"));
        setup.version("0.2.1", Some("pending"), &ack, "exit 0");
        setup.version("0.2.0", None, &setup.records("0.2.0"), "exit 0");
        assert_eq!(start(&setup.root, Role::Gui, &[], &QUICK).unwrap(), 0);
        assert_eq!((setup.started(), standing(&state, "0.2.1")), ("0.2.1 watch=0.2.1 args=\n".to_owned(), Standing::Confirmed));
        let _ = std::fs::remove_dir_all(&setup.root);
    }

    #[test]
    fn a_pending_version_that_opened_its_window_and_stopped_before_it_drew_is_marked_bad_and_the_one_before_it_runs_with_the_arguments() {
        let setup = setup("fallback");
        let state = setup.state();
        setup.version("0.2.1", Some("pending"), &setup.mark("0.2.1", "window"), "exit 0");
        setup.version("0.2.0", None, &setup.records("0.2.0"), "exit 0");
        assert_eq!(start(&setup.root, Role::Gui, &["project".into()], &QUICK).unwrap(), 0);
        assert_eq!(setup.started(), "0.2.0 watch= args=project\n");
        assert_eq!(standing(&state, "0.2.1"), Standing::Bad);
        assert!(std::fs::read_to_string(state.join("refused.txt")).unwrap().starts_with("0.2.1\tKelvin 0.2.1 did not open"));
        assert_eq!(layout::candidates(&setup.root).iter().map(|candidate| candidate.standing).collect::<Vec<_>>(), [Standing::Bad, Standing::Trusted]);
        let _ = std::fs::remove_dir_all(&setup.root);
    }

    #[test]
    fn a_pending_version_that_crashes_is_marked_bad_and_the_one_before_it_runs() {
        let setup = setup("crash");
        setup.version("0.2.1", Some("pending"), "kill -9 $$", "exit 0");
        setup.version("0.2.0", None, &setup.records("0.2.0"), "exit 0");
        assert_eq!(start(&setup.root, Role::Gui, &[], &QUICK).unwrap(), 0);
        assert_eq!((setup.started(), standing(&setup.state(), "0.2.1")), ("0.2.0 watch= args=\n".to_owned(), Standing::Bad));
        let _ = std::fs::remove_dir_all(&setup.root);
    }

    #[test]
    fn a_pending_version_that_finishes_a_command_that_opens_no_window_is_not_marked_bad_and_the_one_before_it_does_not_run() {
        let setup = setup("version-query");
        setup.version("0.2.1", Some("pending"), &format!("{}; exit 7", setup.records("0.2.1")), "exit 0");
        setup.version("0.2.0", None, &setup.records("0.2.0"), "exit 0");
        assert_eq!(start(&setup.root, Role::Gui, &["--version".into()], &QUICK).unwrap(), 7, "the exit code of the command reaches the caller");
        assert_eq!((setup.started(), standing(&setup.state(), "0.2.1")), ("0.2.1 watch=0.2.1 args=--version\n".to_owned(), Standing::Pending));
        let _ = std::fs::remove_dir_all(&setup.root);
    }

    #[test]
    fn a_stale_window_mark_of_an_earlier_start_does_not_turn_a_command_that_opens_no_window_into_a_failed_start() {
        let setup = setup("stale-window");
        setup.version("0.2.1", Some("pending"), "exit 0", "exit 0");
        write_mark(&setup.state(), "0.2.1", "window", "").unwrap();
        setup.version("0.2.0", None, &setup.records("0.2.0"), "exit 0");
        assert_eq!(start(&setup.root, Role::Gui, &[], &QUICK).unwrap(), 0);
        assert_eq!((layout::marked(&setup.state(), "0.2.1", "window").unwrap(), standing(&setup.state(), "0.2.1"), setup.report.exists()), (false, Standing::Pending, false));
        let _ = std::fs::remove_dir_all(&setup.root);
    }

    #[test]
    fn a_pending_version_that_forwards_its_start_to_a_copy_that_is_open_is_not_marked_bad_and_the_one_before_it_does_not_run() {
        let setup = setup("forwarded");
        setup.version("0.2.1", Some("pending"), &format!("{}; {}", setup.mark("0.2.1", "window"), setup.mark("0.2.1", "forwarded")), "exit 0");
        setup.version("0.2.0", None, &setup.records("0.2.0"), "exit 0");
        let _open = hold(&setup.state(), "0.2.0", Duration::from_millis(100)).unwrap();
        assert_eq!(start(&setup.root, Role::Gui, &[], &QUICK).unwrap(), 0);
        assert_eq!((standing(&setup.state(), "0.2.1"), setup.report.exists()), (Standing::Pending, false));
        let _ = std::fs::remove_dir_all(&setup.root);
    }

    #[test]
    fn a_pending_version_that_stopped_while_another_copy_runs_without_forwarding_is_not_taken_for_a_handoff() {
        let setup = setup("not-a-handoff");
        setup.version("0.2.1", Some("pending"), &setup.mark("0.2.1", "window"), "exit 0");
        setup.version("0.2.0", None, &setup.records("0.2.0"), "exit 0");
        let _open = hold(&setup.state(), "0.2.0", Duration::from_millis(100)).unwrap();
        assert_eq!(start(&setup.root, Role::Gui, &[], &QUICK).unwrap(), 0);
        assert_eq!((standing(&setup.state(), "0.2.1"), setup.started()), (Standing::Bad, "0.2.0 watch= args=\n".to_owned()));
        let _ = std::fs::remove_dir_all(&setup.root);
    }

    #[test]
    fn a_pending_version_that_cannot_be_started_does_not_block_the_one_before_it_and_is_not_blamed() {
        let setup = setup("unspawnable");
        setup.version("0.2.1", Some("pending"), "exit 0", "exit 0");
        std::fs::set_permissions(setup.root.join("app-0.2.1/bin/kelvin-app"), std::fs::Permissions::from_mode(0o644)).unwrap();
        setup.version("0.2.0", None, &setup.records("0.2.0"), "exit 0");
        assert_eq!(start(&setup.root, Role::Gui, &[], &QUICK).unwrap(), 0);
        assert_eq!((setup.started(), standing(&setup.state(), "0.2.1")), ("0.2.0 watch= args=\n".to_owned(), Standing::Pending));
        let _ = std::fs::remove_dir_all(&setup.root);
    }

    #[test]
    fn a_failed_start_falls_back_to_the_previous_version_even_when_the_mark_cannot_be_written() {
        let setup = setup("mark-fails");
        let state = setup.state();
        let lock_marks = format!("{}; chmod 555 '{}'", setup.mark("0.2.1", "window"), state.join(layout::MARKS).display());
        setup.version("0.2.1", Some("pending"), &lock_marks, "exit 0");
        setup.version("0.2.0", None, &setup.records("0.2.0"), "exit 0");
        let outcome = start(&setup.root, Role::Gui, &[], &QUICK);
        std::fs::set_permissions(state.join(layout::MARKS), std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(outcome.unwrap(), 0);
        assert_eq!(setup.started(), "0.2.0 watch= args=\n");
        assert!(std::fs::read_to_string(state.join("launcher.log")).unwrap().contains("could not be recorded"));
        let _ = std::fs::remove_dir_all(&setup.root);
    }

    #[test]
    fn a_version_whose_marks_cannot_be_read_is_not_started_and_the_one_before_it_runs() {
        let setup = setup("unreadable");
        setup.version("0.2.1", None, &setup.records("0.2.1"), "exit 0");
        std::fs::create_dir_all(layout::mark(&setup.state(), "0.2.1", "bad")).unwrap();
        setup.version("0.2.0", None, &setup.records("0.2.0"), "exit 0");
        assert_eq!(start(&setup.root, Role::Gui, &[], &QUICK).unwrap(), 0);
        assert_eq!(setup.started(), "0.2.0 watch= args=\n");
        let _ = std::fs::remove_dir_all(&setup.root);
    }

    #[test]
    fn a_pending_version_with_nothing_older_to_fall_back_to_is_reported_and_stays_pending() {
        let setup = setup("alone");
        setup.version("0.2.1", Some("pending"), &setup.mark("0.2.1", "window"), "exit 0");
        let error = start(&setup.root, Role::Gui, &[], &QUICK).unwrap_err();
        assert!(error.contains("0.2.1 did not open"), "{error}");
        assert_eq!(standing(&setup.state(), "0.2.1"), Standing::Pending, "a start that failed once does not brick the only version");
        let _ = std::fs::remove_dir_all(&setup.root);
    }

    #[test]
    fn a_pending_version_that_runs_but_has_not_confirmed_is_left_running_and_stays_pending() {
        let setup = setup("slow");
        setup.version("0.2.1", Some("pending"), &setup.desktop("0.2.1", "sleep 3"), "exit 0");
        setup.version("0.2.0", None, &setup.records("0.2.0"), "exit 0");
        assert_eq!(start(&setup.root, Role::Gui, &[], &QUICK).unwrap(), 0);
        assert_eq!((setup.started(), standing(&setup.state(), "0.2.1")), ("0.2.1 watch=0.2.1 args=\n".to_owned(), Standing::Pending));
        let _ = std::fs::remove_dir_all(&setup.root);
    }

    #[test]
    fn a_pending_version_starts_without_a_watch_when_the_version_that_asked_for_it_is_still_open() {
        let setup = setup("unwatched");
        setup.version("0.2.1", Some("pending"), &setup.records("0.2.1"), "exit 0");
        setup.version("0.2.0", None, "exit 0", "exit 0");
        let _open = hold(&setup.state(), "0.2.0", Duration::from_millis(100)).unwrap();
        let limits = limits_after(&setup.root, Some("0.2.0"), Duration::from_millis(150));
        assert!(!limits.watch);
        assert_eq!(start(&setup.root, Role::Gui, &[], &limits).unwrap(), 0);
        assert_eq!((setup.started(), standing(&setup.state(), "0.2.1")), ("0.2.1 watch= args=\n".to_owned(), Standing::Pending));
        assert!(std::fs::read_to_string(setup.state().join("launcher.log")).unwrap().contains("still open"));
        let _ = std::fs::remove_dir_all(&setup.root);
    }

    #[test]
    fn a_bad_version_is_never_started_and_a_confirmed_one_needs_no_watch() {
        let setup = setup("bad");
        let state = setup.state();
        setup.version("0.3.0", Some("pending"), &setup.records("0.3.0"), "exit 0");
        layout::mark_bad(&state, "0.3.0", "no").unwrap();
        setup.version("0.2.1", None, &setup.records("0.2.1"), "exit 0");
        confirm(&state, "0.2.1").unwrap();
        assert_eq!(start(&setup.root, Role::Gui, &[], &QUICK).unwrap(), 0);
        assert_eq!(setup.started(), "0.2.1 watch= args=\n");
        let _ = std::fs::remove_dir_all(&setup.root);
    }

    #[test]
    fn the_command_line_launcher_runs_the_newest_known_good_version_waits_and_returns_its_exit_code() {
        let setup = setup("cli");
        setup.version("0.2.1", Some("pending"), "exit 0", "exit 9");
        setup.version("0.2.0", None, "exit 0", "echo \"$*\" > \"$0.args\"; exit 4");
        let code = start(&setup.root, Role::Cli, &["version".into(), "--json".into()], &QUICK).unwrap();
        assert_eq!(code, 4);
        let args = std::fs::read_to_string(setup.root.join("app-0.2.0/bin/kelvin.args")).unwrap();
        assert_eq!(args, "version --json\n");
        let _ = std::fs::remove_dir_all(&setup.root);
    }

    #[test]
    fn the_command_line_launcher_runs_an_older_version_when_the_newest_cannot_be_held_or_started() {
        let setup = setup("cli-walk");
        setup.version("0.3.0", None, "exit 0", "exit 1");
        setup.version("0.2.1", None, "exit 0", "exit 2");
        std::fs::set_permissions(setup.root.join("app-0.2.1/bin/kelvin"), std::fs::Permissions::from_mode(0o644)).unwrap();
        setup.version("0.2.0", None, "exit 0", "exit 4");
        let exclusive = std::fs::OpenOptions::new().create(true).read(true).write(true).truncate(false).open(layout::presence(&setup.state(), "0.3.0")).unwrap();
        exclusive.lock().unwrap();
        assert_eq!(start(&setup.root, Role::Cli, &[], &QUICK).unwrap(), 4);
        let _ = std::fs::remove_dir_all(&setup.root);
    }

    #[test]
    fn a_folder_without_any_version_says_so() {
        let setup = setup("empty");
        assert!(start(&setup.root, Role::Gui, &[], &QUICK).unwrap_err().contains("no version of Kelvin"));
        let _ = std::fs::remove_dir_all(&setup.root);
    }

    #[test]
    fn a_command_line_run_holds_the_presence_of_its_version_while_it_runs_so_that_no_cleanup_takes_the_folder_from_under_it() {
        let setup = setup("cli-presence");
        let release = setup.root.join("release");
        setup.version("0.2.1", None, "exit 0", &format!("touch '{}'; while [ ! -e '{}' ]; do sleep 0.05; done", setup.report.display(), release.display()));
        let (root, state) = (setup.root.clone(), setup.state());
        let runner = std::thread::spawn(move || start(&root, Role::Cli, &[], &QUICK));
        setup.started();
        assert!(layout::in_use(&layout::presence(&state, "0.2.1")), "the version is in use while its command runs");
        std::fs::write(&release, b"").unwrap();
        assert_eq!(runner.join().unwrap().unwrap(), 0);
        assert!(!layout::in_use(&layout::presence(&state, "0.2.1")), "and is free when the command ends");
        let _ = std::fs::remove_dir_all(&setup.root);
    }

    #[test]
    fn a_version_that_one_copy_failed_to_open_while_a_second_copy_of_it_opened_is_confirmed_and_is_not_left_bad() {
        let setup = setup("double");
        let state = setup.state();
        let beside = setup.root.join("beside");
        std::fs::create_dir_all(&beside).unwrap();
        let (dir, report) = (beside.display(), setup.report.display());
        let both = format!("if mkdir '{dir}/first' 2>/dev/null; then echo first >> '{report}'; while [ ! -e '{dir}/first.go' ]; do sleep 0.02; done; kill -9 $$; fi; echo second >> '{report}'; while [ ! -e '{dir}/second.go' ]; do sleep 0.02; done; {}; {}; sleep 0.3", setup.mark("0.2.1", "window"), setup.mark("0.2.1", "ok"));
        setup.version("0.2.1", Some("pending"), &both, "exit 0");
        setup.version("0.2.0", None, &setup.records("0.2.0"), "exit 0");
        let patient = Limits { confirm: Duration::from_secs(30), watch: true };
        let launch = |root: PathBuf| std::thread::spawn(move || start(&root, Role::Gui, &[], &Limits { confirm: patient.confirm, watch: true }));
        let seen = |text: &str| {
            let started = Instant::now();
            while !std::fs::read_to_string(&setup.report).unwrap_or_default().contains(text) && started.elapsed() < Duration::from_secs(10) {
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        let first = launch(setup.root.clone());
        seen("first");
        let second = launch(setup.root.clone());
        seen("second");
        std::fs::write(beside.join("first.go"), b"").unwrap();
        assert_eq!(first.join().unwrap().unwrap(), 0);
        seen("0.2.0 watch=");
        assert!(std::fs::read_to_string(&setup.report).unwrap().contains("0.2.0 watch="), "the copy that died sent the first launcher to the version before it");
        std::fs::write(beside.join("second.go"), b"").unwrap();
        assert_eq!(second.join().unwrap().unwrap(), 0);
        assert_eq!(standing(&state, "0.2.1"), Standing::Confirmed, "a version that drew its first frame is not bad because another copy of it died first");
        let _ = std::fs::remove_dir_all(&setup.root);
    }
}
