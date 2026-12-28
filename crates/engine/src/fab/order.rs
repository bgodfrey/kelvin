use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::http_lib::transport::{post_bytes, resolve_location};

use super::bundle::{digest, revision};
use super::house::House;
use super::FabError;

// Forced by PCBWay: the address and field names of its own KiCad plugin (pcbway/PCBWay-Plug-in-for-KiCad, plugins/thread.py). PCBWay documents them for no other program.
const PCBWAY_UPLOAD: &str = "https://www.pcbway.com/Common/KiCadUpFile/";
pub const JLCPCB_QUOTE: &str = "https://cart.jlcpcb.com/quote";
const ZIP_LIMIT: u64 = 128 * 1024 * 1024;

pub struct Staged {
    pub house: House,
    pub zip: PathBuf,
    bytes: Vec<u8>,
    pub report_digest: String,
    pub files: usize,
    pub width_mm: f64,
    pub height_mm: f64,
    pub copper_layers: u64,
    pub failed_checks: u64,
    pub sheet: Vec<(String, String)>,
    pub bom: String,
    pub placements: String,
}

impl Staged {
    pub fn zip_name(&self) -> String {
        self.zip.file_name().map_or_else(String::new, |name| name.to_string_lossy().into_owned())
    }

    pub fn zip_bytes(&self) -> usize {
        self.bytes.len()
    }
}

fn read(path: &Path) -> Result<Vec<u8>, FabError> {
    let mut bytes = Vec::new();
    fs::File::open(path).and_then(|file| file.take(ZIP_LIMIT + 1).read_to_end(&mut bytes)).map_err(|error| FabError::Io(path.to_owned(), error))?;
    if bytes.len() as u64 > ZIP_LIMIT {
        return Err(FabError::Invalid(format!("{} is larger than 128 MiB", path.display())));
    }
    Ok(bytes)
}

pub fn report_digest(report: &Path) -> Result<String, FabError> {
    Ok(digest(&read(report)?))
}

pub fn stage(report: &Path, board: &Path) -> Result<Staged, FabError> {
    let unreadable = || FabError::Invalid("the Fab Bundle report cannot be read; run Fab Bundle again".into());
    let report_bytes = read(report)?;
    let summary: Value = serde_json::from_slice(&report_bytes).map_err(|_| unreadable())?;
    let house = summary["house"].as_str().and_then(House::from_id).filter(|house| *house != House::Oshpark).ok_or_else(unreadable)?;
    let folder = report.parent().ok_or_else(unreadable)?;
    let named = |key: &str| {
        summary[key].as_str().filter(|name| Path::new(name).file_name().is_some_and(|file| file == *name)).map(str::to_owned).ok_or_else(unreadable)
    };
    if summary["board"].as_str() != board.file_name().and_then(|name| name.to_str()) || revision(board)? != summary["revision_blake3"] {
        return Err(FabError::Invalid("the board or its settings changed since this export; run Fab Bundle again".into()));
    }
    let zip = folder.join(named("zip")?);
    let bytes = read(&zip)?;
    if summary["zip_blake3"].as_str() != Some(digest(&bytes).as_str()) {
        return Err(FabError::Invalid("the Gerber ZIP changed since this export; run Fab Bundle again".into()));
    }
    let order = folder.join(named("order")?);
    let sheet = String::from_utf8_lossy(&read(&order)?).lines().filter_map(|line| line.split_once(": ")).map(|(label, value)| (label.to_owned(), value.to_owned())).collect();
    let size = |at: usize| summary["size_mm"][at].as_f64().filter(|size| *size > 0.0).ok_or_else(|| FabError::Invalid("the board has no closed outline, so it has no size to order".into()));
    Ok(Staged {
        house,
        files: summary["zip_contents"].as_array().ok_or_else(unreadable)?.len(),
        width_mm: size(0)?,
        height_mm: size(1)?,
        copper_layers: summary["copper_layers"].as_u64().ok_or_else(unreadable)?,
        failed_checks: summary["counts"]["fail"].as_u64().ok_or_else(unreadable)?,
        sheet,
        bom: named("bom")?,
        placements: named("placements")?,
        zip,
        bytes,
        report_digest: digest(&report_bytes),
    })
}

fn pcbway_page(upload: &str, redirect: &str) -> Result<String, FabError> {
    let refused = || FabError::Export("PCBWay answered with an address outside pcbway.com, so Kelvin did not open it".into());
    let absolute = if redirect.starts_with('/') && !redirect.starts_with("//") { resolve_location(upload, redirect).map_err(|_| refused())? } else { redirect.to_owned() };
    let rest = absolute.strip_prefix("https://").or_else(|| absolute.strip_prefix("http://")).ok_or_else(refused)?;
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default().to_ascii_lowercase();
    let plain = absolute.chars().all(|c| c.is_ascii_graphic() && c != '\\');
    if !plain || !(host == "pcbway.com" || host.strip_suffix(".pcbway.com").is_some_and(|sub| !sub.is_empty() && sub.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.'))) {
        return Err(refused());
    }
    Ok(format!("https://{rest}"))
}

fn upload(address: &str, staged: &Staged) -> Result<String, FabError> {
    let boundary = format!("kelvin-{}", digest(&staged.bytes));
    let name = staged.zip_name().replace(['"', '\r', '\n'], "-");
    let mut body = Vec::with_capacity(staged.bytes.len() + 1024);
    for (field, value) in [("boardWidth", staged.width_mm.to_string()), ("boardHeight", staged.height_mm.to_string()), ("boardLayer", staged.copper_layers.to_string())] {
        body.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{field}\"\r\n\r\n{value}\r\n").as_bytes());
    }
    body.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"upload[file]\"; filename=\"{name}\"\r\nContent-Type: application/zip\r\n\r\n").as_bytes());
    body.extend_from_slice(&staged.bytes);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    let headers = [("Content-Type".to_owned(), format!("multipart/form-data; boundary={boundary}"))];
    let (status, reply) = post_bytes(address, &headers, &body).map_err(|error| FabError::Export(error.message().to_owned()))?;
    if !(200..300).contains(&status) {
        return Err(FabError::Export(format!("PCBWay answered with HTTP status {status}")));
    }
    let reply: Value = serde_json::from_slice(&reply).map_err(|_| FabError::Export("PCBWay's answer was not the expected one".into()))?;
    pcbway_page(address, reply["redirect"].as_str().ok_or_else(|| FabError::Export("PCBWay's answer named no page to open".into()))?)
}

pub fn send_to_pcbway(staged: &Staged) -> Result<String, FabError> {
    if staged.house != House::Pcbway {
        return Err(FabError::Invalid("this export is not for PCBWay".into()));
    }
    upload(PCBWAY_UPLOAD, staged)
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    use super::*;
    use crate::fab::bundle::{build, Options};

    fn exported(name: &str) -> (PathBuf, PathBuf) {
        let (_, board) = crate::fab::house_rules::tests::board(name, None, &[]);
        let directory = crate::test_ref::scratch(name);
        let file = directory.join("r.kicad_pcb");
        fs::write(&file, crate::pcb::write_board(&board)).unwrap();
        let built = build(&Options { house: House::Pcbway, board: file.clone(), out: directory.join("out"), check_zones: false, smd_only: false, drc: false }).unwrap();
        (built.report, file)
    }

    fn server(reply: &'static str) -> (String, std::thread::JoinHandle<Vec<u8>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/Common/KiCadUpFile/", listener.local_addr().unwrap());
        let served = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream);
            let mut length = 0;
            let mut line = String::new();
            while reader.read_line(&mut line).unwrap() > 2 {
                if let Some(value) = line.strip_prefix("Content-Length: ") {
                    length = value.trim().parse().unwrap();
                }
                line.clear();
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            write!(reader.get_mut(), "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{reply}", reply.len()).unwrap();
            body
        });
        (address, served)
    }

    #[test]
    fn pcbway_receives_the_staged_zip_with_the_board_size_and_layers() {
        let (report, board) = exported("order-upload");
        let staged = stage(&report, &board).unwrap();
        let (address, served) = server(r#"{"redirect":"http://www.pcbway.com/orderonline.aspx?id=7"}"#);
        assert_eq!(upload(&address, &staged).unwrap(), "https://www.pcbway.com/orderonline.aspx?id=7");
        let body = served.join().unwrap();
        let text = String::from_utf8_lossy(&body);
        for (field, value) in [("boardWidth", "40"), ("boardHeight", "30"), ("boardLayer", "2")] {
            assert!(text.contains(&format!("name=\"{field}\"\r\n\r\n{value}\r\n")), "{field}: {text}");
        }
        assert!(text.contains("name=\"upload[file]\"; filename=\"r-pcbway-gerbers.zip\""), "{text}");
        let zip = fs::read(&staged.zip).unwrap();
        assert!(body.windows(zip.len()).any(|part| part == zip), "the body does not hold the ZIP");
    }

    #[test]
    fn a_page_outside_pcbway_is_not_opened() {
        for redirect in ["https://pcbway.com.evil.test/", "https://evilpcbway.com/", "https://www.pcbway.com@evil.test/", "https://evil.test\\@www.pcbway.com/", "//evil.test/", "file:///etc/passwd"] {
            assert!(pcbway_page(PCBWAY_UPLOAD, redirect).is_err(), "{redirect}");
        }
        assert_eq!(pcbway_page(PCBWAY_UPLOAD, "/quote?id=1").unwrap(), "https://www.pcbway.com/quote?id=1");
    }

    #[test]
    fn an_export_whose_board_or_zip_changed_is_not_staged() {
        let (report, board) = exported("order-stale");
        let staged = stage(&report, &board).unwrap();
        let zip = fs::read(&staged.zip).unwrap();
        fs::write(&staged.zip, b"other").unwrap();
        assert!(stage(&report, &board).is_err());
        fs::write(&staged.zip, zip).unwrap();
        let text = fs::read_to_string(&board).unwrap();
        fs::write(&board, format!("{text}\n")).unwrap();
        assert!(stage(&report, &board).is_err());
    }
}
