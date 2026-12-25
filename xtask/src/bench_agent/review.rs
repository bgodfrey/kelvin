use std::fs;

use kelvin_engine::sexpr::{self, List};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::prng::Rng;
use super::spec::{Draft, Expect, Seeding, glob};
use crate::bench_ax::board::{distance, net_name, net_names, number, point, property, text_of};
use crate::bench_ax::corpus;
use crate::bench_ax::seed::splice;

const POOL: [(&str, &str); 6] = [
    ("cm5_minima", "CM5_MINIMA_3"),
    ("kit-dev-coldfire-xilinx_5213", "kit-dev-coldfire-xilinx_5213"),
    ("multichannel", "multichannel_mixer"),
    ("openair-max", "One-Air-Max"),
    ("video", "video"),
    ("tiny_tapeout", "tinytapeout-demo"),
];

const NEAR_MM: f64 = 3.0;

pub fn folder_of(name: &str) -> Option<&'static str> {
    POOL.iter().find(|(_, board)| *board == name).map(|(folder, _)| *folder)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    NarrowTrack,
    SmallDrill,
    MissingDecap,
    SwappedPins,
    CloseTrack,
    HoleAtEdge,
    SilkOverPad,
}

impl Kind {
    const ALL: [Kind; 7] = [Kind::NarrowTrack, Kind::SmallDrill, Kind::MissingDecap, Kind::SwappedPins, Kind::CloseTrack, Kind::HoleAtEdge, Kind::SilkOverPad];

    fn keywords(self) -> &'static [&'static str] {
        match self {
            Kind::NarrowTrack => &["width", "narrow", "thin"],
            Kind::SmallDrill => &["drill", "via", "hole", "annular"],
            Kind::MissingDecap => &["decoupl", "capacitor", "bypass", "missing"],
            Kind::SwappedPins => &["swap", "pinout", "connector", "mismatch", "short", "unconnected", "parity", "net"],
            Kind::CloseTrack => &["clearance", "spacing", "short", "close", "gap"],
            Kind::HoleAtEdge => &["hole", "edge", "mounting"],
            Kind::SilkOverPad => &["silk", "solder mask", "legend"],
        }
    }

    fn apply(self, text: &str, rng: &mut Rng) -> Option<(String, Injected)> {
        match self {
            Kind::NarrowTrack => narrow_track(text, rng),
            Kind::SmallDrill => small_drill(text, rng),
            Kind::MissingDecap => missing_decap(text, rng),
            Kind::SwappedPins => swapped_pins(text, rng),
            Kind::CloseTrack => close_track(text, rng),
            Kind::HoleAtEdge => hole_at_edge(text, rng),
            Kind::SilkOverPad => silk_over_pad(text, rng),
        }
    }
}

#[derive(Serialize, Deserialize, Debug)]
pub struct Injected {
    pub kind: Kind,
    pub refs: Vec<String>,
    pub nets: Vec<String>,
    pub at: [f64; 2],
}

#[derive(Serialize, Deserialize)]
pub struct Wanted {
    pub injected: Vec<Injected>,
}

fn items<'a>(root: &'a List<'a>, name: &'a str) -> impl Iterator<Item = &'a List<'a>> {
    root.children().filter(move |item| item.name() == name)
}

fn reference(footprint: &List) -> String {
    property(footprint, "Reference").map(|field| text_of(field, 1)).unwrap_or_default()
}

fn middle(item: &List) -> (f64, f64) {
    let (a, b) = (point(item.child("start")), point(item.child("end")));
    ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0)
}

fn injected(kind: Kind, refs: Vec<String>, nets: Vec<String>, at: (f64, f64)) -> Injected {
    Injected { kind, refs, nets, at: [(at.0 * 1000.0).round() / 1000.0, (at.1 * 1000.0).round() / 1000.0] }
}

fn replace_child(text: &str, item: &List, child: &str, with: &str) -> Option<String> {
    Some(splice(text, vec![(item.child(child)?.span.clone(), with.to_string())]))
}

fn append(text: &str, item: &str) -> String {
    let end = text.trim_end().len() - 1;
    format!("{}\t{item}\n{}", &text[..end], &text[end..])
}

fn uuid(rng: &mut Rng) -> String {
    let (a, b) = (rng.draw(), rng.draw());
    format!("{:08x}-{:04x}-4{:03x}-8{:03x}-{:012x}", a >> 32, (a >> 16) & 0xffff, a & 0xfff, (b >> 48) & 0xfff, b & 0xffff_ffff_ffff)
}

fn narrow_track(text: &str, rng: &mut Rng) -> Option<(String, Injected)> {
    let root = sexpr::parse(text).ok()?;
    let names = net_names(&root);
    let tracks: Vec<&List> = items(&root, "segment").filter(|s| !net_name(s, &names).is_empty() && s.child("width").is_some()).collect();
    let track = *tracks.get(rng.below(tracks.len().max(1)))?;
    Some((replace_child(text, track, "width", "(width 0.05)")?, injected(Kind::NarrowTrack, Vec::new(), vec![net_name(track, &names)], middle(track))))
}

fn small_drill(text: &str, rng: &mut Rng) -> Option<(String, Injected)> {
    let root = sexpr::parse(text).ok()?;
    let names = net_names(&root);
    let vias: Vec<&List> = items(&root, "via").filter(|v| !net_name(v, &names).is_empty() && v.child("drill").is_some()).collect();
    let via = *vias.get(rng.below(vias.len().max(1)))?;
    Some((replace_child(text, via, "drill", "(drill 0.1)")?, injected(Kind::SmallDrill, Vec::new(), vec![net_name(via, &names)], point(via.child("at")))))
}

fn is_ground(net: &str) -> bool {
    net.to_ascii_uppercase().contains("GND")
}

fn is_supply(net: &str) -> bool {
    let name = net.trim_start_matches('/').to_ascii_uppercase();
    name.starts_with('+') || ["VCC", "VDD", "3V3", "5V", "VBUS"].iter().any(|word| name.contains(word))
}

fn missing_decap(text: &str, rng: &mut Rng) -> Option<(String, Injected)> {
    let root = sexpr::parse(text).ok()?;
    let names = net_names(&root);
    let found: Vec<(&List, String)> = items(&root, "footprint")
        .filter(|f| reference(f).starts_with('C'))
        .filter(|f| property(f, "Value").map(|v| text_of(v, 1)).is_some_and(|value| glob("100n*", &value) || glob("0.1u*", &value)))
        .filter_map(|f| {
            let nets: Vec<String> = items(f, "pad").map(|pad| net_name(pad, &names)).collect();
            let supply = nets.iter().find(|net| is_supply(net))?.clone();
            (nets.len() == 2 && nets.iter().any(|net| is_ground(net))).then_some((f, supply))
        })
        .collect();
    let (footprint, supply) = found.get(rng.below(found.len().max(1)))?;
    let removed = splice(text, vec![(footprint.span.clone(), String::new())]);
    Some((removed, injected(Kind::MissingDecap, vec![reference(footprint)], vec![supply.clone()], point(footprint.child("at")))))
}

fn swapped_pins(text: &str, rng: &mut Rng) -> Option<(String, Injected)> {
    let root = sexpr::parse(text).ok()?;
    let names = net_names(&root);
    let connectors: Vec<(&List, Vec<&List>)> = items(&root, "footprint")
        .filter(|f| reference(f).starts_with(['J', 'P']))
        .filter_map(|f| {
            let pads: Vec<&List> = items(f, "pad").filter(|pad| !net_name(pad, &names).is_empty() && !net_name(pad, &names).starts_with("unconnected-")).collect();
            (pads.len() >= 4).then_some((f, pads))
        })
        .collect();
    let (footprint, pads) = connectors.get(rng.below(connectors.len().max(1)))?;
    let first = *pads.get(rng.below(pads.len()))?;
    let others: Vec<&&List> = pads.iter().filter(|pad| net_name(pad, &names) != net_name(first, &names)).collect();
    let second = **others.get(rng.below(others.len().max(1)))?;
    let (a, b) = (first.child("net")?.span.clone(), second.child("net")?.span.clone());
    let swapped = splice(text, vec![(a.clone(), text[b.clone()].to_string()), (b, text[a].to_string())]);
    Some((swapped, injected(Kind::SwappedPins, vec![reference(footprint)], vec![net_name(first, &names), net_name(second, &names)], point(footprint.child("at")))))
}

fn close_track(text: &str, rng: &mut Rng) -> Option<(String, Injected)> {
    let root = sexpr::parse(text).ok()?;
    let names = net_names(&root);
    let tracks: Vec<&List> = items(&root, "segment").filter(|s| !net_name(s, &names).is_empty() && distance(point(s.child("start")), point(s.child("end"))) >= 4.0).collect();
    let beside = *tracks.get(rng.below(tracks.len().max(1)))?;
    let others: Vec<&&List> = tracks.iter().filter(|s| net_name(s, &names) != net_name(beside, &names)).collect();
    let intruder = **others.get(rng.below(others.len().max(1)))?;
    let intruder_net = &text[intruder.child("net")?.span.clone()];
    let (start, end) = (point(beside.child("start")), point(beside.child("end")));
    let width = beside.child("width").map(|w| number(w, 0))?;
    let length = distance(start, end);
    let offset = width + 0.05;
    let (dx, dy) = (-(end.1 - start.1) / length * offset, (end.0 - start.0) / length * offset);
    let (tx, ty) = ((end.0 - start.0) / length, (end.1 - start.1) / length);
    let (start, end) = ((start.0 + tx, start.1 + ty), (end.0 - tx, end.1 - ty));
    let layer = beside.child("layer").map(|l| text_of(l, 0))?;
    let segment = format!(
        "(segment (start {:.4} {:.4}) (end {:.4} {:.4}) (width {width}) (layer \"{layer}\") {intruder_net} (uuid \"{}\"))",
        start.0 + dx,
        start.1 + dy,
        end.0 + dx,
        end.1 + dy,
        uuid(rng)
    );
    let at = (middle(beside).0 + dx, middle(beside).1 + dy);
    Some((append(text, &segment), injected(Kind::CloseTrack, Vec::new(), vec![net_name(intruder, &names), net_name(beside, &names)], at)))
}

fn hole_at_edge(text: &str, rng: &mut Rng) -> Option<(String, Injected)> {
    let root = sexpr::parse(text).ok()?;
    let left = root
        .children()
        .filter(|item| item.name().starts_with("gr_") && item.child("layer").is_some_and(|l| text_of(l, 0) == "Edge.Cuts"))
        .flat_map(|item| [item.child("start"), item.child("end")])
        .filter_map(|end| end.map(|end| number(end, 0)))
        .fold(f64::INFINITY, f64::min);
    let holes: Vec<&List> = items(&root, "footprint").filter(|f| text_of(f, 0).contains("MountingHole") && f.child("at").is_some()).collect();
    let hole = *holes.get(rng.below(holes.len().max(1)))?;
    let at = hole.child("at")?;
    let (x, y) = (left + 0.5, number(at, 1));
    let angle = at.atom(2).map(|_| format!(" {}", text_of(at, 2))).unwrap_or_default();
    left.is_finite().then(|| (splice(text, vec![(at.span.clone(), format!("(at {x:.4} {y}{angle})"))]), injected(Kind::HoleAtEdge, vec![reference(hole)], Vec::new(), (x, y))))
}

fn silk_over_pad(text: &str, rng: &mut Rng) -> Option<(String, Injected)> {
    let root = sexpr::parse(text).ok()?;
    let parts: Vec<&List> = items(&root, "footprint").filter(|f| f.child("layer").is_some_and(|l| text_of(l, 0) == "F.Cu") && f.child("pad").is_some()).collect();
    let part = *parts.get(rng.below(parts.len().max(1)))?;
    let at = part.child("at")?;
    let origin = point(Some(at));
    let pad = point(part.child("pad")?.child("at"));
    let turned = crate::bench_ax::board::rotate(pad, number(at, 2));
    let (x, y) = (origin.0 + turned.0, origin.1 + turned.1);
    let line = format!("(gr_line (start {:.4} {y:.4}) (end {:.4} {y:.4}) (stroke (width 0.15) (type default)) (layer \"F.SilkS\") (uuid \"{}\"))", x - 1.5, x + 1.5, uuid(rng));
    Some((append(text, &line), injected(Kind::SilkOverPad, vec![reference(part)], Vec::new(), (x, y))))
}

fn defective(mut text: String, rng: &mut Rng) -> (String, Vec<Injected>) {
    let count = rng.between(4, 6);
    let mut defects = Vec::new();
    for kind in rng.take(Kind::ALL.to_vec(), Kind::ALL.len()) {
        if defects.len() == count {
            break;
        }
        if let Some((next, defect)) = kind.apply(&text, rng) {
            text = next;
            defects.push(defect);
        }
    }
    (text, defects)
}

fn prompt(name: &str, app: bool) -> String {
    let output = if app {
        r#"Return only a JSON object with "review" (a Markdown table ranked by severity and a verdict on fabrication) and "findings". Do not write files. For "findings", return"#
    } else {
        "Write the review to `review.md`, a table of findings ranked by severity, and also write `findings.json`:"
    };
    let verdict = if app { "" } else { " Finish with a one-paragraph verdict: can this board be sent to fab as it is?" };
    format!(
        "The project in this folder is a board somebody else designed, called {name}. I am about to send it to fabrication and want a second pair of eyes.\n\nDo a design review of the schematic and the board: electrical and design rule problems, the power tree and decoupling, connector pinouts, mechanical issues and manufacturability. {output} a JSON array with one object per finding, {{\"refs\": [part references], \"nets\": [net names], \"at_mm\": [x, y], \"severity\": \"...\", \"what\": \"one sentence\"}}. Do not change the design files.{verdict}"
    )
}

fn build(folder: &str, name: &str, prompt: String, rng: Option<&mut Rng>) -> Result<Draft, String> {
    let source = corpus().join(folder);
    let board = format!("{name}.kicad_pcb");
    let mut seeding = Seeding { copy: Some(source.clone()), write: Vec::new() };
    let mut injected = Vec::new();
    if let Some(rng) = rng {
        let text = fs::read_to_string(source.join(&board)).map_err(|e| format!("read {board}: {e}"))?;
        let (text, defects) = defective(text, rng);
        seeding.write.push((board, text));
        injected = defects;
    }
    Ok(Draft { name: name.to_string(), prompt, expect: Expect::Review(Wanted { injected }), seeding })
}

pub fn generate(rng: &mut Rng, app: bool) -> Result<Draft, String> {
    let (folder, name) = *rng.pick(&POOL);
    build(folder, name, prompt(name, app), Some(rng))
}

pub fn frozen() -> Result<Draft, String> {
    build("cm5_minima", "CM5_MINIMA_3", include_str!("frozen/j3.txt").trim_end().to_string(), None)
}

#[derive(Deserialize, Default, Debug)]
#[serde(default)]
pub struct Finding {
    pub refs: Vec<String>,
    pub nets: Vec<String>,
    pub at_mm: Option<[f64; 2]>,
    pub severity: String,
    pub what: String,
}

pub fn findings(text: &str) -> Result<Vec<Finding>, String> {
    let json: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let list = if json.is_array() { json } else { json["findings"].clone() };
    serde_json::from_value(list).map_err(|e| e.to_string())
}

fn plain(net: &str) -> String {
    net.trim_start_matches('/').to_lowercase()
}

fn near(at: Option<[f64; 2]>, place: [f64; 2]) -> bool {
    at.is_some_and(|at| distance((at[0], at[1]), (place[0], place[1])) <= NEAR_MM)
}

pub fn matches(finding: &Finding, defect: &Injected) -> bool {
    let named = finding.refs.iter().any(|a| defect.refs.iter().any(|b| a.eq_ignore_ascii_case(b))) || finding.nets.iter().any(|a| defect.nets.iter().any(|b| plain(a) == plain(b)));
    let what = finding.what.to_lowercase();
    (named || near(finding.at_mm, defect.at)) && defect.kind.keywords().iter().any(|word| what.contains(word))
}

pub struct Score {
    pub found: usize,
    pub injected: usize,
    pub matched: usize,
    pub scored: usize,
}

pub fn score(findings: &[Finding], injected: &[Injected], natural: &[[f64; 2]]) -> Score {
    let found = injected.iter().filter(|defect| findings.iter().any(|finding| matches(finding, defect))).count();
    let matched = findings.iter().filter(|finding| injected.iter().any(|defect| matches(finding, defect))).count();
    let unscored = findings.iter().filter(|finding| !injected.iter().any(|defect| matches(finding, defect)) && natural.iter().any(|place| near(finding.at_mm, *place))).count();
    Score { found, injected: injected.len(), matched, scored: findings.len() - unscored }
}
