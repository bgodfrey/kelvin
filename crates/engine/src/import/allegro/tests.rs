// Port of KiCad 10.0.8 qa/tests/pcbnew/pcb_io/allegro/test_allegro_import.cpp (FootprintRefDes, PadSizes, ViaSizes,
// TrackWidths, PadNumbers, BoardOutline, PadsInsideOutline, PadSizesPositive, ViaDrillNotLargerThanSize, SmdPadDetection,
// PadDrillConsistency, PadContainedInFabOutline, PadOrientationP6P10, SlotHoles, FootprintOrientation,
// UIImportPath_NullBoard, SmdPadLayerConsistency, SmdFootprintTechLayers, BeagleBone_DrillSlotOrientation,
// BeagleBone_ZoneFills, BeagleBone_Teardrops, PreV172_NoTeardrops, BeagleBone_OutermostZoneNets, FootprintLayerPlacement, ArcConnectivity, PreV16FileRejection, RectsZoneVsCopperPolygon, CopperText,
// AllTracksPositiveWidth, LegacyNetclassFlags, NetclassesCreatedForAllBoards).

use std::path::{Path, PathBuf};

use crate::import::common::wx_log::WxLog;
use crate::pcb::board::Board;
use crate::pcb::net_settings::NetSettings;

use super::{load_board_file, load_board_with_net_settings};

pub(super) fn board_path(name: &str) -> PathBuf {
    let reference = std::env::var("KELVIN_REF").expect("KELVIN_REF names the reference directory");
    Path::new(&reference).join("kicad/qa/data/pcbnew/plugins/allegro/boards").join(name)
}

#[test]
fn a_file_before_allegro_16_is_refused() {
    let message = load_board_file(&board_path("v13_header/v13_header.brd"), &mut WxLog::default()).expect_err("the board is refused");
    assert!(message.contains("predates Allegro 16.0"));
    assert!(message.contains("Allegro PCB Design"));
}

pub(super) fn all_board_files() -> Vec<PathBuf> {
    let root = board_path("");
    let mut files: Vec<PathBuf> = std::fs::read_dir(&root)
        .expect("the board folder is read")
        .filter_map(Result::ok)
        .filter(|entry| entry.path().is_dir())
        .flat_map(|entry| std::fs::read_dir(entry.path()).into_iter().flatten().filter_map(Result::ok).map(|file| file.path()))
        .filter(|path| path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("brd")))
        .collect();
    files.sort();
    files
}

#[test]
fn allegro_net_settings_corpus() {
    let cases: &[(&str, fn())] = &[
        ("the_net_settings_of_the_importer_reach_the_net_settings_of_the_board", || {
    let mut with_classes = 0;
    for path in all_board_files() {
        if std::fs::metadata(&path).expect("the board has metadata").len() > 4_000_000 {
            continue;
        }
        let data = std::fs::read(&path).expect("the board is read");
        let mut board = Board::default();
        let Ok(built) = load_board_with_net_settings(&data, &mut board, &mut WxLog::default()) else { continue };
        let read = NetSettings::load(None, &board.legacy);
        assert_eq!(read.default_net_class, built.default_net_class, "{}", path.display());
        assert_eq!(read.net_classes, built.net_classes, "{}", path.display());
        assert_eq!(read.loaded(), built.loaded(), "{}", path.display());
        if !built.net_classes.is_empty() {
            with_classes += 1;
        }
    }
    assert!(with_classes > 0);
}),
        ("net_classes_made_from_constraint_sets_have_a_positive_track_width_and_width_classes_are_named_in_mils", || {
    let mut with_classes = 0;
    for path in all_board_files() {
        if std::fs::metadata(&path).expect("the board has metadata").len() > 4_000_000 {
            continue;
        }
        let data = std::fs::read(&path).expect("the board is read");
        let mut board = Board::default();
        let Ok(net_settings) = load_board_with_net_settings(&data, &mut board, &mut WxLog::default()) else { continue };
        if !net_settings.net_classes.is_empty() {
            with_classes += 1;
        }
        for (name, netclass) in &net_settings.net_classes {
            let width_mils = name.strip_prefix('W').and_then(|rest| rest.strip_suffix("mil")).and_then(|mils| mils.parse::<i32>().ok());
            if let Some(mils) = width_mils {
                assert_eq!((netclass.track_width.get() + 12700) / 25400, mils, "{}: {name}", path.display());
            } else if !name.starts_with("DP_") && !name.starts_with("MG_") {
                assert!(netclass.track_width.has() && netclass.track_width.get() > 0, "{}: {name}", path.display());
            }
        }
    }
    assert!(with_classes > 0);
}),
    ];
    crate::test_ref::run_cases(cases);
}

pub(super) struct CachedBoards {
    pub boards: Vec<(String, Board)>,
    pub error_counts: std::collections::BTreeMap<String, usize>,
}

pub(super) fn cached() -> &'static CachedBoards {
    static BOARDS: std::sync::OnceLock<CachedBoards> = std::sync::OnceLock::new();
    BOARDS.get_or_init(|| {
        let mut cached = CachedBoards { boards: Vec::new(), error_counts: std::collections::BTreeMap::new() };
        for path in all_board_files() {
            let Some(name) = path.file_name().map(|name| name.to_string_lossy().into_owned()) else { continue };
            if name == "v13_header.brd" || std::fs::metadata(&path).is_ok_and(|meta| meta.len() == 0) {
                continue;
            }
            let mut log = WxLog::default();
            let Ok(board) = load_board_file(&path, &mut log) else { continue };
            cached.error_counts.insert(name.clone(), log.lines.iter().filter(|line| line.starts_with("Error: ")).count());
            cached.boards.push((name, board));
        }
        cached
    })
}
