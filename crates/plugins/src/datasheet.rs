use std::collections::HashMap;
use std::path::{Path, PathBuf};

use kelvin_engine::core::Engine;
use kelvin_engine::parts::PartError;
use kelvin_engine::parts::datasheet::text::{Page, outline, pages};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::error::Failure;
use crate::outputs::{self, Reach};
use crate::policy::{Level, Permissions};

const OP: &str = "kelvin.datasheet";
const PAGE_BYTES: usize = 3 * 1024;
const SNIPPET: usize = 100;
const DEFAULT_MAX: usize = 5;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DatasheetArgs {
    file: String,
    #[serde(default)]
    find: Option<Vec<String>>,
    #[serde(default)]
    page: Option<usize>,
    #[serde(default)]
    max: Option<usize>,
    #[serde(default)]
    from: Option<usize>,
}

pub(crate) fn datasheet(engine: &Engine, reach: &Reach, cache: &mut HashMap<PathBuf, Vec<Page>>, permissions: &Permissions, args: DatasheetArgs) -> Result<Value, Failure> {
    if args.page.is_some() && args.find.is_some() {
        return Err(Failure::new("bad arguments", OP, "page and find name two modes; give page or find, not both", "give page or find alone, or neither for the outline"));
    }
    if args.find.as_ref().is_some_and(|phrases| phrases.is_empty()) {
        return Err(Failure::new("bad arguments", OP, "`find` is empty", "give at least one phrase in find, or leave find out for the outline"));
    }
    if args.find.as_ref().is_some_and(|phrases| phrases.iter().any(|phrase| phrase.split_whitespace().next().is_none())) {
        return Err(Failure::new("bad arguments", OP, "`find` holds an empty phrase", "give the words to search for, such as [\"absolute maximum\"]"));
    }
    if args.page.is_none() && args.from.is_some() {
        return Err(Failure::new("bad arguments", OP, "`from` pages the text of one page", "give page with from, or leave from out"));
    }
    let (_, doc) = load(OP, &args.file, engine, reach, cache, permissions)?;
    if let Some(page) = args.page {
        return page_reply(&args.file, doc, page, args.from.unwrap_or(0));
    }
    if let Some(phrases) = args.find {
        return find_reply(&args.file, doc, &phrases, args.max.unwrap_or(DEFAULT_MAX));
    }
    let headings: Vec<Value> = outline(doc).into_iter().map(|(page, title)| json!({ "page": page, "title": title })).collect();
    Ok(json!({ "file": args.file, "pages": doc.len(), "outline": headings }))
}

pub(crate) fn resolve(op: &str, file: &str, engine: &Engine, reach: &Reach, permissions: &Permissions) -> Result<PathBuf, Failure> {
    if file.starts_with("http://") || file.starts_with("https://") {
        return Err(Failure::new("cannot read the datasheet", op, format!("{file} is a web address, not a file path"), "save the PDF into the project folder, then give its path inside the project, such as \"datasheet.pdf\""));
    }
    let downloaded = match file.strip_prefix(".kelvin/datasheets/") {
        Some(name) => kelvin_engine::datasheet_check::sheets::locate(&outputs::project_dir(engine, op)?, name),
        None => None,
    };
    let chosen = downloaded.or_else(|| reach.reads.iter().find(|path| path.as_os_str() == file).cloned());
    let path = match chosen {
        Some(path) if path.is_absolute() => path,
        Some(path) => outputs::project_dir(engine, op)?.join(path),
        None => match permissions.level() {
            Some(level) if Path::new(file).is_absolute() => {
                let path = PathBuf::from(file);
                if crate::policy::inside_project(&outputs::project_dir(engine, op)?, &path) {
                    outputs::confined(engine, op, &path)?;
                } else {
                    level.require(Level::All, op)?;
                }
                path
            }
            _ => outputs::inside(engine, op, file)?,
        },
    };
    Ok(path)
}

pub(crate) fn load<'c>(op: &str, file: &str, engine: &Engine, reach: &Reach, cache: &'c mut HashMap<PathBuf, Vec<Page>>, permissions: &Permissions) -> Result<(PathBuf, &'c [Page]), Failure> {
    let path = resolve(op, file, engine, reach, permissions)?;
    if !cache.contains_key(&path) {
        let bytes = std::fs::read(&path).map_err(|error| missing(op, engine, file, error))?;
        if !bytes.starts_with(b"%PDF-") {
            return Err(not_pdf(op, file, &bytes));
        }
        cache.insert(path.clone(), pages(&bytes).map_err(|error| extract_error(op, error))?);
    }
    let doc = &cache[&path];
    Ok((path, doc))
}

fn missing(op: &str, engine: &Engine, file: &str, error: std::io::Error) -> Failure {
    let mut cause = format!("{file}: {error}");
    if let Ok(dir) = outputs::project_dir(engine, op) {
        let mut pdfs: Vec<String> = std::fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|extension| extension.to_string_lossy().eq_ignore_ascii_case("pdf")))
            .filter_map(|path| path.file_name().map(|name| name.to_string_lossy().into_owned()))
            .collect();
        pdfs.sort();
        pdfs.truncate(10);
        if pdfs.is_empty() {
            cause.push_str("; no PDF is in the project folder");
        } else {
            cause.push_str(&format!("; PDFs in the project folder: {}", pdfs.join(", ")));
        }
    }
    Failure::new("cannot read the datasheet", op, cause, "give the path of a datasheet PDF inside the project folder, such as \"datasheet.pdf\", or save the PDF there first")
}

fn not_pdf(op: &str, file: &str, bytes: &[u8]) -> Failure {
    let hint = "give the path of a datasheet PDF, such as \"datasheet.pdf\"";
    if bytes.is_empty() {
        return Failure::new("cannot read the datasheet", op, format!("{file} is empty, not a PDF"), hint);
    }
    let shown = String::from_utf8_lossy(&bytes[..bytes.len().min(4)]);
    Failure::new("cannot read the datasheet", op, format!("{file} is not a PDF; it starts with {shown:?}"), hint)
}

fn extract_error(op: &str, error: PartError) -> Failure {
    let text = error.to_string();
    if text.contains("encrypted") {
        return Failure::new("cannot read the datasheet", op, "the PDF is encrypted and needs a password; save an unlocked copy in the project", "save an unlocked copy of the PDF into the project folder, then call again");
    }
    Failure::new("cannot read the datasheet", op, text, "give a readable PDF with a text layer; a scanned PDF cannot be read")
}

fn find_reply(file: &str, doc: &[Page], phrases: &[String], max: usize) -> Result<Value, Failure> {
    let total_text: usize = doc.iter().map(|page| page.text().chars().count()).sum();
    let mut found: Vec<Value> = Vec::new();
    let mut any_missing = false;
    for phrase in phrases {
        let needle = folded_phrase(phrase);
        let mut hits: Vec<Value> = Vec::new();
        let mut total = 0usize;
        for (index, page) in doc.iter().enumerate() {
            if let Some(snippet) = snippet_in(&joined(page), &needle) {
                total += 1;
                if hits.len() < max {
                    hits.push(json!({ "page": index + 1, "snippet": snippet }));
                }
            }
        }
        any_missing |= total == 0;
        found.push(json!({ "phrase": phrase, "hits": hits, "total": total }));
    }
    let mut reply = json!({ "file": file, "pages": doc.len(), "found": found });
    if any_missing && total_text < 200 {
        reply["note"] = json!("no page holds this; the PDF may be scanned (no text layer)");
    }
    Ok(reply)
}

fn folded_phrase(phrase: &str) -> Vec<char> {
    phrase.split_whitespace().collect::<Vec<_>>().join(" ").chars().flat_map(char::to_lowercase).collect()
}

fn snippet_in(text: &str, needle: &[char]) -> Option<String> {
    let collapsed: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let chars: Vec<char> = collapsed.chars().collect();
    let mut folded: Vec<char> = Vec::with_capacity(chars.len());
    let mut origin: Vec<usize> = Vec::with_capacity(chars.len());
    for (index, c) in chars.iter().enumerate() {
        for lowered in c.to_lowercase() {
            folded.push(lowered);
            origin.push(index);
        }
    }
    if needle.is_empty() || folded.len() < needle.len() {
        return None;
    }
    let at = folded.windows(needle.len()).position(|window| window == needle)?;
    let start = origin[at];
    let end = origin[at + needle.len() - 1] + 1;
    let from = start.saturating_sub((SNIPPET - (end - start).min(SNIPPET)) / 2);
    let to = (from + SNIPPET).min(chars.len());
    let from = to.saturating_sub(SNIPPET);
    let mut snippet = String::new();
    if from > 0 {
        snippet.push_str("...");
    }
    snippet.extend(&chars[from..to]);
    if to < chars.len() {
        snippet.push_str("...");
    }
    Some(snippet)
}

fn joined(page: &Page) -> String {
    page.lines.iter().map(|line| line.cells.iter().map(|cell| cell.text.as_str()).collect::<Vec<_>>().join(" ")).collect::<Vec<_>>().join("\n")
}

fn page_reply(file: &str, doc: &[Page], number: usize, from: usize) -> Result<Value, Failure> {
    if number == 0 || number > doc.len() {
        return Err(Failure::new("page out of range", OP, format!("page {number} is not in the document; the valid pages are 1 to {}", doc.len()), format!("give a page between 1 and {}, or leave page out for the outline", doc.len())));
    }
    let lines: Vec<String> = doc[number - 1]
        .lines
        .iter()
        .map(|line| {
            if line.cells.len() >= 2 {
                line.cells.iter().map(|cell| cell.text.as_str()).collect::<Vec<_>>().join(" | ")
            } else {
                line.text()
            }
        })
        .collect();
    if from > 0 && from >= lines.len() {
        return Err(Failure::new("bad arguments", OP, format!("`from` {from} is past the end of page {number}, which has {} lines", lines.len()), "leave `from` out to start at the first line"));
    }
    let mut taken = 0usize;
    let mut bytes = 0usize;
    for line in &lines[from..] {
        let cost = line.len() + usize::from(taken > 0);
        if taken > 0 && bytes + cost > PAGE_BYTES {
            break;
        }
        bytes += cost;
        taken += 1;
    }
    let mut reply = json!({ "file": file, "page": number, "pages": doc.len(), "text": lines[from..from + taken].join("\n") });
    if from + taken < lines.len() {
        reply["next_from"] = json!(from + taken);
    }
    Ok(reply)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use kelvin_engine::core::Engine;

    use super::*;
    use crate::{Mode, Script, run};

    type Placed = (f64, f64, f64, String);

    fn line(size: f64, x: f64, y: f64, text: &str) -> Placed {
        (size, x, y, text.to_string())
    }

    fn sample_pages() -> Vec<Vec<Placed>> {
        vec![
            vec![
                line(18.0, 72.0, 720.0, "Pin Configuration"),
                line(10.0, 72.0, 690.0, "The small signal device has three pins."),
                line(10.0, 72.0, 670.0, "1"),
                line(10.0, 320.0, 670.0, "VDD"),
                line(10.0, 500.0, 670.0, "Power"),
                line(10.0, 72.0, 650.0, "Supply pin for the circuit."),
            ],
            vec![
                line(18.0, 72.0, 720.0, "Absolute Maximum Ratings"),
                line(10.0, 72.0, 690.0, "Stresses above the absolute maximum ratings can damage the device."),
            ],
        ]
    }

    fn sheet_pdf(pages: &[Vec<Placed>], encrypted: bool) -> Vec<u8> {
        let count = pages.len();
        let font = 3 + count;
        let encrypt = font + 1 + count;
        let mut objects: Vec<(usize, String)> = vec![
            (1, "<< /Type /Catalog /Pages 2 0 R >>".to_string()),
            (2, format!("<< /Type /Pages /Kids [{}] /Count {count} >>", (0..count).map(|i| format!("{} 0 R", 3 + i)).collect::<Vec<_>>().join(" "))),
        ];
        for (index, _) in pages.iter().enumerate() {
            objects.push((3 + index, format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 {} 0 R >> >> /Contents {} 0 R >>", font, font + 1 + index)));
        }
        objects.push((font, "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".to_string()));
        for (index, page) in pages.iter().enumerate() {
            let mut content = String::new();
            for (size, x, y, text) in page {
                let escaped = text.replace('\\', "\\\\").replace('(', "\\(").replace(')', "\\)");
                content.push_str(&format!("BT /F1 {size} Tf 1 0 0 1 {x} {y} Tm ({escaped}) Tj ET\n"));
            }
            objects.push((font + 1 + index, format!("<< /Length {} >>\nstream\n{content}endstream", content.len())));
        }
        if encrypted {
            objects.push((encrypt, format!("<< /Filter /Standard /V 2 /R 3 /Length 128 /P -3904 /O <{}> /U <{}> >>", "0".repeat(64), "0".repeat(64))));
        }
        objects.sort_by_key(|(id, _)| *id);
        let mut pdf = String::from("%PDF-1.4\n");
        let mut offsets: Vec<usize> = vec![0];
        for (id, body) in &objects {
            offsets.push(pdf.len());
            pdf.push_str(&format!("{id} 0 obj\n{body}\nendobj\n"));
        }
        let xref = pdf.len();
        let total = objects.len() + 1;
        pdf.push_str(&format!("xref\n0 {total}\n0000000000 65535 f \n"));
        for offset in &offsets[1..] {
            pdf.push_str(&format!("{offset:010} 00000 n \n"));
        }
        let encrypt_ref = if encrypted { format!(" /Encrypt {encrypt} 0 R") } else { String::new() };
        pdf.push_str(&format!("trailer\n<< /Size {total} /Root 1 0 R{encrypt_ref} /ID [<00112233445566778899aabbccddeeff><00112233445566778899aabbccddeeff>] >>\nstartxref\n{xref}\n%%EOF\n"));
        pdf.into_bytes()
    }

    fn project(name: &str, bytes: &[u8]) -> (Engine, PathBuf) {
        let engine = crate::tests::engine(name);
        let dir = engine.design().dir.clone();
        std::fs::write(dir.join("sheet.pdf"), bytes).unwrap();
        (engine, dir)
    }

    fn ask(engine: &mut Engine, source: &str) -> Value {
        crate::tests::value(crate::tests::go(engine, source, Mode::Apply))
    }

    fn denied(engine: &mut Engine, source: &str) -> String {
        crate::tests::error(crate::tests::go(engine, source, Mode::Apply))
    }

    #[test]
    fn find_returns_the_page_and_a_snippet_of_a_phrase() {
        let (mut engine, _) = project("datasheet-find", &sheet_pdf(&sample_pages(), false));
        let reply = ask(&mut engine, "return kelvin.datasheet({file: 'sheet.pdf', find: ['absolute maximum', 'thermal resistance']})");
        assert_eq!(reply["pages"], json!(2), "{reply}");
        assert_eq!(reply["found"][0]["total"], json!(1), "{reply}");
        assert_eq!(reply["found"][0]["hits"][0]["page"], json!(2), "{reply}");
        let snippet = reply["found"][0]["hits"][0]["snippet"].as_str().unwrap();
        assert!(snippet.contains("absolute maximum"), "{snippet}");
        assert_eq!(reply["found"][1]["total"], json!(0), "{reply}");
        let said = denied(&mut engine, "return kelvin.datasheet({file: 'sheet.pdf', page: 1, find: ['absolute maximum']})");
        assert!(said.contains("give page or find"), "{said}");
    }

    #[test]
    fn a_table_row_is_joined_with_bars() {
        let (mut engine, _) = project("datasheet-table", &sheet_pdf(&sample_pages(), false));
        let reply = ask(&mut engine, "return kelvin.datasheet({file: 'sheet.pdf', page: 1})");
        assert_eq!(reply["page"], json!(1), "{reply}");
        let text = reply["text"].as_str().unwrap();
        assert!(text.lines().any(|line| line == "1 | VDD | Power"), "{text}");
    }

    #[test]
    fn the_outline_keeps_headings_and_skips_a_repeated_contents_page() {
        let pages = vec![
            vec![
                line(14.0, 72.0, 720.0, "Absolute Maximum Ratings"),
                line(10.0, 72.0, 690.0, "Pin Configuration"),
                line(10.0, 72.0, 670.0, "Electrical Characteristics"),
                line(10.0, 72.0, 650.0, "Package Outline"),
            ],
            vec![
                line(18.0, 72.0, 720.0, "Absolute Maximum Ratings"),
                line(10.0, 72.0, 690.0, "Stresses above absolute maximum ratings can damage the device."),
                line(18.0, 72.0, 650.0, "Pin Configuration"),
                line(10.0, 72.0, 620.0, "The supply pin is pin 1."),
            ],
        ];
        let (mut engine, _) = project("datasheet-outline", &sheet_pdf(&pages, false));
        let reply = ask(&mut engine, "return kelvin.datasheet({file: 'sheet.pdf'})");
        let outline = reply["outline"].as_array().unwrap();
        assert_eq!(outline.len(), 2, "{reply}");
        assert_eq!(outline[0], json!({ "page": 1, "title": "Absolute Maximum Ratings" }), "{reply}");
        assert_eq!(outline[1]["page"], json!(2), "{reply}");
        assert_eq!(outline[1]["title"], json!("Pin Configuration"), "{reply}");
    }

    #[test]
    fn an_encrypted_pdf_and_a_non_pdf_each_say_what_to_do() {
        let (mut engine, _) = project("datasheet-locked", &sheet_pdf(&sample_pages(), true));
        let locked = denied(&mut engine, "return kelvin.datasheet({file: 'sheet.pdf'})");
        assert!(locked.contains("encrypted") && locked.contains("save an unlocked copy"), "{locked}");
        let (mut engine, _) = project("datasheet-plain", b"not a pdf at all");
        let plain = denied(&mut engine, "return kelvin.datasheet({file: 'sheet.pdf'})");
        assert!(plain.contains("not a PDF") && plain.contains("starts with \"not \""), "{plain}");
    }

    #[test]
    fn a_page_over_the_cap_is_cut_at_a_line_with_a_cursor() {
        let mut page: Vec<Placed> = Vec::new();
        for index in 0..130 {
            page.push(line(10.0, 72.0, 780.0 - 5.0 * index as f64, &format!("Line {index:03} ordinary text for the page")));
        }
        let (mut engine, _) = project("datasheet-long", &sheet_pdf(&[page], false));
        let first = ask(&mut engine, "return kelvin.datasheet({file: 'sheet.pdf', page: 1})");
        let first_text = first["text"].as_str().unwrap();
        assert!(first_text.len() <= 3072, "{} bytes", first_text.len());
        let at = first["next_from"].as_u64().unwrap() as usize;
        let second = ask(&mut engine, &format!("return kelvin.datasheet({{file: 'sheet.pdf', page: 1, from: {at}}})"));
        let joined = format!("{}\n{}", first_text, second["text"].as_str().unwrap());
        let lines: Vec<&str> = joined.lines().collect();
        assert_eq!(lines.len(), 130, "{joined}");
        assert_eq!(lines[0], "Line 000 ordinary text for the page", "{joined}");
        assert_eq!(lines[129], "Line 129 ordinary text for the page", "{joined}");
        assert!(second["next_from"].is_null(), "{second}");
    }

    #[test]
    fn a_missing_file_lists_the_pdfs_in_the_project() {
        let (mut engine, dir) = project("datasheet-missing", &sheet_pdf(&sample_pages(), false));
        std::fs::write(dir.join("other.pdf"), b"%PDF-").unwrap();
        let said = denied(&mut engine, "return kelvin.datasheet({file: 'absent.pdf'})");
        assert!(said.contains("sheet.pdf") && said.contains("other.pdf"), "{said}");
    }

    #[test]
    fn the_part_reader_and_the_text_reader_share_one_parse_of_a_file() {
        let (engine, dir) = project("datasheet-once", &sheet_pdf(&sample_pages(), false));
        let (reach, permissions) = (Reach { external: false, dry: false, reads: Vec::new() }, Level::Project.permissions());
        let mut cache = HashMap::new();
        assert_eq!(load(OP, "sheet.pdf", &engine, &reach, &mut cache, &permissions).unwrap().1.len(), 2);
        std::fs::remove_file(dir.join("sheet.pdf")).unwrap();
        assert_eq!(load("kelvin.parts.specFromDatasheet", "sheet.pdf", &engine, &reach, &mut cache, &permissions).unwrap().1.len(), 2);
    }

    #[test]
    fn absolute_and_relative_datasheets_respect_the_same_private_project_directories() {
        let (mut engine, dir) = project("datasheet-private", &sheet_pdf(&sample_pages(), false));
        let folder = dir.join(".kelvin");
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("sheet.pdf");
        std::fs::copy(dir.join("sheet.pdf"), &path).unwrap();
        for method in ["kelvin.datasheet", "kelvin.parts.specFromDatasheet"] {
            for file in [path.to_str().unwrap(), ".kelvin/sheet.pdf"] {
                let source = format!("return {method}({{file: {}}})", serde_json::to_string(file).unwrap());
                let said = crate::tests::error(run(&mut engine, Script::agent(&source, crate::Caller::Server(crate::Level::Project)), Mode::Apply));
                assert!(said.contains("version control or history folder, or .kelvin"), "{said}");
            }
        }
    }

    #[test]
    fn a_file_outside_the_project_needs_level_all() {
        let (mut engine, _) = project("datasheet-level", &sheet_pdf(&sample_pages(), false));
        let outside_dir = crate::testing::scratch("datasheet-outside");
        let outside = outside_dir.join("sheet.pdf");
        std::fs::write(&outside, sheet_pdf(&sample_pages(), false)).unwrap();
        let source = format!("return kelvin.datasheet({{file: {}}})", serde_json::to_string(&outside.display().to_string()).unwrap());
        let said = crate::tests::error(run(&mut engine, Script::agent(source.as_str(), crate::Caller::Server(crate::Level::Project)), Mode::Apply));
        assert!(said.contains("needs level all"), "{said}");
        let plugin = denied(&mut engine, &source);
        assert!(plugin.contains("does not stay inside the project folder"), "a plugin reads no file outside the project: {plugin}");
        let allowed = crate::tests::value(run(&mut engine, Script::agent(source.as_str(), crate::Caller::Server(crate::Level::All)), Mode::Apply));
        assert_eq!(allowed["pages"], json!(2), "{allowed}");
        let inside = crate::tests::value(run(&mut engine, Script::agent("return kelvin.datasheet({file: 'sheet.pdf'})", crate::Caller::Server(crate::Level::Project)), Mode::Apply));
        assert_eq!(inside["pages"], json!(2), "{inside}");
        let spec = source.replace("kelvin.datasheet", "kelvin.parts.specFromDatasheet");
        let said = crate::tests::error(run(&mut engine, Script::agent(spec.as_str(), crate::Caller::Server(crate::Level::Project)), Mode::Apply));
        assert!(said.contains("needs level all"), "{said}");
        let plugin = denied(&mut engine, &spec);
        assert!(plugin.contains("does not stay inside the project folder"), "a plugin reads no file outside the project: {plugin}");
        let past = crate::tests::error(run(&mut engine, Script::agent(spec.as_str(), crate::Caller::Server(crate::Level::All)), Mode::Apply));
        assert!(past.contains("cannot read a part from the datasheet"), "{past}");
    }

    #[test]
    fn a_datasheet_is_read_before_the_step_that_holds_the_engine() {
        for source in ["return kelvin.datasheet({file: 'sheet.pdf'}).pages", "return kelvin.check.report({parts: ['R1'], claim: 'c', why: 'w', fix: 'f', datasheet: 'sheet.pdf', page: 1, quote: 'q'}).id"] {
            let (mut engine, _) = project("datasheet-aside", &sheet_pdf(&sample_pages(), false));
            let mut session = crate::Session::start(&mut engine, Script::agent(source, crate::Caller::Server(Level::All)), Mode::Apply).unwrap();
            let mut progress = crate::Progress::Waiting;
            while progress == crate::Progress::Waiting {
                progress = session.step(&mut engine, std::time::Duration::from_millis(4), false);
            }
            assert_eq!(progress, crate::Progress::Heavy, "{source}");
            assert_eq!(session.pdfs_read(), 1, "the engine step would have to read the PDF itself: {source}");
            while session.step(&mut engine, std::time::Duration::from_millis(4), true) != crate::Progress::Done {}
            let outcome = session.finish(&mut engine);
            assert!(outcome.result.is_ok(), "{source}: {:?}", outcome.result.err().map(|failure| failure.to_string()));
        }
    }
}
