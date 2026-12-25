use super::board::{board_print_plan, DrillMarks, Pagination, PcbnewPrintoutSettings, MULTIPLE_LAYERS};
use super::sch::{sch_print_plan, SchPrintSettings};
use super::{fit_scale, PaperSize};
use crate::pcb::board::Board;
use crate::pcb::footprint_bbox::BoardVisibility;
use crate::pcb::layer::{Lset, B_CU, EDGE_CUTS, F_CU, F_SILKS};
use crate::settings::app_settings_params::AppSettingsParams;
use crate::settings::layer_ids::{LAYER_DRAWINGSHEET, LAYER_DRC_EXCLUSION, LAYER_PADS, LAYER_TRACKS, LAYER_VIA_THROUGH, LAYER_VIAS};

const LETTER: PaperSize = PaperSize { width_inches: 11.0, height_inches: 8.5 };

#[test]
fn the_fit_scale_is_the_smaller_ratio_and_one_for_an_empty_box() {
    assert_eq!(fit_scale((300.0, 200.0), (100, 100)), Some(2.0));
    assert_eq!(fit_scale((300.0, 200.0), (100, 50)), Some(3.0));
    assert_eq!(fit_scale((300.0, 200.0), (0, 50)), None);
}

#[test]
fn print_plan_pagination_cases() {
    let cases: [(&str, fn()); 3] = [
        ("a_page_per_layer_names_each_layer_and_adds_the_board_outline", || {
            let board = Board::default();
            let mut settings = PcbnewPrintoutSettings { pagination: Pagination::LayerPerPage, ..PcbnewPrintoutSettings::default() };
            settings.set_layer_set_from_list(&[B_CU, F_CU], true);
            let pages = board_print_plan(&board, &BoardVisibility::default(), &settings, LETTER);
            assert_eq!(pages.len(), 2);
            assert_eq!(pages[0].title, board.layer_name(F_CU));
            assert_eq!(pages[1].title, board.layer_name(B_CU));
            assert!(pages[0].layers.contains(F_CU) && pages[0].layers.contains(EDGE_CUTS) && !pages[0].layers.contains(B_CU));

            settings.print_edge_cuts_on_all_pages = false;
            let pages = board_print_plan(&board, &BoardVisibility::default(), &settings, LETTER);
            assert_eq!(pages[0].layers, Lset::of(&[F_CU]));
        }),
        ("all_layers_on_one_page_is_titled_multiple_layers", || {
            let board = Board::default();
            let mut settings = PcbnewPrintoutSettings::default();
            settings.set_layer_set_from_list(&[F_CU, B_CU], false);
            let pages = board_print_plan(&board, &BoardVisibility::default(), &settings, LETTER);
            assert_eq!(pages.len(), 1);
            assert_eq!(pages[0].title, MULTIPLE_LAYERS);
        }),
        ("nothing_checked_prints_no_page", || {
            let board = Board::default();
            let settings = PcbnewPrintoutSettings::default();
            assert!(board_print_plan(&board, &BoardVisibility::default(), &settings, LETTER).is_empty());
        }),
    ];
    crate::test_ref::run_cases(&cases);
}

#[test]
fn the_fit_scale_is_fixed_by_the_first_page_and_uses_the_sheet_with_a_title_block() {
    let board = Board::default();
    let mut settings = PcbnewPrintoutSettings { pagination: Pagination::LayerPerPage, ..PcbnewPrintoutSettings::default() };
    settings.base.scale = 0.0;
    settings.base.title_block = true;
    settings.set_layer_set_from_list(&[F_CU, B_CU], true);
    let pages = board_print_plan(&board, &BoardVisibility::default(), &settings, LETTER);
    let expected = (11000.0 / board.page.width_mils).min(8500.0 / board.page.height_mils);
    assert!((pages[0].scale - expected).abs() < 1e-6, "{} against {expected}", pages[0].scale);
    assert_eq!(pages[0].scale, pages[1].scale);
    assert!(pages[0].print_drawing_sheet);
}

#[test]
fn an_empty_board_without_a_title_block_scales_by_one() {
    let board = Board::default();
    let mut settings = PcbnewPrintoutSettings::default();
    settings.base.scale = 0.0;
    settings.set_layer_set_from_list(&[F_CU], false);
    let pages = board_print_plan(&board, &BoardVisibility::default(), &settings, LETTER);
    assert_eq!(pages[0].scale, 1.0);
}

#[test]
fn colour_background_and_drill_marks_follow_the_settings() {
    let board = Board::default();
    let mut settings = PcbnewPrintoutSettings::default();
    settings.set_layer_set_from_list(&[F_CU], false);
    let page = &board_print_plan(&board, &BoardVisibility::default(), &settings, LETTER)[0];
    assert!(page.black_white && page.background_white);
    assert_eq!(page.holes.as_ref().map(|holes| (holes.marks, holes.mark_size, holes.walls)), Some((DrillMarks::SmallDrillShape, 350_000, false)));

    settings.base.black_white = false;
    settings.base.background = true;
    settings.drill_marks = DrillMarks::FullDrillShape;
    let page = &board_print_plan(&board, &BoardVisibility::default(), &settings, LETTER)[0];
    assert!(!page.background_white);
    assert!(page.holes.as_ref().is_some_and(|holes| holes.walls));

    settings.drill_marks = DrillMarks::NoDrillShape;
    assert!(board_print_plan(&board, &BoardVisibility::default(), &settings, LETTER)[0].holes.is_none());
}

#[test]
fn via_layers_show_only_with_a_copper_layer() {
    let board = Board::default();
    let mut settings = PcbnewPrintoutSettings::default();
    settings.set_layer_set_from_list(&[F_SILKS], false);
    assert!(!board_print_plan(&board, &BoardVisibility::default(), &settings, LETTER)[0].items.contains(&LAYER_VIA_THROUGH));
    settings.set_layer_set_from_list(&[F_SILKS, F_CU], false);
    assert!(board_print_plan(&board, &BoardVisibility::default(), &settings, LETTER)[0].items.contains(&LAYER_VIA_THROUGH));
}

#[test]
fn the_settings_round_trip_through_the_application_settings() {
    let mut config = AppSettingsParams::default();
    let mut settings = PcbnewPrintoutSettings::default();
    settings.set_layer_set_from_list(&[F_CU, EDGE_CUTS], true);
    settings.mirror = true;
    settings.drill_marks = DrillMarks::FullDrillShape;
    settings.pagination = Pagination::LayerPerPage;
    settings.print_edge_cuts_on_all_pages = false;
    settings.as_item_checkboxes = true;
    settings.base.scale = 2.5;
    settings.base.black_white = false;
    settings.base.title_block = true;
    settings.save(&mut config);
    assert_eq!(config.printing_layers, vec![F_CU.0, EDGE_CUTS.0]);
    let mut loaded = PcbnewPrintoutSettings::default();
    loaded.load(&config);
    settings.base.page_count = 0;
    assert_eq!(loaded, settings);
}

#[test]
fn a_schematic_prints_one_fitted_page_per_sheet() {
    let directory = crate::test_ref::scratch("print");
    let file = directory.join("one.kicad_sch");
    std::fs::write(&file, "(kicad_sch (version 20250114) (generator \"eeschema\") (generator_version \"9.0\") (uuid \"11111111-1111-4111-8111-111111111111\") (paper \"A4\") (lib_symbols) (sheet_instances (path \"/\" (page \"1\"))) (embedded_fonts no))").unwrap();
    let schematic = crate::sch::hierarchy::load_schematic(&file, "one").unwrap();
    let pages = sch_print_plan(&schematic, &SchPrintSettings::default(), LETTER);
    let _ = std::fs::remove_dir_all(&directory);
    assert_eq!(pages.len(), 1);
    let page = &pages[0];
    assert_eq!(page.sheet_iu, (2_970_022, 2_100_072));
    let expected = (page.paper_iu.0 as f64 / page.sheet_iu.0 as f64).min(page.paper_iu.1 as f64 / page.sheet_iu.1 as f64);
    assert_eq!(page.scale, expected);
    assert!(page.is_first_page && page.print_drawing_sheet && page.monochrome && page.background_white && !page.pins_electrical_type);
}

#[test]
fn item_checkboxes_make_the_page_follow_the_board_visibility() {
    let board = Board::default();
    let mut settings = PcbnewPrintoutSettings::default();
    settings.set_layer_set_from_list(&[F_CU], false);
    settings.as_item_checkboxes = true;
    let mut visibility = BoardVisibility::default();
    let page = &board_print_plan(&board, &visibility, &settings, LETTER)[0];
    assert!(page.items.contains(&LAYER_TRACKS) && page.items.contains(&LAYER_VIA_THROUGH));
    assert!(!page.items.contains(&LAYER_DRC_EXCLUSION) && !page.items.contains(&LAYER_DRAWINGSHEET));
    visibility.visible_items.retain(|&item| item != LAYER_TRACKS && item != LAYER_VIA_THROUGH);
    let page = &board_print_plan(&board, &visibility, &settings, LETTER)[0];
    assert!(!page.items.contains(&LAYER_TRACKS) && !page.items.contains(&LAYER_VIA_THROUGH));
    assert!(page.items.contains(&LAYER_PADS));
    settings.as_item_checkboxes = false;
    let page = &board_print_plan(&board, &visibility, &settings, LETTER)[0];
    assert!(page.items.contains(&LAYER_TRACKS) && page.items.contains(&LAYER_VIA_THROUGH));
}

#[test]
fn the_visible_items_of_the_project_override_the_defaults() {
    let defaults = BoardVisibility::default();
    assert!(defaults.is_element_visible(LAYER_TRACKS) && !defaults.is_element_visible(LAYER_DRC_EXCLUSION));
    let mut local = crate::project::local_settings::LocalSettings::new_default("t.kicad_prl");
    local.set("board.visible_items", serde_json::json!(["vias", "drc_exclusions"]));
    let visibility = BoardVisibility::from_local_settings(&local);
    assert!(!visibility.is_element_visible(LAYER_TRACKS));
    assert!(visibility.is_element_visible(LAYER_VIAS) && visibility.is_element_visible(LAYER_DRC_EXCLUSION));
    assert!(visibility.is_element_visible(LAYER_VIA_THROUGH));
}

#[test]
fn the_dialog_choice_of_a_colour_theme_reaches_the_page_and_the_settings() {
    let board = Board::default();
    let mut config = AppSettingsParams::default();
    let mut settings = PcbnewPrintoutSettings::default();
    settings.set_layer_set_from_list(&[F_CU], false);
    settings.base.black_white = false;

    settings.set_background_and_theme(&mut config, true, true, Some("witchhazel"));
    assert!(config.printing_background && config.printing_use_theme);
    assert_eq!(config.printing_color_theme, "witchhazel");
    let page = &board_print_plan(&board, &BoardVisibility::default(), &settings, LETTER)[0];
    assert_eq!(page.theme.as_deref(), Some("witchhazel"));
    assert!(!page.background_white);

    settings.set_background_and_theme(&mut config, false, false, Some("other"));
    assert_eq!(config.printing_color_theme, "witchhazel");
    let page = &board_print_plan(&board, &BoardVisibility::default(), &settings, LETTER)[0];
    assert!(page.theme.is_none() && page.background_white);
}

mod gerbview {
    use super::super::gerber::{gerbview_print_plan, plot_pdf, GerbviewPrintoutSettings, PrintLayer};
    use super::super::PaperSize;
    use crate::gerber::{read_gerber, GerberImage};
    use crate::settings::color4d::Color4d;

    const A4: PaperSize = PaperSize { width_inches: 8.268, height_inches: 11.693 };
    const TRACE: &str = "%FSLAX24Y24*%\n%MOMM*%\n%ADD10C,1.0*%\nD10*\nX0Y0D02*\nX100000Y0D01*\nX100000Y200000D01*\nM02*\n";
    const DOT: &str = "%FSLAX24Y24*%\n%MOMM*%\n%ADD10C,2.0*%\nD10*\nX50000Y50000D03*\nM02*\n";

    fn images() -> (GerberImage, GerberImage, GerberImage) {
        (read_gerber(TRACE.as_bytes()), read_gerber(DOT.as_bytes()), read_gerber(DOT.as_bytes()))
    }

    #[test]
    fn the_dialog_checks_every_layer_at_first_and_counts_one_page_for_each_checked_layer() {
        let mut settings = GerbviewPrintoutSettings::default();
        assert!(settings.base.black_white && !settings.mirror && settings.base.scale == 1.0 && !settings.base.title_block);
        assert_eq!(settings.layer_set.count(), 128);
        assert_eq!(settings.set_layer_set_from_list(&[true, false, true, true]), 3);
        assert_eq!(settings.base.page_count, 3);
        assert_eq!(settings.set_layer_set_from_list(&[false; 32]), 0);
    }

    #[test]
    fn the_pages_follow_the_ui_order_of_the_layer_numbers_and_name_the_file_of_each_layer() {
        let (a, b, c) = images();
        let layers = [PrintLayer { slot: 0, file_name: "top.gtl", image: &a }, PrintLayer { slot: 1, file_name: "mask.gts", image: &b }, PrintLayer { slot: 2, file_name: "bottom.gbl", image: &c }];
        let mut settings = GerbviewPrintoutSettings::default();
        settings.set_layer_set_from_list(&[true, true, true]);
        let plan = gerbview_print_plan(&layers, &settings, A4);
        assert_eq!(plan.iter().map(|page| (page.number, page.slot, page.file_name.as_str())).collect::<Vec<_>>(), [(1, 0, "top.gtl"), (2, 2, "bottom.gbl"), (3, 1, "mask.gts")]);
    }

    #[test]
    fn fit_to_page_takes_the_box_of_all_layers_and_keeps_its_scale_for_the_next_pages() {
        let (a, b, c) = images();
        let layers = [PrintLayer { slot: 0, file_name: "top.gtl", image: &a }, PrintLayer { slot: 1, file_name: "dot.gbr", image: &b }, PrintLayer { slot: 2, file_name: "dot2.gbr", image: &c }];
        let mut settings = GerbviewPrintoutSettings::default();
        settings.base.scale = 0.0;
        settings.mirror = true;
        settings.set_layer_set_from_list(&[true, true, true]);
        let plan = gerbview_print_plan(&layers, &settings, A4);
        let expected = (21_000_720.0f64 / 1_100_000.0).min(29_700_220.0 / 2_100_000.0);
        assert!(plan.iter().all(|page| (page.scale - expected).abs() < 1e-9 && page.mirror));
        assert_eq!((plan[0].center.x, plan[0].center.y), (500_000, -1_000_000), "the centre of the layout box, y down");
        settings.base.scale = 2.5;
        assert!(gerbview_print_plan(&layers, &settings, A4).iter().all(|page| page.scale == 2.5));
    }

    #[test]
    fn the_pdf_has_a_page_for_each_layer_and_draws_the_items() {
        let (a, b, c) = images();
        let layers = [PrintLayer { slot: 0, file_name: "top.gtl", image: &a }, PrintLayer { slot: 1, file_name: "mask.gts", image: &b }, PrintLayer { slot: 2, file_name: "bottom.gbl", image: &c }];
        let mut settings = GerbviewPrintoutSettings::default();
        settings.base.scale = 0.0;
        settings.base.black_white = false;
        settings.set_layer_set_from_list(&[true, true, true]);
        let plan = gerbview_print_plan(&layers, &settings, A4);
        let colors: Vec<Color4d> = (0..3).map(|_| Color4d::new(1.0, 0.0, 0.0, 1.0)).collect();
        let pdf = plot_pdf(&layers, &plan, &colors, "Print");
        assert!(pdf.starts_with(b"%PDF"));
        let text = String::from_utf8_lossy(&pdf);
        assert_eq!(text.matches("/Type /Page\n").count() + text.matches("/Type /Page ").count(), 3, "{}", &text[..text.len().min(1500)]);
    }
}
