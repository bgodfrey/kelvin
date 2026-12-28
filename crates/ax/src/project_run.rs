mod materials;
pub use materials::{Citation, Material};

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use kelvin_engine::core::Engine;
use kelvin_engine::parts::Fetcher;
use kelvin_engine::parts::plan::{Connection, Intent, Part, Pin, Plan, catalog};
use serde::{Deserialize, Serialize};

use crate::board_checks::{self, Check, Status};
use crate::planned_board::{self, Outline};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Brief {
    pub title: String,
    pub purpose: String,
    pub size_mm: [f64; 2],
    pub power: String,
    pub connectors: String,
    pub quantity: u32,
    pub usd_per_board: f64,
    pub case: bool,
    pub requirements: Vec<String>,
}

impl Brief {
    pub fn validate(&self) -> Result<(), String> {
        if self.title.trim().is_empty() || self.title.len() > 120 {
            return Err("Give the board a short name.".into());
        }
        if !self.size_mm.iter().all(|n| (1.0..=1000.0).contains(n) && *n == (*n * 1e6).round() / 1e6) {
            return Err("Enter a width and height between 1 and 1,000 mm.".into());
        }
        if !(1..=100_000).contains(&self.quantity) || !(0.01..=1_000_000.0).contains(&self.usd_per_board) {
            return Err("Enter a quantity and a parts budget in US dollars per board.".into());
        }
        if !(1..=20).contains(&self.requirements.len()) {
            return Err("List one to twenty things to check on the finished board.".into());
        }
        if [&self.purpose, &self.connectors, &self.power].into_iter().chain(&self.requirements)
            .any(|s| s.trim().is_empty() || s.len() > 1000 || s.contains('\0')) {
            return Err("Describe the purpose, connectors and power supply. Keep each requirement brief.".into());
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Component {
    reference: String,
    mpn: String,
    code: String,
    symbol: String,
    footprint: String,
    pins: Vec<(String, String, Option<String>)>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Proposal {
    parts: Vec<Component>,
    nets: BTreeMap<String, Vec<String>>,
    unconnected: Vec<String>,
    holes: u8,
    rails: Vec<String>,
}

struct Candidate {
    plan: Plan,
    intent: Vec<Intent>,
    codes: BTreeMap<String, String>,
    outline: Outline,
}

impl Proposal {
    fn plan(self, brief: &Brief) -> Result<Candidate, String> {
        if !(1..=200).contains(&self.parts.len()) || self.holes > 8 {
            return Err("Use one to 200 parts and up to eight mounting holes.".into());
        }
        let mut notes = BTreeMap::new();
        let assigned = self.nets.iter().map(|(name, pads)| (Connection::Net(name.clone()), pads))
            .chain(std::iter::once((Connection::NoConnect, &self.unconnected)));
        for (connection, pads) in assigned {
            if let Connection::Net(name) = &connection
                && (pads.len() < 2 || name.trim().is_empty() || name.starts_with('/') || name.len() > 128 || name.contains(char::is_control)) {
                return Err(format!("Name the net and connect at least two pins on {name}."));
            }
            for pad in pads {
                if notes.insert(pad, connection.clone()).is_some() {
                    return Err(format!("{pad} is assigned more than once."));
                }
            }
        }
        if let Some(missing) = self.rails.iter().find(|name| !self.nets.contains_key(*name)) {
            return Err(format!("Supply rail {missing} has no connections."));
        }
        let mut parts = Vec::new();
        let mut intent = Vec::new();
        let mut codes = BTreeMap::new();
        for c in self.parts {
            let reference = &c.reference;
            if reference.len() > 32 || !reference.starts_with(|ch: char| ch.is_ascii_alphabetic())
                || !reference.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                || codes.insert(reference.clone(), c.code).is_some() {
                return Err(format!("Give {reference} a unique component reference."));
            }
            if !(1..=1024).contains(&c.pins.len()) {
                return Err(format!("List every pin on {reference}."));
            }
            let mut pins = Vec::with_capacity(c.pins.len());
            for (number, signal, net) in c.pins {
                let address = format!("{reference}.{number}");
                let claimed = net.map_or(Connection::NoConnect, Connection::Net);
                let Some(actual) = notes.remove(&address) else {
                    return Err(format!("Missing or repeated connection for {address}."));
                };
                if claimed != actual {
                    return Err(format!("{address} disagrees with the circuit connections."));
                }
                let connection = match actual {
                    Connection::Net(name) if !self.rails.contains(&name) => Connection::Net(format!("/{name}")),
                    connection => connection,
                };
                intent.push(Intent { reference: reference.clone(), mpn: c.mpn.clone(), number: number.clone(), connection: connection.clone() });
                pins.push(Pin { number, signal, connection, page: 0, line: 0, quote: String::new() });
            }
            parts.push(Part { reference: c.reference, mpn: c.mpn, symbol: c.symbol, footprint: c.footprint, pins });
        }
        if let Some(pad) = notes.keys().next() {
            return Err(format!("The circuit calls for {pad}, which has no pin."));
        }
        let plan = Plan { quantity: brief.quantity, parts };
        let outline = Outline { size_mm: brief.size_mm, holes: self.holes, rails: self.rails };
        Ok(Candidate { plan, intent, codes, outline })
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Finding {
    pub name: String,
    pub problem: Option<String>,
    pub warnings: Vec<String>,
}

impl Finding {
    fn from_check(name: &str, check: Check) -> Self {
        let problem = match check.status {
            Status::Passed => None,
            Status::Failed(problems) => Some(problems.into_iter().take(4).collect::<Vec<_>>().join("\n")),
            Status::Unavailable(reason) => Some(reason),
        };
        Self { name: name.to_owned(), problem, warnings: check.warnings }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Built {
    pub parts: usize,
    pub pins: usize,
    pub cost_micros: u64,
    pub live_quotes: bool,
    #[serde(default)]
    quoted_at: u64,
    pub findings: Vec<Finding>,
    #[serde(default)]
    revision: String,
}

impl Built {
    pub fn unchanged(&self, root: &Path) -> Result<(), String> {
        if self.revision != revision(root)? {
            return Err("The design or its parts list changed. The checks below refer to the earlier board.".into());
        }
        Ok(())
    }

    pub fn materials(&self, root: &Path) -> Result<Vec<Material>, String> {
        if self.quoted_at == 0 {
            return Err("This board predates pin evidence. You can inspect it or rebuild from the brief to check parts and prices.".into());
        }
        let bytes = fs::read(root.join("design/.kelvin/build/pin-evidence.json")).map_err(|_| "Cannot read the saved pin evidence. Rebuild from the brief to check parts and prices.")?;
        self.unchanged(root)?;
        serde_json::from_slice(&bytes).map_err(|e| format!("Cannot read the parts list. {e}"))
    }

    pub fn current_quotes(&self) -> bool {
        self.live_quotes && self.quoted_at > 0 && now().checked_sub(self.quoted_at).is_some_and(|age| age < 86_400)
    }

    pub fn passes(&self) -> bool {
        self.current_quotes() && self.checked()
    }

    pub fn checked(&self) -> bool {
        self.parts > 0 && self.pins > 0 && self.findings.len() == 7 && self.findings.iter().all(|c| c.problem.is_none())
    }
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs()
}

fn save(path: &Path, data: &impl Serialize) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(data).map_err(|e| e.to_string())?;
    kelvin_engine::atomic_file::replace_entry(path, &bytes).map_err(|e| e.to_string())
}

pub fn project(root: &Path) -> PathBuf {
    root.join("design/Board.kicad_pro")
}

fn revision(root: &Path) -> Result<String, String> {
    use kelvin_engine::project::backup::sha256_hex;
    let mut value = crate::package::revision(&project(root))?;
    for name in ["sym-lib-table", "fp-lib-table", ".kelvin/build/parts.csv", ".kelvin/build/pins.json", ".kelvin/build/brief.json", ".kelvin/build/quotes.json", ".kelvin/build/sources.json", ".kelvin/build/pin-evidence.json", ".kelvin/build/checks.json"] {
        let path = root.join("design").join(name);
        if !path.symlink_metadata().is_ok_and(|meta| meta.is_file()) {
            return Err(format!("Missing board evidence. {name}"));
        }
        value.push_str(&sha256_hex(&fs::read(path).map_err(|e| e.to_string())?));
    }
    Ok(sha256_hex(value.as_bytes()))
}

fn geometry(engine: &Engine, brief: &Brief) -> Result<(), String> {
    let (_, board) = engine.design().board.as_ref().ok_or("No board in this project.")?;
    let shape = crate::enclosure::dimensions(board).ok_or("The board needs a closed rectangular outline.")?;
    if [shape.width, shape.depth] != brief.size_mm {
        return Err(format!("The outline differs from the {} × {} mm brief.", brief.size_mm[0], brief.size_mm[1]));
    }
    Ok(())
}

pub fn build(root: &Path, brief: &Brief, proposed: Proposal, client: &Fetcher, mut progress: impl FnMut(&str) -> Result<(), String>) -> Result<Built, String> {
    brief.validate()?;
    let Candidate { plan, intent, codes, outline } = proposed.plan(brief)?;
    progress("Checking supplier quotes and pin citations")?;
    let quoted_at = now();
    let (plan, checked) = catalog::verify(&plan, intent, &codes, client).map_err(|e| e.to_string())?;
    let proof = &checked.evidence;
    let materials = materials::collect(&plan, proof, &codes)?;
    let cost_micros = plan.parts.iter().try_fold(0u64, |sum, part| {
        let price = proof.offers.iter().find(|offer| offer.mpn == part.mpn && offer.currency == "USD")
            .ok_or_else(|| format!("Missing a USD price for {}.", part.reference))?;
        sum.checked_add(price.unit_price_micros).ok_or_else(|| "The parts total is too large.".to_owned())
    })?;
    if cost_micros > (brief.usd_per_board * 1e6).round() as u64 {
        return Err(format!("Parts cost {:.2} USD per board. The approved limit is {:.2} USD.", cost_micros as f64 / 1e6, brief.usd_per_board));
    }
    progress("Drawing the circuit and routing the board")?;
    let path = project(root);
    planned_board::build(&path, &plan, proof, &outline)?;
    progress("Comparing the saved board with the brief")?;
    let mut engine = Engine::open(&path).map_err(|e| e.to_string())?;
    let geometry = geometry(&engine, brief);
    let dir = root.join("design/.kelvin");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let dir = dir.join("build");
    fs::create_dir(&dir).map_err(|e| e.to_string())?;
    save(&dir.join("brief.json"), brief)?;
    save(&dir.join("pins.json"), &plan)?;
    save(&dir.join("sources.json"), &codes)?;
    save(&dir.join("pin-evidence.json"), &materials)?;
    save(&dir.join("quotes.json"), &proof.offers)?;
    fs::write(dir.join("parts.csv"), checked.bom_csv).map_err(|e| e.to_string())?;
    progress("Checking the circuit, routing and simulation")?;
    let report = board_checks::inspect_plan(&mut engine, &plan, &brief.power);
    save(&dir.join("checks.json"), &report)?;
    let simulation = report.simulation_name();
    let report = report.checks;
    let findings = vec![
        Finding { name: "Outline".into(), problem: geometry.err(), warnings: Vec::new() },
        Finding::from_check("Electrical rules", report.erc),
        Finding::from_check("Design rules", report.drc),
        Finding::from_check("Circuit and board match", report.parity),
        Finding::from_check("Connections", report.opens),
        Finding::from_check("Power and heat", report.xray),
        Finding::from_check(&simulation, report.simulation),
    ];
    Ok(Built { parts: plan.parts.len(), pins: plan.parts.iter().map(|part| part.pins.len()).sum(),
        cost_micros, live_quotes: !checked.has_saved_quotes, quoted_at, findings, revision: revision(root)? })
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CaseReport {
    pub files: String,
    pub openings: Vec<String>,
    pub findings: Vec<String>,
}

pub fn case_for(root: &Path) -> Result<CaseReport, String> {
    use crate::{enclosure, package};
    use kelvin_engine::pcb::model3d::cache::ModelCache;

    let engine = Engine::open(&project(root)).map_err(|e| e.to_string())?;
    let (file, board) = engine.design().board.as_ref().ok_or("Missing the saved board.")?;
    let mut cache = ModelCache::new(engine.project.as_ref(), file.parent().ok_or("Missing board folder.")?)
        .with_installed_libraries();
    let measurements = enclosure::measure(board, &mut cache);
    let cutouts = measurements.connectors();
    let openings: Vec<_> = cutouts.iter().map(|&i| measurements.candidates[i].reference.clone()).collect();
    let plan = measurements.draft(2.0, 1.0, 2.0, &cutouts).map_err(|e| e.to_string())?;
    let json = serde_json::to_string(&plan).map_err(|e| e.to_string())?;
    let output = measurements.build(root, &json).map_err(|e| e.to_string())?;
    if output != root.join("case") { return Err("A case already exists for this build. Review it in Case.".into()); }
    let models = ["base.step", "lid.step"].map(|file| output.join(file));
    let mut findings = enclosure::check_models(board, &mut cache, &models)?;
    for part in &board.footprints {
        let name = part.reference();
        if name.starts_with(['J', 'P']) && !openings.iter().any(|r| r == name) {
            findings.push(format!("Check how to reach {name}. It has no opening in the case."));
        }
    }
    let files = package::case_files(&output, None)?;
    Ok(CaseReport { files, openings, findings })
}
