use kelvin_ax::attach::DEFAULT_PORT;
use kelvin_ax::cli::argparse::Command;
use kelvin_ax::cli::{KELVIN_COMMANDS, tree};
use kelvin_ax::{exporters, parts, plot, studio, update};
use kelvin_render::model3d::pbr::Preset;

const MCP: &str = "usage: kelvin mcp [PROJECT] [--level LEVEL] [--full-tools]
       kelvin mcp --attach [PORT] [--level LEVEL]
The default tools are open, search, do and render. Use --full-tools for the complete list, 32 per page via nextCursor. An attached app uses the default tools.
The stricter of --level and KELVIN_LEVEL wins.
Codex with approval_policy \"never\" blocks MCP tools that are not marked safe. open, do and render are marked non-destructive and closed-world. To approve every Kelvin tool, set default_tools_approval_mode = \"approve\" under [mcp_servers.kelvin] in ~/.codex/config.toml.";

pub fn answer(args: &[String]) -> Option<String> {
    if !args.iter().any(|arg| arg == "--help" || arg == "-h") {
        return None;
    }
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let studio_flag = words.contains(&"--studio");
    let text = match words.as_slice() {
        ["ax" | "sim" | "circuit-json", ..]
        | ["sch", "sim" | "diff", ..]
        | ["assembly", "guide" | "package", ..]
        | ["fab", "check", ..]
        | ["pcb", "fab" | "ibom" | "stitch" | "optimize-tracks" | "autoroute" | "models" | "stackup" | "diff" | "xray", ..] => return None,
        ["import", ..] => kelvin_ax::cli::IMPORT_HELP.to_owned(),
        ["do", ..] => format!("{}\n\nThe script API:\n{}", crate::once::USAGE, kelvin_ax::do_tool::SCRIPT),
        ["assembly", ..] => crate::assembly::USAGE.to_owned(),
        ["check", ..] => kelvin_ax::check::USAGE.to_owned(),
        ["merge", ..] => kelvin_ax::merge::USAGE.to_owned(),
        ["mcp", ..] if words.iter().any(|word| *word == "--attach" || word.starts_with("--attach=")) => attach(),
        ["mcp", ..] => MCP.to_owned(),
        ["crew", ..] => crate::crew::USAGE.to_owned(),
        ["api", ..] => kelvin_ax::cli::api::USAGE.to_owned(),
        ["render", ..] => kelvin_ax::preview::USAGE.to_owned(),
        [name @ ("parts" | "lib"), rest @ ..] => parts_help(name, rest)?,
        ["plugin", rest @ ..] => plugin(rest)?,
        ["fab", ..] => format!("usage: kelvin fab <check>\n{}", extensions("fab")),
        ["pcb", "export", "pcb3d", ..] => studio::PCB3D_USAGE.to_owned(),
        ["pcb", "export", "glb", ..] if studio_flag => studio::GLB_USAGE.to_owned(),
        ["pcb", "render", ..] if studio_flag => studio_render(),
        ["pcb", "place", ..] => exporters::PLACE_USAGE.to_owned(),
        ["pcb", "jobfile", ..] => exporters::JOBFILE_USAGE.to_owned(),
        ["pcb", "vrml", ..] => format!("{}\nThe other options are those of kelvin pcb export vrml. Units are millimetres.", exporters::VRML_USAGE),
        ["pcb", "drill", ..] => drill(),
        ["pcb", "plot", ..] => plot::USAGE.to_owned(),
        ["pcb", "update", ..] => update::USAGE.to_owned(),
        ["update", ..] => kelvin_ax::self_update::USAGE.to_owned(),
        ["multiboard", ..] if kelvin_engine::backplane::compatible() => kelvin_ax::multiboard::USAGE.to_owned(),
        _ => from_tree(&words),
    };
    Some(text.trim_end().to_owned())
}

pub fn relabel(args: &[String], stdout: &str) -> String {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let root = tree();
    let (chain, label) = match words.as_slice() {
        ["pcb", name @ ("drill" | "vrml"), ..] => (located(&root, &["pcb", "export", *name]), format!("kelvin pcb {name}")),
        _ => {
            let chain = located(&root, &words);
            let label = kelvin_path(&chain);
            (chain, label)
        }
    };
    let kicad = match chain.as_slice() {
        [.., parent, command] => format!("{} {}", parent.name, command.name),
        _ => root.name.to_owned(),
    };
    stdout.replacen(&format!("Usage: {kicad} ["), &format!("Usage: {label} ["), 1)
}

fn located<'a>(root: &'a Command, words: &[&str]) -> Vec<&'a Command> {
    let mut chain = vec![root];
    for word in words.iter().filter(|word| !word.starts_with('-')) {
        let Some(next) = chain[chain.len() - 1].find(word) else { break };
        chain.push(next);
    }
    chain
}

fn kelvin_path(chain: &[&Command]) -> String {
    chain.iter().skip(1).fold("kelvin".to_owned(), |path, command| format!("{path} {}", command.name))
}

fn from_tree(words: &[&str]) -> String {
    let root = tree();
    let chain = located(&root, words);
    let path = kelvin_path(&chain);
    let mut text = chain[chain.len() - 1].help(&path);
    if let Some(prefix) = path.strip_prefix("kelvin ") {
        text.push_str(&extensions(prefix));
    }
    text
}

fn extensions(prefix: &str) -> String {
    let lines: String = KELVIN_COMMANDS
        .iter()
        .filter(|(name, _)| {
            matches!(prefix, "sym" | "fp") && *name == "parts check"
                || name.strip_prefix(prefix).is_some_and(|rest| rest.starts_with(' '))
        })
        .map(|(name, about)| format!("  {name:<24}{about}\n"))
        .collect();
    if lines.is_empty() { lines } else { format!("\nKelvin commands:\n{lines}") }
}

fn attach() -> String {
    format!(
        "usage: kelvin mcp --attach [PORT] [--level LEVEL]

Serves MCP over stdio for a running kelvin-app, on the design that the app has open.
  PORT            the app's agent port (default: KELVIN_ATTACH_PORT, else {DEFAULT_PORT})
  --level LEVEL   read, design, project or all. The stricter of --level and KELVIN_LEVEL wins."
    )
}

fn parts_help(command: &str, rest: &[&str]) -> Option<String> {
    let line = |name: &str| {
        let found = parts::USAGE.lines().find(|line| line.contains(&format!("kelvin parts {name} ")))?;
        Some(format!("usage: {}", found.trim().trim_start_matches("usage: ").replacen("parts", command, 1)))
    };
    match *rest.first()? {
        "check" => Some(format!("{}\n\n{}", line("check")?, parts::CHECK_HELP)),
        "create-part" => Some(format!("{}\n\n{}", line("create-part")?, kelvin_engine::parts::spec_help())),
        name @ ("import" | "search") => line(name),
        flag if flag.starts_with('-') => Some(parts::USAGE.replace("kelvin parts ", &format!("kelvin {command} "))),
        _ => None,
    }
}

fn plugin(rest: &[&str]) -> Option<String> {
    let usage = kelvin_ax::plugin::run(&[]).stderr;
    let name = *rest.first()?;
    if name.starts_with('-') {
        return Some(usage);
    }
    let mut lines = usage.lines().skip_while(|line| !line.strip_prefix("  ").and_then(|line| line.strip_prefix(name)).is_some_and(|after| after.starts_with(' ')));
    let first = lines.next()?.trim_start();
    let more: String = lines.take_while(|line| line.starts_with("      ")).map(|line| format!("\n{line}")).collect();
    Some(format!("usage: kelvin plugin {first}{more}\n{}", usage.lines().last()?))
}

fn drill() -> String {
    let root = tree();
    let chain = located(&root, &["pcb", "export", "drill"]);
    format!(
        "{}\nKelvin options:\n  --drill-offset X,Y      drill origin in nanometres, instead of --drill-origin\n  --gerber-format-unset   with --format gerber, keep the writer's own coordinate format",
        chain[chain.len() - 1].help("kelvin pcb drill")
    )
}

fn studio_render() -> String {
    let presets: Vec<&str> = Preset::ALL.iter().map(|preset| preset.key()).collect();
    format!(
        "usage: kelvin pcb render --studio [PRESET] [--shot SHOT] [--reference REF] [--samples N] [--turntable N] [--bench N] [--no-chip-names] [--synth] [render options] BOARD

  --studio [PRESET]   choose a look from {}
                      auto chooses a set from the mask colour. Try black-glass, stone, sun or colour
  --shot SHOT         choose product, hero, rim, macro, diagonal or editorial
                      default stills write the product PNG and a companion ending in -hero.png
  --reference REF     focus the hero on a visible part such as U3
  --finish FINISH     choose as-built (default) or black solder mask for the render
  --glow, --no-glow   add or omit an artistic light under the Hero part (on for dark looks)
  --fill N            frame coverage in percent, 50 to 95 (default 78)
  --samples N         paths per pixel, 1 to 4096 (default 96), Ctrl+C stops the render
  --turntable N       N frames from 2 to 1440, and an MP4 when ffmpeg is on the PATH
  --bench N           time N live-view frames instead of tracing a picture
  --no-chip-names     omit design values from chips, TO-92 packages and capacitor sleeves in stills
  --synth             add approximate models for missing parts
  --no-synth          use installed 3D models only (default)
--quality, --floor and the --light options do not apply with --studio.

{}",
        presets.join(", "),
        from_tree(&["pcb", "render"])
    )
}
