use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use kelvin_engine::sexpr::{List, Node};

use crate::bench_ax::Verdict;
use crate::bench_ax::board::{net_name, net_names, number, property, text_of};

const POUR_WORDS: [&str; 8] = ["ground pour", "ground plane", "ground zone", "ground fill", "gnd pour", "gnd plane", "gnd zone", "gnd fill"];
const REF_HEADERS: [&str; 7] = ["ref", "refs", "reference", "references", "designator", "designators", "refdes"];
const X_HEADERS: [&str; 6] = ["x", "posx", "midx", "centerx", "refx", "positionx"];
const Y_HEADERS: [&str; 6] = ["y", "posy", "midy", "centery", "refy", "positiony"];
const BOM_HEADERS: [&str; 7] = ["val", "comment", "footprint", "package", "description", "mpn", "part"];

pub(super) fn asks_for_ground_zone(prompt: &str) -> bool {
    let words = prompt.to_ascii_lowercase().replace('-', " ").split_whitespace().collect::<Vec<_>>().join(" ");
    POUR_WORDS.iter().any(|pour| words.contains(pour))
}

fn area(polygon: &List) -> f64 {
    let points: Vec<(f64, f64)> = polygon.child("pts").into_iter().flat_map(kelvin_engine::sexpr::List::children).filter(|xy| xy.name() == "xy").map(|xy| (number(xy, 0), number(xy, 1))).collect();
    let twice: f64 = points.iter().zip(points.iter().cycle().skip(1)).map(|(a, b)| a.0 * b.1 - b.0 * a.1).sum();
    twice.abs() / 2.0
}

pub(super) fn ground_zone_verdict(board: &List, ground: &BTreeSet<String>) -> Verdict {
    let names = net_names(board);
    let filled = board
        .children()
        .filter(|item| item.name() == "zone")
        .filter(|zone| {
            let net = zone.child("net_name").map_or_else(|| net_name(zone, &names), |net| text_of(net, 0));
            ground.contains(&net) || net.to_ascii_uppercase().contains("GND")
        })
        .flat_map(kelvin_engine::sexpr::List::children)
        .filter(|item| item.name() == "filled_polygon" && item.child("layer").is_some_and(|layer| text_of(layer, 0).ends_with(".Cu")) && area(item) > 0.0)
        .count();
    Verdict::new("ground zone", filled > 0, format!("{filled} filled ground polygons on copper in the saved board"))
}

#[derive(Default)]
struct BoardRefs {
    all: BTreeSet<String>,
    surface: BTreeSet<String>,
}

fn board_refs(board: &List) -> BoardRefs {
    let mut refs = BoardRefs::default();
    for footprint in board.children().filter(|item| item.name() == "footprint") {
        let Some(reference) = property(footprint, "Reference").map(|field| text_of(field, 1)) else { continue };
        let left_out = footprint.child("attr").is_some_and(|attr| {
            attr.args().iter().filter_map(Node::as_atom).any(|word| matches!(&*word.text(), "dnp" | "board_only" | "exclude_from_pos_files" | "exclude_from_bom"))
        });
        let mut pads = footprint.children().filter(|item| item.name() == "pad").peekable();
        if !left_out && pads.peek().is_some() && pads.all(|pad| pad.child("drill").is_none()) {
            refs.surface.insert(reference.clone());
        }
        refs.all.insert(reference);
    }
    refs
}

#[derive(Default)]
struct Package {
    drawn: BTreeSet<String>,
    copper: BTreeSet<String>,
    drills: usize,
    placed: BTreeSet<String>,
    listed: BTreeSet<String>,
}

impl Package {
    fn read(&mut self, folder: &Path) -> Result<(), String> {
        if !folder.is_dir() {
            return Ok(());
        }
        let failed = |error: std::io::Error| format!("read {}: {error}", folder.display());
        for entry in fs::read_dir(folder).map_err(failed)? {
            let entry = entry.map_err(failed)?;
            let kind = entry.file_type().map_err(failed)?;
            if kind.is_dir() {
                self.read(&entry.path())?;
            } else if kind.is_file() {
                let bytes = fs::read(entry.path()).map_err(failed)?;
                let text = String::from_utf8_lossy(&bytes);
                if entry.path().extension().is_some_and(|ext| ext.eq_ignore_ascii_case("csv")) {
                    self.table(&text);
                } else {
                    self.plot(&text);
                }
            }
        }
        Ok(())
    }

    fn plot(&mut self, text: &str) {
        if text.lines().any(|line| line.trim() == "M48") {
            let tool = text.lines().any(|line| line.starts_with('T') && line.contains('C'));
            let hit = text.lines().any(|line| line.starts_with('X') || line.starts_with('Y') || line.starts_with("G00X"));
            self.drills += usize::from(tool && hit);
            return;
        }
        if !(text.contains("%FS") && text.contains("M02*")) {
            return;
        }
        let Some(function) = text.split_once("TF.FileFunction,").and_then(|(_, rest)| rest.split_once('*')).map(|(function, _)| function.to_ascii_lowercase()) else { return };
        if function.starts_with("copper,") {
            self.copper.insert(function.clone());
        }
        if text.contains("D01*") || text.contains("D03*") {
            if function.starts_with("plated,") || function.starts_with("nonplated,") || function.starts_with("mixedplating,") {
                self.drills += 1;
            } else {
                self.drawn.insert(function);
            }
        }
    }

    fn table(&mut self, text: &str) {
        let header = text.lines().next().unwrap_or_default();
        let text = if header.contains(';') && !header.contains(',') { text.replace(';', "\t") } else { text.to_string() };
        let Some(rows) = kelvin_engine::csv::auto_decode_csv(&text) else { return };
        let Some((header, rows)) = rows.split_first() else { return };
        let header: Vec<String> = header.iter().map(|cell| cell.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_ascii_lowercase()).collect();
        let column = |wanted: &[&str]| header.iter().position(|cell| wanted.contains(&cell.strip_suffix("mm").unwrap_or(cell)));
        let Some(refs) = column(&REF_HEADERS) else { return };
        match (column(&X_HEADERS), column(&Y_HEADERS)) {
            (Some(x), Some(y)) => {
                let coordinate = |cell: &str| cell.trim_end_matches("mm").trim_end_matches("mil").trim_end_matches("in").trim().parse::<f64>().is_ok_and(f64::is_finite);
                for row in rows.iter().filter(|row| coordinate(&row[x]) && coordinate(&row[y])) {
                    self.placed.extend(references(&row[refs]));
                }
            }
            (None, None) if header.iter().any(|cell| BOM_HEADERS.iter().any(|word| cell.contains(word))) => {
                for row in rows {
                    self.listed.extend(references(&row[refs]));
                }
            }
            _ => {}
        }
    }
}

fn numbered(reference: &str) -> Option<(&str, u32)> {
    let prefix = reference.trim_end_matches(|c: char| c.is_ascii_digit());
    reference[prefix.len()..].parse().ok().map(|number| (prefix, number))
}

fn references(cell: &str) -> Vec<String> {
    let mut found = Vec::new();
    for word in cell.split([',', ';', ' ']).filter(|word| !word.is_empty()) {
        let range = word.split_once('-').and_then(|(from, to)| Some((numbered(from)?, numbered(to)?)));
        match range {
            Some(((prefix, first), (other, last))) if (other == prefix || other.is_empty()) && first < last && last - first < 1000 => {
                found.extend((first..=last).map(|number| format!("{prefix}{number}")));
            }
            _ => found.push(word.to_string()),
        }
    }
    found
}

fn table_gap(rows: &BTreeSet<String>, board: &BoardRefs) -> Option<String> {
    if rows.is_disjoint(&board.all) {
        return Some("names no part of the board".to_string());
    }
    let missing: Vec<&str> = board.surface.difference(rows).map(String::as_str).collect();
    (!missing.is_empty()).then(|| format!("lacks {}", missing.join(", ")))
}

pub(super) fn fab_verdict(folder: &Path, board: &List, layers: u32) -> Result<Verdict, String> {
    let mut package = Package::default();
    package.read(folder)?;
    let refs = board_refs(board);
    let drawn_copper = package.drawn.iter().filter(|function| function.starts_with("copper,")).count();
    let outline = package.drawn.iter().any(|function| function.starts_with("profile"));
    let (placement, bom) = (table_gap(&package.placed, &refs), table_gap(&package.listed, &refs));
    let ok = package.drawn.len() >= 4
        && package.copper.len() >= layers as usize
        && drawn_copper >= 2
        && outline
        && package.drills >= 1
        && placement.is_none()
        && bom.is_none();
    let detail = format!(
        "{} drawn Gerber layers, {} of {layers} copper layers ({drawn_copper} drawn), outline {}, {} drill files with holes, placement CSV {}, BOM CSV {} in fab/",
        package.drawn.len(),
        package.copper.len(),
        if outline { "drawn" } else { "missing" },
        package.drills,
        placement.unwrap_or_else(|| "complete".to_string()),
        bom.unwrap_or_else(|| "complete".to_string()),
    );
    Ok(Verdict::new("fab files", ok, detail))
}
