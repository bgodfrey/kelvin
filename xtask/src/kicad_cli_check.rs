use std::process::ExitCode;

use crate::source_tree::{listed_files, worktree_root};

const SOURCES_THAT_NAME_THE_PROGRAM: [&str; 6] = [
    "xtask/src/kicad_cli.rs",
    "xtask/src/kicad_cli_check.rs",
    "crates/engine/src/project/env_vars.rs",
    "crates/engine/src/sch/bom_plugins.rs",
    "tools/ax/attach-small/harness.py",
    "tools/release/macos.sh",
];

fn names_the_program(name: &str, line: &str) -> bool {
    if name.ends_with(".rs") {
        line.contains("\"KICAD_CLI\"") || line.contains("kicad-cli.exe") || (line.contains("Command::new(\"") && line.contains("kicad-cli"))
    } else {
        line.contains("KICAD_CLI") || line.to_ascii_lowercase().contains("kicad-cli")
    }
}

pub fn check() -> ExitCode {
    let root = worktree_root();
    let listing = listed_files(&root, &["*.rs", "*.py", "*.sh", "*.ps1", "*.cmd", "*.bat", ":!vendor/"]);
    let mut found = 0;
    for name in listing.iter().filter(|name| !SOURCES_THAT_NAME_THE_PROGRAM.contains(&name.as_str())) {
        let Ok(source) = std::fs::read_to_string(root.join(name)) else { continue };
        if !names_the_program(name, &source) {
            continue;
        }
        for (index, line) in source.lines().enumerate().filter(|(_, line)| names_the_program(name, line)) {
            println!("{name}:{}: {}", index + 1, line.trim());
            found += 1;
        }
    }
    println!("kicad-cli-check: {found} places name the kicad-cli program outside xtask/src/kicad_cli.rs; start it with crate::kicad_cli::command() and find KiCad's folders with crate::kicad_cli::install()");
    if found == 0 { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}
