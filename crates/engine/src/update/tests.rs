use std::process::Command;

use ed25519_compact::{KeyPair, Seed};
use kelvin_launcher::layout;

use super::*;

pub(super) const NEW: &str = "9.9.9";
pub(super) const OLD: &str = "0.2.1";

pub(super) struct Fixture {
    pub directory: PathBuf,
    pub release: Release,
    pub install: target::Install,
    pub work: Work,
    pub key: PublicKey,
}

pub(super) fn pair(byte: u8) -> KeyPair {
    KeyPair::from_seed(Seed::from_slice(&[byte; 32]).unwrap())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub(super) fn tar() -> PathBuf {
    if cfg!(windows) { PathBuf::from(std::env::var_os("SystemRoot").unwrap_or("C:\\Windows".into())).join("System32").join("tar.exe") } else { PathBuf::from("tar") }
}

pub(super) fn build(name: &str, package_version: &str) -> Fixture {
    build_with(name, package_version, |_| {})
}

pub(super) fn build_with(name: &str, package_version: &str, tweak: impl FnOnce(&Path)) -> Fixture {
    let directory = std::env::temp_dir().join(format!("kelvin-update-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    let package = directory.join("package").join("Kelvin");
    std::fs::create_dir_all(package.join(layout::STATE)).unwrap();
    std::fs::write(layout::gui_launcher(&package), b"launcher").unwrap();
    std::fs::write(layout::cli_launcher(&package), b"cli launcher").unwrap();
    let unit = package.join(layout::app_folder_name(NEW));
    target::fake_unit(&unit, package_version);
    tweak(&unit);
    let source = directory.join("release");
    std::fs::create_dir_all(&source).unwrap();
    let asset = unpack::ASSET.unwrap();
    assert!(Command::new(tar()).arg("-cJf").arg(source.join(asset)).arg("-C").arg(directory.join("package")).arg("Kelvin").status().unwrap().success());
    let sums = format!("{}  {asset}\n", trust::hash_of(&source.join(asset)).unwrap());
    std::fs::write(source.join("SHA256SUMS"), &sums).unwrap();
    let keys = pair(5);
    std::fs::write(source.join("SHA256SUMS.sig"), format!("{}\n", hex(&keys.sk.sign(sums.as_bytes(), None)[..]))).unwrap();
    std::fs::write(source.join("release.json"), format!("{{\"tag_name\":\"v{NEW}\",\"html_url\":\"https://github.com/hridaya423/kelvin/releases/tag/v{NEW}\",\"body\":\"- A change\"}}")).unwrap();
    let install = target::fake_install(&directory.join("installed"), OLD);
    Fixture { release: local_release(&source).unwrap(), work: Work(install.state.clone()), install, key: keys.pk, directory }
}

impl Fixture {
    pub fn prepare(&self, key: &PublicKey) -> Result<Ready, Failure> {
        let context = Context { running: OLD, install: &self.install, work: &self.work, key, stop: &AtomicBool::new(false), chunk: fetch::CHUNK, pauses: &[] };
        prepare_in(&self.release, &context)
    }

    pub fn asset(&self, name: &str) -> PathBuf {
        self.directory.join("release").join(name)
    }

    pub fn reload(&mut self) {
        self.release = local_release(&self.directory.join("release")).unwrap();
    }

    pub fn downloaded(&self) -> PathBuf {
        self.work.0.join(NEW)
    }

    pub fn untouched(&self) {
        assert_eq!(target::installed_version(&self.install.unit).unwrap(), OLD);
        let mut beside: Vec<String> = std::fs::read_dir(&self.install.root).unwrap().flatten().map(|entry| entry.file_name().to_string_lossy().into_owned()).collect();
        beside.sort();
        let mut wanted = vec![layout::STATE.to_owned(), layout::app_folder_name(OLD), layout::gui_launcher(&self.install.root).file_name().unwrap().to_string_lossy().into_owned(), layout::cli_launcher(&self.install.root).file_name().unwrap().to_string_lossy().into_owned()];
        wanted.sort();
        assert_eq!(beside, wanted, "nothing was added to the install folder");
        assert_eq!(target::differences(&self.install.unit, true).unwrap(), Vec::<String>::new(), "the running version is byte for byte what it was");
    }
}

#[test]
fn a_signed_release_is_downloaded_checked_unpacked_into_a_unit_and_the_archive_is_dropped() {
    let fixture = build("ready", NEW);
    let ready = fixture.prepare(&fixture.key).unwrap();
    assert_eq!(ready, Ready { version: NEW.to_owned(), root: fixture.install.root.clone() });
    for kept in ["SHA256SUMS", "SHA256SUMS.sig", "ready.json", "unit"] {
        assert!(fixture.downloaded().join(kept).exists(), "{kept} is kept");
    }
    assert!(!fixture.downloaded().join(unpack::ASSET.unwrap()).exists() && !fixture.downloaded().join("incoming").exists(), "the archive is deleted once it is unpacked");
    assert_eq!(target::installed_version(&fixture.downloaded().join("unit")).unwrap(), NEW);
    assert_eq!(target::differences(&fixture.downloaded().join("unit"), true).unwrap(), Vec::<String>::new());
    assert!(std::fs::read_dir(fixture.downloaded()).unwrap().flatten().all(|entry| !entry.file_name().to_string_lossy().starts_with("stage-")), "the private folder of the unpacking is gone");
    fixture.untouched();
    assert_eq!(remembered_in(&fixture.work, &fixture.install.root, OLD), Some(ready));
    let _ = std::fs::remove_dir_all(&fixture.directory);
}

#[test]
fn a_changed_byte_in_the_checksum_list_or_a_signature_of_another_key_is_rejected_before_anything_downloads() {
    let fixture = build("sums", NEW);
    let sums = fixture.asset("SHA256SUMS");
    let mut bytes = std::fs::read(&sums).unwrap();
    bytes[0] = if bytes[0] == b'a' { b'b' } else { b'a' };
    std::fs::write(&sums, bytes).unwrap();
    let Failure::Rejected(reason) = fixture.prepare(&fixture.key).unwrap_err() else { panic!("a tampered list is rejected") };
    assert!(reason.contains("signature"), "{reason}");
    assert!(!fixture.downloaded().exists(), "nothing was downloaded");

    let other = build("other-key", NEW);
    let Failure::Rejected(reason) = other.prepare(&pair(6).pk).unwrap_err() else { panic!("another key is rejected") };
    assert!(reason.contains("signature"), "{reason}");
    assert!(!other.downloaded().exists());
    let _ = std::fs::remove_dir_all(&fixture.directory);
    let _ = std::fs::remove_dir_all(&other.directory);
}

#[test]
fn an_archive_with_one_changed_byte_is_deleted_and_is_never_published_under_the_name_that_the_installer_trusts() {
    let fixture = build("archive", NEW);
    let asset = fixture.asset(unpack::ASSET.unwrap());
    let mut bytes = std::fs::read(&asset).unwrap();
    let middle = bytes.len() / 2;
    bytes[middle] ^= 1;
    std::fs::write(&asset, bytes).unwrap();
    let Failure::Rejected(reason) = fixture.prepare(&fixture.key).unwrap_err() else { panic!("a changed archive is rejected") };
    assert!(reason.contains("checksum"), "{reason}");
    assert!(!fixture.downloaded().exists(), "the download is deleted");
    fixture.untouched();
    let _ = std::fs::remove_dir_all(&fixture.directory);
}

#[test]
fn a_package_that_says_it_is_another_version_than_the_release_is_rejected_and_its_files_are_deleted() {
    let fixture = build("replay", "0.2.5");
    let Failure::Rejected(reason) = fixture.prepare(&fixture.key).unwrap_err() else { panic!("an old package under a new tag is rejected") };
    assert!(reason.contains("0.2.5") && reason.contains(NEW), "{reason}");
    assert!(!fixture.downloaded().exists());
    fixture.untouched();
    let _ = std::fs::remove_dir_all(&fixture.directory);
}

#[test]
fn a_release_without_a_signature_asset_is_left_to_the_release_page() {
    let mut fixture = build("unsigned", NEW);
    std::fs::remove_file(fixture.asset("SHA256SUMS.sig")).unwrap();
    fixture.reload();
    let Failure::Manual(reason) = fixture.prepare(&fixture.key).unwrap_err() else { panic!("an unsigned release is not installed") };
    assert!(reason.contains("not signed"), "{reason}");
    assert!(!fixture.downloaded().exists());
    let _ = std::fs::remove_dir_all(&fixture.directory);
}

#[test]
fn a_release_that_is_not_newer_is_not_prepared() {
    let fixture = build("same", NEW);
    let context = Context { running: NEW, install: &fixture.install, work: &fixture.work, key: &fixture.key, stop: &AtomicBool::new(false), chunk: fetch::CHUNK, pauses: &[] };
    assert!(matches!(prepare_in(&fixture.release, &context), Err(Failure::Interrupted(_))));
    let _ = std::fs::remove_dir_all(&fixture.directory);
}

#[test]
fn a_test_build_is_not_an_install_so_it_never_updates_itself_and_says_why() {
    let release = Release { version: NEW.to_owned(), page: format!("https://github.com/hridaya423/kelvin/releases/tag/v{NEW}"), notes: Vec::new(), assets: Vec::new() };
    let Failure::Manual(reason) = prepare(&release, &AtomicBool::new(false)).unwrap_err() else { panic!("a build folder is not an install") };
    assert!(reason.contains("installed package") || reason.contains("app bundle"), "{reason}");
}

#[test]
fn a_users_file_in_the_running_version_does_not_stop_a_download_because_nothing_there_is_replaced() {
    let fixture = build("user-file", NEW);
    std::fs::write(fixture.install.unit.join("my-notes.txt"), "a user's file").unwrap();
    fixture.prepare(&fixture.key).expect("the new version is unpacked beside the old one");
    assert_eq!(std::fs::read_to_string(fixture.install.unit.join("my-notes.txt")).unwrap(), "a user's file");
    let _ = std::fs::remove_dir_all(&fixture.directory);
}

#[test]
fn two_copies_of_kelvin_do_not_download_the_same_update_at_once() {
    let fixture = build("slot", NEW);
    let busy = journal::download_slot(&fixture.work).unwrap().expect("the first copy takes the slot");
    let Failure::Interrupted(reason) = fixture.prepare(&fixture.key).unwrap_err() else { panic!("the second copy waits") };
    assert!(reason.contains("downloading"), "{reason}");
    assert!(!fixture.downloaded().join(unpack::ASSET.unwrap()).exists(), "the second copy wrote nothing into the first one's file");
    drop(busy);
    fixture.prepare(&fixture.key).unwrap();
    let _ = std::fs::remove_dir_all(&fixture.directory);
}

#[test]
fn a_package_whose_files_do_not_match_its_own_list_or_that_lacks_the_version_folder_is_rejected() {
    let fixture = build_with("tampered", NEW, |unit| {
        let stock = unit.join("share").join("stock.txt");
        let mut bytes = std::fs::read(&stock).unwrap();
        bytes[0] ^= 1;
        std::fs::write(stock, bytes).unwrap();
    });
    let Failure::Rejected(reason) = fixture.prepare(&fixture.key).unwrap_err() else { panic!("a package that differs from its list is rejected") };
    assert!(reason.contains("file list") && reason.contains("stock.txt"), "{reason}");
    assert!(!fixture.downloaded().exists());
    let _ = std::fs::remove_dir_all(&fixture.directory);

    let fixture = build_with("no-unit", NEW, |unit| {
        let wrong = unit.with_file_name("app-9.9.8");
        std::fs::rename(unit, wrong).unwrap();
    });
    let Failure::Rejected(reason) = fixture.prepare(&fixture.key).unwrap_err() else { panic!("a package without the folder of its version is rejected") };
    assert!(reason.contains("does not hold app-9.9.9"), "{reason}");
    let _ = std::fs::remove_dir_all(&fixture.directory);

    let fixture = build_with("no-list", NEW, |unit| std::fs::remove_file(unit.join(target::INVENTORY)).unwrap());
    let Failure::Rejected(reason) = fixture.prepare(&fixture.key).unwrap_err() else { panic!("a signed package without its file list is a verdict on the release") };
    assert!(reason.contains(target::INVENTORY), "{reason}");
    let _ = std::fs::remove_dir_all(&fixture.directory);
}

#[test]
fn a_signed_download_that_tar_cannot_list_is_tried_again_later_and_is_not_refused_for_good() {
    let fixture = build("garbage", NEW);
    let asset = fixture.asset(unpack::ASSET.unwrap());
    std::fs::write(&asset, b"not an archive at all").unwrap();
    let sums = format!("{}  {}\n", trust::hash_of(&asset).unwrap(), unpack::ASSET.unwrap());
    std::fs::write(fixture.asset("SHA256SUMS"), &sums).unwrap();
    std::fs::write(fixture.asset("SHA256SUMS.sig"), format!("{}\n", hex(&pair(5).sk.sign(sums.as_bytes(), None)[..]))).unwrap();
    let failure = fixture.prepare(&fixture.key).unwrap_err();
    assert!(matches!(failure, Failure::Interrupted(_)), "{failure:?}");
    assert!(fixture.downloaded().join(unpack::ASSET.unwrap()).exists(), "the verified download is kept for the next try");
    let _ = std::fs::remove_dir_all(&fixture.directory);
}

#[test]
fn an_archive_that_changes_between_the_checksum_check_and_the_unpacking_is_never_unpacked() {
    let fixture = build("late-change", NEW);
    let folder = fixture.downloaded();
    std::fs::create_dir_all(&folder).unwrap();
    let archive = folder.join(unpack::ASSET.unwrap());
    std::fs::copy(fixture.asset(unpack::ASSET.unwrap()), &archive).unwrap();
    let expected = trust::hash_of(&archive).unwrap();
    let mut bytes = std::fs::read(&archive).unwrap();
    let middle = bytes.len() / 2;
    bytes[middle] ^= 1;
    std::fs::write(&archive, bytes).unwrap();
    let Failure::Interrupted(reason) = side::stage(&folder, &archive, &expected, NEW).unwrap_err() else { panic!("a changed archive is not unpacked") };
    assert!(reason.contains("changed after it was checked"), "{reason}");
    assert!(!folder.join("unit").exists(), "nothing was unpacked");
    assert!(std::fs::read_dir(&folder).unwrap().flatten().all(|entry| !entry.file_name().to_string_lossy().starts_with("stage-")), "the private folder is gone");
    let _ = std::fs::remove_dir_all(&fixture.directory);
}

#[test]
fn the_ready_update_is_the_newest_one_for_this_install_that_is_unpacked_and_never_a_refused_or_foreign_one() {
    let fixture = build("remembered", NEW);
    let work = &fixture.work;
    for (version, root, unpacked) in [("9.9.9", &fixture.install.root, true), ("9.9.10", &fixture.install.root, true), ("9.9.11", &fixture.directory.join("elsewhere").join("Kelvin"), true), ("9.9.12", &fixture.install.root, true), ("9.9.13", &fixture.install.root, false)] {
        let folder = work.0.join(version);
        std::fs::create_dir_all(&folder).unwrap();
        if unpacked {
            std::fs::create_dir_all(folder.join("unit")).unwrap();
        }
        std::fs::write(folder.join("ready.json"), serde_json::to_vec(&Ready { version: version.to_owned(), root: root.clone() }).unwrap()).unwrap();
    }
    swap::refuse(&work.refused(), "9.9.12", "it did not open");
    let ready = remembered_in(work, &fixture.install.root, OLD).unwrap();
    assert_eq!(ready.version, "9.9.10");
    assert_eq!(remembered_in(work, &fixture.install.root, "9.9.10"), None);
    let _ = std::fs::remove_dir_all(&fixture.directory);
}

#[test]
fn the_state_folder_belongs_to_the_install_and_two_copies_with_different_cache_variables_use_the_same_one() {
    let fixture = build("state", NEW);
    let exe = target::app_program(&fixture.install.unit);
    let found = target::detect(&exe).unwrap();
    assert_eq!(found.state, fixture.install.root.join(layout::STATE));
    assert_eq!(found.state, fixture.work.0, "the downloads, the locks and the markers live in the state folder of the install");
    let _ = std::fs::remove_dir_all(&fixture.directory);
}

#[test]
fn agent_registrations_name_the_launcher_that_survives_updates_not_the_versioned_program() {
    let parent = std::env::temp_dir().join(format!("kelvin-stable-cli-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&parent);
    let install = target::fake_install(&parent, OLD);
    let program = target::cli_program(&install.unit);
    let expected = if cfg!(target_os = "macos") { program.clone() } else { layout::cli_launcher(&install.root) };
    assert_eq!(stable_cli(&program), expected);
    let loose = parent.join("loose").join("kelvin");
    assert_eq!(stable_cli(&loose), loose, "a program outside an install keeps its own path");
    let _ = std::fs::remove_dir_all(&parent);
}

fn served_with_a_damaged_part(fixture: &mut Fixture, served: Vec<u8>) -> super::fetch::tests::Server {
    let name = unpack::ASSET.unwrap();
    let server = super::fetch::tests::serve(served, false);
    fixture.release.assets.iter_mut().find(|asset| asset.name == name).unwrap().url = format!("http://127.0.0.1:{}/{name}", server.port);
    std::fs::create_dir_all(fixture.downloaded()).unwrap();
    let whole = std::fs::read(fixture.asset(name)).unwrap();
    std::fs::write(fixture.downloaded().join("incoming.part"), vec![0; whole.len() / 2]).unwrap();
    server
}

fn times_from_the_start(server: &super::fetch::tests::Server) -> usize {
    server.requests.lock().unwrap().iter().filter(|range| range.starts_with("0-")).count()
}

#[test]
fn a_partial_download_that_a_power_cut_damaged_is_fetched_again_from_the_start_and_the_release_is_not_refused() {
    let mut fixture = build("damaged-part", NEW);
    let whole = std::fs::read(fixture.asset(unpack::ASSET.unwrap())).unwrap();
    let server = served_with_a_damaged_part(&mut fixture, whole);
    fixture.prepare(&fixture.key).unwrap();
    assert_eq!(times_from_the_start(&server), 1);
    let _ = std::fs::remove_dir_all(&fixture.directory);
}

#[test]
fn a_bad_file_is_still_refused_after_one_fetch_from_the_start() {
    let mut fixture = build("damaged-part-bad", NEW);
    let mut whole = std::fs::read(fixture.asset(unpack::ASSET.unwrap())).unwrap();
    let middle = whole.len() - 1;
    whole[middle] ^= 1;
    let server = served_with_a_damaged_part(&mut fixture, whole);
    let Failure::Rejected(reason) = fixture.prepare(&fixture.key).unwrap_err() else { panic!("a bad file is rejected") };
    assert!(reason.contains("checksum"), "{reason}");
    assert_eq!(times_from_the_start(&server), 1);
    assert!(!fixture.downloaded().exists());
    let _ = std::fs::remove_dir_all(&fixture.directory);
}
