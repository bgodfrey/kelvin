use std::path::Path;

use kelvin_engine::project::backup::sha256_hex;
use kelvin_engine::project::pcm::repository_id;
use kelvin_engine::project::platform::LocalTime;
use kelvin_engine::project::zip::ZipWriter;
use serde_json::{Value, json};

use super::{Category, Setup};
use crate::shell::{State, View};

pub(super) fn package_zip(identifier: &str, name: &str, version: &str, files: &[(&str, &str)]) -> Vec<u8> {
    let mut zip = ZipWriter::new(Vec::new());
    let time = LocalTime { year: 2026, month: 11, day: 17, hour: 12, minute: 0, second: 0 };
    let metadata = json!({
        "$schema": "https://go.kicad.org/pcm/schemas/v1",
        "name": name,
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
    for (file, text) in files {
        zip.add(file, time, text.as_bytes()).unwrap();
    }
    zip.finish().unwrap()
}

fn file_url(path: &Path) -> String {
    format!("file:///{}", path.to_string_lossy().replace('\\', "/").trim_start_matches('/'))
}

fn version(url: &dyn Fn(&str) -> String, repo: &Path, number: &str, status: &str, kicad: &str, archive: Option<&[u8]>) -> Value {
    let mut js = json!({ "version": number, "status": status, "kicad_version": kicad });
    if let Some(bytes) = archive {
        let file = format!("fancy-{number}.zip");
        std::fs::write(repo.join(&file), bytes).expect("the repository folder is writable");
        js["download_url"] = url(&file).into();
        js["download_sha256"] = sha256_hex(bytes).into();
        js["download_size"] = (bytes.len() as u64).into();
        js["install_size"] = (bytes.len() as u64 * 3).into();
    }
    js
}

fn package(identifier: &str, name: &str, kind: &str, description: &str, full: &str, author: &str, versions: Vec<Value>) -> Value {
    json!({
        "name": name,
        "description": description,
        "description_full": full,
        "identifier": identifier,
        "type": kind,
        "author": { "name": author, "contact": { "web": "https://example.org" } },
        "license": "CC-BY-SA-4.0",
        "resources": { "homepage": format!("https://example.org/{identifier}") },
        "tags": ["parts", "connectors"],
        "keep_on_update": ["^footprints/org_example_fancy/user\\.txt$"],
        "versions": versions,
    })
}

fn write_repository(root: &Path, url: &dyn Fn(&str) -> String) -> String {
    let repo = root.join("repo");
    std::fs::create_dir_all(&repo).expect("the repository folder is writable");
    let v1 = package_zip("org.example.fancy", "Fancy Footprints", "1.0.0", &[("footprints/Fancy.pretty/A.kicad_mod", "(footprint \"A\")"), ("footprints/user.txt", "one")]);
    let v2 = package_zip("org.example.fancy", "Fancy Footprints", "1.1.0", &[("footprints/Fancy.pretty/A.kicad_mod", "(footprint \"A2\")"), ("footprints/user.txt", "two")]);
    let fab = package("org.example.fab", "Fab Exporter", "plugin", "Exports for a fab", "Writes the files a fab asks for.", "B. Fab", vec![version(url, &repo, "0.3", "stable", "10.0", None)]);
    let mut fab = fab;
    fab["category"] = "fab".into();
    let packages = json!({ "packages": [
        package(
            "org.example.fancy",
            "Fancy Footprints",
            "library",
            "Footprints for fancy parts",
            "A library of footprints for connectors, headers and the other parts that a fancy board needs. Each footprint follows the IPC density level B land pattern.",
            "A. Maker",
            vec![
                version(url, &repo, "1.0.0", "stable", "8.0", Some(&v1)),
                version(url, &repo, "1.1.0", "stable", "9.0", Some(&v2)),
                version(url, &repo, "2.0.0", "testing", "11.0", None),
            ],
        ),
        package("org.example.connectors", "Connector Pack", "library", "Headers, sockets and card edges", "Pin headers, sockets and card edge connectors with 3D models.", "C. Pins", vec![version(url, &repo, "0.9.2", "stable", "8.0", None)]),
        package("org.example.symbols", "Symbols Pro", "library", "Analog and power symbols", "Symbols for amplifiers, regulators and references, drawn to the IEEE 315 style.", "D. Symbol", vec![version(url, &repo, "3.4.0", "stable", "9.0", None)]),
        fab,
        package("org.example.bom", "BOM Helper", "plugin", "Groups and prices a bill of materials", "Reads the schematic, groups the parts by value and writes a priced bill of materials.", "E. Parts", vec![version(url, &repo, "2.1.0", "stable", "8.0", None)]),
        package("org.example.midnight", "Midnight", "colortheme", "A dark color theme", "A dark color theme with low contrast copper layers.", "F. Dusk", vec![version(url, &repo, "1.0", "stable", "8.0", None)]),
        package("org.example.prices", "Supplier Prices", "datasource", "Live part prices", "A data source with supplier prices and stock for the parts of a design.", "G. Cost", vec![version(url, &repo, "0.2.0", "development", "9.0", None)]),
    ]});
    let packages_text = serde_json::to_string_pretty(&packages).expect("the packages serialize");
    std::fs::write(repo.join("packages.json"), &packages_text).expect("the repository folder is writable");
    let repository = json!({
        "$schema": "https://go.kicad.org/pcm/schemas/v2#/definitions/Repository",
        "schema_version": 2,
        "name": "Example repository",
        "maintainer": { "name": "Example", "contact": {} },
        "packages": { "url": url("packages.json"), "sha256": sha256_hex(packages_text.as_bytes()), "update_timestamp": 1_763_000_000u64 },
    });
    std::fs::write(repo.join("repository.json"), serde_json::to_string_pretty(&repository).expect("the repository serializes")).expect("the repository folder is writable");
    url("repository.json")
}

pub(super) fn local_setup(s: &mut State, name: &str) -> Setup {
    let scene_dir = crate::shell::scene_dir::SceneDir::new(name);
    let root = scene_dir.path().to_path_buf();
    s.manager.scene_dir = Some(scene_dir);
    let repo = root.join("repo");
    let url = write_repository(&root, &|file: &str| file_url(&repo.join(file)));
    Setup { third_party: root.join("3rdparty"), settings_dir: root.join("settings"), cache_dir: root.join("cache"), repositories: vec![("Example repository".to_owned(), url)] }
}

fn opened(s: &mut State, name: &str, installed: bool) {
    s.set_view(View::Board);
    let setup = local_setup(s, name);
    if installed {
        let (mut manager, _) = setup.manager();
        let id = repository_id(&setup.repositories[0].1);
        manager.cache_repository(&id).expect("the example repository reads");
        manager.download_and_install(&id, "org.example.fancy", "1.0.0", false).expect("the example package installs");
        manager.save_installed_packages().expect("the installed list saves");
    }
    s.open_pcm_with(setup);
}

pub(super) fn icon_png([body_x, body_y, body_z]: [u8; 3]) -> Vec<u8> {
    let mut data = Vec::new();
    let mut encoder = png::Encoder::new(&mut data, 48, 48);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().expect("the header writes");
    let mut pixels = Vec::with_capacity(48 * 48 * 4);
    for y in 0..48 {
        for x in 0..48 {
            let inside = (6..42).contains(&x) && (6..42).contains(&y);
            let ring = inside && !(14..34).contains(&x) || inside && !(14..34).contains(&y);
            pixels.extend_from_slice(&if !inside { [0, 0, 0, 0] } else if ring { [body_x, body_y, body_z, 255] } else { [255, 255, 255, 235] });
        }
    }
    writer.write_image_data(&pixels).expect("the pixels write");
    drop(writer);
    data
}

pub(super) fn write_icons(setup: &Setup, packages: &[(&str, [u8; 3])]) {
    let mut zip = ZipWriter::new(Vec::new());
    let time = LocalTime { year: 2026, month: 11, day: 21, hour: 12, minute: 0, second: 0 };
    for (package, body) in packages {
        zip.add(&format!("{package}/icon.png"), time, &icon_png(*body)).unwrap();
    }
    let folder = setup.cache_dir.join("pcm").join(repository_id(&setup.repositories[0].1));
    std::fs::create_dir_all(&folder).expect("the cache folder is writable");
    std::fs::write(folder.join("resources.zip"), zip.finish().unwrap()).expect("the resources file is writable");
}

pub fn open(s: &mut State) {
    s.set_view(View::Board);
    let setup = local_setup(s, "scene-open");
    write_icons(&setup, &[("org.example.fancy", [196, 90, 70]), ("org.example.connectors", [70, 140, 196]), ("org.example.fab", [90, 170, 110])]);
    s.open_pcm_with(setup);
}

pub fn details(s: &mut State) {
    opened(s, "scene-details", true);
    s.pcm_select_package("org.example.fancy");
    s.pcm_toggle_versions();
    s.pcm_show_all_versions();
}

pub fn pending(s: &mut State) {
    opened(s, "scene-pending", true);
    s.pcm_select_package("org.example.fancy");
    s.pcm_select_version("1.1.0");
    s.pcm_run_action(false);
    s.pcm_category(Category::Plugins);
    s.pcm_select_package("org.example.bom");
    s.pcm_run_action(false);
    s.pcm_category(Category::Pending);
}

pub fn progress(s: &mut State) {
    opened(s, "scene-progress", true);
    s.pcm_select_package("org.example.fancy");
    s.pcm_select_version("1.1.0");
    s.pcm_run_action(false);
    s.pcm_apply();
}

pub fn progress_failed(s: &mut State) {
    opened(s, "scene-progress-failed", true);
    s.pcm_select_package("org.example.fancy");
    s.pcm_select_version("1.1.0");
    s.pcm_run_action(false);
    s.pcm_category(Category::Plugins);
    s.pcm_select_package("org.example.bom");
    s.pcm_run_action(false);
    s.pcm_apply();
}

pub fn progress_download(s: &mut State) {
    opened(s, "scene-progress-download", true);
    let pcm = s.pcm.as_mut().expect("open");
    pcm.progress = Some(super::Progress {
        steps: vec![("Update Fancy Footprints".to_owned(), super::Step::Done), ("Install Connector Pack".to_owned(), super::Step::Running), ("Install BOM Helper".to_owned(), super::Step::Waiting)],
        reports: vec![kelvin_engine::project::archiver::Report::Info("Downloading package url: 'https://packages.example.org/connectors-0.9.2.zip'".to_owned())],
        finished: false,
        downloaded: 1_834_000,
        download_total: 4_562_000,
    });
}

pub fn repositories(s: &mut State) {
    opened(s, "scene-repositories", false);
    s.pcm_manage_open();
}

fn html_bom() -> kelvin_engine::project::pcm_data::Package {
    let mut package: kelvin_engine::project::pcm_data::Package = serde_json::from_value(json!({
        "name": "Interactive Html Bom",
        "description": "Generate interactive html BOM to assist with manual pcb assembly",
        "description_full": "This plugin generates a convenient Bill of Materials (BOM) listing with the ability to visually correlate and easily search for components and their placements on the PCB.",
        "identifier": "org.openscopeproject.InteractiveHtmlBom",
        "type": "plugin",
        "author": { "name": "qu1ck", "contact": { "email": "mail@qu1ck.org" } },
        "license": "MIT",
        "resources": { "Github": "https://github.com/openscopeproject/InteractiveHtmlBom" },
        "versions": [{
            "version": "2.13.0",
            "status": "stable",
            "kicad_version": "6.0",
            "kicad_version_max": "10",
            "platforms": ["linux", "macos", "windows"],
            "download_size": 154756u64,
            "install_size": 750417u64,
        }],
    }))
    .expect("the catalog entry parses");
    kelvin_engine::project::pcm::prepare_package(&mut package);
    package
}

fn without_wx(s: &mut State) {
    let pcm = s.pcm.as_mut().expect("open");
    pcm.probe = Some(super::preflight::Probe { interpreter: "python3".into(), python: Some((3, 13, 1)), wx: false, bridge: true, kikit: false });
    pcm.offer_python = true;
}

pub fn setup(s: &mut State) {
    opened(s, "scene-setup", false);
    let pcm = s.pcm.as_mut().expect("open");
    let repository_name = "KiCad official repository".to_owned();
    pcm.repository_rows = vec![super::Row { package: html_bom(), state: kelvin_engine::project::pcm::PackageState::Available, current: String::new(), update: None, pinned: false, repository_id: "official".to_owned(), repository_name }];
    s.pcm_category(Category::Plugins);
    without_wx(s);
}

pub fn trust(s: &mut State) {
    s.set_view(View::Board);
    let setup = local_setup(s, "scene-trust");
    let (mut manager, _) = setup.manager();
    let mut zip = ZipWriter::new(Vec::new());
    zip.add("plugins/__init__.py", LocalTime { year: 2026, month: 12, day: 29, hour: 12, minute: 0, second: 0 }, b"").expect("the archive writes");
    let package = html_bom();
    manager.install_archive(&package, "2.13.0", "", &zip.finish().expect("the archive closes"), false).expect("the stand-in installs");
    manager.save_installed_packages().expect("the installed list saves");
    s.open_pcm_with(setup);
    s.pcm_category(Category::Installed);
    without_wx(s);
}
