use super::*;

fn board(pull_up: &str) -> String {
    let footprint = |reference: &str, value: &str, x: u32, pads: &str| {
        format!("(footprint \"L:{reference}\" (layer \"F.Cu\") (at {x} 10) (property \"Reference\" \"{reference}\" (at 0 0) (layer \"F.SilkS\")) (property \"Value\" \"{value}\" (at 0 0) (layer \"F.Fab\")) {pads})")
    };
    let pad = |number: u32, net: &str, x: u32| format!("(pad \"{number}\" smd rect (at {x} 0) (size 1 1) (layers \"F.Cu\") (net \"{net}\") (pinfunction \"P{number}\") (pintype \"passive\"))");
    format!(
        "(kicad_pcb (version 20260206) (generator \"pcbnew\") (generator_version \"10.0\") (general (thickness 1.6)) (paper \"A4\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user)) (setup) {} {})\n",
        footprint("U1", "LDO", 10, &(pad(1, "/EN", 0) + &pad(2, "GND", 2))),
        footprint("R1", pull_up, 20, &(pad(1, "/EN", 0) + &pad(2, "+3V3", 2))),
    )
}

fn pdf(text: &str) -> Vec<u8> {
    let content = format!("BT /F1 10 Tf 1 0 0 1 72 700 Tm ({text}) Tj ET\n");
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

fn open(dir: &std::path::Path) -> Engine {
    Engine::open(&dir.join("t.kicad_pcb")).unwrap()
}

#[test]
fn a_report_is_stored_beside_the_project_and_a_dismissed_finding_stays_dismissed_until_the_circuit_changes() {
    let dir = crate::test_ref::scratch("check-report");
    std::fs::write(dir.join("t.kicad_pcb"), board("10k")).unwrap();
    std::fs::create_dir_all(sheets::folder(&dir)).unwrap();
    std::fs::write(sheets::folder(&dir).join("ldo.pdf"), pdf("The EN pin must be pulled below 0.4 V to disable.")).unwrap();
    let engine = open(&dir);
    let asked = |quote: &str| Report { pins: vec!["U1.1".to_owned()], claim: "The regulator is always on.".to_owned(), why: "EN is pulled up.".to_owned(), fix: "Pull EN down.".to_owned(), datasheet: "ldo.pdf".to_owned(), page: Some(1), quote: quote.to_owned(), ..Report::default() };
    let first = report(&engine, asked("EN pin must be pulled below 0.4 V")).unwrap();
    assert!(first.proven, "{first:?}");
    let again = report(&engine, asked("words that are not in the sheet")).unwrap();
    assert_eq!((again.id, again.proven), (first.id, false), "the same pins are one finding");
    dismiss(&engine, first.id, "the enable pin is driven by the microcontroller").unwrap();
    let after = report(&engine, asked("EN pin must be pulled below 0.4 V")).unwrap();
    assert_eq!(after.dismissed_by_user.as_deref(), Some("the enable pin is driven by the microcontroller"));
    let held = findings(&engine).unwrap();
    assert_eq!(held.len(), 1);
    assert!(held[0].dismissed && !held[0].out_of_date);

    let other = Report { claim: "The enable pin has no series resistor.".to_owned(), ..asked("The EN pin must be pulled below") };
    let second = report(&engine, other).unwrap();
    assert!(second.id != first.id && second.dismissed_by_user.is_none(), "another problem on the same pin is shown: {second:?}");
    let held = findings(&engine).unwrap();
    assert_eq!(held.iter().map(|entry| entry.dismissed).collect::<Vec<_>>(), [true, false]);
    for (command, args) in [
        ("vcs.pin_remove", serde_json::json!({ "id": second.id })),
        ("vcs.pin_resolve", serde_json::json!({ "id": second.id, "resolved": true })),
        ("vcs.pin_remove", serde_json::json!({ "id": first.id })),
        ("vcs.pin_resolve", serde_json::json!({ "id": first.id, "resolved": false })),
    ] {
        let refused = crate::core::vcs_command(Some(&engine), command, &args).expect_err(command).to_string();
        assert!(refused.contains("only the user"), "{command}: {refused}");
    }
    assert_eq!(findings(&engine).unwrap(), held);

    std::fs::write(dir.join("t.kicad_pcb"), board("1k")).unwrap();
    let changed = open(&dir);
    assert!(findings(&changed).unwrap()[0].out_of_date);
    let back = report(&changed, asked("EN pin must be pulled below 0.4 V")).unwrap();
    assert_eq!(back.dismissed_by_user, None, "the circuit changed, so the finding comes back");
    assert!(!findings(&changed).unwrap()[0].dismissed);
}

#[test]
fn a_finding_filed_again_with_a_quote_that_checks_replaces_the_unproven_one() {
    let dir = crate::test_ref::scratch("check-refiled");
    std::fs::write(dir.join("t.kicad_pcb"), board("10k")).unwrap();
    std::fs::create_dir_all(sheets::folder(&dir)).unwrap();
    std::fs::write(sheets::folder(&dir).join("ldo.pdf"), pdf("The EN pin must be pulled below 0.4 V to disable.")).unwrap();
    let engine = open(&dir);
    let asked = |claim: &str, quote: &str| Report { pins: vec!["U1.1".to_owned()], claim: claim.to_owned(), why: "w".to_owned(), fix: "f".to_owned(), datasheet: "ldo.pdf".to_owned(), page: Some(1), quote: quote.to_owned(), ..Report::default() };
    let first = report(&engine, asked("The regulator is stuck on.", "EN pin")).unwrap();
    let second = report(&engine, asked("The regulator is always on.", "EN pin must be pulled below 0.4 V")).unwrap();
    assert_eq!((second.id, second.proven), (first.id, true));
    assert_eq!(findings(&engine).unwrap().len(), 1);
}

#[test]
fn the_check_names_what_it_could_not_read_of_a_kicad_11_board() {
    let dir = crate::test_ref::scratch("check-kicad11");
    let ellipse = "(gr_ellipse (center 10 10) (radius_x 2) (radius_y 1) (rotation_angle 0) (stroke (width 0.1) (type solid)) (fill no) (layer \"F.Cu\") (uuid \"22222222-2222-2222-2222-222222222222\")))";
    let newer = board("10k").replace("(version 20260206)", "(version 20261031)");
    std::fs::write(dir.join("t.kicad_pcb"), format!("{}{ellipse}", newer.trim_end().strip_suffix(')').unwrap())).unwrap();
    let engine = open(&dir);
    let missed = design_page(&engine, 0).unwrap().incomplete.expect("the ellipse is not read");
    assert!(missed.contains("This check is incomplete") && missed.contains("ellipses"), "{missed}");
}

#[test]
fn the_parts_list_is_read_in_pages_that_join_to_the_whole() {
    let dir = crate::test_ref::scratch("check-design");
    let many: String = (100..500).map(|number| format!("(footprint \"L:R\" (layer \"F.Cu\") (at {number} 40) (property \"Reference\" \"R{number}\" (at 0 0) (layer \"F.SilkS\")) (property \"Value\" \"10k\" (at 0 0) (layer \"F.Fab\")) (pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\") (net \"BIG\") (pinfunction \"GROUND\") (pintype \"passive\")))\n")).collect();
    let slashed = "(footprint \"L:J\" (layer \"F.Cu\") (at 90 40) (property \"Reference\" \"J1\" (at 0 0) (layer \"F.SilkS\")) (property \"Value\" \"Header\" (at 0 0) (layer \"F.Fab\")) (pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\") (net \"/SDA{slash}TX\")))";
    let large = board("10k").trim_end().strip_suffix(')').unwrap().to_owned() + &many + slashed + ")\n";
    std::fs::write(dir.join("t.kicad_pcb"), large).unwrap();
    let engine = open(&dir);
    let mut joined = String::new();
    let mut from = 0;
    let mut pages = 0;
    loop {
        let page = design_page(&engine, from).unwrap();
        assert!(page.text.len() < 5_200, "one page fits a script reply: {} bytes", page.text.len());
        joined.push_str(&page.text);
        pages += 1;
        let Some(next) = page.next_from else { break };
        from = next;
    }
    assert!(pages > 1);
    let lines: Vec<&str> = joined.lines().collect();
    assert_eq!(lines.iter().filter(|line| line.contains(" | 10k | ")).count(), 401);
    assert_eq!(&lines[1..3], ["J1 | Header | J |  | ", "R1 | 10k | R1 |  | "]);
    assert!(lines.contains(&"/EN: R1.1(P1,passive) U1.1(P1,passive)"), "{joined}");
    assert!(lines.contains(&"/SDA/TX: J1.1"), "a net is named as KiCad shows it: {joined}");
    let big: Vec<&str> = lines.iter().skip_while(|line| !line.starts_with("BIG: ")).take_while(|line| line.starts_with("BIG: ") || line.starts_with("  (continued) ")).flat_map(|line| line.split_whitespace()).filter(|word| word.ends_with(".1(GROUND,passive)")).collect();
    assert_eq!(big.len(), 400, "a net longer than a page is wrapped, never cut");
    assert!(design_page(&engine, 9999).is_err());
}

#[test]
fn a_part_marked_not_fitted_in_any_form_is_listed_as_not_fitted() {
    let dir = crate::test_ref::scratch("check-unfitted");
    let part = |reference: &str, value: &str, more: &str| format!("(footprint \"L:R\" (layer \"F.Cu\") (at 10 10) (property \"Reference\" \"{reference}\" (at 0 0) (layer \"F.SilkS\")) (property \"Value\" \"{value}\" (at 0 0) (layer \"F.Fab\")) {more})\n");
    let field = |name: &str, text: &str| format!("(property \"{name}\" \"{text}\" (at 0 0) (layer \"F.Fab\"))");
    let parts = [
        part("R1", "DNP", ""),
        part("R2", "10k (DNF)", ""),
        part("R3", "10k", &field("Assembly", "Do not populate")),
        part("R4", "10k", &field("DNP", "yes")),
        part("R5", "10k", "(attr smd dnp)"),
        part("R6", "10k", &field("DNP", "no")),
        part("R7", "DNPQ100", &field("Description", "resistor")),
    ]
    .concat();
    std::fs::write(dir.join("t.kicad_pcb"), board("10k").trim_end().strip_suffix(')').unwrap().to_owned() + &parts + ")\n").unwrap();
    let engine = open(&dir);
    let circuit = Circuit::of(&engine).unwrap();
    let unfitted: Vec<&str> = circuit.parts.values().filter(|part| part.dnp).map(|part| part.reference.as_str()).collect();
    assert_eq!(unfitted, ["R1", "R2", "R3", "R4", "R5"]);
    report(&engine, Report { parts: vec!["R2".to_owned(), "U1".to_owned()], claim: "c".to_owned(), why: "w".to_owned(), fix: "f".to_owned(), ..Report::default() }).unwrap();
    assert_eq!(findings(&engine).unwrap()[0].unfitted, ["R2"]);
}

#[test]
fn what_was_not_checked_is_kept_with_the_reading_and_replaced_by_the_next() {
    let dir = crate::test_ref::scratch("check-unchecked");
    std::fs::write(dir.join("t.kicad_pcb"), board("10k")).unwrap();
    let engine = open(&dir);
    let item = |parts: &[&str], why: &str| Unchecked { parts: parts.iter().map(|part| (*part).to_owned()).collect(), why: why.to_owned() };
    assert_eq!(unchecked(&engine).unwrap(), None);
    assert!(set_unchecked(&engine, vec![item(&["Q9"], "unknown")]).is_err(), "a part that is not in the design is refused");
    assert!(set_unchecked(&engine, vec![item(&["U1"], " ")]).is_err(), "a reason is required");
    assert_eq!(set_unchecked(&engine, vec![item(&["U1", "R1"], "no order number"), item(&["R1"], "no datasheet")]).unwrap(), 2);
    let asked = Report { parts: vec!["U1".to_owned()], claim: "c".to_owned(), why: "w".to_owned(), fix: "f".to_owned(), ..Report::default() };
    let finding = report(&engine, asked).unwrap();
    dismiss(&engine, finding.id, "intended").unwrap();
    assert_eq!(unchecked(&engine).unwrap().unwrap()[0].parts, ["R1", "U1"], "reports and dismissals keep the list");
    set_unchecked(&engine, Vec::new()).unwrap();
    assert_eq!(unchecked(&engine).unwrap(), Some(Vec::new()), "nothing left out is not the same as not said");
    forget_unchecked(&engine).unwrap();
    assert_eq!(unchecked(&engine).unwrap(), None);
    assert_eq!(findings(&engine).unwrap().len(), 1);
}

#[test]
fn only_a_finding_first_reported_in_this_run_and_not_dismissed_can_be_withdrawn() {
    let dir = crate::test_ref::scratch("check-withdraw");
    std::fs::write(dir.join("t.kicad_pcb"), board("10k")).unwrap();
    let mut engine = open(&dir);
    let asked = |claim: &str| Report { pins: vec!["U1.1".to_owned()], claim: claim.to_owned(), why: "w".to_owned(), fix: "f".to_owned(), ..Report::default() };
    engine.set_agent_run(Some(1));
    let earlier = report(&engine, asked("The regulator is always on.")).unwrap().id;
    engine.set_agent_run(Some(2));
    report(&engine, asked("The regulator is always on.")).unwrap();
    assert!(withdraw(&engine, earlier).is_err(), "a finding of an earlier run was withdrawn");
    let dismissed = report(&engine, asked("The enable pin has no series resistor.")).unwrap().id;
    dismiss(&engine, dismissed, "intended").unwrap();
    assert!(withdraw(&engine, dismissed).is_err(), "a finding the user dismissed was withdrawn");
    let wrong = report(&engine, asked("The capacitor is missing.")).unwrap().id;
    withdraw(&engine, wrong).unwrap();
    assert_eq!(findings(&engine).unwrap().iter().map(|entry| entry.id).collect::<Vec<_>>(), [earlier, dismissed]);
}
