use crate::shell::State;

#[test]
fn a_download_keeps_the_file_only_when_the_hash_matches() {
    let mut s = State::blank();
    let setup = super::scenes::local_setup(&mut s, "download");
    let file = setup.cache_dir.join("saved.zip");
    s.open_pcm_with(setup);
    let row = s.pcm.as_ref().unwrap().rows().into_iter().find(|row| row.package.identifier == "org.example.fancy").unwrap().clone();
    let version = row.package.versions.iter().find(|v| v.download_url.is_some()).unwrap();
    let url = version.download_url.clone().unwrap();
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let cancel = std::sync::atomic::AtomicBool::new(false);
    super::work::download_to(&url, version.download_sha256.as_deref(), &file, &cancel).unwrap();
    assert_eq!(std::fs::read(&file).unwrap().len() as u64, version.download_size.unwrap());
    std::fs::write(&file, b"previous download").unwrap();
    let wrong = "0".repeat(64);
    assert!(super::work::download_to(&url, Some(&wrong), &file, &cancel).unwrap_err().contains("hash does not match"));
    assert_eq!(std::fs::read(&file).unwrap(), b"previous download");
    assert!(super::work::download_to(&format!("{}x", url), None, &file, &cancel).is_err());
    assert_eq!(std::fs::read(&file).unwrap(), b"previous download");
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
