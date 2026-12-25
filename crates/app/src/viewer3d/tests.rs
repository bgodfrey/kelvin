use super::*;

#[test]
fn the_first_3d_build_of_a_second_project_replaces_the_board_on_the_gpu_so_its_parts_are_not_drawn_from_the_first() {
    let first_build = || {
        let cache = Mutex::new(ModelCache::new(None, Path::new("")));
        build(std::sync::Arc::new(Board::default()), None, Eda3dViewerSettings::default(), ColorSettings::default(), crate::theme::Colors::cold().ground.premul_srgb(1.0), &cache, Parts::default(), &AtomicU8::new(0)).expect("an empty board builds").studio
    };
    let mut shown = gpu::ShownScene::default();
    let project = first_build();
    assert!(shown.replace(&project), "the first board is loaded");
    assert!(!shown.replace(&project), "the next frame of the same board loads nothing");
    let other_tab = first_build();
    assert!(shown.replace(&other_tab), "the first build of another tab is another board");
    assert!(shown.replace(&project), "going back to the first tab loads its board again");
    drop(project);
    assert!(shown.replace(&first_build()), "a project opened again after it was closed is loaded, wherever its scene lies in memory");
}
