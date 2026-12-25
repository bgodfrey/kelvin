use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;

use kelvin_engine::font::strings::unescape_string;
use kelvin_engine::font::{Angle, HAlign, Metrics, TextAttributes, TextItem, VAlign};
use kelvin_engine::geom::V2;

pub fn run(args: &[&str]) -> ExitCode {
    let wanted = |name: &str| args.first().is_none_or(|filter| filter.contains(name));
    let mut passed = true;
    if wanted("stroke") {
        passed &= stroke_board();
    }
    if wanted("schematic") {
        passed &= stroke_schematic();
    }
    if wanted("outline") {
        passed &= outline_board();
    }
    if passed { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

const CELL_NM: i64 = 100_000_000;

#[derive(Clone)]
struct Case {
    text: &'static str,
    size: (f64, f64),
    thickness: f64,
    halign: &'static str,
    valign: &'static str,
    angle: f64,
    mirror: bool,
    italic: bool,
    bold: bool,
    spacing: f64,
    face: &'static str,
}

impl Default for Case {
    fn default() -> Case {
        Case { text: "Hello", size: (1.0, 1.0), thickness: 0.15, halign: "center", valign: "center", angle: 0.0, mirror: false, italic: false, bold: false, spacing: 1.0, face: "" }
    }
}

const MULTILINE: &str = "Line one\nSecond line\n\nFourth";

fn cases() -> Vec<Case> {
    let base = Case::default();
    let mut cases = vec![
        Case { text: "AB", halign: "left", valign: "bottom", ..base },
        Case { text: "The quick brown fox jumps over the lazy dog 0123456789", ..base },
        Case { text: "!\"#$%&'()*+,-./:;<=>?@[\\]^_`{|}~", ..base },
        Case { text: "gjpqy Typical descenders", valign: "top", halign: "left", ..base },
        Case { text: "R1", size: (1.5, 1.5), thickness: 0.3, ..base },
        Case { text: "Wide and short", size: (2.0, 0.8), thickness: 0.1, ..base },
        Case { text: "Tall", size: (0.7, 2.54), thickness: 0.0, ..base },
        Case { text: "Auto thickness", size: (1.27, 1.27), thickness: 0.0, ..base },
        Case { text: "Bold auto", size: (1.27, 1.27), thickness: 0.0, bold: true, ..base },
        Case { text: "Bold fixed", bold: true, ..base },
        Case { text: "Italic text", italic: true, ..base },
        Case { text: "Bold italic", italic: true, bold: true, thickness: 0.0, ..base },
        Case { text: "Mirrored", mirror: true, ..base },
        Case { text: "Mirrored left", mirror: true, halign: "left", ..base },
        Case { text: "Mirrored right", mirror: true, halign: "right", ..base },
        Case { text: "~{RESET} bar", ..base },
        Case { text: "a~{b}c~{de}f", halign: "left", ..base },
        Case { text: "x^{2} + y_{n} = z", ..base },
        Case { text: "H_{2}O and E=mc^{2}", halign: "right", ..base },
        Case { text: "~{A_{1}} ^{up~{bar}} _{dn^{x}}", ..base },
        Case { text: "Unclosed ~{bar and ^{sup", ..base },
        Case { text: "Empty ~{} markup _{} here", ..base },
        Case { text: "http://kicad.org link", ..base },
        Case { text: "Esc {dblquote}quoted{dblquote} {slash} {brace}x", ..base },
        Case { text: "Tab\tseparated\tcolumns", halign: "left", ..base },
        Case { text: "Mixed  double  spaces", ..base },
        Case { text: "\u{b5}\u{3a9}\u{b0}\u{b1}\u{c4}\u{d6}\u{dc}\u{df} \u{e9}\u{e0}\u{e7} \u{2211}\u{2192}\u{221e}", ..base },
        Case { text: "\u{41f}\u{440}\u{438}\u{432}\u{435}\u{442} \u{3b1}\u{3b2}\u{3b3} \u{65e5}\u{672c}\u{8a9e}", ..base },
        Case { text: "Beyond table \u{ffee} \u{fffd}", ..base },
        Case { text: MULTILINE, ..base },
        Case { text: MULTILINE, halign: "left", valign: "top", ..base },
        Case { text: MULTILINE, halign: "right", valign: "bottom", spacing: 1.5, ..base },
        Case { text: MULTILINE, halign: "center", valign: "top", spacing: 0.8, italic: true, ..base },
        Case { text: "Two\nlines ~{bar}", mirror: true, ..base },
        Case { text: "Line~{ a\nb }bar", ..base },
    ];
    for halign in ["left", "center", "right"] {
        for valign in ["top", "center", "bottom"] {
            cases.push(Case { text: "Just Gy", halign, valign, size: (1.2, 1.2), ..base });
        }
    }
    for angle in [90.0, 180.0, 270.0, 45.0, 17.5, 33.3, 359.5, 450.0, -90.0, -30.0] {
        cases.push(Case { text: "Rotated gy", angle, halign: "left", valign: "bottom", ..base });
        cases.push(Case { text: "Rot mirror\ntwo", angle, mirror: true, halign: "right", valign: "top", ..base });
    }
    cases.push(Case { text: "Rot italic ~{x}^{2}", angle: 30.0, italic: true, ..base });
    cases.push(Case { text: MULTILINE, angle: 60.0, halign: "right", valign: "center", spacing: 1.3, ..base });
    cases
}

fn sexpr_string(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

const BOARD_HEAD: &str = r#"(kicad_pcb
	(version 20260206)
	(generator "pcbnew")
	(generator_version "10.0")
	(general
		(thickness 1.6)
		(legacy_teardrops no)
	)
	(paper "A3")
	(layers
		(0 "F.Cu" signal)
		(2 "B.Cu" signal)
		(5 "F.SilkS" user "F.Silkscreen")
		(7 "B.SilkS" user "B.Silkscreen")
		(25 "Edge.Cuts" user)
	)
	(setup
		(pad_to_mask_clearance 0)
	)
	(net 0 "")
"#;

fn scaled(mm: f64, scale: f64) -> i32 {
    (mm * 1e6 * scale).round() as i32
}

fn cell_center_nm(index: usize) -> (i32, i32) {
    let (column, row) = ((index % 5) as i32, (index / 5) as i32);
    (50_000_000 + 100_000_000 * column, 50_000_000 + 100_000_000 * row)
}

fn board_for(cases: &[Case]) -> String {
    let mut board = String::from(BOARD_HEAD);
    for (index, case) in cases.iter().enumerate() {
        let (x, y) = cell_center_nm(index);
        let mut justify_items = Vec::new();
        if case.halign != "center" {
            justify_items.push(case.halign);
        }
        if case.valign != "center" {
            justify_items.push(case.valign);
        }
        if case.mirror {
            justify_items.push("mirror");
        }
        let justify = if justify_items.is_empty() { String::new() } else { format!("(justify {})", justify_items.join(" ")) };
        let face = if case.face.is_empty() { String::new() } else { format!("(face {})", sexpr_string(case.face)) };
        board.push_str(&format!(
            "\t(gr_text {} (at {} {} {}) (layer \"F.SilkS\") (uuid \"00000000-0000-0000-0000-{:012}\") (effects (font {face} (size {} {}) (thickness {}){}{}{}) {justify}))\n",
            sexpr_string(case.text),
            f64::from(x) / 1e6,
            f64::from(y) / 1e6,
            case.angle,
            index,
            case.size.1,
            case.size.0,
            case.thickness,
            if case.bold { " (bold yes)" } else { "" },
            if case.italic { " (italic yes)" } else { "" },
            if case.spacing != 1.0 { format!(" (line_spacing {})", case.spacing) } else { String::new() },
        ));
    }
    board.push_str(")\n");
    board
}

type Segment = ((i64, i64), (i64, i64));

fn parse_gerber(gerber: &str) -> Vec<Segment> {
    let mut segments = Vec::new();
    let (mut x, mut y) = (0_i64, 0_i64);
    let mut position = (0_i64, 0_i64);
    for line in gerber.lines() {
        let Some(body) = line.strip_suffix("D01*").map(|b| (b, true)).or_else(|| line.strip_suffix("D02*").map(|b| (b, false))) else {
            continue;
        };
        let (coordinates, draws) = body;
        if let Some(rest) = coordinates.strip_prefix('X') {
            let (x_text, y_text) = match rest.split_once('Y') {
                Some((x_text, y_text)) => (Some(x_text), Some(y_text)),
                None => (Some(rest), None),
            };
            if let Some(x_text) = x_text {
                x = x_text.parse().expect("gerber x");
            }
            if let Some(y_text) = y_text {
                y = y_text.parse().expect("gerber y");
            }
        } else if let Some(y_text) = coordinates.strip_prefix('Y') {
            y = y_text.parse().expect("gerber y");
        }
        if draws {
            segments.push((position, (x, y)));
        }
        position = (x, y);
    }
    segments
}

fn cell_of(point: (i64, i64)) -> usize {
    let column = point.0.div_euclid(CELL_NM);
    let row = (-point.1).div_euclid(CELL_NM);
    (row * 5 + column) as usize
}

fn item_for(case: &Case, index: usize, scale: f64) -> TextItem {
    let (x, y) = cell_center_nm(index);
    let (x, y) = ((f64::from(x) * scale) as i32, (f64::from(y) * scale) as i32);
    let halign = match case.halign {
        "left" => HAlign::Left,
        "right" => HAlign::Right,
        _ => HAlign::Center,
    };
    let valign = match case.valign {
        "top" => VAlign::Top,
        "bottom" => VAlign::Bottom,
        _ => VAlign::Center,
    };
    TextItem {
        shown_text: unescape_string(case.text),
        draw_pos: V2::new(x, y),
        attributes: TextAttributes {
            font_name: case.face.to_string(),
            halign,
            valign,
            angle: Angle::from_degrees(case.angle),
            line_spacing: case.spacing,
            stroke_width: scaled(case.thickness, scale),
            italic: case.italic,
            bold: case.bold,
            mirrored: case.mirror,
            size: V2::new(scaled(case.size.0, scale), scaled(case.size.1, scale)),
            ..TextAttributes::default()
        },
    }
}

fn work_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("kelvin-font-oracle").join(name);
    if dir.exists() {
        fs::remove_dir_all(&dir).expect("clear work directory");
    }
    fs::create_dir_all(&dir).expect("create work directory");
    dir
}

struct Outcome {
    compared: usize,
    max_difference: i64,
    failures: Vec<String>,
}

fn compare(cases: &[Case], by_cell: &[Vec<Segment>], ours: impl Fn(&Case, usize) -> Vec<Segment>) -> Outcome {
    let mut outcome = Outcome { compared: 0, max_difference: 0, failures: Vec::new() };
    for (index, case) in cases.iter().enumerate() {
        let ours = ours(case, index);
        let theirs = &by_cell[index];
        let label = format!("#{index} {:?}", case.text);
        if ours.len() != theirs.len() {
            outcome.failures.push(format!("{label}: {} segments, KiCad {}", ours.len(), theirs.len()));
            continue;
        }
        let mut case_max = 0;
        for (a, b) in ours.iter().zip(theirs) {
            for (p, q) in [(a.0, b.0), (a.1, b.1)] {
                case_max = case_max.max((p.0 - q.0).abs()).max((p.1 - q.1).abs());
            }
        }
        outcome.compared += ours.len();
        outcome.max_difference = outcome.max_difference.max(case_max);
        if case_max != 0 {
            outcome.failures.push(format!("{label}: max difference {case_max} over {} segments", ours.len()));
        }
    }
    outcome
}

fn report(name: &str, unit: &str, outcome: &Outcome) -> bool {
    println!("{name}: {} segments compared, maximum coordinate difference {} {unit}", outcome.compared, outcome.max_difference);
    for failure in &outcome.failures {
        println!("FAIL {failure}");
    }
    if outcome.failures.is_empty() {
        true
    } else {
        println!("{} cases differ", outcome.failures.len());
        false
    }
}

fn run_kicad_cli(args: &[&str], paths: &[&std::path::Path]) -> bool {
    let output = match crate::kicad_cli::command().args(args).args(paths).output() {
        Ok(output) => output,
        Err(error) => {
            println!("FAIL run kicad-cli: {error}");
            return false;
        }
    };
    if output.status.success() {
        true
    } else {
        println!("FAIL kicad-cli failed: {}", String::from_utf8_lossy(&output.stderr));
        false
    }
}

fn stroke_board() -> bool {
    let cases = cases();
    let dir = work_dir("stroke");
    let board_path = dir.join("test.kicad_pcb");
    fs::write(&board_path, board_for(&cases)).expect("write board");
    let gerber_dir = dir.join("gerber");
    let args = ["pcb", "export", "gerbers", "--layers", "F.SilkS", "--no-protel-ext", "--no-x2", "--output"];
    if !run_kicad_cli(&args, &[&gerber_dir, &board_path]) {
        return false;
    }
    let gerber = fs::read_to_string(gerber_dir.join("test-F_Silkscreen.gbr")).expect("read gerber");
    let mut by_cell: Vec<Vec<Segment>> = vec![Vec::new(); cases.len()];
    for segment in parse_gerber(&gerber) {
        by_cell[cell_of(segment.0)].push(segment);
    }
    let outcome = compare(&cases, &by_cell, |case, index| {
        item_for(case, index, 1.0)
            .plot_glyphs(0, V2::ZERO, &Metrics::DEFAULT)
            .iter()
            .flat_map(kelvin_engine::font::Glyph::stroke_segments)
            .map(|s| ((i64::from(s.start.x), -i64::from(s.start.y)), (i64::from(s.end.x), -i64::from(s.end.y))))
            .collect()
    });
    report("stroke font, board gerber", "nm", &outcome)
}

const SCH_HEAD: &str = r#"(kicad_sch
	(version 20260306)
	(generator "eeschema")
	(generator_version "10.0")
	(uuid "11111111-1111-1111-1111-111111111111")
	(paper "A0")
	(lib_symbols)
"#;

fn schematic_for(cases: &[Case]) -> String {
    let mut schematic = String::from(SCH_HEAD);
    for (index, case) in cases.iter().enumerate() {
        let (x, y) = cell_center_nm(index);
        let mut justify_items = Vec::new();
        if case.halign != "center" {
            justify_items.push(case.halign);
        }
        if case.valign != "center" {
            justify_items.push(case.valign);
        }
        let justify = if justify_items.is_empty() { String::new() } else { format!("(justify {})", justify_items.join(" ")) };
        schematic.push_str(&format!(
            "\t(text {} (exclude_from_sim no) (at {} {} {}) (effects (font (size {} {}) (thickness {}){}{}{}) {justify}) (uuid \"00000000-0000-0000-0000-{:012}\"))\n",
            sexpr_string(case.text),
            f64::from(x) / 1e6,
            f64::from(y) / 1e6,
            case.angle,
            case.size.1,
            case.size.0,
            case.thickness,
            if case.bold { " (bold yes)" } else { "" },
            if case.italic { " (italic yes)" } else { "" },
            if case.spacing != 1.0 { format!(" (line_spacing {})", case.spacing) } else { String::new() },
            index,
        ));
    }
    schematic.push_str("\t(sheet_instances (path \"/\" (page \"1\")))\n\t(embedded_fonts no)\n)\n");
    schematic
}

fn parse_svg_strokes(svg: &str) -> Vec<Segment> {
    let to_units = |text: &str| (text.parse::<f64>().expect("svg coordinate") * 10_000.0).round() as i64;
    let mut segments = Vec::new();
    let mut lines = svg.lines();
    while let Some(line) = lines.next() {
        let Some(start) = line.strip_prefix("<path d=\"M") else { continue };
        let Some(end) = lines.next().and_then(|line| line.strip_prefix('L')) else { continue };
        let point = |text: &str| {
            let mut parts = text.split_whitespace();
            (to_units(parts.next().expect("x")), to_units(parts.next().expect("y")))
        };
        segments.push((point(start), point(end)));
    }
    segments
}

fn stroke_schematic() -> bool {
    let cases: Vec<Case> = cases().into_iter().filter(|case| !case.mirror && (case.angle == 0.0 || case.angle == 90.0)).collect();
    let dir = work_dir("schematic");
    let path = dir.join("test.kicad_sch");
    fs::write(&path, schematic_for(&cases)).expect("write schematic");
    let svg_dir = dir.join("svg");
    let args = ["sch", "export", "svg", "--no-background-color", "--exclude-drawing-sheet", "--output"];
    if !run_kicad_cli(&args, &[&svg_dir, &path]) {
        return false;
    }
    let svg = fs::read_to_string(svg_dir.join("test.svg")).expect("read svg");
    let mut by_cell: Vec<Vec<Segment>> = vec![Vec::new(); cases.len()];
    for segment in parse_svg_strokes(&svg) {
        let column = segment.0.0.div_euclid(1_000_000);
        let row = segment.0.1.div_euclid(1_000_000);
        by_cell[(row * 5 + column) as usize].push(segment);
    }
    let outcome = compare(&cases, &by_cell, |case, index| {
        item_for(case, index, 0.01)
            .plot_glyphs(1524, V2::new(0, -2500), &Metrics::DEFAULT)
            .iter()
            .flat_map(kelvin_engine::font::Glyph::stroke_segments)
            .map(|s| ((i64::from(s.start.x), i64::from(s.start.y)), (i64::from(s.end.x), i64::from(s.end.y))))
            .collect()
    });
    report("stroke font, schematic svg", "x100 nm", &outcome)
}

type Ring = Vec<(i64, i64)>;

fn parse_gerber_rings(gerber: &str) -> Vec<Ring> {
    let mut rings: Vec<Ring> = Vec::new();
    let mut in_region = false;
    for line in gerber.lines() {
        match line {
            "G36*" => in_region = true,
            "G37*" => in_region = false,
            _ => {}
        }
        if !in_region {
            continue;
        }
        let starts = line.ends_with("D02*");
        let Some(body) = line.strip_suffix("D01*").or_else(|| line.strip_suffix("D02*")) else { continue };
        let Some((x_text, y_text)) = body.strip_prefix('X').and_then(|rest| rest.split_once('Y')) else { continue };
        let point = (x_text.parse().expect("gerber x"), y_text.parse().expect("gerber y"));
        if starts {
            rings.push(Vec::new());
        }
        if let Some(ring) = rings.last_mut() {
            ring.push(point);
        }
    }
    rings
}

fn outline_cases() -> Vec<Case> {
    let base = Case { size: (2.0, 2.0), thickness: 0.0, ..Case::default() };
    let mut cases = Vec::new();
    for face in ["Arial", "Times New Roman", "Courier New", "Verdana", "Segoe UI", "Calibri", "Consolas", "Georgia"] {
        cases.push(Case { text: "Hamburgefonts 0123", face, ..base });
    }
    cases.extend([
        Case { text: "Bold Arial", face: "Arial", bold: true, ..base },
        Case { text: "Italic Arial", face: "Arial", italic: true, ..base },
        Case { text: "Bold italic Times", face: "Times New Roman", bold: true, italic: true, ..base },
        Case { text: "Fake style script", face: "Segoe Script", bold: true, italic: true, ..base },
        Case { text: "Bold variable font", face: "Bahnschrift", bold: true, mirror: true, ..base },
        Case { text: "AVAWTo kerning fi office", face: "Arial", halign: "left", valign: "bottom", ..base },
        Case { text: "AVAWTo kerning fi office", face: "Times New Roman", halign: "right", valign: "top", ..base },
        Case { text: "Rotated 30", face: "Arial", angle: 30.0, ..base },
        Case { text: "Mirrored text", face: "Verdana", mirror: true, ..base },
        Case { text: "Two\nline text", face: "Calibri", ..base },
        Case { text: "x^{2} H_{2}O ~{bar}", face: "Arial", ..base },
        Case { text: "Tab\tstop", face: "Arial", halign: "left", ..base },
        Case { text: "\u{3a9}\u{b5}\u{b0}\u{c4}\u{e9} \u{41f}\u{440}\u{438}\u{432}\u{435}\u{442}", face: "Segoe UI", ..base },
        Case { text: "\u{645}\u{631}\u{62d}\u{628}\u{627} ABC", face: "Segoe UI", ..base },
        Case { text: "No such font", face: "NoSuchFontXyz", ..base },
    ]);
    cases
}

fn point_to_segment(p: (i64, i64), a: (i64, i64), b: (i64, i64)) -> f64 {
    let (px, py, ax, ay) = (p.0 as f64, p.1 as f64, a.0 as f64, a.1 as f64);
    let (dx, dy) = (b.0 as f64 - ax, b.1 as f64 - ay);
    let length_squared = dx * dx + dy * dy;
    let t = if length_squared == 0.0 { 0.0 } else { (((px - ax) * dx + (py - ay) * dy) / length_squared).clamp(0.0, 1.0) };
    (px - (ax + t * dx)).hypot(py - (ay + t * dy))
}

fn distance_to_rings(p: (i64, i64), rings: &[Ring]) -> f64 {
    rings
        .iter()
        .flat_map(|ring| (0..ring.len()).map(move |i| (ring[i], ring[(i + 1) % ring.len()])))
        .map(|(a, b)| point_to_segment(p, a, b))
        .fold(f64::MAX, f64::min)
}

fn farthest(from: &[Ring], to: &[Ring]) -> f64 {
    from.iter().flatten().map(|&p| distance_to_rings(p, to)).fold(0.0, f64::max)
}

fn bounds(rings: &[Ring]) -> [i64; 4] {
    let points = rings.iter().flatten();
    let min_x = points.clone().map(|p| p.0).min().unwrap_or(0);
    let min_y = points.clone().map(|p| p.1).min().unwrap_or(0);
    let max_x = points.clone().map(|p| p.0).max().unwrap_or(0);
    let max_y = points.map(|p| p.1).max().unwrap_or(0);
    [min_x, min_y, max_x, max_y]
}

fn our_rings(case: &Case, index: usize) -> Vec<Ring> {
    let mut rings = Vec::new();
    for glyph in item_for(case, index, 1.0).plot_glyphs(0, V2::ZERO, &Metrics::DEFAULT) {
        if let kelvin_engine::font::Glyph::Outline(outline) = glyph {
            for polygon in outline.polygons {
                for ring in std::iter::once(polygon.outline).chain(polygon.holes).filter(|ring| ring.len() >= 3) {
                    rings.push(ring.iter().map(|p| (i64::from(p.x), -i64::from(p.y))).collect());
                }
            }
        }
    }
    rings
}

fn outline_board() -> bool {
    let cases = outline_cases();
    let dir = work_dir("outline");
    let board_path = dir.join("test.kicad_pcb");
    fs::write(&board_path, board_for(&cases)).expect("write board");
    let gerber_dir = dir.join("gerber");
    let args = ["pcb", "export", "gerbers", "--layers", "F.SilkS", "--no-protel-ext", "--no-x2", "--output"];
    if !run_kicad_cli(&args, &[&gerber_dir, &board_path]) {
        return false;
    }
    let gerber = fs::read_to_string(gerber_dir.join("test-F_Silkscreen.gbr")).expect("read gerber");
    let mut by_cell: Vec<Vec<Ring>> = vec![Vec::new(); cases.len()];
    for ring in parse_gerber_rings(&gerber) {
        by_cell[cell_of(ring[0])].push(ring);
    }
    let mut worst = 0.0_f64;
    for (index, case) in cases.iter().enumerate() {
        let ours = our_rings(case, index);
        let theirs = &by_cell[index];
        let (ob, tb) = (bounds(&ours), bounds(theirs));
        let kicad_to_ours = farthest(theirs, &ours);
        let ours_to_kicad = farthest(&ours, theirs);
        worst = worst.max(kicad_to_ours).max(ours_to_kicad);
        println!(
            "{:<18} {:<28} rings {:>3}/{:>3}  KiCad-to-ours {:>8.0} nm  ours-to-KiCad {:>8.0} nm  edges {:?}",
            case.face,
            format!("{:?}", case.text.chars().take(24).collect::<String>()),
            ours.len(),
            theirs.len(),
            kicad_to_ours,
            ours_to_kicad,
            [ob[0] - tb[0], ob[1] - tb[1], ob[2] - tb[2], ob[3] - tb[3]]
        );
    }
    println!("outline fonts: worst boundary distance {worst:.0} nm");
    if worst < 25_000.0 {
        true
    } else {
        println!("FAIL outline difference above 25 um");
        false
    }
}
