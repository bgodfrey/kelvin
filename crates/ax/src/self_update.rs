use std::sync::atomic::AtomicBool;

use kelvin_engine::flatpak;
use kelvin_engine::update::{self, Failure};
use kelvin_engine::update_check;

use crate::cli::Outcome;

pub const USAGE: &str = "usage: kelvin update [--check] [--install] [--relaunch] [--launch-arg ARG]...\n\
\n\
Looks for a newer Kelvin on GitHub, downloads it, checks its signature and checksum, and unpacks it next to this install.\n\
  --check        only look for a newer release\n\
  --install      install the downloaded version; it opens the next time Kelvin starts\n\
  --relaunch     start the new version after --install\n\
  --launch-arg   an argument for the new version, such as a project to open (repeatable)\n\
\n\
Exit code 0: up to date, or the update is ready or installing. 1: the update failed. 3: Kelvin cannot update this copy by itself.";

fn said(code: i32, stdout: String, stderr: String) -> Outcome {
    Outcome { code, stdout, stderr, ..Outcome::default() }
}

fn flatpak_refusal() -> Outcome {
    said(3, String::new(), "Kelvin cannot update this copy by itself: Flatpak updates it. Run `flatpak update dev.kelvin.Kelvin` or use your software center.\n".to_owned())
}

pub fn run(args: &[String]) -> Outcome {
    if let Some(rest) = args.strip_prefix(&["--swap".to_owned()]) {
        if flatpak::running() {
            return flatpak_refusal();
        }
        return said(update::run_helper(rest), String::new(), String::new());
    }
    if flatpak::running() {
        return flatpak_refusal();
    }
    update::recover();
    let (mut check, mut install, mut relaunch, mut launch) = (false, false, false, Vec::new());
    let mut rest = args.iter();
    while let Some(word) = rest.next() {
        match word.as_str() {
            "--check" => check = true,
            "--install" => install = true,
            "--relaunch" => relaunch = true,
            "--launch-arg" => match rest.next() {
                Some(value) => launch.push(value.clone()),
                None => return said(2, String::new(), format!("--launch-arg takes a value\n{USAGE}\n")),
            },
            other => return said(2, String::new(), format!("unknown argument {other}\n{USAGE}\n")),
        }
    }
    if (check && install) || (relaunch && !install) || (!launch.is_empty() && !relaunch) {
        return said(2, String::new(), format!("{USAGE}\n"));
    }
    let release = match update_check::latest_release() {
        Ok(release) => release,
        Err(error) => return said(1, String::new(), format!("kelvin update: {error}\n")),
    };
    let running = update_check::running();
    if !update_check::is_newer(&release, &running) {
        return said(0, format!("Kelvin {running} is up to date.\n"), String::new());
    }
    if check {
        return said(0, format!("Kelvin {} is available (this copy is {running}): {}\n", release.version, release.page), String::new());
    }
    let ready = match update::prepare(&release, &AtomicBool::new(false), &|_, _| {}) {
        Ok(ready) => ready,
        Err(Failure::Manual(reason)) => return said(3, String::new(), format!("Kelvin cannot update this copy by itself: {reason}.\nThe release page is {}\n", release.page)),
        Err(failure) => return said(1, String::new(), format!("kelvin update: {failure}\n")),
    };
    let mut out = format!("Kelvin {} is downloaded and checked.\n", ready.version);
    if install {
        if update::open_elsewhere() {
            return said(1, out, "kelvin update: Kelvin is open in another window. Close it, then run this command again.\n".to_owned());
        }
        match update::install(&ready, relaunch.then_some(launch)) {
            Ok(()) if cfg!(target_os = "macos") => out.push_str("Installing now. This command ends, and the new version replaces this one.\n"),
            Ok(()) => out.push_str(&format!("Kelvin {} is installed next to this version. It opens the next time Kelvin starts.\n", ready.version)),
            Err(Failure::Manual(reason)) => return said(3, out, format!("Kelvin cannot update this copy by itself: {reason}.\nThe release page is {}\n", release.page)),
            Err(failure) => return said(1, out, format!("kelvin update: {failure}\n")),
        }
    }
    said(0, out, String::new())
}
