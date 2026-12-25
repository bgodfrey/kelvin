

mod gerbview {
    use super::super::gerber::{gerbview_print_plan, GerbviewPrintoutSettings, PrintLayer};
    use super::super::PaperSize;
    use crate::gerber::{read_gerber, GerberImage};
    

    const A4: PaperSize = PaperSize { width_inches: 8.268, height_inches: 11.693 };
    const TRACE: &str = "%FSLAX24Y24*%\n%MOMM*%\n%ADD10C,1.0*%\nD10*\nX0Y0D02*\nX100000Y0D01*\nX100000Y200000D01*\nM02*\n";
    const DOT: &str = "%FSLAX24Y24*%\n%MOMM*%\n%ADD10C,2.0*%\nD10*\nX50000Y50000D03*\nM02*\n";

    fn images() -> (GerberImage, GerberImage, GerberImage) {
        (read_gerber(TRACE.as_bytes()).unwrap(), read_gerber(DOT.as_bytes()).unwrap(), read_gerber(DOT.as_bytes()).unwrap())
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

}
