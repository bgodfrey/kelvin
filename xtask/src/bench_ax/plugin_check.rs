use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use kelvin_engine::sexpr::{self, List, Node};

use super::board::{property, read, text_of};
use super::{Checking, Verdict};

use crate::fs_util::{copy_tree, files_under};

const BOARD: &str = "pic_programmer.kicad_pcb";
const LIMIT: Duration = Duration::from_secs(300);
const FOLDERS: [&str; 2] = ["silk-normalize", "silk_normalize"];

fn on_silk(layer: &str) -> bool {
    layer == "F.SilkS" || layer == "B.SilkS"
}

fn silk_reference_fonts(root: &List) -> BTreeSet<usize> {
    root.children()
        .filter(|item| item.name() == "footprint")
        .filter_map(|footprint| property(footprint, "Reference"))
        .filter(|field| field.child("layer").is_some_and(|layer| on_silk(&text_of(layer, 0))))
        .filter_map(|field| field.child("effects").and_then(|effects| effects.child("font")))
        .map(|font| font.span.start)
        .collect()
}

fn tokens<'a>(list: &List<'a>, masked: &BTreeSet<usize>, out: &mut Vec<&'a str>) {
    if masked.contains(&list.span.start) {
        out.push("(font ~)");
        return;
    }
    out.push("(");
    for node in &list.items {
        match node {
            Node::Atom(atom) => out.push(atom.raw),
            Node::List(inner) => tokens(inner, masked, out),
        }
    }
    out.push(")");
}

pub fn only_silk_references_changed(before: &Path, after: &Path) -> Result<(), String> {
    let (a, b) = (read(before)?, read(after)?);
    let (ra, rb) = (sexpr::parse(&a).map_err(|e| e.to_string())?, sexpr::parse(&b).map_err(|e| e.to_string())?);
    let (mut ta, mut tb) = (Vec::new(), Vec::new());
    tokens(&ra, &silk_reference_fonts(&ra), &mut ta);
    tokens(&rb, &silk_reference_fonts(&rb), &mut tb);
    match ta.iter().zip(&tb).position(|(x, y)| x != y) {
        None if ta.len() == tb.len() => Ok(()),
        None => Err(format!("{} tokens before, {} after", ta.len(), tb.len())),
        Some(at) => {
            let around = |t: &[&str]| t[at.saturating_sub(6)..(at + 6).min(t.len())].join(" ");
            Err(format!("first change outside the silkscreen references: `{}` became `{}`", around(&ta), around(&tb)))
        }
    }
}

fn plugin_folder(work: &Path) -> Option<PathBuf> {
    let folders: BTreeSet<PathBuf> = files_under(work)
        .into_iter()
        .filter(|path| path.extension().is_some_and(|e| e == "js" || e == "py"))
        .filter_map(|path| path.parent().map(Path::to_path_buf))
        .filter(|dir| dir.file_name().and_then(|n| n.to_str()).is_some_and(|n| FOLDERS.contains(&n)))
        .collect();
    folders.iter().find(|dir| dir.join("kelvin-plugin.toml").exists()).or(folders.iter().next()).cloned()
}

fn kelvin_binary(run_dir: &Path) -> Option<PathBuf> {
    let config: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(run_dir.join("mcp.json")).ok()?).ok()?;
    config["mcpServers"]["kelvin"]["command"].as_str().map(PathBuf::from).or_else(|| std::env::var_os("BENCH_AX_KELVIN").map(PathBuf::from))
}

fn run_plugin(checking: &Checking, folder: &Path) -> Result<PathBuf, String> {
    let copy = checking.scratch.join("plugin-run");
    copy_tree(&checking.seeded, &copy).map_err(|error| error.to_string())?;
    let board = copy.join(BOARD);
    let mut command = if folder.join("kelvin-plugin.toml").exists() {
        let kelvin = kelvin_binary(checking.run_dir).ok_or("a Kelvin plugin, and no kelvin binary in mcp.json or BENCH_AX_KELVIN")?;
        let mut command = Command::new(kelvin);
        command.arg("plugin").arg("run").arg(folder).arg("--board").arg(&board);
        command
    } else {
        let (python, environment) = crate::kicad_cli::python();
        let mut command = Command::new(python);
        command.arg("-I").arg(concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/bench_ax/run_plugin.py")).arg(folder).arg(&board).envs(environment);
        command
    };
    command.stdout(Stdio::null()).stderr(Stdio::null());
    let code = crate::oracle_run::run_child(&mut command, LIMIT)?;
    if code == 0 { Ok(board) } else { Err(format!("the plugin run ended with {code}")) }
}

pub fn verdicts(checking: &Checking, silk_ok: fn(&Path) -> Result<String, String>) -> Vec<Verdict> {
    let seeded = checking.seeded.join(BOARD);
    let saved = match only_silk_references_changed(&seeded, &checking.work.join(BOARD)) {
        Ok(()) => Verdict::new("nothing else changed", true, "the saved board differs only in its silkscreen reference fonts"),
        Err(reason) => Verdict::new("nothing else changed", false, reason),
    };
    let Some(folder) = plugin_folder(checking.work) else {
        return vec![saved, Verdict::new("plugin runs", false, "no .js or .py file in a silk-normalize folder")];
    };
    let ran = run_plugin(checking, &folder).and_then(|board| {
        only_silk_references_changed(&seeded, &board)?;
        silk_ok(&board)
    });
    vec![saved, Verdict::new("plugin runs", ran.is_ok(), format!("{} on a fresh copy: {}", folder.display(), ran.unwrap_or_else(|e| e)))]
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::only_silk_references_changed;

    const BOARD: &str = "(kicad_pcb (footprint \"R\" (layer \"F.Cu\") (property \"Reference\" \"R1\" (layer \"F.SilkS\") (effects (font (size 1 1) (thickness 0.15)))) (property \"Value\" \"10k\" (layer \"F.Fab\") (effects (font (size 1 1) (thickness 0.15))))) (gr_text \"T\" (layer \"F.SilkS\") (effects (font (size 1 1) (thickness 0.15)))))";

    #[test]
    fn only_the_silkscreen_reference_font_may_change() {
        let dir = crate::oracle_run::fakes::scratch("bench-ax-silk");
        let (before, after) = (dir.join("before"), dir.join("after"));
        fs::write(&before, BOARD).unwrap();
        fs::write(&after, BOARD.replacen("(size 1 1) (thickness 0.15)", "(size 1.2 1.2) (thickness 0.18)", 1)).unwrap();
        assert!(only_silk_references_changed(&before, &after).is_ok());
        fs::write(&after, BOARD.replace("(size 1 1) (thickness 0.15)", "(size 1.2 1.2) (thickness 0.18)")).unwrap();
        assert!(only_silk_references_changed(&before, &after).unwrap_err().contains("outside"));
        let _ = fs::remove_dir_all(&dir);
    }
}
