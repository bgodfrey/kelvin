use super::appearance::Tab;
use crate::shell::layout_tests::{open_pic, rect_of};
use crate::shell::{State, View};

fn settle(rt: &mut rune::Runtime<State>) {
    for _ in 0..30 {
        rt.frame(1.0 / 60.0);
    }
}

#[test]
fn issue_feedback_1_opening_a_disclosure_under_any_tab_never_pushes_the_foot_over_the_list() {
    for (width, height) in [(1440.0, 900.0), (960.0, 640.0)] {
        for tab in [Tab::Layers, Tab::Objects, Tab::Nets] {
            for all in [false, true] {
                let mut rt = open_pic(width, height);
                rt.update(move |s: &mut State, _| {
                    s.reduced_motion.set(true);
                    s.set_view(View::Board);
                    s.appearance.tab = tab;
                    s.appearance.presets_open = true;
                    s.appearance.viewports.open = all;
                    s.appearance.options_open = all;
                    s.appearance.net_display_open = all;
                });
                settle(&mut rt);
                let list = rect_of(&rt, match tab {
                    Tab::Layers => "layers-list",
                    Tab::Objects => "objects-list",
                    Tab::Nets => "nets-tab",
                });
                let foot = rect_of(&rt, "layers-foot");
                let what = format!("{tab:?}, all disclosures {all}, {width}x{height}");
                assert!(list[1] + list[3] <= foot[1] + 0.5, "the {what} list ends at {} below the top of the foot at {}", list[1] + list[3], foot[1]);
                assert!(foot[1] + foot[3] <= height, "the foot of {what} ends at {} below the window", foot[1] + foot[3]);
            }
        }
    }
}
