use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};

use super::scenes::{package_zip, setup_at, write_repository};
use super::{Category, Setup};
use crate::shell::State;

fn serve(directory: PathBuf) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a free local port");
    let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let mut request = vec![0u8; 4096];
            let read = stream.read(&mut request).unwrap_or(0);
            let head = String::from_utf8_lossy(&request[..read]).into_owned();
            let target = head.split_whitespace().nth(1).unwrap_or("/").trim_start_matches('/').to_owned();
            let reply = match std::fs::read(directory.join(&target)) {
                Ok(body) => [format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).into_bytes(), body].concat(),
                Err(_) => b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
            };
            let _ = stream.write_all(&reply);
        }
    });
    base
}

fn served(name: &str) -> (PathBuf, Setup) {
    let root = crate::test_ref::scratch(name);
    let base = serve(root.join("repo"));
    let url = write_repository(&root, &|file: &str| format!("{base}/{file}"));
    let setup = setup_at(&root, &url);
    (root, setup)
}

fn opened(name: &str) -> (State, PathBuf) {
    let (root, setup) = served(name);
    let mut s = State::blank();
    s.open_pcm_with(setup);
    (s, root)
}

fn installed_file(root: &Path) -> PathBuf {
    root.join("3rdparty/footprints/org_example_fancy/Fancy.pretty/A.kicad_mod")
}

#[test]
fn a_download_keeps_the_file_only_when_the_hash_matches() {
    let (s, root) = opened("download");
    let row = s.pcm.as_ref().unwrap().rows().into_iter().find(|row| row.package.identifier == "org.example.fancy").unwrap().clone();
    let version = row.package.versions.iter().find(|v| v.download_url.is_some()).unwrap();
    let url = version.download_url.clone().unwrap();
    let file = root.join("saved.zip");
    super::work::download_to(&url, version.download_sha256.as_deref(), &file).unwrap();
    assert_eq!(std::fs::read(&file).unwrap().len() as u64, version.download_size.unwrap());
    std::fs::remove_file(&file).unwrap();
    let wrong = "0".repeat(64);
    assert!(super::work::download_to(&url, Some(&wrong), &file).unwrap_err().contains("hash does not match"));
    assert!(!file.exists(), "a mismatch writes no file");
    assert!(super::work::download_to(&format!("{}x", url), None, &file).is_err());
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_package_archive_installs_from_a_file() {
    let (mut s, root) = opened("archive");
    let archive = root.join("fancy.zip");
    std::fs::write(&archive, package_zip("org.example.fancy", "Fancy Footprints", "1.0.0", &[("footprints/Fancy.pretty/A.kicad_mod", "(footprint \"A\")")])).unwrap();
    s.pcm_install_file(archive);
    let pcm = s.pcm.as_ref().unwrap();
    assert!(pcm.progress.as_ref().unwrap().finished);
    assert_eq!(std::fs::read_to_string(installed_file(&root)).unwrap(), "(footprint \"A\")");
    assert_eq!(pcm.count(Category::Installed), 1);
    s.pcm_finish_progress();
    s.pcm_install_file(root.join("missing.zip"));
    let progress = s.pcm.as_ref().unwrap().progress.as_ref().unwrap();
    assert_eq!(progress.steps[0].1, super::Step::Failed);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_failed_install_stays_in_the_footer_after_done_closes_the_progress() {
    let (mut s, root) = opened("failed-stays");
    s.pcm_install_file(root.join("missing.zip"));
    s.pcm_finish_progress();
    let pcm = s.pcm.as_ref().unwrap();
    assert!(pcm.progress.is_none(), "Done closes the progress");
    let (words, error) = pcm.status.clone().expect("the failure stays visible");
    assert!(error && words.starts_with("Not applied: Install missing.zip"), "{words}");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn cancelling_after_the_last_download_byte_leaves_the_old_footprint_intact() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use kelvin_engine::project::pcm::{PcmError, repository_id};

    let mut s = State::blank();
    let setup = super::scenes::local_setup(&mut s, "cancel-update");
    let (mut manager, _) = setup.manager();
    let id = repository_id(&setup.repositories[0].1);
    manager.download_and_install(&id, "org.example.fancy", "1.0.0", false).unwrap();
    let cancel = AtomicBool::new(false);
    let result = manager.download_and_install_with_progress(&id, "org.example.fancy", "1.1.0", true, Some(&cancel), &mut |done, total| {
        if total == Some(done) {
            cancel.store(true, Ordering::Relaxed);
        }
    });
    assert!(matches!(result, Err(PcmError::Cancelled)));
    let file = setup.third_party.join("footprints/org_example_fancy/Fancy.pretty/A.kicad_mod");
    assert_eq!(std::fs::read_to_string(file).unwrap(), "(footprint \"A\")");
}
