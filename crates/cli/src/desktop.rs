use std::os::unix::fs::FileTypeExt;
use std::os::unix::process::{CommandExt, parent_id};
use std::process::{Command, Stdio};

use kelvin_engine::command_line::without_a_window;

pub fn opened() -> bool {
    let desktop = ["WAYLAND_DISPLAY", "DISPLAY"].iter().any(|name| std::env::var_os(name).is_some_and(|value| !value.is_empty()));
    let read_by_a_program = !std::fs::metadata("/proc/self/fd/1").is_ok_and(|output| output.file_type().is_char_device());
    let asked_for_the_cli = std::fs::read_link(format!("/proc/{}/exe", parent_id())).is_ok_and(|parent| parent.file_name().is_some_and(|name| name == "kelvin-cli"));
    if !desktop || read_by_a_program || asked_for_the_cli {
        return false;
    }
    let Some(app) = std::env::current_exe().ok().map(|exe| exe.with_file_name("kelvin-app")).filter(|app| app.is_file()) else { return false };
    let opened = without_a_window(&mut Command::new(app)).process_group(0).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().is_ok();
    if opened {
        eprintln!("Opening Kelvin. For the commands, run kelvin --help.");
    }
    opened
}
