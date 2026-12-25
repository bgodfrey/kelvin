use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};

use super::*;
use crate::pcb::model3d::resolver::ModelOrigin;
use crate::project::backup::sha256_hex;

const CUBE: &[u8] = include_bytes!("step/cube.step");

struct Served {
    body: Vec<u8>,
    sha256: String,
}

fn serve(files: HashMap<String, Served>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a local port");
    let port = listener.local_addr().expect("an address").port();
    let base = format!("http://127.0.0.1:{port}/files/");
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream);
            let mut request = String::new();
            if reader.read_line(&mut request).is_err() {
                continue;
            }
            let mut line = String::new();
            while reader.read_line(&mut line).is_ok_and(|read| read > 2) {
                line.clear();
            }
            let target = request.split_whitespace().nth(1).unwrap_or("");
            let relative = target.trim_start_matches("/files/").split("/raw?").next().unwrap_or("").replace("%2F", "/");
            let mut stream = reader.into_inner();
            let moved = |location: String| format!("HTTP/1.1 302 Found\r\nLocation: {location}\r\nContent-Length: 0\r\n\r\n").into_bytes();
            let reply = match (relative.as_str(), files.get(&relative)) {
                ("Lib.3dshapes/Moved.step", _) => moved("/files/Lib.3dshapes%2FCube.step/raw?ref=10.0.8".to_owned()),
                ("Lib.3dshapes/Away.step", _) => moved(format!("http://localhost:{port}/files/Lib.3dshapes%2FCube.step/raw?ref=10.0.8")),
                ("Lib.3dshapes/PortHop.step", _) => moved(format!("http://127.0.0.1:{}/files/Lib.3dshapes%2FCube.step/raw?ref=10.0.8", port.wrapping_add(1))),
                ("Lib.3dshapes/Sizeless.step", Some(file)) => {
                    let mut head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nx-gitlab-content-sha256: {}\r\n\r\n", file.body.len(), file.sha256).into_bytes();
                    head.extend_from_slice(&file.body);
                    head
                }
                (_, Some(file)) => {
                    let mut head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nx-gitlab-size: {}\r\nx-gitlab-content-sha256: {}\r\n\r\n", file.body.len(), file.body.len(), file.sha256).into_bytes();
                    head.extend_from_slice(&file.body);
                    head
                }
                (_, None) => b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n".to_vec(),
            };
            let _ = stream.write_all(&reply);
        }
    });
    base
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kelvin-stock-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    dir
}

fn wanted(relative: &str, names: &[&str]) -> Wanted {
    Wanted { relative: relative.to_owned(), names: names.iter().map(|name| (*name).to_owned()).collect(), parts: vec!["U1".to_owned()] }
}

fn leftovers(dir: &Path) -> Vec<String> {
    let mut found = Vec::new();
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        if entry.path().is_dir() {
            found.extend(leftovers(&entry.path()));
        } else if entry.file_name().to_string_lossy().contains(PARTIAL) {
            found.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    found
}

#[test]
fn a_fetch_keeps_only_verified_readable_models_and_the_board_then_finds_them() {
    let good = sha256_hex(CUBE);
    let junk = b"ISO-10303-21; not a model".to_vec();
    let mut files = HashMap::new();
    files.insert("Lib.3dshapes/Cube.step".to_owned(), Served { body: CUBE.to_vec(), sha256: good.clone() });
    files.insert("Lib.3dshapes/Twin.step".to_owned(), Served { body: CUBE.to_vec(), sha256: good.clone() });
    files.insert("Lib.3dshapes/Tampered.step".to_owned(), Served { body: CUBE.to_vec(), sha256: sha256_hex(b"other") });
    files.insert("Lib.3dshapes/Junk.step".to_owned(), Served { sha256: sha256_hex(&junk), body: junk });
    files.insert("Lib.3dshapes/Sizeless.step".to_owned(), Served { body: CUBE.to_vec(), sha256: good.clone() });
    let source = Source { base: serve(files), tag: LIBRARY_TAG.to_owned() };
    let dir = scratch("fetch");
    let plan = Plan {
        wanted: vec![wanted("Lib.3dshapes/Cube.step", &["Cube.step"]), wanted("Lib.3dshapes/Twin.wrl", &[]), wanted("Lib.3dshapes/Tampered.step", &[]), wanted("Lib.3dshapes/Junk.step", &[]), wanted("Lib.3dshapes/Gone.step", &[]), wanted("Lib.3dshapes/Sizeless.step", &[]), wanted("Lib.3dshapes/Away.step", &[]), wanted("Lib.3dshapes/Moved.step", &[]), wanted("Lib.3dshapes/Twin.step", &[])],
        unmatched: Vec::new(),
    };
    let steps = Mutex::new(Vec::new());
    let outcome = fetch(&plan, &source, &dir, &[], &AtomicBool::new(false), &|done, total| steps.lock().unwrap().push((done, total)));

    let fetched: Vec<&str> = outcome.fetched.iter().map(|file| file.relative.as_str()).collect();
    assert_eq!(fetched, ["Lib.3dshapes/Cube.step", "Lib.3dshapes/Twin.step", "Lib.3dshapes/Moved.step"], "a missing .wrl falls back to the .step of the same name, a file that two rows fetch counts once, and a redirect on the same host is followed");
    assert_eq!(outcome.fetched[0].sha256, good);
    let away = format!("the server sent the download on to http://localhost:{}", source.base.trim_start_matches("http://127.0.0.1:").trim_end_matches("/files/"));
    let reasons: Vec<(&str, &str)> = outcome.failed.iter().map(|(relative, reason)| (relative.as_str(), reason.as_str())).collect();
    assert_eq!(
        reasons,
        [
            ("Lib.3dshapes/Tampered.step", "the download does not match the library's checksum"),
            ("Lib.3dshapes/Junk.step", "the download is not a readable 3D model"),
            ("Lib.3dshapes/Gone.step", "not in KiCad's model library 10.0.8"),
            ("Lib.3dshapes/Sizeless.step", "the server sent no size"),
            ("Lib.3dshapes/Away.step", away.as_str()),
        ]
    );
    assert!(!outcome.offline());
    assert_eq!(outcome.lacked(), 1);
    assert_eq!(steps.lock().unwrap().last(), Some(&(9, 9)));
    assert!(leftovers(&dir).is_empty(), "{:?}", leftovers(&dir));
    assert!(!dir.join("Lib.3dshapes/Tampered.step").exists() && !dir.join("Lib.3dshapes/Junk.step").exists());

    let cache = ModelCache::new(None, &dir).with_stock_models(&dir);
    assert_eq!(cache.resolve_loadable("${ANT3DMDL}/Cube.step", &ModelOrigin::default()), Some(dir.join("Lib.3dshapes/Cube.step")), "a fetched name stands in for the private library's file");
    assert_eq!(cache.resolve_loadable("${KICAD10_3DMODEL_DIR}/Lib.3dshapes/Twin.wrl", &ModelOrigin::default()), Some(dir.join("Lib.3dshapes/Twin.step")));
    assert_eq!(cache.resolve_loadable("${ANT3DMDL}/Twin.step", &ModelOrigin::default()), None, "only names that the plan matched are taken");
    assert_eq!(ModelCache::new(None, &dir).resolve_loadable("${ANT3DMDL}/Cube.step", &ModelOrigin::default()), None, "KiCad's own resolution is unchanged");
    assert!(cache.absent_from_stock_library("Lib.3dshapes/Gone.step") && !cache.absent_from_stock_library("Lib.3dshapes/Junk.step"), "only a model the library lacks is kept out of the next plan");

    let again = fetch(&plan, &source, &dir, &[], &AtomicBool::new(false), &|_, _| {});
    assert_eq!((again.fetched.len(), again.present), (0, 4), "what is cached is not fetched again");

    assert_eq!(forget_absent(&dir).expect("the list is written"), 1);
    assert!(!ModelCache::new(None, &dir).with_stock_models(&dir).absent_from_stock_library("Lib.3dshapes/Gone.step"), "the remembered misses are forgotten without the models");
    assert_eq!(read_manifest(&dir).files.len(), 3);

    let size = cache_size(&dir);
    assert!(size > 2 * CUBE.len() as u64, "{size}");
    assert_eq!(clear(&dir).expect("the cache is cleared"), size);
    assert!(!dir.exists());
    assert_eq!(cache_size(&dir), 0);
}

#[test]
fn offline_a_fetch_writes_nothing_and_says_so() {
    let dir = scratch("offline");
    let source = Source { base: format!("https://{}/files/", crate::offline::SELF_TEST_HOST), tag: LIBRARY_TAG.to_owned() };
    crate::offline::forbid_network();
    let outcome = fetch(&Plan { wanted: vec![wanted("Lib.3dshapes/Cube.step", &["Cube.step"])], unmatched: Vec::new() }, &source, &dir, &[], &AtomicBool::new(false), &|_, _| {});
    assert!(outcome.offline(), "{outcome:?}");
    assert!(outcome.failed[0].1.contains(crate::offline::REFUSAL), "{outcome:?}");
    assert!(!dir.exists());
}

#[test]
fn a_private_model_name_finds_the_stock_model_of_the_footprint_with_that_name() {
    let root = scratch("footprints");
    let library = root.join("Resistor_SMD.pretty");
    fs::create_dir_all(&library).unwrap();
    fs::write(library.join("R_0402_1005Metric.kicad_mod"), "(footprint \"R_0402_1005Metric\"\n\t(model \"${KICAD10_3DMODEL_DIR}/Resistor_SMD.3dshapes/R_0402_1005Metric.step\"\n\t\t(offset (xyz 0 0 0))))").unwrap();
    fs::write(library.join("Odd.kicad_mod"), "(footprint \"Odd\" (model \"${KICAD10_3DMODEL_DIR}/Resistor_SMD.3dshapes/Other.step\"))").unwrap();
    let libraries = footprint_libraries(&root);
    assert_eq!(stock_model_named(&libraries, "R_0402_1005Metric.step").as_deref(), Some("Resistor_SMD.3dshapes/R_0402_1005Metric.step"));
    assert_eq!(stock_model_named(&libraries, "R_0402_1005Metric.wrl").as_deref(), Some("Resistor_SMD.3dshapes/R_0402_1005Metric.wrl"));
    assert_eq!(stock_model_named(&libraries, "r_0402_1005metric.step"), None, "names match exactly");
    assert_eq!(stock_model_named(&libraries, "Odd.step"), None, "a footprint whose model has another name is no match");
    assert_eq!(Source::kicad().url("Resistor_SMD.3dshapes/R 1.step"), format!("{REPOSITORY}Resistor_SMD.3dshapes%2FR%201.step/raw?ref=10.0.8"));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn a_model_path_never_leaves_the_cache_folder_and_a_download_has_a_size_cap() {
    let dir = scratch("escape");
    for relative in ["C:/x/y.step", "C:name.3dshapes/y.step", "/abs/y.step", "\\\\host\\share\\y.step", "Lib.3dshapes/../../y.step", "Lib.3dshapes//y.step"] {
        assert!(!is_plain_relative(relative), "{relative}");
        assert_eq!(store(&dir, relative, CUBE), Err("the model path leaves the cache folder".to_owned()), "{relative}");
    }
    assert!(is_plain_relative("Lib.3dshapes/Cube.step"));
    assert_eq!(stock_model_named(&[dir.clone()], "C:R.step"), None);

    let mut files = HashMap::new();
    files.insert("Lib.3dshapes/Cube.step".to_owned(), Served { body: CUBE.to_vec(), sha256: sha256_hex(CUBE) });
    let source = Source { base: serve(files), tag: LIBRARY_TAG.to_owned() };
    let error = crate::http_lib::transport::get_from_one_host(&source.url("Lib.3dshapes/Cube.step"), 100, &AtomicBool::new(false)).expect_err("the cap holds");
    assert_eq!(error.message(), "the server sent more than 100 bytes");
    let hop = crate::http_lib::transport::get_from_one_host(&source.url("Lib.3dshapes/PortHop.step"), MAX_MODEL_BYTES, &AtomicBool::new(false)).expect_err("another port is another server");
    assert!(hop.message().starts_with("the server sent the download on to http://127.0.0.1:"), "{hop}");
    assert!(!dir.exists());
}

#[test]
fn a_cancel_stops_a_download_that_is_still_coming_in() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a local port");
    let base = format!("http://{}/files/", listener.local_addr().expect("an address"));
    std::thread::spawn(move || {
        let Some(Ok(stream)) = listener.incoming().next() else { return };
        let mut reader = BufReader::new(stream);
        let mut line = String::new();
        while reader.read_line(&mut line).is_ok_and(|read| read > 2) {
            line.clear();
        }
        let mut stream = reader.into_inner();
        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 1000000\r\n\r\n");
        while stream.write_all(b"x").is_ok() {
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
    });
    let source = Source { base, tag: LIBRARY_TAG.to_owned() };
    let dir = scratch("cancel");
    let cancel = AtomicBool::new(false);
    let plan = Plan { wanted: vec![wanted("Lib.3dshapes/Trickle.step", &[])], unmatched: Vec::new() };
    let started = std::time::Instant::now();
    let outcome = std::thread::scope(|scope| {
        let running = scope.spawn(|| fetch(&plan, &source, &dir, &[], &cancel, &|_, _| {}));
        std::thread::sleep(std::time::Duration::from_millis(500));
        cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        running.join().expect("the fetch returns")
    });
    assert!(started.elapsed() < std::time::Duration::from_secs(2), "{:?}", started.elapsed());
    assert!(outcome.cancelled && outcome.fetched.is_empty(), "{outcome:?}");
    assert!(outcome.failed[0].1.contains("the download was stopped"), "{outcome:?}");
    assert!(leftovers(&dir).is_empty());
}

#[test]
fn a_cancel_stops_a_download_whose_server_never_finishes_the_tls_handshake() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a local port");
    let url = format!("https://{}/files/Lib.3dshapes/Silent.step", listener.local_addr().expect("an address"));
    std::thread::spawn(move || {
        let held = listener.incoming().next();
        std::thread::sleep(std::time::Duration::from_secs(10));
        drop(held);
    });
    let cancel = AtomicBool::new(false);
    let started = std::time::Instant::now();
    let error = std::thread::scope(|scope| {
        let running = scope.spawn(|| crate::http_lib::transport::get_from_one_host(&url, MAX_MODEL_BYTES, &cancel));
        std::thread::sleep(std::time::Duration::from_millis(300));
        cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        running.join().expect("the fetch returns").expect_err("a stopped download")
    });
    assert!(started.elapsed() < std::time::Duration::from_secs(2), "{:?}", started.elapsed());
    assert_eq!(error.message(), "the download was stopped");
}
