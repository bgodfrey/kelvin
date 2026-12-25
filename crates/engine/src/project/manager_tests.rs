use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use super::archiver::{Report, archive, files_to_archive, unarchive};
use super::backup::{AutoBackup, BackupFormat, BackupLocation, BackupOutcome, trigger_backup_if_needed};
use super::create::{create_from_template, create_new_project, new_project_file, stub_board};
use super::env_vars::{Environment, stock_data_dir};
use super::lockfile::{Lockfile, lock_info, lock_path};
use super::platform::{LocalTime, host_name, user_id};
use super::template::{Category, ProjectTemplate, TemplateFolders, ensure_default_project_template};
use super::tree::{FileKind, list_dir};
use super::zip;

fn files_under(dir: &Path) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for entry in std::fs::read_dir(&d).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else {
                out.insert(path.strip_prefix(dir).unwrap().to_string_lossy().replace('\\', "/"));
            }
        }
    }
    out
}

fn set(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|s| s.to_string()).collect()
}

fn stock_templates() -> Option<Vec<ProjectTemplate>> {
    let stock = stock_data_dir()?;
    let folders = TemplateFolders { user: None, system: Some(stock.join("template")), default: None };
    Some(folders.templates(None))
}

#[test]
fn every_stock_template_creates_a_project_by_kicads_rules() {
    let Some(templates) = stock_templates() else {
        eprintln!("KICAD_CLI is not set; the stock templates are unknown");
        return;
    };
    let stock = stock_data_dir().expect("KICAD_CLI is set").join("template");
    let folders = std::fs::read_dir(&stock).unwrap().flatten().filter(|e| e.path().join("meta").join("info.html").is_file()).count();
    assert_eq!(templates.len(), folders);
    let environment = Environment::from_process();
    let root = crate::test_ref::scratch("templates");
    let folder = |title: &str| root.join(format!("p{}", templates.iter().position(|t| t.title == title).expect("a stock template")));
    for template in &templates {
        assert_eq!(template.error, None, "{}", template.title);
        let file = folder(&template.title).join("newproj.kicad_pro");
        create_from_template(template, &file, &environment).unwrap_or_else(|e| panic!("{}: {e}", template.title));
        for copy in template.copies(&file).iter().filter(|c| !c.is_dir) {
            assert_eq!(std::fs::read(&copy.from).unwrap(), std::fs::read(&copy.to).unwrap(), "{}", copy.to.display());
        }
        let made = files_under(file.parent().unwrap());
        for needed in ["newproj.kicad_pro", "newproj.kicad_sch", "newproj.kicad_pcb"] {
            assert!(made.contains(needed), "{}: {needed} missing from {made:?}", template.title);
        }
        assert!(!made.iter().any(|f| f.contains("fp-info-cache") || f.starts_with("meta/")), "{}: {made:?}", template.title);
    }
    let made = |title: &str| files_under(&folder(title));
    assert_eq!(
        made("Arduino_Uno"),
        set(&[
            "Arduino_MountingHole.pretty/MountingHole_1.2mm.kicad_mod",
            "Arduino_MountingHole.pretty/MountingHole_3.2mm.kicad_mod",
            "fp-lib-table",
            "newproj.kicad_pcb",
            "newproj.kicad_pro",
            "newproj.kicad_sch",
        ])
    );
    assert_eq!(made("STM32_Nucleo-64_Morpho"), set(&["newproj.kicad_pcb", "newproj.kicad_prl", "newproj.kicad_pro", "newproj.kicad_sch"]));
    assert_eq!(
        made("Edgeberry_Cartridge"),
        set(&[
            "Edgeberry.kicad_sym",
            "Hardware_Cartridge_Design_Guide.pdf",
            "faceplate/Edgeberry_Hardware_Cartridge_faceplate.FCStd",
            "faceplate/Edgeberry_Hardware_Cartridge_faceplate.step",
            "newproj.kicad_pcb",
            "newproj.kicad_pro",
            "newproj.kicad_sch",
            "sym-lib-table",
        ])
    );
    let titles: Vec<&str> = templates.iter().map(|t| t.title.as_str()).collect();
    let mut sorted = titles.clone();
    sorted.sort_by_key(|t| t.to_lowercase());
    assert_eq!(titles, sorted);
    eprintln!("{} stock templates created", templates.len());
}

#[test]
fn the_default_template_and_a_plain_project() {
    let root = crate::test_ref::scratch("seeded");
    let template_dir = ensure_default_project_template(&root.join("templates")).unwrap();
    let default = ProjectTemplate::new(&template_dir, Category::System);
    assert_eq!(default.title, "default");
    assert_eq!(default.description, "Default KiCad project template.");
    let environment = Environment::from_process();
    let file = new_project_file(&root.join("made").join("blinky"), true);
    assert_eq!(file, root.join("made").join("blinky").join("blinky.kicad_pro"));
    create_from_template(&default, &file, &environment).unwrap();
    let written = "{\n  \"meta\": {\n    \"version\": 1\n  }\n}\n";
    assert_eq!(std::fs::read_to_string(&file).unwrap(), if cfg!(windows) { written.replace('\n', "\r\n") } else { written.to_string() });
    let schematic = std::fs::read_to_string(file.with_extension("kicad_sch")).unwrap();
    assert!(schematic.starts_with("(kicad_sch\n\t(version 20260306)\n\t(generator \"eeschema\")\n\t(generator_version \"10.0\")\n\t(uuid "), "{schematic}");
    assert!(schematic.ends_with("\t(paper \"A4\")\n\t(lib_symbols)\n\t(sheet_instances\n\t\t(path \"/\"\n\t\t\t(page \"1\")\n\t\t)\n\t)\n\t(embedded_fonts no)\n)"));
    assert_eq!(std::fs::read_to_string(file.with_extension("kicad_pcb")).unwrap(), stub_board());

    let plain = root.join("plain").join("plain.kicad_pro");
    create_new_project(&plain, true, &environment).unwrap();
    match stock_data_dir() {
        Some(stock) => assert_eq!(std::fs::read(&plain).unwrap(), std::fs::read(stock.join("template/kicad.kicad_pro")).unwrap()),
        None => assert_eq!(std::fs::read_to_string(&plain).unwrap(), "{\n}\n"),
    }
}

#[test]
fn lock_files_hold_user_and_host_and_go_away() {
    let root = crate::test_ref::scratch("lock");
    let file = root.join("board.kicad_pro");
    std::fs::write(&file, "{}").unwrap();
    let path = lock_path(&file);
    assert_eq!(path.file_name().unwrap(), "~board.kicad_pro.lck");
    {
        let first = Lockfile::new(&file);
        assert!(first.valid() && first.locked());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), lock_info(&user_id(), &host_name()));
        let mut second = Lockfile::new(&file);
        assert!(!second.valid());
        assert_eq!(second.error_msg, "Lock file already exists");
        assert!(second.is_locked_by_me());
        assert!(second.override_lock(true));
        assert!(second.valid());
    }
    assert!(!path.exists());
    std::fs::write(&path, lock_info("someone", "elsewhere")).unwrap();
    let foreign = Lockfile::new(&file);
    assert!(!foreign.valid() && !foreign.is_locked_by_me());
    assert_eq!((foreign.username.as_str(), foreign.hostname.as_str()), ("someone", "elsewhere"));
    drop(foreign);
    assert!(path.exists());
    assert_eq!(lock_info("a\"b", "h"), "{\"hostname\":\"h\",\"username\":\"a\\\"b\"}");
}

#[test]
fn a_lock_held_by_a_live_handle_is_reported_and_a_dead_one_is_not() {
    let root = crate::test_ref::scratch("lock-live");
    let file = root.join("board.kicad_pro");
    std::fs::write(&file, "{}").unwrap();
    let path = lock_path(&file);
    std::fs::write(&path, lock_info(&user_id(), &host_name())).unwrap();
    let theirs = std::fs::File::open(&path).unwrap();
    theirs.try_lock_shared().unwrap();
    let live = Lockfile::new(&file);
    assert!(!live.valid() && live.is_locked_by_me() && live.held_by_other_process());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), lock_info(&user_id(), &host_name()), "KiCad can still read who holds it");
    drop((live, theirs));
    let stale = Lockfile::new(&file);
    assert!(!stale.valid() && !stale.held_by_other_process());
    std::fs::remove_file(&path).unwrap();
    let first = Lockfile::new(&file);
    let mut second = Lockfile::new(&file);
    assert!(!second.held_by_other_process(), "this process holds it");
    assert!(second.override_lock(true));
    drop(first);
    assert!(path.is_file(), "the lock stays while a second holder of this process lives");
    drop(second);
    assert!(!path.exists());
}

fn fixture(root: &Path) -> PathBuf {
    for (name, text) in [
        ("demo.kicad_pro", "{}"),
        ("demo.kicad_prl", "{}"),
        ("demo.kicad_sch", "(kicad_sch)"),
        ("demo.kicad_pcb", "(kicad_pcb)"),
        ("sub.kicad_sch", "(kicad_sch)"),
        ("fp-lib-table", "(fp_lib_table)"),
        ("notes.txt", "notes"),
        ("photo.png", "png"),
        ("~demo.kicad_pcb.lck", "{}"),
        ("gerbers/demo-F_Cu.gbr", "G04*"),
        ("gerbers/demo.drl", "M48"),
        ("lib.pretty/R.kicad_mod", "(footprint)"),
        ("demo-backups/demo-2026-01-01_000000.zip", "PK"),
        ("other.sch", "EESchema"),
        ("other.pro", "legacy"),
    ] {
        let path = root.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    root.join("demo.kicad_pro")
}

#[test]
fn archives_hold_kicads_file_list() {
    let root = crate::test_ref::scratch("archive");
    let project = fixture(&root.join("demo"));
    let dir = project.parent().unwrap();
    let names = |extra| files_to_archive(dir, extra).into_iter().map(|(n, _)| n).collect::<Vec<_>>();
    assert_eq!(names(false), ["lib.pretty/R.kicad_mod", "demo.kicad_pcb", "demo.kicad_prl", "demo.kicad_pro", "demo.kicad_sch", "fp-lib-table", "sub.kicad_sch"]);
    assert_eq!(
        names(true),
        [
            "gerbers/demo-F_Cu.gbr",
            "gerbers/demo.drl",
            "lib.pretty/R.kicad_mod",
            "demo.kicad_pcb",
            "demo.kicad_prl",
            "demo.kicad_pro",
            "demo.kicad_sch",
            "fp-lib-table",
            "notes.txt",
            "other.pro",
            "other.sch",
            "sub.kicad_sch",
        ]
    );
    let output = root.join("demo.zip");
    archive(dir, &output, true, true).unwrap();
    let bytes = std::fs::read(&output).unwrap();
    let entries: Vec<String> = zip::entries(&bytes).unwrap().into_iter().map(|e| e.name).collect();
    assert_eq!(entries, names(true));
    let back = root.join("back");
    unarchive(&output, &back).unwrap();
    assert_eq!(files_under(&back), names(true).into_iter().collect());
    assert_eq!(std::fs::read(back.join("gerbers/demo-F_Cu.gbr")).unwrap(), b"G04*");
}

#[test]
fn unarchive_refuses_entries_outside_the_folder() {
    let root = crate::test_ref::scratch("escape");
    let mut writer = zip::ZipWriter::new(Vec::new());
    writer.add("../evil.kicad_sch", LocalTime::now(), b"x").unwrap();
    let file = root.join("evil.zip");
    std::fs::write(&file, writer.finish().unwrap()).unwrap();
    assert!(unarchive(&file, &root.join("out")).is_err());
    assert!(!root.join("evil.kicad_sch").exists());
}

#[test]
fn backups_are_written_once_per_change() {
    let root = crate::test_ref::scratch("backup");
    let project = fixture(&root.join("demo"));
    let settings = AutoBackup {
        enabled: true,
        format: BackupFormat::Zip,
        location: BackupLocation::ProjectDir,
        limit_total_files: 0,
        limit_daily_files: 0,
        min_interval: 0,
        limit_total_size: 104_857_600,
    };
    let backups = root.join("demo/demo-backups");
    let _ = std::fs::remove_dir_all(&backups);
    let at = |second| LocalTime { year: 2026, month: 11, day: 17, hour: 12, minute: 0, second };
    let first = trigger_backup_if_needed(&project, &settings, at(1)).unwrap();
    assert_eq!(first, BackupOutcome::Written { file: backups.join("demo-2026-11-17_120001.zip"), removed: vec![], unread: vec![] });
    assert_eq!(trigger_backup_if_needed(&project, &settings, at(2)).unwrap(), BackupOutcome::Unchanged);
    std::fs::write(root.join("demo/demo.kicad_sch"), "(kicad_sch (version 2))").unwrap();
    let third = trigger_backup_if_needed(&project, &settings, at(3)).unwrap();
    assert_eq!(third, BackupOutcome::Written { file: backups.join("demo-2026-11-17_120003.zip"), removed: vec![], unread: vec![] });
    let small = AutoBackup { limit_total_size: 1, ..settings.clone() };
    std::fs::write(root.join("demo/demo.kicad_sch"), "(kicad_sch (version 3))").unwrap();
    let BackupOutcome::Written { removed, .. } = trigger_backup_if_needed(&project, &small, at(4)).unwrap() else { panic!("a backup") };
    assert_eq!(removed.len(), 3);
    let incremental = AutoBackup { format: BackupFormat::Incremental, ..settings };
    assert_eq!(trigger_backup_if_needed(&project, &incremental, at(5)).unwrap(), BackupOutcome::IncrementalFormat);
}

#[test]
fn the_tree_lists_kicads_kinds_in_kicads_order() {
    let root = crate::test_ref::scratch("tree");
    let project = fixture(&root.join("demo"));
    let dir = project.parent().unwrap();
    let items = list_dir(dir, &project, false);
    let shown: Vec<(&str, FileKind)> = items.iter().map(|i| (i.name.as_str(), i.kind)).collect();
    assert_eq!(
        shown,
        [
            ("demo-backups", FileKind::Directory),
            ("gerbers", FileKind::Directory),
            ("lib.pretty", FileKind::Directory),
            ("demo.kicad_pcb", FileKind::SexprPcb),
            ("demo.kicad_sch", FileKind::SexprSchematic),
            ("notes.txt", FileKind::Txt),
            ("other.pro", FileKind::LegacyProject),
            ("other.sch", FileKind::LegacySchematic),
        ]
    );
    let all = list_dir(dir, &project, true);
    assert!(all.iter().any(|i| i.name == "sub.kicad_sch"));
    let gerbers: Vec<FileKind> = list_dir(&dir.join("gerbers"), &project, false).iter().map(|i| i.kind).collect();
    assert_eq!(gerbers, [FileKind::Gerber, FileKind::Drill]);
}

#[test]
fn an_empty_or_corrupt_lock_file_is_reclaimable() {
    let root = crate::test_ref::scratch("stale-lock");
    for (name, content) in [("empty", ""), ("corrupt", "{\"username\":\"partia")] {
        let file = root.join(format!("{name}.kicad_pro"));
        let path = lock_path(&file);
        std::fs::write(&path, content).unwrap();
        {
            let mut lock = Lockfile::new(&file);
            assert!(!lock.valid());
            assert!(lock.is_locked_by_me());
            assert!(lock.username.is_empty() && lock.hostname.is_empty());
            assert!(lock.override_lock(true));
            assert!(lock.valid());
        }
        assert!(!path.exists());
    }
}

fn sibling_temporaries(target: &Path) -> usize {
    let prefix = target.file_name().unwrap().to_string_lossy().into_owned();
    std::fs::read_dir(target.parent().unwrap())
        .unwrap()
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().starts_with(&prefix) && entry.path() != target)
        .count()
}

#[test]
fn a_failed_atomic_write_keeps_the_original_and_leaves_no_temporary() {
    use crate::atomic_file::write as atomic_write;
    let root = crate::test_ref::scratch("atomic-fail");
    let target = root.join("target");
    std::fs::write(&target, "unchanged\n").unwrap();
    assert!(atomic_write(&target.join("subdir").join("cannot-create"), b"x").is_err());
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "unchanged\n");

    let directory = root.join("directory");
    std::fs::create_dir(&directory).unwrap();
    assert!(atomic_write(&directory, b"doomed save\n").is_err());
    assert!(directory.is_dir());
    assert_eq!(sibling_temporaries(&directory), 0);
}

#[cfg(windows)]
fn make_unreadable(path: &Path) -> Option<impl Sized> {
    use std::os::windows::fs::OpenOptionsExt;
    std::fs::OpenOptions::new().read(true).write(true).share_mode(0).open(path).ok()
}

#[cfg(unix)]
fn make_unreadable(path: &Path) -> Option<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0)).ok()?;
    std::fs::File::open(path).is_err().then_some(())
}

#[test]
fn archiving_keeps_the_partial_archive_when_a_file_cannot_be_read() {
    let root = crate::test_ref::scratch("archive-partial");
    let project = root.join("project");
    std::fs::create_dir(&project).unwrap();
    std::fs::write(project.join("board.kicad_pcb"), "(kicad_pcb)\n").unwrap();
    let sheet = project.join("sheet.kicad_sch");
    std::fs::write(&sheet, "(kicad_sch)\n").unwrap();
    let Some(_held) = make_unreadable(&sheet) else {
        println!("skipped, the file could not be made unreadable");
        return;
    };
    let zip_path = root.join("project.zip");

    let quiet = archive(&project, &zip_path, false, true).unwrap();
    assert!(quiet.iter().any(|report| matches!(report, Report::Error(text) if text.contains("'sheet.kicad_sch': "))));
    assert!(quiet.iter().all(|report| matches!(report, Report::Error(_))));

    let names: BTreeSet<String> = zip::entries(&std::fs::read(&zip_path).unwrap()).unwrap().into_iter().map(|entry| entry.name).collect();
    assert_eq!(names, set(&["board.kicad_pcb"]));
}

#[test]
fn a_backup_that_leaves_a_file_out_names_it() {
    let dir = crate::test_ref::scratch("backup-unread");
    let project = dir.join("demo.kicad_pro");
    std::fs::write(&project, "{}").unwrap();
    let board = dir.join("demo.kicad_pcb");
    std::fs::write(&board, "(kicad_pcb)").unwrap();
    #[cfg(windows)]
    let held = {
        use std::os::windows::fs::OpenOptionsExt;
        std::fs::OpenOptions::new().read(true).share_mode(0).open(&board).unwrap()
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&board, std::fs::Permissions::from_mode(0)).unwrap();
    }
    let settings = AutoBackup { enabled: true, format: BackupFormat::Zip, location: BackupLocation::ProjectDir, limit_total_files: 0, limit_daily_files: 0, min_interval: 0, limit_total_size: 0 };
    let at = LocalTime { year: 2026, month: 12, day: 8, hour: 1, minute: 2, second: 3 };
    let outcome = trigger_backup_if_needed(&project, &settings, at).unwrap();
    #[cfg(windows)]
    drop(held);
    let BackupOutcome::Written { unread, .. } = outcome else { panic!("{outcome:?}") };
    assert!(unread.len() == 1 && unread[0].contains("demo.kicad_pcb"), "{unread:?}");
    let _ = std::fs::remove_dir_all(&dir);
}
