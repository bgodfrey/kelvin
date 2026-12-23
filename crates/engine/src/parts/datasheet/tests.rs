use super::text::{Cell, Line, Page};
use super::{Hint, Reading, interpret};
use crate::parts::{PartError, PartLibrary, create_part, parse_spec};

fn pages(fixture: &str) -> Vec<Page> {
    let mut pages: Vec<Page> = Vec::new();
    for written in fixture.lines().filter(|line| !line.trim().is_empty()) {
        if let Some(number) = written.strip_prefix("page ") {
            pages.push(Page { number: number.parse().expect("a page number"), lines: Vec::new() });
            continue;
        }
        let (y, cells) = written.split_once(" | ").expect("a line is y | cells");
        let y: f64 = y.parse().expect("a height");
        let cells = cells
            .split(" ¦ ")
            .map(|cell| {
                let (span, text) = cell.split_once(':').expect("a cell is left-right:text");
                let (left, right) = span.split_once('-').expect("a cell has two edges");
                Cell { left: left.parse().expect("a left edge"), right: right.parse().expect("a right edge"), size: 8.0, base: y, text: text.to_string() }
            })
            .collect();
        pages.last_mut().expect("a page comes first").lines.push(Line { y, size: 8.0, cells });
    }
    pages
}

fn pins(reading: &Reading) -> Vec<(u64, String, String)> {
    reading.spec["pins"].as_array().expect("pins").iter().map(|pin| (pin["number"].as_u64().unwrap(), pin["name"].as_str().unwrap().to_string(), pin["type"].as_str().unwrap().to_string())).collect()
}

fn named(list: &[(&str, &str)]) -> Vec<(u64, String, String)> {
    list.iter().enumerate().map(|(index, (name, kind))| (index as u64 + 1, name.to_string(), kind.to_string())).collect()
}

fn drawn_clean(reading: &Reading, scratch: &str) {
    let dir = crate::test_ref::scratch(&format!("datasheet-{scratch}"));
    std::fs::write(dir.join("p.kicad_pro"), "{}").unwrap();
    let report = create_part(&PartLibrary::open(&dir).unwrap(), &parse_spec(&reading.spec.to_string()).unwrap(), false).unwrap();
    assert!(report.verification.clean(), "{:?}", report.verification);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_ti_pin_table_and_board_layout_make_a_clean_soic() {
    let reading = interpret(&pages(include_str!("fixtures/ti-soic8.txt")), &Hint { package: "D", mpn: "NE555DR" }).unwrap();
    assert_eq!(reading.spec["package"], serde_json::json!({ "type": "soic", "pins": 8, "pitch": 1.27, "body": [3.9, 4.91], "land": { "pad": [1.55, 0.6], "spacing": 5.4 } }));
    let expected = [("GND", "power_in"), ("TRIG", "input"), ("OUT", "output"), ("~{RESET}", "input"), ("CONT", "bidirectional"), ("THRES", "input"), ("DISCH", "open_collector"), ("VCC", "power_in")];
    assert_eq!(pins(&reading), named(&expected));
    assert_eq!((reading.pin_table_page, reading.land_pattern_page, reading.body_page), (3, 31, Some(30)));
    drawn_clean(&reading, "ti");
}

#[test]
fn a_microchip_pin_table_and_land_table_make_a_clean_sot() {
    let reading = interpret(&pages(include_str!("fixtures/microchip-sot235.txt")), &Hint { package: "SOT-23-5", mpn: "MCP73831T-2ACI/OT" }).unwrap();
    assert_eq!(reading.spec["package"], serde_json::json!({ "type": "sot", "pins": 5, "pitch": 0.95, "body": [1.6, 2.9], "land": { "pad": [1.1, 0.6], "spacing": 2.8 } }));
    let expected = [("STAT", "output"), ("VSS", "power_in"), ("VBAT", "power_out"), ("VDD", "power_in"), ("PROG", "input")];
    assert_eq!(pins(&reading), named(&expected));
    drawn_clean(&reading, "microchip");
}

#[test]
fn a_diodes_pad_layout_is_solved_and_an_unlisted_pin_is_named() {
    let reading = interpret(&pages(include_str!("fixtures/diodes-sot25.txt")), &Hint { package: "SOT-23-5", mpn: "AP2112K-3.3" }).unwrap();
    assert_eq!(reading.spec["package"], serde_json::json!({ "type": "sot", "pins": 5, "pitch": 0.95, "body": [1.6, 2.9], "land": { "pad": [0.8, 0.55], "spacing": 2.4 } }));
    let expected = [("VIN", "power_in"), ("GND", "power_in"), ("EN", "input"), ("NC", "no_connect"), ("VOUT", "power_out")];
    assert_eq!(pins(&reading), named(&expected));
    assert!(reading.notes.iter().any(|note| note.contains("lists no pin 4")), "{:?}", reading.notes);
    drawn_clean(&reading, "diodes");
}

#[test]
fn what_cannot_be_read_says_why() {
    let table = pages(include_str!("fixtures/diodes-sot25.txt"));
    let refused = |hint: Hint| match interpret(&table, &hint) {
        Err(PartError::Datasheet(message)) => message,
        other => panic!("{other:?}"),
    };
    assert!(refused(Hint { package: "QFN-16", mpn: "X" }).contains("SOT89-5"));
    assert!(refused(Hint { package: "SO-8", mpn: "X" }).contains("no land pattern"));
    assert!(refused(Hint { package: "", mpn: "" }).contains("mpn"));
    assert!(matches!(super::text::pages(b"not a pdf"), Err(PartError::Datasheet(message)) if message.contains("not a PDF")));
}

#[test]
fn the_text_of_a_pdf_keeps_its_places() {
    let stream = "BT /F1 10 Tf 72 700 Td (Pin No.) Tj 100 0 Td (Symbol) Tj ET";
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".to_string(),
        format!("<< /Length {} >>\nstream\n{stream}\nendstream", stream.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".to_string(),
    ];
    let mut pdf = "%PDF-1.4\n".to_string();
    let mut offsets = Vec::new();
    for (index, object) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.push_str(&format!("{} 0 obj\n{object}\nendobj\n", index + 1));
    }
    let table = pdf.len();
    pdf.push_str(&format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1));
    for offset in offsets {
        pdf.push_str(&format!("{offset:010} 00000 n \n"));
    }
    pdf.push_str(&format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{table}\n%%EOF\n", objects.len() + 1));
    let pages = super::text::pages(pdf.as_bytes()).unwrap();
    let cells: Vec<(i64, &str)> = pages[0].lines[0].cells.iter().map(|cell| (cell.left.round() as i64, cell.text.as_str())).collect();
    assert_eq!(cells, [(72, "Pin No."), (172, "Symbol")]);
}

#[test]
fn a_page_that_breaks_the_reader_does_not_lose_the_other_pages() {
    let page = |content: u32| format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents {content} 0 R /Resources << /Font << /F1 7 0 R >> >> >>");
    let stream = |content: &str| format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len());
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".to_string(),
        page(5),
        page(6),
        stream("m"),
        stream("BT /F1 10 Tf 72 700 Td (Pin No.) Tj ET"),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".to_string(),
    ];
    let mut pdf = "%PDF-1.4\n".to_string();
    let mut offsets = Vec::new();
    for (index, object) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.push_str(&format!("{} 0 obj\n{object}\nendobj\n", index + 1));
    }
    let table = pdf.len();
    pdf.push_str(&format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1));
    for offset in offsets {
        pdf.push_str(&format!("{offset:010} 00000 n \n"));
    }
    pdf.push_str(&format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{table}\n%%EOF\n", objects.len() + 1));
    let pages = super::text::pages(pdf.as_bytes()).unwrap();
    let read: Vec<(usize, String)> = pages.iter().map(|page| (page.number, page.text())).collect();
    assert_eq!(read, [(1, String::new()), (2, "Pin No.".to_string())]);
}
