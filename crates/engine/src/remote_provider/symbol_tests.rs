use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::rc::Rc;
use std::cell::RefCell;

use super::metadata::RemoteProviderMetadata;
use super::models::{PartAsset, PartManifest};
use super::settings::RemoteProviderSettings;
use super::symbol_import::{
    FetchResponse, ImportContext, ImportJob, SymbolDownloadManager, build_remote_lib_id, ensure_remote_destination_root, ensure_remote_library_entry, load_remote_symbol_from_payload,
    remote_library_prefix, sanitize_remote_file_component, save_remote_symbol_to_library, write_remote_binary_file,
};
use crate::project::backup::sha256_hex;
use crate::project::library_table::{LibraryTable, LibraryTableType};
use crate::sch::field::FieldId;
use crate::sch::parse_symbol_lib;

fn symbol_payload(name: &str) -> String {
    format!(
        "(kicad_symbol_lib (version 20220914) (generator kicad_symbol_editor)\n\
         \x20 (symbol \"{name}\" (in_bom yes) (on_board yes)\n\
         \x20   (property \"Reference\" \"R\" (at 0 0 0)\n\
         \x20     (effects (font (size 1.27 1.27)))\n\
         \x20   )\n\
         \x20   (property \"Value\" \"{name}\" (at 0 0 0)\n\
         \x20     (effects (font (size 1.27 1.27)))\n\
         \x20   )\n\
         \x20   (property \"Footprint\" \"\" (at 0 0 0)\n\
         \x20     (effects (font (size 1.27 1.27)) hide)\n\
         \x20   )\n\
         \x20   (property \"Datasheet\" \"\" (at 0 0 0)\n\
         \x20     (effects (font (size 1.27 1.27)) hide)\n\
         \x20   )\n\
         \x20   (symbol \"{name}_0_1\"\n\
         \x20     (rectangle (start -1.27 -1.27) (end 1.27 1.27)\n\
         \x20       (stroke (width 0) (type default))\n\
         \x20       (fill (type background))\n\
         \x20     )\n\
         \x20   )\n\
         \x20   (symbol \"{name}_1_1\"\n\
         \x20     (pin passive line (at -3.81 0 0) (length 2.54)\n\
         \x20       (name \"PIN\" (effects (font (size 1.27 1.27))))\n\
         \x20       (number \"1\" (effects (font (size 1.27 1.27))))\n\
         \x20     )\n\
         \x20   )\n\
         \x20 )\n\
         )\n"
    )
}

fn provider() -> RemoteProviderMetadata {
    RemoteProviderMetadata { provider_name: "Acme".into(), provider_version: "1.0.0".into(), api_base_url: "https://provider.example.test/api".into(), max_download_bytes: 4096, parts_v1: true, direct_downloads_v1: true, ..RemoteProviderMetadata::default() }
}

fn asset(kind: &str, name: &str, content_type: &str, payload: &[u8], url: &str, library: &str, target: &str) -> PartAsset {
    PartAsset {
        asset_type: kind.into(),
        name: name.into(),
        target_library: library.into(),
        target_name: target.into(),
        content_type: content_type.into(),
        size_bytes: payload.len() as i64,
        sha256: sha256_hex(payload),
        download_url: format!("https://provider.example.test/downloads/{url}"),
        required: false,
    }
}

const FOOTPRINT_0603: &str = "(module \"R_0603_1608Metric\" (layer \"F.Cu\"))\n";
const FOOTPRINT_0805: &str = "(module \"R_0805_2012Metric\" (layer \"F.Cu\"))\n";

fn context() -> ImportContext {
    ImportContext { symbol_name: "R".into(), library_name: "Device".into() }
}

fn settings(directory: &Path) -> RemoteProviderSettings {
    RemoteProviderSettings { destination_dir: directory.to_string_lossy().into_owned(), library_prefix: "testremote".into(), add_to_global_table: true, ..RemoteProviderSettings::default() }
}

fn downloader(symbol: String) -> SymbolDownloadManager {
    SymbolDownloadManager::with_handler(Box::new(move |url| {
        let (content_type, payload) = if url.ends_with("acme-res-10k.kicad_sym") {
            ("application/x-kicad-symbol", symbol.clone())
        } else if url.ends_with("R_0805.kicad_mod") {
            ("application/x-kicad-footprint", FOOTPRINT_0805.to_owned())
        } else {
            ("application/x-kicad-footprint", FOOTPRINT_0603.to_owned())
        };
        Ok(FetchResponse { status_code: 200, content_type: content_type.into(), payload: payload.into_bytes() })
    }))
}

fn job(directory: &Path, symbol: String) -> ImportJob {
    ImportJob { downloader: downloader(symbol), settings: settings(directory), variables: BTreeMap::new(), registrar: None }
}

fn manifest(symbol: &str) -> PartManifest {
    PartManifest {
        part_id: "acme-res-10k".into(),
        display_name: "RC0603FR-0710KL".into(),
        assets: vec![
            asset("symbol", "acme-res-10k.kicad_sym", "application/x-kicad-symbol", symbol.as_bytes(), "acme-res-10k.kicad_sym", "Device", "R"),
            asset("footprint", "R_0603.pretty", "application/x-kicad-footprint", FOOTPRINT_0603.as_bytes(), "R_0603.kicad_mod", "Resistor_SMD", "R_0603_1608Metric"),
        ],
        ..PartManifest::default()
    }
}

fn footprint_field(path: &Path, name: &str) -> (String, Vec<String>) {
    let library = parse_symbol_lib(&std::fs::read_to_string(path).unwrap()).unwrap();
    let symbol = library.symbol(name).expect("the symbol is in the library");
    (symbol.field(FieldId::Footprint).unwrap().text.text.clone(), symbol.fp_filters.clone())
}

#[test]
fn an_import_writes_the_symbol_library_and_the_footprint_and_links_the_footprint_to_the_symbol() {
    let directory = crate::test_ref::scratch("import");
    let symbol = symbol_payload("R");
    let mut job = job(&directory, symbol.clone());
    let imported = job.import(&provider(), &context(), &manifest(&symbol), false).expect("the import runs").expect("a symbol was imported");
    assert_eq!((imported.nickname.as_str(), imported.symbol_name.as_str()), ("testremote_device", "R"));
    let symbol_path = directory.join("symbols/testremote_device.kicad_sym");
    assert!(symbol_path.is_file());
    assert_eq!(std::fs::read_to_string(directory.join("footprints/testremote_resistor_smd.pretty/R_0603_1608Metric.kicad_mod")).unwrap(), FOOTPRINT_0603);
    assert_eq!(footprint_field(&symbol_path, "R").0, "testremote_resistor_smd:R_0603_1608Metric");
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn a_symbol_payload_without_the_expected_name_is_refused() {
    let directory = crate::test_ref::scratch("wrong-name");
    let mut job = job(&directory, symbol_payload("WrongName"));
    let error = job.import(&provider(), &context(), &manifest(&symbol_payload("R")), false).unwrap_err();
    assert!(error.contains("did not match") || error.contains("expected symbol"), "{error}");
    let mut job = ImportJob { downloader: SymbolDownloadManager::with_handler(Box::new(|url| Ok(FetchResponse { status_code: 200, content_type: if url.ends_with("kicad_sym") { "application/x-kicad-symbol" } else { "application/x-kicad-footprint" }.into(), payload: if url.ends_with("kicad_sym") { symbol_payload("WrongName").into_bytes() } else { FOOTPRINT_0603.as_bytes().to_vec() } }))), settings: settings(&directory), variables: BTreeMap::new(), registrar: None };
    let mut wrong = manifest(&symbol_payload("WrongName"));
    wrong.assets[0].sha256 = sha256_hex(symbol_payload("WrongName").as_bytes());
    wrong.assets[0].size_bytes = symbol_payload("WrongName").len() as i64;
    let error = job.import(&provider(), &context(), &wrong, false).unwrap_err();
    assert_eq!(error, "Downloaded symbol payload did not include expected symbol 'R'.");
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn the_first_footprint_is_the_link_and_the_others_are_filters_whatever_the_manifest_order() {
    let directory = crate::test_ref::scratch("filters");
    let symbol = symbol_payload("R");
    let mut multi = manifest(&symbol);
    multi.assets.push(asset("footprint", "R_0805.pretty", "application/x-kicad-footprint", FOOTPRINT_0805.as_bytes(), "R_0805.kicad_mod", "Resistor_SMD", "R_0805_2012Metric"));
    let mut job = job(&directory, symbol);
    job.import(&provider(), &context(), &multi, false).unwrap();
    let (footprint, filters) = footprint_field(&directory.join("symbols/testremote_device.kicad_sym"), "R");
    assert_eq!(footprint, "testremote_resistor_smd:R_0603_1608Metric");
    assert_eq!(filters, ["R_0805_2012Metric"]);
    assert!(directory.join("footprints/testremote_resistor_smd.pretty/R_0805_2012Metric.kicad_mod").is_file());
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn a_symbol_without_a_footprint_keeps_the_downloaded_file_byte_for_byte() {
    let directory = crate::test_ref::scratch("raw");
    let symbol = symbol_payload("R");
    let mut only_symbol = manifest(&symbol);
    only_symbol.assets.truncate(1);
    job(&directory, symbol.clone()).import(&provider(), &context(), &only_symbol, true).unwrap().expect("placed");
    assert_eq!(std::fs::read_to_string(directory.join("symbols/testremote_device.kicad_sym")).unwrap(), symbol);
    let mut none = only_symbol.clone();
    none.assets.clear();
    assert_eq!(job_error(&directory, &none, true), "No symbol asset was available to place.");
    assert_eq!(job(&directory, symbol).import(&provider(), &context(), &none, false).unwrap(), None);
    let _ = std::fs::remove_dir_all(directory);
}

fn job_error(directory: &Path, manifest: &PartManifest, place: bool) -> String {
    job(directory, symbol_payload("R")).import(&provider(), &context(), manifest, place).unwrap_err()
}

#[test]
fn three_d_models_and_spice_files_go_to_their_own_folders_with_clean_names() {
    let directory = crate::test_ref::scratch("others");
    let symbol = symbol_payload("R");
    let mut multi = manifest(&symbol);
    multi.assets.truncate(1);
    multi.assets.push(asset("3dmodel", "R 0603.step", "application/step", b"STEP", "model.step", "", ""));
    multi.assets.push(asset("spice", "model", "text/plain", b".model r", "model.cir", "", ""));
    let downloader = SymbolDownloadManager::with_handler(Box::new(move |url| {
        let (content_type, payload): (&str, Vec<u8>) = if url.ends_with("kicad_sym") {
            ("application/x-kicad-symbol", symbol_payload("R").into_bytes())
        } else if url.ends_with("step") {
            ("application/step", b"STEP".to_vec())
        } else {
            ("text/plain", b".model r".to_vec())
        };
        Ok(FetchResponse { status_code: 200, content_type: content_type.into(), payload })
    }));
    let mut job = ImportJob { downloader, settings: settings(&directory), variables: BTreeMap::new(), registrar: None };
    job.import(&provider(), &context(), &multi, false).unwrap();
    assert_eq!(std::fs::read(directory.join("testremote_3d/R_0603.step")).unwrap(), b"STEP");
    assert_eq!(std::fs::read(directory.join("testremote_spice/model.cir")).unwrap(), b".model r");
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn an_import_with_library_tables_registers_each_library_and_saves_into_a_missing_library() {
    let directory = crate::test_ref::scratch("tables");
    let symbol = symbol_payload("R");
    let tables = directory.join("tables");
    std::fs::create_dir_all(&tables).unwrap();
    let registered: Rc<RefCell<Vec<(LibraryTableType, String)>>> = Rc::default();
    let log = registered.clone();
    let table_dir = tables.clone();
    let mut job = job(&directory.join("out"), symbol.clone());
    job.registrar = Some(Box::new(move |table_type, path, nickname| {
        log.borrow_mut().push((table_type, nickname.to_owned()));
        let (file, text) = match table_type {
            LibraryTableType::Footprint => ("fp-lib-table", format!("{}{}", path.display(), std::path::MAIN_SEPARATOR)),
            _ => ("sym-lib-table", path.display().to_string()),
        };
        ensure_remote_library_entry(&table_dir.join(file), table_type, nickname, &text)
    }));
    job.import(&provider(), &context(), &manifest(&symbol), false).unwrap().unwrap();
    assert_eq!(*registered.borrow(), [(LibraryTableType::Footprint, "testremote_resistor_smd".to_owned()), (LibraryTableType::Symbol, "testremote_device".to_owned())]);
    let symbols = LibraryTable::read(&tables.join("sym-lib-table"), LibraryTableType::Symbol).unwrap();
    assert_eq!(symbols.rows.len(), 1);
    let row = &symbols.rows[0];
    assert_eq!((row.nickname.as_str(), row.library_type.as_str(), row.description.as_str(), row.options.as_str()), ("testremote_device", "KiCad", "Remote download", ""));
    assert!(row.uri.ends_with("symbols/testremote_device.kicad_sym"), "{}", row.uri);
    let footprints = LibraryTable::read(&tables.join("fp-lib-table"), LibraryTableType::Footprint).unwrap();
    assert!(footprints.rows[0].uri.ends_with("testremote_resistor_smd.pretty/"), "{}", footprints.rows[0].uri);
    let saved = std::fs::read_to_string(directory.join("out/symbols/testremote_device.kicad_sym")).unwrap();
    assert!(saved.starts_with(&*crate::richio::text_mode("(kicad_symbol_lib\n\t(version 20251024)")) && saved.contains("testremote_resistor_smd:R_0603_1608Metric"), "{saved}");
    ensure_remote_library_entry(&tables.join("sym-lib-table"), LibraryTableType::Symbol, "testremote_device", "elsewhere.kicad_sym").unwrap();
    let moved = LibraryTable::read(&tables.join("sym-lib-table"), LibraryTableType::Symbol).unwrap();
    assert_eq!((moved.rows.len(), moved.rows[0].uri.as_str()), (1, "elsewhere.kicad_sym"), "an entry of the same name keeps its row and gets the new place");
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn saving_into_a_library_replaces_the_symbol_of_the_same_name_and_keeps_the_others() {
    let directory = crate::test_ref::scratch("save");
    let library = directory.join("lib.kicad_sym");
    let symbol_r = load_remote_symbol_from_payload(symbol_payload("R").as_bytes(), "R").unwrap();
    let symbol_c = load_remote_symbol_from_payload(symbol_payload("C").as_bytes(), "C").unwrap();
    save_remote_symbol_to_library(&library, symbol_r.clone()).unwrap();
    save_remote_symbol_to_library(&library, symbol_c).unwrap();
    let mut changed = symbol_r;
    changed.field_mut(FieldId::Value).unwrap().set_text("10k");
    save_remote_symbol_to_library(&library, changed).unwrap();
    let parsed = parse_symbol_lib(&std::fs::read_to_string(&library).unwrap()).unwrap();
    assert_eq!(parsed.symbols.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["C", "R"]);
    assert_eq!(parsed.symbol("R").unwrap().field(FieldId::Value).unwrap().text.text, "10k");
    assert_eq!(load_remote_symbol_from_payload(b"", "R").unwrap_err(), "Symbol payload was empty.");
    assert_eq!(load_remote_symbol_from_payload(symbol_payload("R").as_bytes(), "Q").unwrap_err(), "Symbol payload did not include the expected symbol.");
    assert!(load_remote_symbol_from_payload(b"(not a library", "R").unwrap_err().starts_with("Unable to decode the symbol payload"));
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn names_are_cleaned_for_files_and_libraries_and_the_destination_expands_its_variables() {
    assert_eq!(sanitize_remote_file_component("  Resistor SMD/0603  ", "x", true), "resistor_smd_0603");
    assert_eq!(sanitize_remote_file_component("R_0603.pretty", "x", false), "R_0603.pretty");
    assert_eq!(sanitize_remote_file_component("   ", "footprints", false), "footprints");
    assert_eq!(sanitize_remote_file_component("\u{c4}b-c", "x", true), "\u{e4}b-c");
    let prefix = |value: &str| remote_library_prefix(&RemoteProviderSettings { library_prefix: value.into(), ..RemoteProviderSettings::default() });
    assert_eq!((prefix("Vendor Parts").as_str(), prefix("").as_str()), ("vendor_parts", "remote"));
    let id = build_remote_lib_id("remote", "Resistor SMD", "R 0603");
    assert_eq!((id.lib_nickname.as_str(), id.item_name.as_str(), id.format().as_str()), ("remote_resistor_smd", "R_0603", "remote_resistor_smd:R_0603"));
    let directory = crate::test_ref::scratch("root");
    let variables = BTreeMap::from([("KIPRJMOD".to_owned(), directory.to_string_lossy().into_owned())]);
    let root = ensure_remote_destination_root(&RemoteProviderSettings::default(), &variables).unwrap();
    assert!(root.is_dir() && root.ends_with("RemoteLibrary"), "{}", root.display());
    let dotted = RemoteProviderSettings { destination_dir: format!("{}/a/../b", directory.display()), ..RemoteProviderSettings::default() };
    assert_eq!(ensure_remote_destination_root(&dotted, &variables).unwrap(), directory.join("b"));
    assert_eq!(write_remote_binary_file(&directory.join("x/y.bin"), b"").unwrap_err(), "Payload was empty.");
    write_remote_binary_file(&directory.join("x/y.bin"), b"data").unwrap();
    assert_eq!(std::fs::read(directory.join("x/y.bin")).unwrap(), b"data");
    let _ = std::fs::remove_dir_all(directory);
}

fn with_response(status_code: u16, content_type: &str, payload: &[u8]) -> SymbolDownloadManager {
    let (content_type, payload) = (content_type.to_owned(), payload.to_vec());
    SymbolDownloadManager::with_handler(Box::new(move |_| Ok(FetchResponse { status_code, content_type: content_type.clone(), payload: payload.clone() })))
}

#[test]
fn a_download_is_checked_for_size_digest_type_origin_status_and_budget_in_the_order_of_kicad() {
    let good = asset("footprint", "f", "application/x-kicad-footprint", FOOTPRINT_0603.as_bytes(), "f.kicad_mod", "", "");
    let ok = with_response(200, "application/x-kicad-footprint", FOOTPRINT_0603.as_bytes());
    assert_eq!(ok.download_and_verify(&provider(), &good, 4096).unwrap().payload, FOOTPRINT_0603.as_bytes());
    assert!(ok.download_and_verify(&provider(), &good, -1).is_ok(), "a negative budget is no limit");
    let check = |asset: &PartAsset, budget: i64| ok.download_and_verify(&provider(), asset, budget).unwrap_err();
    assert_eq!(check(&PartAsset { size_bytes: 0, ..good.clone() }, 4096), "Remote asset manifest declared an invalid size.");
    assert_eq!(check(&PartAsset { sha256: String::new(), ..good.clone() }, 4096), "Remote asset manifest must declare sha256 for URL-based downloads.");
    assert_eq!(check(&PartAsset { download_url: "http://provider.example.test/api/f".into(), ..good.clone() }, 4096), "Remote asset URL must use HTTPS unless allow_insecure_localhost is enabled for a loopback URL.");
    assert_eq!(check(&PartAsset { download_url: "https://evil.example.test/f".into(), ..good.clone() }, 4096), "Remote asset URL origin must match the selected provider.");
    assert_eq!(check(&good, 10), "Remote asset exceeds the provider download limit.");
    let panel = RemoteProviderMetadata { panel_url: "https://panel.example.test/app".into(), ..provider() };
    let from_panel = PartAsset { download_url: "https://panel.example.test/f".into(), ..good.clone() };
    assert!(ok.download_and_verify(&panel, &from_panel, 4096).is_ok(), "the panel origin is allowed too");
    let failing = |status, content_type: &str, payload: &[u8]| with_response(status, content_type, payload).download_and_verify(&provider(), &good, 4096).unwrap_err();
    assert_eq!(failing(404, "application/x-kicad-footprint", b""), "Remote download failed with HTTP 404.");
    assert_eq!(failing(302, "application/x-kicad-footprint", b""), "Remote download failed with HTTP 302.");
    assert_eq!(failing(200, "text/html", FOOTPRINT_0603.as_bytes()), "Remote asset content type did not match the manifest.");
    assert_eq!(failing(200, "application/x-kicad-footprint", b"short"), "Remote asset size did not match the manifest.");
    let other = FOOTPRINT_0603.replace('R', "Q");
    assert_eq!(failing(200, "application/x-kicad-footprint", other.as_bytes()), "Remote asset digest did not match the manifest.");
    let upper = PartAsset { sha256: good.sha256.to_uppercase(), ..good.clone() };
    assert!(ok.download_and_verify(&provider(), &upper, 4096).is_ok(), "the digest compares without case");
    let down = SymbolDownloadManager::with_handler(Box::new(|_| Err("Couldn't connect to server".into())));
    assert_eq!(down.download_and_verify(&provider(), &good, 4096).unwrap_err(), "Couldn't connect to server");
}

#[test]
fn the_default_download_handler_reads_the_type_from_a_local_server_and_follows_no_redirect() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let mut buffer = [0u8; 2048];
            let count = stream.read(&mut buffer).unwrap_or(0);
            let head = String::from_utf8_lossy(&buffer[..count]).into_owned();
            let reply = if head.starts_with("GET /api/moved ") {
                "HTTP/1.1 302 Found\r\nLocation: /api/f.kicad_mod\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_owned()
            } else {
                format!("HTTP/1.1 200 OK\r\nContent-Type: application/x-kicad-footprint\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{FOOTPRINT_0603}", FOOTPRINT_0603.len())
            };
            let _ = stream.write_all(reply.as_bytes());
        }
    });
    let local = RemoteProviderMetadata { api_base_url: format!("http://127.0.0.1:{port}/api"), allow_insecure_localhost: true, ..provider() };
    let mut good = asset("footprint", "f", "application/x-kicad-footprint", FOOTPRINT_0603.as_bytes(), "f", "", "");
    good.download_url = format!("http://127.0.0.1:{port}/api/f.kicad_mod");
    let manager = SymbolDownloadManager::default();
    assert_eq!(manager.download_and_verify(&local, &good, 4096).unwrap().content_type, "application/x-kicad-footprint");
    good.download_url = format!("http://127.0.0.1:{port}/api/moved");
    assert_eq!(manager.download_and_verify(&local, &good, 4096).unwrap_err(), "Remote download failed with HTTP 302.");
}
