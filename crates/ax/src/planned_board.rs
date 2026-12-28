mod configuration;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Component, Path};

use kelvin_engine::core::Engine;
use kelvin_engine::parts::plan::{Connection, Evidence, Plan};
use kelvin_engine::sch::common::unescape_string;
use kelvin_plugins::{Caller, Level, Mode, Script};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::ax::{Syntax, create_project};

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Outline {
    pub size_mm: [f64; 2],
    pub holes: u8,
    pub rails: Vec<String>,
}

#[derive(Serialize)]
struct Part<'a> {
    r#ref: &'a str,
    symbol: &'a str,
    footprint: &'a str,
    value: &'a str,
}

pub fn build(
    project: &Path,
    plan: &Plan,
    evidence: &Evidence,
    outline: &Outline,
) -> Result<(), String> {
    plan.check(evidence).map_err(|e| e.to_string())?;
    let path = project.to_str().ok_or("Invalid project path")?;
    if project.extension().is_none_or(|ext| ext != "kicad_pro")
        || project.components().any(|c| c == Component::ParentDir)
    {
        return Err("Expected a new project directory and a .kicad_pro file".into());
    }
    let root = project
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or("Missing project directory")?;
    for dir in root
        .ancestors()
        .skip(1)
        .filter(|p| !p.as_os_str().is_empty())
    {
        if !fs::symlink_metadata(dir)
            .map_err(|e| e.to_string())?
            .is_dir()
        {
            return Err(format!(
                "Expected a directory without links at {}",
                dir.display()
            ));
        }
    }
    if !outline.size_mm.iter().all(|n| n.is_finite() && *n > 0.0) {
        return Err("Invalid board dimensions".into());
    }
    let mut nets = BTreeMap::<&str, Vec<String>>::new();
    let mut parts = Vec::new();
    for part in &plan.parts {
        parts.push(Part {
            r#ref: &part.reference,
            symbol: &part.symbol,
            footprint: &part.footprint,
            value: &part.mpn,
        });
        for pin in &part.pins {
            if let Connection::Net(name) = &pin.connection {
                nets.entry(name)
                    .or_default()
                    .push(format!("{}.{}", part.reference, pin.number));
            }
        }
    }
    let mut script = Script::agent(
        "return kelvin.build(params)",
        Caller::Server(Level::Project),
    );
    script.params = json!({
        "parts": parts, "nets": nets, "rails": outline.rails, "unused": "no_connect",
        "board": {"place": "auto", "size_mm": outline.size_mm, "holes": outline.holes},
        "finish": true
    });
    let mut directory = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        directory.mode(0o700);
    }
    directory
        .create(root)
        .map_err(|e| format!("Cannot create {}: {e}", root.display()))?;
    let (mut engine, _) = create_project(json!({"path": path}), Syntax::Mcp)?;
    let report = kelvin_plugins::run(&mut engine, script, Mode::Apply)
        .result
        .map_err(|e| format!("{}: {}", e.error, e.cause))?
        .ok_or("Missing board build result")?;
    if report.get("error").is_some() || report["finish"]["applied"] == false {
        return Err(format!("Board build failed: {report}"));
    }
    engine.save().map_err(|e| e.to_string())?;
    configuration::write(project, root, &engine)?;
    drop(engine);
    let reopened = Engine::open(project).map_err(|e| e.to_string())?;
    plan.verify(evidence, &reopened, outline.holes)
        .map_err(|e| e.to_string())?;
    let (_, board) = reopened
        .design()
        .board
        .as_ref()
        .ok_or("Missing saved board")?;
    if board.footprints.len() != plan.parts.len() + usize::from(outline.holes) {
        return Err("Saved board component count differs from the approved plan.".into());
    }
    for index in 1..=outline.holes {
        let reference = format!("H{index}");
        if !board.footprints.iter().any(|fp| fp.reference() == reference && fp.fpid.format() == "MountingHole:MountingHole_2.2mm_M2") {
            return Err(format!("Missing mounting hole {reference}."));
        }
    }
    for part in &plan.parts {
        let mut matches = board
            .footprints
            .iter()
            .filter(|fp| fp.reference() == part.reference);
        let fp = matches
            .next()
            .ok_or_else(|| format!("Missing footprint for {}", part.reference))?;
        if matches.next().is_some() || fp.fpid.format() != part.footprint {
            return Err(format!("Footprint differs for {}", part.reference));
        }
        for pin in &part.pins {
            let mut pads = fp
                .pads
                .iter()
                .filter(|pad| pad.number == pin.number)
                .peekable();
            if pads.peek().is_none()
                || !pads.all(|pad| {
                    let net = unescape_string(board.net_name(pad.net));
                    match &pin.connection {
                        Connection::Net(name) => net == *name,
                        Connection::NoConnect => net.is_empty() || net.starts_with("unconnected-("),
                    }
                })
            {
                return Err(format!(
                    "Board differs at {} pin {}",
                    part.reference, pin.number
                ));
            }
        }
    }
    Ok(())
}
