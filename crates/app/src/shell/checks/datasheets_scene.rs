use std::path::PathBuf;

use kelvin_engine::datasheet_check::{self, Report, Unchecked, sheets};

use super::super::{State, View, open};
use crate::shell::agentbar::scenes::check_run;
use crate::shell::agentbar::store::Outcome;

const PAGE: &[&str] = &[
    "If the device is more than six inches from the input filter capacitors,",
    "an input bypass capacitor, 0.1 uF or greater, of any type is needed.",
    "The SHDN pin must be pulled below 0.3 V to turn the regulator off.",
];

fn pdf() -> Vec<u8> {
    let mut content = String::from("BT /F1 11 Tf\n");
    for (index, line) in PAGE.iter().enumerate() {
        content.push_str(&format!("1 0 0 1 72 {} Tm ({line}) Tj\n", 700 - 20 * index));
    }
    content.push_str("ET\n");
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>".to_owned(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".to_owned(),
        format!("<< /Length {} >>\nstream\n{content}endstream", content.len()),
    ];
    let mut out = String::from("%PDF-1.4\n");
    let mut offsets = Vec::new();
    for (index, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.push_str(&format!("{} 0 obj\n{body}\nendobj\n", index + 1));
    }
    let xref = out.len();
    out.push_str("xref\n0 6\n0000000000 65535 f \n");
    for offset in offsets {
        out.push_str(&format!("{offset:010} 00000 n \n"));
    }
    out.push_str(&format!("trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n"));
    out.into_bytes()
}

fn copy() -> Option<PathBuf> {
    let source = PathBuf::from(std::env::var_os("KELVIN_REF")?).join("kicad/demos/pic_programmer");
    let copy = std::env::temp_dir().join(format!("kelvin-scene-datasheets-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&copy);
    std::fs::create_dir_all(sheets::folder(&copy)).ok()?;
    for entry in std::fs::read_dir(&source).ok()?.flatten().filter(|entry| entry.path().is_file()) {
        std::fs::copy(entry.path(), copy.join(entry.file_name())).ok()?;
    }
    std::fs::write(sheets::folder(&copy).join("lm340.pdf"), pdf()).ok()?;
    open::project_file(&copy).ok()
}

fn found(s: &State, which: usize) {
    let Some(engine) = s.engine.as_ref() else { return };
    let report = |pin: &str, claim: &str, why: &str, fix: &str, quote: &str| Report {
        pins: vec![pin.to_owned()],
        claim: claim.to_owned(),
        why: why.to_owned(),
        fix: fix.to_owned(),
        datasheet: "lm340.pdf".to_owned(),
        page: Some(1),
        quote: quote.to_owned(),
        ..Report::default()
    };
    let all = [
        report("U3.1", "The 7805 regulator has no small capacitor close to its input.", "Without it the regulator can oscillate when the big capacitor is far away.", "Add a 100 nF capacitor between U3 pin 1 and ground.", "an input bypass capacitor, 0.1 uF or greater, of any type is needed"),
        report("U4.4", "The shutdown pin of the boost converter floats.", "A floating pin can switch the converter off at random.", "Tie U4 pin 4 to a defined level.", "The SHDN pin must be pulled below 0.3 V to turn the regulator off"),
        report("U5.4", "The programming voltage reaches the PIC without a series resistor.", "A short on the socket would then damage the switch.", "Add a resistor between Q2 and U5 pin 4.", "a series resistor is required on the programming pin"),
    ];
    for report in all.into_iter().take(which) {
        if let Err(error) = datasheet_check::report(engine, report) {
            eprintln!("kelvin: scene set-up checks-datasheets: {error}");
        }
    }
}

fn skipped(s: &State, any: bool) {
    let Some(engine) = s.engine.as_ref() else { return };
    let item = |parts: &[&str], why: &str| Unchecked { parts: parts.iter().map(|part| (*part).to_owned()).collect(), why: why.to_owned() };
    let items = if any {
        vec![item(&["J1", "P1", "P2", "P3"], "The pinout depends on the cable or board plugged in."), item(&["Q1", "Q2", "Q3"], "No order number says which maker's transistor this is.")]
    } else {
        Vec::new()
    };
    if let Err(error) = datasheet_check::set_unchecked(engine, items) {
        eprintln!("kelvin: scene set-up checks-datasheets: {error}");
    }
}

fn age(s: &State) {
    let Some(engine) = s.engine.as_ref() else { return };
    let path = datasheet_check::sidecar(engine);
    if let Ok(text) = std::fs::read_to_string(&path) {
        let aged = text.replacen("\"circuit\": \"", "\"circuit\": \"0", 1);
        if let Err(error) = std::fs::write(&path, aged) {
            eprintln!("kelvin: scene set-up checks-datasheets-stale: {error}");
        }
    }
}

pub(in crate::shell) fn scene(s: &mut State, name: &str) {
    let Some(opened) = copy().and_then(|file| open::open(&file, s.look(), None).ok()) else {
        eprintln!("kelvin: scene set-up checks-datasheets-{name}: KELVIN_REF holds no demo pic_programmer");
        return;
    };
    s.install(opened);
    s.set_view(View::Board);
    let reply = "I could not check the connector pinouts: they depend on the cable.";
    let (connected, outcome) = match name {
        "no-agent" => (false, None),
        "ready" => (true, None),
        "running" => (true, Some((Outcome::Running, ""))),
        _ => (true, Some((Outcome::Answered, reply))),
    };
    check_run(s, connected, outcome);
    match name {
        "running" => found(s, 1),
        "findings" | "schematic" | "unproven" | "stale" | "listed" => found(s, 3),
        _ => {}
    }
    match name {
        "listed" | "nothing" | "not-checked" => skipped(s, true),
        "all-checked" => skipped(s, false),
        _ => {}
    }
    if name == "stale" {
        age(s);
    }
    s.ui.checks_open = true;
    super::datasheets::show(s);
    if name == "not-checked" {
        super::datasheets::unfold(s);
    }
    let wanted = match name {
        "findings" | "schematic" | "stale" => Some(0),
        "unproven" => Some(2),
        _ => None,
    };
    if name == "schematic" {
        s.set_view(View::Schematic);
    }
    if let Some(index) = wanted {
        super::datasheets::choose(s, index);
    }
}
