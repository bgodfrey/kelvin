use std::path::{Component, Path};

use serde_json::{Value, json};

use crate::core::args::{ArgDef, ArgKind, Args};
use crate::core::queries::QueryDef;
use crate::core::{CommandError, Engine, ReadScope};

pub(in crate::core) const DESIGN_AUDIT: QueryDef = QueryDef {
    name: "design.audit",
    effects: &[],
    scope: ReadScope::Both,
    title: "Audit the design across schematic and board",
    description: "Cross-checks the schematic and the board and lists what disagrees. check rail_mismatch with net lists every pad \
                  that the schematic puts on the net and the board puts elsewhere, or the board puts on it and the schematic \
                  elsewhere, as rows {ref, pin, schematic_net, board_net}. check missing_3d lists the footprints that have no 3D \
                  model, or whose model path starts with ${KIPRJMOD}/ and names no file inside the project folder (a path that leaves \
                  the folder, by .. or a link, is listed and not followed), as rows {ref, reason}; models of KiCad's stock libraries \
                  are not looked for. Nothing changes.",
    args: &[
        ArgDef::new("check", ArgKind::Text, "What to audit.").required().values(&["rail_mismatch", "missing_3d"]),
        ArgDef::new("net", ArgKind::Text, "The rail to compare, such as VCC. Required for rail_mismatch; missing_3d ignores it."),
    ],
    run: audit,
};

fn audit(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    match args.text("check") {
        "rail_mismatch" => {
            let net = args.opt_text("net").filter(|net| !net.is_empty()).ok_or_else(|| CommandError::argument("net", "rail_mismatch needs the rail, such as VCC".to_owned()))?;
            rail_mismatch(engine, net)
        }
        _ => missing_3d(engine),
    }
}

fn rail_mismatch(engine: &Engine, rail: &str) -> Result<Value, CommandError> {
    let design = engine.design();
    let board = design.loaded_board()?;
    let netlist = super::netlist_of_schematic(design, engine.project.as_ref())?;
    let mut rows: Vec<(String, String, String, String)> = Vec::new();
    for footprint in board.footprints.iter() {
        let Some(component) = netlist.component_by_reference(footprint.reference()) else { continue };
        for pad in footprint.pads.iter().filter(|pad| !pad.number.is_empty()) {
            let Some(net) = component.net(&pad.number) else { continue };
            let board_net = board.net_name(pad.net);
            if (net.net_name == rail) != (board_net == rail) {
                rows.push((footprint.reference().to_owned(), pad.number.clone(), net.net_name.clone(), board_net.to_owned()));
            }
        }
    }
    rows.sort();
    rows.dedup();
    Ok(json!({ "check": "rail_mismatch", "net": rail, "rows": rows.into_iter().map(|(reference, pin, schematic_net, board_net)| json!({ "ref": reference, "pin": pin, "schematic_net": schematic_net, "board_net": board_net })).collect::<Vec<_>>() }))
}

#[derive(Debug, PartialEq)]
enum Held {
    Present,
    Absent,
    Outside,
}

fn held(folder: &Path, relative: &str) -> Held {
    let parts: Vec<Component> = Path::new(relative).components().collect();
    if !parts.iter().all(|part| matches!(part, Component::Normal(_) | Component::CurDir)) {
        return Held::Outside;
    }
    let mut at = folder.to_path_buf();
    for part in parts {
        at.push(part);
        match at.symlink_metadata() {
            Ok(found) if found.is_symlink() => return Held::Outside,
            Ok(_) => {}
            Err(_) => return Held::Absent,
        }
    }
    Held::Present
}

fn missing_3d(engine: &Engine) -> Result<Value, CommandError> {
    let design = engine.design();
    let board = design.loaded_board()?;
    let mut rows: Vec<(String, String)> = Vec::new();
    for footprint in board.footprints.iter() {
        if footprint.models.is_empty() {
            rows.push((footprint.reference().to_owned(), "no 3D model".to_owned()));
            continue;
        }
        for model in &footprint.models {
            let Some(relative) = model.filename.strip_prefix("${KIPRJMOD}/") else { continue };
            let reason = match held(&design.dir, relative) {
                Held::Present => continue,
                Held::Absent => "is not in the project folder",
                Held::Outside => "leaves the project folder and is not looked for",
            };
            rows.push((footprint.reference().to_owned(), format!("{} {reason}", model.filename)));
        }
    }
    rows.sort();
    rows.dedup();
    Ok(json!({ "check": "missing_3d", "rows": rows.into_iter().map(|(reference, reason)| json!({ "ref": reference, "reason": reason })).collect::<Vec<_>>() }))
}

#[cfg(test)]
mod tests {
    use super::{Held, held};

    #[test]
    fn a_model_path_that_leaves_the_project_is_not_followed() {
        let root = crate::test_ref::scratch("audit-held");
        let project = root.join("project");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(project.join("models")).unwrap();
        std::fs::write(project.join("models/a.step"), "x").unwrap();
        std::fs::write(root.join("secret.step"), "x").unwrap();
        assert_eq!(held(&project, "models/a.step"), Held::Present);
        assert_eq!(held(&project, "./models/b.step"), Held::Absent);
        let absolute = root.join("secret.step").to_string_lossy().into_owned();
        for outside in ["../secret.step", "models/../../secret.step", "../nothing.step", absolute.as_str()] {
            assert_eq!(held(&project, outside), Held::Outside, "{outside}");
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&root, project.join("out")).unwrap();
            assert_eq!(held(&project, "out/secret.step"), Held::Outside);
        }
        std::fs::remove_dir_all(&root).unwrap();
    }
}
