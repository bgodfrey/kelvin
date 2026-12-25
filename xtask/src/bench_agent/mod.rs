pub(crate) mod arms;
mod app;
mod change;
mod claim;
mod design;
mod fabcheck;
mod grade;
mod library;
mod plan;
mod prng;
pub(crate) mod scoreboard;
mod report;
mod review;
mod route;
mod run;
mod setup;
mod sim;
mod spec;
pub(crate) mod stats;
mod suite;

use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use crate::bench_ax::{DEFAULT_BUDGET_USD, MODEL};
use spec::{Family, Variant};

const USAGE: &str = "usage: cargo xtask bench-agent list
       cargo xtask bench-agent list-arms
       cargo xtask bench-agent tool-paths
       cargo xtask bench-agent make <family> [--seed N] [--variant generated|frozen|sealed] [--arm ARM] [--from RUN] [--sealed DIR] <dir>
       cargo xtask bench-agent run <family> --arm ARM --root DIR [--seed N] [--variant ...] [--from RUN] [--sealed DIR] [--kelvin BIN] [--model MODEL] [--timeout SECONDS] [--dry]
       cargo xtask bench-agent grade <run dir>
       cargo xtask bench-agent report --out FILE <label>=<root>...
       cargo xtask bench-agent suite --plan FILE [--root DIR] [--dry]
       cargo xtask bench-agent nightly [--kelvin BIN] [--model MODEL] [--root DIR] [--runs DIR] [--date DATE] [--budget USD] [--dry]
       cargo xtask bench-agent scoreboard [--check] [--runs DIR] [--out FILE]
       cargo xtask bench-agent claim --baseline ARM --candidate ARM <results>...
  <family> is design, route, review, change, setup, library, sim, fabcheck or app; ARM is kelvin, kelvin-bare, kelvin-cli, kicad-bare (alias kicad), kicad-skill, kicad-mcp or kicad-ipc.";

struct Flags<'a> {
    seed: Option<u64>,
    variant: Variant,
    arm: String,
    model: Option<String>,
    source: Option<PathBuf>,
    root: Option<PathBuf>,
    kelvin: Option<PathBuf>,
    timeout: u64,
    dry: bool,
    rest: Vec<&'a str>,
}

pub(crate) fn repo_top() -> Result<PathBuf, String> {
    let out = std::process::Command::new("git").args(["rev-parse", "--show-toplevel"]).output().map_err(|e| format!("git rev-parse --show-toplevel: {e}"))?;
    if !out.status.success() {
        return Err("git rev-parse --show-toplevel failed: run inside the repository worktree".into());
    }
    Ok(PathBuf::from(String::from_utf8_lossy(&out.stdout).trim()))
}

fn absolute(path: &str) -> Result<PathBuf, String> {
    std::path::absolute(path).map_err(|e| format!("{path}: {e}"))
}

fn flags<'a>(args: &[&'a str]) -> Result<Flags<'a>, String> {
    let mut flags = Flags { seed: None, variant: Variant::Generated, arm: "kelvin".to_string(), model: None, source: None, root: None, kelvin: None, timeout: 1800, dry: false, rest: Vec::new() };
    let mut words = args.iter();
    while let Some(word) = words.next() {
        let mut value = || words.next().copied().ok_or_else(|| format!("{word} needs a value"));
        match *word {
            "--seed" => flags.seed = Some(value()?.parse().map_err(|_| "--seed takes a number")?),
            "--variant" => {
                flags.variant = match value()? {
                    "generated" => Variant::Generated,
                    "frozen" => Variant::Frozen,
                    "sealed" => Variant::Sealed,
                    other => return Err(format!("variant {other:?} is not generated, frozen or sealed")),
                }
            }
            "--arm" => flags.arm = value()?.to_string(),
            "--model" => flags.model = Some(value()?.to_string()),
            "--from" => flags.source = Some(absolute(value()?)?),
            "--sealed" => {
                flags.source = Some(absolute(value()?)?);
                flags.variant = Variant::Sealed;
            }
            "--root" => flags.root = Some(absolute(value()?)?),
            "--kelvin" => flags.kelvin = Some(absolute(value()?)?),
            "--timeout" => flags.timeout = value()?.parse().map_err(|_| "--timeout takes seconds")?,
            "--dry" => flags.dry = true,
            other if other.starts_with("--") => return Err(format!("unknown flag {other}\n{USAGE}")),
            other => flags.rest.push(other),
        }
    }
    Ok(flags)
}

fn order<'a>(family: &str, flags: &'a Flags) -> Result<run::Order<'a>, String> {
    let seed = flags.seed.unwrap_or_else(prng::os_seed);
    Ok(run::Order { family: Family::parse(family)?, variant: flags.variant, seed, source: flags.source.as_deref(), arm: arms::by_name(&flags.arm)?, repeat: 0 })
}

fn list_arms() {
    for spec in arms::arms() {
        println!("{} (host {})", spec.name, spec.host.name());
        println!("  note ({} bytes): {}", spec.note.len(), spec.note);
        println!("  tools: {}", spec.tool_list());
        if spec.skill.is_empty() {
            println!("  skill: {}", if spec.has_skill_tool() { "installed by kelvin ax setup" } else { "none" });
        } else {
            for dir in &spec.skill {
                let bytes = fs::metadata(dir.join("SKILL.md")).map_or(0, |meta| meta.len());
                println!("  skill: {} ({bytes} bytes)", dir.display());
            }
        }
        let servers = spec.mcp_names();
        println!("  mcp servers: {}", if servers.is_empty() { "none".to_string() } else { servers.join(", ") });
        if let Some(pin) = spec.pin() {
            println!("  pinned server: {} at {}, profile {}, {} tools, {} bytes of tools/list", pin.name, pin.sha, pin.profile, pin.tools, pin.tools_list_bytes);
        }
        println!("  instructions: {}", if spec.instructions == arms::Instructions::Full { "full" } else { "none" });
    }
}

fn list() {
    for family in Family::ALL {
        let variants = match family {
            Family::Change => "generated, from a finished design run",
            Family::App => "generated, from a finished design run or a corpus review",
            Family::Setup | Family::Library | Family::Sim | Family::Fabcheck => "generated",
            _ => "generated, frozen",
        };
        println!("{:<8} {variants}", family.name());
    }
}

fn execute(args: &[&str]) -> Result<ExitCode, String> {
    match args {
        ["list"] => {
            list();
            Ok(ExitCode::SUCCESS)
        }
        ["tool-paths"] => {
            let cli = crate::kicad_cli::command();
            let [symbols, footprints] = crate::kicad_cli::stock_tables()?;
            println!("{}", serde_json::json!({
                "kicad": PathBuf::from(cli.get_program()),
                "sym-lib-table": symbols,
                "fp-lib-table": footprints,
                "python": crate::kicad_cli::python().0,
                "ngspice": sim::program(),
            }));
            Ok(ExitCode::SUCCESS)
        }
        ["list-arms"] => {
            list_arms();
            Ok(ExitCode::SUCCESS)
        }
        ["make", family, rest @ ..] => {
            let flags = flags(rest)?;
            let [dir] = flags.rest[..] else { return Err(USAGE.to_string()) };
            let folder = absolute(dir)?;
            std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
            let order = order(family, &flags)?;
            let job = run::make(&order, &folder)?;
            run::save_job(&order, &job, &folder)?;
            println!("{} job {} in {}", job.family.name(), job.seed, folder.display());
            Ok(ExitCode::SUCCESS)
        }
        ["run", family, rest @ ..] => {
            let flags = flags(rest)?;
            let root = flags.root.clone().ok_or("--root is required")?;
            let model = flags.model.as_deref().unwrap_or(MODEL);
            run::run(&order(family, &flags)?, &root, flags.kelvin.as_deref(), model, DEFAULT_BUDGET_USD, Duration::from_secs(flags.timeout), flags.dry)?;
            Ok(ExitCode::SUCCESS)
        }
        ["grade", dir] => {
            let graded = run::regrade(&absolute(dir)?)?;
            println!("{}", serde_json::to_string_pretty(&graded).map_err(|e| e.to_string())?);
            Ok(ExitCode::SUCCESS)
        }
        ["report", rest @ ..] => {
            report::write(rest)?;
            Ok(ExitCode::SUCCESS)
        }
        ["suite", rest @ ..] => suite::execute(rest),
        ["nightly", rest @ ..] => plan::execute(rest),
        ["scoreboard", rest @ ..] => scoreboard::execute(rest),
        ["claim", rest @ ..] => claim::execute(rest),
        _ => Err(USAGE.to_string()),
    }
}

pub fn attach(args: &[&str]) -> ExitCode {
    app::drive::run(args)
}

pub fn run(args: &[&str]) -> ExitCode {
    match execute(args) {
        Ok(code) => code,
        Err(message) => {
            eprintln!("bench-agent: {message}");
            ExitCode::FAILURE
        }
    }
}
