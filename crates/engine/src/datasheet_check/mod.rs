pub mod circuit;
mod finding;
pub mod sheets;
#[cfg(test)]
mod tests;

use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap};
use std::fmt;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::core::{Engine, VcsProject};
use crate::geom::V2;
use crate::kicad11::incomplete_check;
use crate::kiid::Kiid;
use crate::parts::datasheet::text::Page;
use crate::sch::screen::SchItem;
use crate::vcs::review::{NewPin, Pin, Review, ReviewError};

use circuit::natural;

pub use circuit::Circuit;
pub use finding::{Finding, Report};

pub const AUTHOR: &str = "Datasheet check";
const PAGE_BYTES: usize = 5_000;
const CONTINUED: &str = "  (continued) ";
const PCB_IU_PER_MM: f64 = 1_000_000.0;
const SCH_IU_PER_MM: f64 = 10_000.0;

pub const PROMPT: &str = "Check this design against the datasheets of its chips before the boards are ordered. Use the do tool.
1. Read the design: return kelvin.check.design(); read on with {from: next_from} until there is none.
2. See what is already known: return kelvin.check.findings(). Do not report again what is listed there, least of all a dismissed finding.
A maker's or shop's order number in any field (MPN, LCSC, JLC, Digi-Key, Mouser) decides what a part is; a generic name of a symbol or value does not, and a part without such a number is one you could not check.
3. Get datasheets: kelvin.check.datasheets() lists what is stored; kelvin.check.datasheets({urls: [...]}) downloads the maker's PDFs, at most 8 at a time, once the user has allowed it. If a part has no link that works and you can search the web, search for the maker's PDF by its part number. Read them with kelvin.datasheet({file, find: [...]}) and kelvin.datasheet({file, page}).
4. For each chip, regulator, transistor, oscillator, connector and LED: is each pin on the right net, by the pin numbers of the datasheet for that part number and package? Is each supply voltage right, and do feedback, enable and threshold resistors give the intended values? Are the pull-ups, pull-downs, resistors and capacitors the chip needs present, fitted and sensible? Do signals between chips go the right way at the right voltage?
5. Follow every serial link from end to end, by pin number and direction on both sides, not by net name: TX to RX, RTS to CTS, MOSI, MISO, clock and data, the two lines of a pair, and the order of the bits.
6. A part is not fitted when the DNP column, its value or any field says so (DNP, DNF, do not populate). Do not rely on it in the circuit. A finding about such a part says in its claim that it is not fitted.
7. Report each mistake as soon as you find it: kelvin.check.report({parts, pins, claim, why, fix, datasheet, page, quote, confidence}), confidence a whole number from 0 to 100. claim is one plain sentence a beginner understands. quote is copied exactly from that page. Report only what you would defend: a false alarm costs more trust than a missed mistake. If a finding of yours turns out wrong, take it back: kelvin.check.withdraw({id}). No layout or style advice.
8. When you are done, call once: kelvin.check.unchecked({items: [{parts, why}]}), naming every part you could not check, or could check only in part, with one short plain reason. Give {items: []} if nothing was left out.
Change nothing in the design. End with one short sentence on what you could not check.";

#[derive(Debug)]
pub enum CheckError {
    NoDesign,
    Netlist(String),
    Unknown(String),
    NotAllowed(Vec<String>),
    Url(String, String),
    Io(PathBuf, String),
    Linked(PathBuf),
    Review(ReviewError),
}

impl fmt::Display for CheckError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CheckError::NoDesign => f.write_str("the project has neither a schematic nor a board"),
            CheckError::Netlist(why) => write!(f, "the schematic nets could not be read: {why}"),
            CheckError::Unknown(why) => f.write_str(why),
            CheckError::NotAllowed(sites) => write!(f, "the user has not allowed datasheet downloads for this project; the sites asked are {}", sites.join(", ")),
            CheckError::Url(url, why) => write!(f, "{url} was not downloaded: {why}"),
            CheckError::Io(path, why) => write!(f, "{}: {why}", path.display()),
            CheckError::Linked(path) => write!(f, "{} is a link to another place, so Kelvin leaves it alone. Put a real folder or file there.", path.display()),
            CheckError::Review(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for CheckError {}

impl From<ReviewError> for CheckError {
    fn from(error: ReviewError) -> CheckError {
        CheckError::Review(error)
    }
}

pub fn sidecar(engine: &Engine) -> PathBuf {
    let project = VcsProject::of(engine);
    Review::sidecar(&project.dir, &project.name)
}

#[derive(Debug, Clone, Serialize)]
pub struct DesignPage {
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_from: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub incomplete: Option<String>,
}

pub fn incomplete(engine: &Engine) -> Option<String> {
    let design = engine.design();
    let mut unseen = design.schematic.as_ref().map(|schematic| schematic.kicad11_unseen()).unwrap_or_default();
    if let Some((_, board)) = design.board.as_ref() {
        unseen.extend(board.unread().iter().cloned());
    }
    incomplete_check(&unseen)
}

fn wrapped(line: &str) -> Vec<String> {
    let mut pieces = Vec::new();
    let mut rest = line;
    while let Some((limit, _)) = rest.char_indices().nth(PAGE_BYTES) {
        let at = rest[..limit].rfind(' ').filter(|&at| at > 0).unwrap_or(limit);
        pieces.push(format!("{}{}", if pieces.is_empty() { "" } else { CONTINUED }, &rest[..at]));
        rest = rest[at..].trim_start();
    }
    pieces.push(format!("{}{rest}", if pieces.is_empty() { "" } else { CONTINUED }));
    pieces
}

pub fn design_page(engine: &Engine, from: usize) -> Result<DesignPage, CheckError> {
    let text = Circuit::of(engine)?.text();
    let lines: Vec<String> = text.lines().flat_map(wrapped).collect();
    if from >= lines.len() && from > 0 {
        return Err(CheckError::Unknown(format!("`from` {from} is past the end; the design has {} lines", lines.len())));
    }
    let mut page = String::new();
    let mut next = from;
    while next < lines.len() {
        if !page.is_empty() && page.len() + lines[next].len() > PAGE_BYTES {
            break;
        }
        page.push_str(&lines[next]);
        page.push('\n');
        next += 1;
    }
    Ok(DesignPage { text: page, next_from: (next < lines.len()).then_some(next), incomplete: incomplete(engine) })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Unchecked {
    pub parts: Vec<String>,
    pub why: String,
}

pub fn set_unchecked(engine: &Engine, mut items: Vec<Unchecked>) -> Result<usize, CheckError> {
    let circuit = Circuit::of(engine)?;
    let mut named = BTreeSet::new();
    for item in &mut items {
        item.why = item.why.trim().to_owned();
        item.parts = item.parts.iter().map(|part| part.trim().to_owned()).collect();
        item.parts.sort_by(|a, b| natural(a, b));
        item.parts.dedup();
        if item.why.is_empty() || item.parts.is_empty() {
            return Err(CheckError::Unknown("each item needs at least one part and a reason in `why`".to_owned()));
        }
        if let Some(part) = item.parts.iter().find(|part| !circuit.parts.contains_key(*part)) {
            return Err(CheckError::Unknown(format!("there is no part {part:?} in the design")));
        }
        named.extend(item.parts.iter().cloned());
    }
    Review::update(&sidecar(engine), |review| {
        review.unchecked = Some(items);
        Ok(())
    })?;
    Ok(named.len())
}

pub fn unchecked(engine: &Engine) -> Result<Option<Vec<Unchecked>>, CheckError> {
    Ok(Review::load(&sidecar(engine))?.unchecked)
}

pub fn forget_unchecked(engine: &Engine) -> Result<(), CheckError> {
    if unchecked(engine)?.is_none() {
        return Ok(());
    }
    Review::update(&sidecar(engine), |review| {
        review.unchecked = None;
        Ok(())
    })
    .map_err(CheckError::from)
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Listed {
    pub id: u32,
    pub dismissed: bool,
    pub out_of_date: bool,
    pub unfitted: Vec<String>,
    #[serde(flatten)]
    pub finding: Finding,
}

pub fn findings(engine: &Engine) -> Result<Vec<Listed>, CheckError> {
    let pins = Review::load(&sidecar(engine))?.pins;
    if pins.iter().all(|pin| pin.finding.is_none()) {
        return Ok(Vec::new());
    }
    let circuit = Circuit::of(engine)?;
    Ok(listed(&pins, &circuit))
}

pub fn listed(pins: &[Pin], circuit: &Circuit) -> Vec<Listed> {
    pins.iter().filter_map(|pin| pin.finding.as_deref().map(|finding| Listed { id: pin.id, dismissed: pin.resolved, out_of_date: finding.stale(circuit), unfitted: finding.parts.iter().filter(|reference| circuit.parts.get(*reference).is_some_and(|part| part.dnp)).cloned().collect(), finding: finding.clone() })).collect()
}

#[derive(Debug, Clone, Serialize)]
pub struct Reported {
    pub id: u32,
    pub proven: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub not_proven_because: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dismissed_by_user: Option<String>,
}

fn prove(engine: &Engine, finding: &mut Finding, read: &HashMap<PathBuf, Vec<Page>>) {
    let project = engine.design().dir.clone();
    if finding.datasheet.is_empty() {
        finding.unproven = Some("no datasheet was given".to_owned());
        return;
    }
    let name = finding.datasheet.trim_start_matches(".kelvin/datasheets/").to_owned();
    let Some(path) = sheets::locate(&project, &name) else {
        finding.unproven = Some(format!("the datasheet file {name} is not in the project"));
        return;
    };
    let pages = read.get(&path).map_or_else(|| sheets::read(&path).map(|(pages, _)| Cow::Owned(pages)), |pages| Ok(Cow::Borrowed(pages)));
    match pages {
        Ok(pages) => finding.unproven = finding::unproven(&pages, finding.page, &finding.quote),
        Err(error) => finding.unproven = Some(format!("the datasheet cannot be read: {error}")),
    }
    finding.url = sheets::stored(&project).into_iter().find(|sheet| sheet.file == name).map(|sheet| sheet.url).unwrap_or_default();
    finding.datasheet = name;
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Places {
    pub board: Option<(V2, Kiid)>,
    pub sheet: Option<(usize, V2, Kiid)>,
}

pub fn places(engine: &Engine, finding: &Finding) -> Places {
    let first_pin = finding.pins.first().and_then(|label| label.split_once('.'));
    let found: Vec<Places> = finding.parts.iter().map(|reference| part_places(engine, reference, first_pin.filter(|(part, _)| part == reference).map(|(_, number)| number))).collect();
    Places { board: found.iter().find_map(|places| places.board), sheet: found.iter().find_map(|places| places.sheet) }
}

pub fn part_places(engine: &Engine, reference: &str, pin: Option<&str>) -> Places {
    let design = engine.design();
    let board = design.board.as_ref().and_then(|(_, board)| {
        let footprint = board.footprints.iter().find(|footprint| footprint.reference() == reference)?;
        let pad = pin.and_then(|number| footprint.pads.iter().find(|pad| pad.number == number));
        Some((pad.map_or(footprint.pos, |pad| pad.pos), footprint.uuid))
    });
    let sheet = design.schematic.as_ref().and_then(|schematic| {
        schematic.hierarchy.iter().enumerate().find_map(|(index, path)| {
            schematic.screens[path.screen].screen.items.iter().find_map(|item| match item {
                SchItem::Symbol(symbol) if symbol.instance(&path.path).is_some_and(|instance| instance.reference == reference) => Some((index, symbol.position, symbol.uuid)),
                _ => None,
            })
        })
    });
    Places { board, sheet }
}

fn spot(engine: &Engine, finding: &Finding) -> (String, V2, f64) {
    let design = engine.design();
    let relative = |path: &std::path::Path| path.strip_prefix(&design.dir).unwrap_or(path).to_string_lossy().replace('\\', "/");
    let places = places(engine, finding);
    if let (Some((at, _)), Some((path, _))) = (places.board, design.board.as_ref()) {
        return (relative(path), at, PCB_IU_PER_MM);
    }
    if let (Some((index, at, _)), Some(schematic)) = (places.sheet, design.schematic.as_ref()) {
        return (relative(&schematic.screens[schematic.hierarchy[index].screen].file), at, SCH_IU_PER_MM);
    }
    (String::new(), V2::ZERO, PCB_IU_PER_MM)
}

pub fn report(engine: &Engine, report: Report) -> Result<Reported, CheckError> {
    report_reading(engine, report, &HashMap::new())
}

pub fn report_reading(engine: &Engine, report: Report, read: &HashMap<PathBuf, Vec<Page>>) -> Result<Reported, CheckError> {
    let circuit = Circuit::of(engine)?;
    let mut finding = report.checked(&circuit)?;
    prove(engine, &mut finding, read);
    let (file, at, per_mm) = spot(engine, &finding);
    let note = format!("{AUTHOR}: {}", finding.claim);
    let (x_mm, y_mm) = (f64::from(at.x) / per_mm, f64::from(at.y) / per_mm);
    let mut added = None;
    let reply = |id: u32, finding: &Finding, dismissed: Option<String>| Reported { id, proven: finding.unproven.is_none(), not_proven_because: finding.unproven.clone(), dismissed_by_user: dismissed };
    Review::update(&sidecar(engine), |review| {
        let matching = |wanted: &dyn Fn(&Pin, &Finding) -> bool| review.pins.iter().position(|pin| pin.finding.as_deref().is_some_and(|held| wanted(pin, held)));
        let replaces = |held: &Finding| held.stale(&circuit) || held.unproven.is_some() && finding.unproven.is_none();
        let held = matching(&|_, held| held.same_problem(&finding)).or_else(|| matching(&|pin, held| !pin.resolved && held.key() == finding.key() && replaces(held)));
        if let Some(pin) = held.map(|at| &mut review.pins[at]) {
            let previous = pin.finding.as_deref().expect("found by its finding");
            if pin.resolved && !previous.stale(&circuit) {
                let reason = previous.reason.clone().unwrap_or_default();
                return Ok(reply(pin.id, &finding, Some(reason)));
            }
            pin.resolved = false;
            pin.note = note.clone();
            pin.finding = Some(Box::new(finding.clone()));
            return Ok(reply(pin.id, &finding, None));
        }
        let id = review.add(NewPin { file: file.clone(), x_mm, y_mm, author: AUTHOR.to_owned(), note: note.clone() })?;
        if let Some(pin) = review.pins.iter_mut().find(|pin| pin.id == id) {
            pin.finding = Some(Box::new(finding.clone()));
        }
        added = Some(id);
        Ok(reply(id, &finding, None))
    })
    .inspect(|_| remember(engine, added))
    .map_err(CheckError::from)
}

fn reported(engine: &Engine) -> std::sync::MutexGuard<'_, (Option<u64>, std::collections::BTreeSet<u32>)> {
    let mut reported = engine.check_reported.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if reported.0 != engine.agent_run() {
        *reported = (engine.agent_run(), Default::default());
    }
    reported
}

fn remember(engine: &Engine, added: Option<u32>) {
    reported(engine).1.extend(added);
}

pub fn withdraw(engine: &Engine, id: u32) -> Result<(), CheckError> {
    if !reported(engine).1.contains(&id) {
        return Err(CheckError::Unknown(format!("finding {id} was not first reported in this run, so it stays; the user can dismiss it")));
    }
    let dismissed = Review::update(&sidecar(engine), |review| {
        let dismissed = review.pins.iter().any(|pin| pin.id == id && pin.resolved);
        if !dismissed {
            review.remove(id)?;
        }
        Ok(dismissed)
    })?;
    if dismissed {
        return Err(CheckError::Unknown(format!("the user dismissed finding {id}, so it stays")));
    }
    reported(engine).1.remove(&id);
    Ok(())
}

pub fn dismiss(engine: &Engine, id: u32, reason: &str) -> Result<(), CheckError> {
    let reason = reason.trim().to_owned();
    if reason.is_empty() {
        return Err(CheckError::Unknown("give the reason for dismissing the finding".to_owned()));
    }
    Review::update(&sidecar(engine), |review| {
        review.resolve(id, true)?;
        if let Some(finding) = review.pins.iter_mut().find(|pin| pin.id == id).and_then(|pin| pin.finding.as_mut()) {
            finding.reason = Some(reason);
        }
        Ok(())
    })
    .map_err(CheckError::from)
}
