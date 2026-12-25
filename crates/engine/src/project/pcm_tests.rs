use std::path::{Path, PathBuf};

use super::backup::sha256_hex;
use super::pcm::{ContentManager, PackageState, prepare_package, repository_id, search_rank, split_archive_entry_name, validate_json};
use super::pcm_data::{Package, PackageType};
use super::platform::LocalTime;
use super::zip::ZipWriter;

thread_local! {
    static BASE: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

fn url(path: &Path) -> String {
    if let Some(base) = BASE.with(|base| base.borrow().clone()) {
        return format!("{base}/{}", path.file_name().expect("a file name").to_string_lossy());
    }
    format!("file:///{}", path.to_string_lossy().replace('\\', "/").trim_start_matches('/'))
}

fn package_zip(identifier: &str, version: &str, files: &[(&str, &str)]) -> Vec<u8> {
    let mut zip = ZipWriter::new(Vec::new());
    let time = LocalTime { year: 2026, month: 11, day: 17, hour: 12, minute: 0, second: 0 };
    let metadata = serde_json::json!({
        "$schema": "https://go.kicad.org/pcm/schemas/v1",
        "name": "Fancy Footprints",
        "description": "Footprints for fancy parts",
        "description_full": "A library of footprints.",
        "identifier": identifier,
        "type": "library",
        "author": { "name": "A. Maker", "contact": { "web": "https://example.org" } },
        "license": "CC-BY-SA-4.0",
        "resources": {},
        "versions": [{ "version": version, "status": "stable", "kicad_version": "8.0" }],
    });
    zip.add("metadata.json", time, metadata.to_string().as_bytes()).unwrap();
    for (name, text) in files {
        zip.add(name, time, text.as_bytes()).unwrap();
    }
    zip.finish().unwrap()
}

fn version(v: &str, status: &str, kicad: &str, archive: Option<(&Path, &[u8])>) -> serde_json::Value {
    let mut js = serde_json::json!({ "version": v, "status": status, "kicad_version": kicad });
    if let Some((path, bytes)) = archive {
        js["download_url"] = url(path).into();
        js["download_sha256"] = sha256_hex(bytes).into();
        js["download_size"] = (bytes.len() as u64).into();
    }
    js
}

struct Fixture {
    root: PathBuf,
    repository_url: String,
    v1: Vec<u8>,
    v2: Vec<u8>,
}

fn repository(name: &str) -> Fixture {
    let root = crate::test_ref::scratch(name);
    let repo = root.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    let v1 = package_zip("org.example.fancy", "1.0.0", &[("footprints/Fancy.pretty/A.kicad_mod", "(footprint \"A\")"), ("footprints/user.txt", "one")]);
    let v2 = package_zip("org.example.fancy", "1.1.0", &[("footprints/Fancy.pretty/A.kicad_mod", "(footprint \"A2\")"), ("footprints/user.txt", "two")]);
    std::fs::write(repo.join("fancy-1.0.0.zip"), &v1).unwrap();
    std::fs::write(repo.join("fancy-1.1.0.zip"), &v2).unwrap();
    let packages = serde_json::json!({ "packages": [
        {
            "name": "Fancy Footprints",
            "description": "Footprints for fancy parts",
            "description_full": "A library of footprints.",
            "identifier": "org.example.fancy",
            "type": "library",
            "author": { "name": "A. Maker", "contact": {} },
            "license": "CC-BY-SA-4.0",
            "resources": { "homepage": "https://example.org/fancy" },
            "tags": ["footprints", "connectors"],
            "keep_on_update": ["^footprints/org_example_fancy/user\\.txt$"],
            "versions": [
                version("1.0.0", "stable", "8.0", Some((&repo.join("fancy-1.0.0.zip"), &v1))),
                version("1.1.0", "stable", "9.0", Some((&repo.join("fancy-1.1.0.zip"), &v2))),
                version("2.0.0", "testing", "11.0", None),
            ],
        },
        {
            "name": "Fab Exporter",
            "description": "Exports for a fab",
            "description_full": "Writes the files a fab asks for.",
            "identifier": "org.example.fab",
            "type": "plugin",
            "category": "fab",
            "author": { "name": "B. Fab", "contact": {} },
            "license": "MIT",
            "resources": {},
            "versions": [version("0.3", "stable", "10.0", None)],
        },
        {
            "name": "Old Theme",
            "description": "A colour theme",
            "description_full": "Colours.",
            "identifier": "org.example.theme",
            "type": "colortheme",
            "author": { "name": "C. Old", "contact": {} },
            "license": "MIT",
            "resources": {},
            "versions": [version("1.0", "stable", "5.1", None)],
        },
    ]});
    let packages_text = serde_json::to_string_pretty(&packages).unwrap();
    std::fs::write(repo.join("packages.json"), &packages_text).unwrap();
    let repository = serde_json::json!({
        "$schema": "https://go.kicad.org/pcm/schemas/v1#/definitions/Repository",
        "name": "Example repository",
        "maintainer": { "name": "Example", "contact": {} },
        "packages": { "url": url(&repo.join("packages.json")), "sha256": sha256_hex(packages_text.as_bytes()), "update_timestamp": 1_763_000_000u64 },
    });
    std::fs::write(repo.join("repository.json"), serde_json::to_string_pretty(&repository).unwrap()).unwrap();
    Fixture { repository_url: url(&repo.join("repository.json")), root, v1, v2 }
}

fn serve(directory: PathBuf) -> (String, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a free local port");
    let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let served = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = served.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let mut request = vec![0u8; 4096];
            let read = stream.read(&mut request).unwrap_or(0);
            let head = String::from_utf8_lossy(&request[..read]).into_owned();
            let target = head.split_whitespace().nth(1).unwrap_or("/").trim_start_matches('/').to_string();
            count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let reply = match std::fs::read(directory.join(&target)) {
                Ok(body) => [format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).into_bytes(), body].concat(),
                _ => b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
            };
            let _ = stream.write_all(&reply);
        }
    });
    (base, served)
}

fn manager(fixture: &Fixture) -> ContentManager {
    let (mut pcm, reports) = ContentManager::new(fixture.root.join("3rdparty"), fixture.root.join("settings"), fixture.root.join("cache"));
    assert!(reports.is_empty(), "{reports:?}");
    pcm.set_repository_list(&[("Example".into(), fixture.repository_url.clone())]);
    pcm
}

#[test]
fn a_repository_on_disk_caches_and_its_packages_prepare() {
    let fixture = repository("cache");
    let mut pcm = manager(&fixture);
    let id = repository_id(&fixture.repository_url);
    assert_eq!(id.len(), 16);
    pcm.cache_repository(&id).unwrap();
    let packages = pcm.repository_packages(&id);
    assert_eq!(packages.iter().map(|p| p.identifier.as_str()).collect::<Vec<_>>(), ["org.example.fancy", "org.example.fab", "org.example.theme"]);
    let fancy = &packages[0];
    assert_eq!(fancy.versions.iter().map(|v| v.version.as_str()).collect::<Vec<_>>(), ["2.0.0", "1.1.0", "1.0.0"]);
    assert_eq!(fancy.versions.iter().map(|v| v.compatible).collect::<Vec<_>>(), [false, true, true]);
    assert_eq!(packages[1].kind, PackageType::Fab);
    assert_eq!(packages[2].kind, PackageType::Colortheme);
    let cache = fixture.root.join("cache/pcm").join(&id);
    assert!(cache.join("repository.json").is_file() && cache.join("packages.json").is_file());
    assert!(std::fs::read_to_string(cache.join("packages.json")).unwrap().starts_with("{\n    \"packages\": [\n        {\n"));
    assert_eq!(pcm.package_state(&id, "org.example.fancy"), PackageState::Available);
    assert_eq!(pcm.package_state(&id, "org.example.missing"), PackageState::Unavailable);
    assert_eq!(pcm.package_state("", "org.example.fancy"), PackageState::Unavailable);

    let mut again = manager(&fixture);
    std::fs::write(fixture.root.join("repo/packages.json"), "not json").unwrap();
    again.cache_repository(&id).expect("the cached packages are current, so the broken file is not read");
    assert_eq!(again.repository_packages(&id).len(), 3);
}

#[test]
fn packages_install_update_keep_files_and_uninstall() {
    let fixture = repository("install");
    let mut pcm = manager(&fixture);
    let id = repository_id(&fixture.repository_url);
    let reports = pcm.download_and_install(&id, "org.example.fancy", "1.0.0", false).unwrap();
    assert!(reports.iter().all(|r| matches!(r, super::archiver::Report::Info(_))), "{reports:?}");
    let third = fixture.root.join("3rdparty");
    assert_eq!(std::fs::read_to_string(third.join("footprints/org_example_fancy/Fancy.pretty/A.kicad_mod")).unwrap(), "(footprint \"A\")");
    assert!(!third.join("metadata.json").exists());
    assert_eq!(pcm.package_state(&id, "org.example.fancy"), PackageState::UpdateAvailable);
    let fancy = pcm.repository_packages(&id)[0].clone();
    assert_eq!(pcm.package_update_version(&fancy).as_deref(), Some("1.1.0"));

    std::fs::write(third.join("footprints/org_example_fancy/user.txt"), "mine").unwrap();
    pcm.download_and_install(&id, "org.example.fancy", "1.1.0", true).unwrap();
    assert_eq!(std::fs::read_to_string(third.join("footprints/org_example_fancy/Fancy.pretty/A.kicad_mod")).unwrap(), "(footprint \"A2\")");
    assert_eq!(std::fs::read_to_string(third.join("footprints/org_example_fancy/user.txt")).unwrap(), "two");
    assert_eq!(pcm.package_state(&id, "org.example.fancy"), PackageState::Installed);

    pcm.set_pinned("org.example.fancy", true);
    pcm.save_installed_packages().unwrap();
    let saved = std::fs::read_to_string(fixture.root.join("settings/installed_packages.json")).unwrap();
    assert!(saved.starts_with("{\n    \"packages\": [\n        {\n            \"current_version\": \"1.1.0\",\n"), "{saved}");
    assert!(saved.contains("\"pinned\": true") && saved.contains("\"repository_name\": \"Example repository\""));
    let (reloaded, reports) = ContentManager::new(third.clone(), fixture.root.join("settings"), fixture.root.join("cache"));
    assert!(reports.is_empty());
    assert_eq!(reloaded.installed_packages().iter().map(|e| (e.package.identifier.as_str(), e.current_version.as_str(), e.pinned)).collect::<Vec<_>>(), [("org.example.fancy", "1.1.0", true)]);

    pcm.uninstall("org.example.fancy");
    assert!(!third.join("footprints/org_example_fancy").exists());
    assert!(pcm.installed_packages().is_empty());
    let _ = (&fixture.v1, &fixture.v2);
}

#[test]
fn package_icons_come_from_the_resources_zip_of_the_repository_and_from_the_installed_resources_folder() {
    let root = crate::test_ref::scratch("icons");
    let mut pcm = ContentManager::new(root.join("3rdparty"), root.join("settings"), root.join("cache")).0;
    pcm.set_repository_list(&[("Example".into(), "file:///none".into())]);
    let id = pcm.repositories[0].0.clone();
    let mut zip = ZipWriter::new(Vec::new());
    let time = LocalTime { year: 2026, month: 11, day: 21, hour: 12, minute: 0, second: 0 };
    zip.add("com.example.fancy/icon.png", time, b"png-one").unwrap();
    zip.add("com.example.fancy/readme.txt", time, b"text").unwrap();
    zip.add("com.example.fancy/deeper/icon.png", time, b"png-deep").unwrap();
    zip.add("icon.png", time, b"png-root").unwrap();
    let folder = pcm.cache_dir.join("pcm").join(&id);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("resources.zip"), zip.finish().unwrap()).unwrap();
    let icons = pcm.repository_package_icons(&id);
    assert_eq!(icons.keys().collect::<Vec<_>>(), ["com.example.fancy"]);
    assert_eq!(icons["com.example.fancy"], b"png-one");
    assert!(pcm.repository_package_icons("missing").is_empty());
    let installed = pcm.third_party.join("resources").join("com_example_other");
    std::fs::create_dir_all(&installed).unwrap();
    std::fs::write(installed.join("icon.png"), b"png-two").unwrap();
    std::fs::create_dir_all(pcm.third_party.join("resources").join("no_icon")).unwrap();
    assert_eq!(pcm.installed_package_icons().into_iter().collect::<Vec<_>>(), [("com.example.other".to_owned(), b"png-two".to_vec())]);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_wrong_hash_refuses_the_archive() {
    let fixture = repository("hash");
    std::fs::write(fixture.root.join("repo/fancy-1.0.0.zip"), &fixture.v2).unwrap();
    let mut pcm = manager(&fixture);
    let id = repository_id(&fixture.repository_url);
    let error = pcm.download_and_install(&id, "org.example.fancy", "1.0.0", false).unwrap_err();
    assert!(error.to_string().starts_with("Downloaded archive hash for package Fancy Footprints does not match"), "{error}");
    assert!(!fixture.root.join("3rdparty/footprints/org_example_fancy").exists());
}

#[test]
fn install_from_file_reads_its_metadata_and_folders_without_records_count_as_installed() {
    let fixture = repository("file");
    let mut pcm = manager(&fixture);
    let archive = package_zip("org.example.local", "0.1", &[("symbols/Local.kicad_sym", "(kicad_symbol_lib)"), ("README.md", "root files stay out")]);
    let (package, update, _) = pcm.install_from_file(&archive).unwrap();
    assert_eq!((package.identifier.as_str(), update), ("org.example.local", false));
    assert!(fixture.root.join("3rdparty/symbols/org_example_local/Local.kicad_sym").is_file());
    assert!(!fixture.root.join("3rdparty/README.md").exists());
    assert_eq!(pcm.installed["org.example.local"].repository_name, "Local file");

    std::fs::create_dir_all(fixture.root.join("3rdparty/plugins/com_github_someone_tool")).unwrap();
    let (fresh, _) = ContentManager::new(fixture.root.join("3rdparty"), fixture.root.join("settings"), fixture.root.join("cache"));
    let found = &fresh.installed["com.github.someone.tool"];
    assert_eq!((found.current_version.as_str(), found.repository_name.as_str(), found.package.name.as_str()), ("0.0", "<unknown>", "com_github_someone_tool"));
}

#[test]
fn archive_entry_names_split_as_wx_filename_does() {
    assert_eq!(split_archive_entry_name("footprints\\a//./b.kicad_mod"), Some(vec!["footprints".into(), "a".into(), "b.kicad_mod".into()]));
    assert_eq!(split_archive_entry_name("footprints/../../evil"), None);
    assert_eq!(split_archive_entry_name("/etc/passwd"), None);
    assert_eq!(split_archive_entry_name("C:/evil"), None);
    assert_eq!(split_archive_entry_name("./"), None);
    assert_eq!(split_archive_entry_name(""), None);
}

#[test]
fn search_ranks_and_versions_follow_kicad() {
    let mut package: Package = serde_json::from_value(serde_json::json!({
        "name": "Fancy Footprints", "description": "Footprints for fancy parts", "description_full": "",
        "identifier": "org.example.fancy", "type": "library", "author": { "name": "A. Maker", "contact": {} },
        "license": "MIT", "resources": {}, "tags": ["footprints"],
        "versions": [
            { "version": "1.2", "status": "stable", "kicad_version": "10.0", "kicad_version_max": "10.0.7" },
            { "version": "1.10", "status": "stable", "kicad_version": "10.0.8", "platforms": ["plan9"] },
            { "version": "1.2", "version_epoch": 1, "status": "stable", "kicad_version": "6" },
        ],
    }))
    .unwrap();
    prepare_package(&mut package);
    assert_eq!(package.versions.iter().map(|v| (v.parsed_version, v.compatible)).collect::<Vec<_>>(), [((1, 1, 2, 0), true), ((0, 1, 10, 0), false), ((0, 1, 2, 0), false)]);
    assert_eq!(search_rank(&package, "org.example.fancy"), 10000 + 1000);
    assert_eq!(search_rank(&package, "Fancy footprints"), 500 * 2 + 100 + 10 * 2);
    assert_eq!(search_rank(&package, "mit"), 0);
    assert_eq!(search_rank(&package, "MIT"), 0);
}

#[test]
fn a_repository_on_a_local_http_server_caches_installs_and_reports_a_missing_file() {
    let listener_dir = crate::test_ref::scratch("http-serve");
    let (base, served) = serve(listener_dir.clone());
    BASE.with(|slot| *slot.borrow_mut() = Some(base.clone()));
    let fixture = repository("http");
    BASE.with(|slot| *slot.borrow_mut() = None);
    for entry in std::fs::read_dir(fixture.root.join("repo")).unwrap() {
        let entry = entry.unwrap();
        std::fs::copy(entry.path(), listener_dir.join(entry.file_name())).unwrap();
    }
    let repository_url = format!("{base}/repository.json");
    let mut pcm = manager(&Fixture { root: fixture.root.clone(), repository_url: repository_url.clone(), v1: fixture.v1.clone(), v2: fixture.v2.clone() });
    let id = repository_id(&repository_url);
    pcm.cache_repository(&id).unwrap();
    assert_eq!(pcm.repository_packages(&id).len(), 3);
    pcm.download_and_install(&id, "org.example.fancy", "1.1.0", false).unwrap();
    let third = fixture.root.join("3rdparty");
    assert_eq!(std::fs::read_to_string(third.join("footprints/org_example_fancy/Fancy.pretty/A.kicad_mod")).unwrap(), "(footprint \"A2\")");
    assert!(served.load(std::sync::atomic::Ordering::SeqCst) >= 3, "the repository, the packages and the archive came over the socket");
    assert!(matches!(super::pcm::download(&format!("{base}/missing"), 1000), Err(super::pcm::PcmError::Download(_))));
    assert!(matches!(super::pcm::download(&format!("{base}/fancy-1.1.0.zip"), 10), Err(super::pcm::PcmError::TooLarge(_))));
    let _ = std::fs::remove_dir_all(&fixture.root);
    let _ = std::fs::remove_dir_all(&listener_dir);
}

#[test]
fn repository_and_package_files_are_checked_against_the_stock_schema_of_their_version() {
    let repository = serde_json::json!({
        "name": "Example repository",
        "maintainer": { "name": "Example", "contact": {} },
        "packages": { "url": "https://example.org/packages.json", "update_timestamp": 1_763_000_000u64 },
    });
    assert_eq!(validate_json(&repository, 1, "#/definitions/Repository"), Ok(()));
    let mut unnamed = repository.clone();
    unnamed.as_object_mut().unwrap().remove("name");
    let error = validate_json(&unnamed, 1, "#/definitions/Repository").unwrap_err();
    assert!(error.starts_with("At ") && error.contains("name"), "{error}");
    let packages = serde_json::json!({ "packages": [{
        "name": "Odd", "description": "d", "description_full": "d", "identifier": "org.example.odd", "type": "hologram",
        "author": { "name": "A", "contact": {} }, "license": "MIT", "resources": {},
        "versions": [{ "version": "1.0", "status": "stable", "kicad_version": "8.0" }],
    }]});
    let error = validate_json(&packages, 1, "#/definitions/PackageArray").unwrap_err();
    assert!(error.contains("At /packages/0/type, value:\n\"hologram\"\n"), "{error}");
}

#[test]
fn an_archive_whose_metadata_breaks_the_schema_is_refused_with_the_message_of_kicad() {
    let root = crate::test_ref::scratch("bad-metadata");
    let mut pcm = ContentManager::new(root.join("3rdparty"), root.join("settings"), root.join("cache")).0;
    let time = LocalTime { year: 2026, month: 11, day: 21, hour: 12, minute: 0, second: 0 };
    let mut zip = ZipWriter::new(Vec::new());
    let metadata = serde_json::json!({ "name": "Odd", "identifier": "org.example.odd", "type": "hologram" });
    zip.add("metadata.json", time, metadata.to_string().as_bytes()).unwrap();
    let error = pcm.install_from_file(&zip.finish().unwrap()).unwrap_err().to_string();
    assert!(error.starts_with("Unable to parse package metadata:\n\nAt "), "{error}");
    let _ = std::fs::remove_dir_all(&root);
}
