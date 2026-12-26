#[cfg(all(target_os = "linux", target_env = "gnu", not(feature = "mem-probe")))]
mod allocator;
#[cfg(test)]
mod board_only_tests;
mod delivery;
mod help;
mod jobs;
mod recovery;
mod mcp;
mod once;
mod plugin_tools;
#[cfg(test)]
mod replay;
mod render;
mod session;
mod surface;

use std::io::Write;

use kelvin_ax::access::{Level, asked_level};

#[cfg(feature = "mem-probe")]
#[global_allocator]
static ALLOCATOR: kelvin_engine::kprobe::Counting = kelvin_engine::kprobe::Counting;

#[cfg(all(target_os = "linux", target_env = "gnu", not(feature = "mem-probe")))]
#[global_allocator]
static ALLOCATOR: allocator::Allocator = allocator::Allocator;

fn leveled(given: &[String]) -> (Vec<String>, Option<Level>, String) {
    let (mut words, mut flag) = (Vec::new(), None);
    let mut rest = given.iter();
    while let Some(word) = rest.next() {
        if word == "--level" || word.starts_with("--level=") {
            if flag.is_some() {
                eprintln!("kelvin mcp: --level is given twice");
                std::process::exit(2);
            }
            flag = Some(word.strip_prefix("--level=").map(str::to_owned).or_else(|| rest.next().cloned()).unwrap_or_default());
        } else if let Some(port) = word.strip_prefix("--attach=") {
            words.extend(["--attach".to_owned(), port.to_owned()]);
        } else {
            words.push(word.clone());
        }
    }
    let variable = std::env::var("KELVIN_LEVEL").ok().filter(|word| !word.is_empty());
    match asked_level(flag.as_deref(), variable.as_deref()) {
        Ok(level) => {
            let source = match (flag, variable) {
                (Some(f), Some(v)) => format!("--level {f}, KELVIN_LEVEL={v}"),
                (Some(f), None) => format!("--level {f}"),
                (None, Some(v)) => format!("KELVIN_LEVEL={v}"),
                _ => String::new(),
            };
            (words, level, source)
        }
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(2);
        }
    }
}

fn main() {
    let words: Vec<String> = std::env::args_os().skip(1).map(|word| word.to_string_lossy().into_owned()).collect();
    if let Some((_, words)) = words.split_first().filter(|(first, _)| *first == kelvin_ax::sim_worker::SIM_WORKER) {
        leave(kelvin_ax::sim_worker::sim_worker(words));
    }
    if let Some((_, words)) = words.split_first().filter(|(first, _)| *first == kelvin_ax::opencode::RUN) {
        leave(kelvin_ax::opencode::run(words));
    }
    #[cfg(feature = "mem-probe")]
    kelvin_engine::kprobe::start();
    kelvin_ax::this_program_is_kelvin();
    let argv: Vec<String> = std::env::args_os().map(|arg| arg.to_string_lossy().into_owned()).collect();
    if let Some(text) = help::answer(&argv[1..]) {
        let _ = writeln!(std::io::stdout(), "{text}");
        return;
    }
    let asked: Vec<&str> = argv[1..].iter().map(String::as_str).collect();
    let command = asked.first().copied().unwrap_or_default();
    if command != "update"
        && let Err(error) = kelvin_engine::update::present()
    {
        eprintln!("kelvin: {error}");
        leave(1);
    }
    if command == "do" {
        leave(once::run(&argv[2..]));
    }
    if command == "mcp" {
        let (words, level, source) = leveled(&argv[2..]);
        let full_tools = words.iter().any(|word| word == "--full-tools") || std::env::var("KELVIN_MCP_TOOLS").is_ok_and(|mode| mode == "full");
        if words.first().is_some_and(|flag| flag == "--attach") {
            if full_tools {
                eprintln!("--full-tools serves the old tool list over stdio only; an attached app serves the v2 tools");
                std::process::exit(2);
            }
            if words.len() > 2 {
                eprintln!("kelvin mcp --attach takes one optional port and no project. The app holds the design.");
                std::process::exit(2);
            }
            leave(session::attach(words.get(1).map(String::as_str), level, &source));
        }
        let mut inputs = words.iter().filter(|word| *word != "--full-tools");
        let project = inputs.next().map(String::as_str);
        if inputs.next().is_some() || project.is_some_and(|path| path.starts_with("--")) {
            eprintln!("usage: kelvin mcp [PROJECT] [--level LEVEL] [--full-tools] or kelvin mcp --attach [PORT] [--level LEVEL]");
            std::process::exit(2);
        }
        if full_tools {
            eprintln!("Full MCP lists 32 tools per page. Follow nextCursor or pass a prefix in _meta[\"{}\"] to tools/list.", mcp::PAGE_KEY);
        }
        leave(session::serve(project, full_tools, level.unwrap_or_default(), &source));
    }
    if command == "ax" {
        leave(kelvin_ax::ax::shell::run(&argv[2..]));
    }
    if command == "api" {
        leave(kelvin_ax::cli::api::run(&argv[2..]));
    }
    let outcome = match asked.as_slice() {
        ["lib", ..] => {
            eprintln!("kelvin lib is deprecated. Use kelvin parts.");
            kelvin_ax::parts::run(&argv[2..])
        }
        ["parts", ..] => kelvin_ax::parts::run(&argv[2..]),
        ["check", ..] => kelvin_ax::check::run(&argv[2..]),
        ["merge", ..] => kelvin_ax::merge::run(&argv[2..]),
        ["plugin", ..] => kelvin_ax::plugin::run(&argv[2..]),
        _ if kelvin_ax::cli::pcb_studio::wanted(&argv) => kelvin_ax::cli::pcb_studio::run(&argv),
        ["render", ..] => kelvin_ax::preview::run(&argv[2..]),
        ["pcb", "export", "glb", ..] if asked.contains(&"--studio") => kelvin_ax::studio::run_glb(&argv[4..]),
        ["pcb", "export", "pcb3d", ..] => kelvin_ax::studio::run_pcb3d(&argv[4..]),
        ["pcb", "plot", ..] => kelvin_ax::plot::run(&argv[3..]),
        ["pcb", "fab", ..] => kelvin_ax::fab::run(&argv[3..]),
        ["pcb", "ibom", ..] => kelvin_ax::ibom::run(&argv[3..]),
        ["pcb", "stitch", ..] => kelvin_ax::stitch::run(&argv[3..]),
        ["pcb", "optimize-tracks", ..] => kelvin_ax::optimize::run(&argv[3..]),
        ["pcb", "autoroute", ..] => kelvin_ax::autoroute::run(&argv[3..]),
        ["pcb", "models", ..] => kelvin_ax::models::run(&argv[3..]),
        ["pcb", "stackup", ..] => kelvin_ax::stackup::run(&argv[3..]),
        ["pcb", "place", ..] => kelvin_ax::exporters::run_place(&argv[3..]),
        ["pcb", "vrml", ..] => kelvin_ax::exporters::run_vrml(&argv[3..]),
        ["pcb", "jobfile", ..] => kelvin_ax::exporters::run_jobfile(&argv[3..]),
        ["pcb", "drill", ..] => kelvin_ax::plot::run_drill(&argv[3..]),
        ["pcb", "diff", ..] => kelvin_ax::diff::run(kelvin_engine::vcs::diff::DocKind::Board, &argv[3..]),
        ["sch", "diff", ..] => kelvin_ax::diff::run(kelvin_engine::vcs::diff::DocKind::Schematic, &argv[3..]),
        ["pcb", "xray", ..] => kelvin_ax::xray::run(&argv[3..]),
        ["pcb", "update", ..] => kelvin_ax::update::run(&argv[3..]),
        ["update", ..] => kelvin_ax::self_update::run(&argv[2..]),
        ["multiboard", ..] if kelvin_engine::backplane::compatible() => kelvin_ax::multiboard::run(&argv[2..]),
        _ => kelvin_ax::cli::execute(&argv),
    };
    let _ = std::io::stdout().write_all(help::relabel(&argv[1..], &outcome.stdout).as_bytes());
    let _ = std::io::stderr().write_all(outcome.stderr.as_bytes());
    leave(outcome.code);
}

fn leave(code: i32) -> ! {
    kelvin_engine::cache::finish_writes();
    std::process::exit(code);
}
