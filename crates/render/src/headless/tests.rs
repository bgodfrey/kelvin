    use kelvin_engine::geom::V2;

    use super::*;
    use crate::scene::{LayerStyle, Shape};

    fn tint_colour(k: u32) -> [u8; 3] {
        [(k * 53 % 251) as u8, (k * 97 % 241) as u8, (k * 193 % 239) as u8]
    }

    fn tinted_layer(scene: &mut Scene, colours: u32) -> crate::scene::LayerId {
        let layer = scene.add_layer(LayerStyle { color: [1.0; 3], opacity: 1.0, visible: true });
        let mut palette = vec![[0.0; 4]];
        palette.extend((1..=colours).map(|k| {
            let [r, g, b] = tint_colour(k);
            [f32::from(r) / 255.0, f32::from(g) / 255.0, f32::from(b) / 255.0, 1.0]
        }));
        scene.set_layer_palette(layer, palette);
        layer
    }

    fn busy_scene(mirror: bool) -> Scene {
        use crate::scene::{Emphasis, Knockout};
        let mut scene = Scene::new([0.1, 0.1, 0.1]);
        scene.mirror = mirror;
        let style = |color| LayerStyle { color, opacity: 0.8, visible: true };
        let plain = scene.add_layer(style([0.9, 0.2, 0.2]));
        let lit = scene.add_layer(style([0.2, 0.9, 0.2]));
        let fill = scene.add_layer(style([0.2, 0.2, 0.9]));
        let hole = scene.add_layer(style([0.9, 0.2, 0.9]));
        let tinted = tinted_layer(&mut scene, 2);
        scene.set_layer_knockout(fill, Some(Knockout { group: 1, clear: false }));
        scene.set_layer_knockout(hole, Some(Knockout { group: 1, clear: true }));
        for k in 0..40_i32 {
            let at = V2::new((k * 37_000) % 1_400_000 - 700_000, (k * 23_000) % 900_000 - 450_000);
            scene.insert(plain, &Shape::Segment { a: at, b: V2::new(at.x + 90_000, at.y + 31_000), width: 6_000 });
            let handle = scene.insert(lit, &Shape::Circle { center: V2::new(at.y, at.x / 2), radius: 25_000 });
            if k % 3 == 0 {
                scene.set_emphasis(handle, Emphasis::Highlight);
            }
            scene.insert(fill, &Shape::Polygon { outline: vec![at, V2::new(at.x + 120_000, at.y), V2::new(at.x, at.y + 80_000)], holes: Vec::new() });
            scene.insert(hole, &Shape::Rect { center: V2::new(at.x + 20_000, at.y + 15_000), size: V2::new(18_000, 9_000), rotation: 0.3 });
            let tint = scene.insert(tinted, &Shape::Arc { center: V2::new(-at.x, at.y), radius: 40_000, start: V2::new(-at.x + 40_000, at.y), end: V2::new(-at.x, at.y + 40_000), width: 5_000 });
            scene.set_tint(tint, 1 + (k as u32 % 2));
        }
        scene
    }

    #[test]
    #[ignore = "release: Split zoom/pan gesture rests on whole-draw pixels; multi-camera GPU sequence"]
    fn the_frame_at_the_rest_of_a_split_zoom_and_pan_gesture_equals_a_whole_draw_of_its_camera() {
        let size = (120, 80);
        let start = Camera { center: [0.0, 0.0], pixels_per_nm: 120.0 / 1_300_000.0, rotation_deg: 0.0 };
        for mirror in [false, true] {
            let scene = busy_scene(mirror);
            let mut cameras = vec![start, start];
            for factor in [1.15, 1.15, 0.8, 1.3] {
                let mut at: Camera = *cameras.last().expect("a start camera");
                at.zoom_about([70.0, 30.0], size, factor);
                cameras.push(at);
            }
            for pan in [[2.4, -1.7], [0.3, 0.2]] {
                let at: Camera = *cameras.last().expect("a start camera");
                cameras.push(Camera { center: [at.center[0] + pan[0] / at.pixels_per_nm, at.center[1] + pan[1] / at.pixels_per_nm], pixels_per_nm: at.pixels_per_nm, rotation_deg: 0.0 });
            }
            let last = cameras.last().expect("a gesture");
            let whole = render_rgba(&scene, last, size);
            let last_step = render_rgba_cameras(Frames::Shared(&scene), &cameras[cameras.len() - 2..], size, false, None, true).expect("read the rendered image");
            let preview = render_rgba_cameras(Frames::Shared(&scene), &cameras, size, false, Some((1, 40.0)), false).expect("read the rendered image");
            let rested = render_rgba_cameras(Frames::Shared(&scene), &cameras, size, false, Some((1, 40.0)), true).expect("read the rendered image");
            let differ = |a: &[u8], b: &[u8]| a.chunks(4).zip(b.chunks(4)).filter(|(a, b)| a != b).count();
            assert_eq!(differ(&last_step, &whole), 0, "a subpixel pan must settle at the requested center, mirror {mirror}");
            assert!(differ(&preview, &whole) > 100, "the gesture's last frame shows the preview, mirror {mirror}");
            assert_eq!(differ(&rested, &whole), 0, "pixels that differ between the rested and the whole frame, mirror {mirror}");
        }
    }

    #[test]
    #[ignore = "release: Panned frames equal whole draws over seven pans, rotations and mirrors; multi-frame GPU"]
    fn frames_after_pans_equal_whole_draws_of_the_same_pixel_snapped_views() {
        let size = (120, 80);
        for (mirror, rotation_deg) in [(false, 0.0), (true, 0.0), (false, 25.0), (true, -90.0)] {
            let start = Camera { center: [0.0, 0.0], pixels_per_nm: 120.0 / 1_300_000.0, rotation_deg };
            let scene = busy_scene(mirror);
            let mut cameras = vec![start];
            for pan in [[7.0, 0.0], [0.0, -5.0], [-3.0, 4.0], [12.0, 9.0], [-30.0, -2.0], [2.4, -1.7], [0.3, 0.2]] {
                let at: Camera = *cameras.last().expect("a start camera");
                let [x, y] = at.turn().undo(pan);
                cameras.push(Camera { center: [at.center[0] + x / at.pixels_per_nm, at.center[1] + y / at.pixels_per_nm], ..at });
            }
            let panned = render_rgba_cameras(Frames::Shared(&scene), &cameras, size, false, None, false).expect("read the rendered image");
            let whole = render_rgba_cameras(Frames::Shared(&scene), &cameras, size, true, None, false).expect("read the rendered image");
            assert!(whole.chunks(4).filter(|p| p[1] > 150).count() > 50, "the scene draws");
            let different = panned.chunks(4).zip(whole.chunks(4)).filter(|(a, b)| a != b).count();
            assert_eq!(different, 0, "pixels that differ between the panned and the whole frame, mirror {mirror}, rotation {rotation_deg}");
        }
    }

    fn probed_scene(mirror: bool) -> (Scene, Vec<crate::scene::Handle>) {
        let mut scene = busy_scene(mirror);
        scene.dim_normal = true;
        scene.lod_scale = 40.0;
        let probe = scene.add_layer(LayerStyle { color: [0.9, 0.9, 0.2], opacity: 0.9, visible: true });
        let handles: Vec<crate::scene::Handle> = (0..6).map(|k| scene.insert(probe, &Shape::Circle { center: V2::new(-500_000 + k * 190_000, 300_000), radius: 30_000 })).collect();
        scene.set_emphasis(handles[5], crate::scene::Emphasis::Highlight);
        (scene, handles)
    }

    fn edited_against_whole(mirror: bool, edit: &mut dyn FnMut(usize, &mut Scene, &[crate::scene::Handle])) -> (usize, usize) {
        let size = (120, 80);
        let camera = Camera { center: [0.0, 0.0], pixels_per_nm: 120.0 / 1_300_000.0, rotation_deg: 0.0 };
        let (mut scene, handles) = probed_scene(mirror);
        let before = render_rgba(&scene, &camera, size);
        let mut step = |frame: usize, s: &mut Scene| edit(frame.saturating_sub(1), s, &handles);
        let edited = render_rgba_cameras(Frames::Edited(&mut scene, &mut step), &[camera; 6], size, false, None, false).expect("read the rendered image");
        let whole = render_rgba(&scene, &camera, size);
        let differ = |a: &[u8], b: &[u8]| a.chunks(4).zip(b.chunks(4)).filter(|(a, b)| a != b).count();
        (differ(&before, &whole), differ(&edited, &whole))
    }

    #[test]
    #[ignore = "release: Translate/remove/replace/insert drawn in place equals whole draw; multi-frame GPU"]
    fn an_edit_drawn_in_place_equals_a_whole_draw_of_the_edited_scene() {
        for mirror in [false, true] {
            let (changed, wrong) = edited_against_whole(mirror, &mut |frame, scene, handles| match frame {
                1 => scene.translate(handles[1], V2::new(60_000, -40_000)),
                2 => {
                    scene.remove(handles[2]);
                    scene.replace(handles[4], &Shape::Segment { a: V2::new(200_000, 100_000), b: V2::new(400_000, 350_000), width: 20_000 });
                }
                3 => {
                    scene.insert(crate::scene::LayerId(0), &Shape::Circle { center: V2::new(-300_000, -200_000), radius: 50_000 });
                }
                _ => {}
            });
            assert!(changed > 20, "the edit changes the picture: {changed} pixels, mirror {mirror}");
            assert_eq!(wrong, 0, "pixels that differ between the edit drawn in place and a whole draw, mirror {mirror}");
        }
    }

    #[test]
    #[ignore = "release: Wide edit stays split then rests on whole draw while small edit draws in place; multi-frame GPU"]
    fn an_edit_whose_damage_costs_more_than_a_part_is_drawn_split_and_rests_on_a_whole_draw() {
        let size = (120, 80);
        let camera = Camera { center: [0.0, 0.0], pixels_per_nm: 120.0 / 1_300_000.0, rotation_deg: 0.0 };
        let differ = |a: &[u8], b: &[u8]| a.chunks(4).zip(b.chunks(4)).filter(|(a, b)| a != b).count();
        let by = V2::new(30_000, -20_000);
        for mirror in [false, true] {
            for wide in [false, true] {
                let (scene, handles) = probed_scene(mirror);
                let moved = if wide { scene.query(V2::new(-800_000, -500_000), V2::new(800_000, 500_000)) } else { vec![handles[1]] };
                let mut edited = scene.clone();
                moved.iter().for_each(|&h| edited.translate(h, by));
                let (before, whole) = (render_rgba(&scene, &camera, size), render_rgba(&edited, &camera, size));
                let mut step = |frame: usize, s: &mut Scene| {
                    if frame == 2 {
                        moved.iter().for_each(|&h| s.translate(h, by));
                    }
                };
                let at_edit = render_rgba_cameras(Frames::Edited(&mut scene.clone(), &mut step), &[camera; 3], size, false, Some((1, 40.0)), false).expect("read the rendered image");
                let rested = render_rgba_cameras(Frames::Edited(&mut scene.clone(), &mut step), &[camera; 3], size, false, Some((1, 40.0)), true).expect("read the rendered image");
                assert!(differ(&before, &whole) > 20, "the edit changes the picture, mirror {mirror}, wide {wide}");
                match wide {
                    true => assert_eq!(differ(&at_edit, &before), 0, "a wide edit keeps the shown picture while its split draw runs, mirror {mirror}"),
                    false => assert_eq!(differ(&at_edit, &whole), 0, "a small edit is drawn in place at once, mirror {mirror}"),
                }
                assert_eq!(differ(&rested, &whole), 0, "pixels that differ between the rested and a whole draw, mirror {mirror}, wide {wide}");
            }
        }
    }

    #[test]
    #[ignore = "release: New scene inheriting upload draws whole-upload pixels, incl. late install; multi-frame GPU"]
    fn a_new_scene_that_inherits_the_upload_of_the_shown_scene_draws_the_pixels_of_a_whole_upload() {
        use crate::scene::{Emphasis, Handle};
        let (tinted, written) = (Handle(54), Handle(50));
        for mirror in [false, true] {
            for later in [false, true] {
                let mut rebuilt: Option<Scene> = None;
                let (changed, wrong) = edited_against_whole(mirror, &mut |frame, shown, handles| match frame {
                    1 => shown.set_tint(tinted, 2),
                    2 => {
                        shown.set_tint(tinted, 1);
                        let uploaded = shown.clone();
                        let (mut new, _) = probed_scene(mirror);
                        new.translate(handles[1], V2::new(60_000, -40_000));
                        new.replace(handles[4], &Shape::Segment { a: V2::new(200_000, 100_000), b: V2::new(400_000, 350_000), width: 20_000 });
                        new.set_emphasis(handles[2], Emphasis::Highlight);
                        new.share_with(&uploaded);
                        drop(uploaded);
                        if later {
                            shown.translate(written, V2::new(90_000, 70_000));
                            rebuilt = Some(new);
                        } else {
                            let uploaded = std::mem::replace(shown, new);
                            shown.inherit_upload(uploaded);
                        }
                    }
                    3 => {
                        if let Some(new) = rebuilt.take() {
                            let uploaded = std::mem::replace(shown, new);
                            shown.inherit_upload(uploaded);
                        }
                    }
                    4 => shown.translate(handles[2], V2::new(-30_000, 20_000)),
                    _ => {}
                });
                assert!(changed > 20, "the new scene changes the picture: {changed} pixels, mirror {mirror}, installed a frame later {later}");
                assert_eq!(wrong, 0, "pixels that differ between the inherited upload and a whole upload, mirror {mirror}, installed a frame later {later}");
            }
        }
    }

    #[test]
    #[ignore = "release: Board scene patched on a thread after delete/undo/move equals whole build; parses board, threaded GPU patch"]
    fn a_board_scene_patched_on_a_thread_after_deletes_undos_and_moves_draws_the_pixels_of_a_whole_build() {
        use kelvin_engine::core::pcb_item::{move_item, BoardItem};
        use kelvin_engine::pcb::board::Board;

        use crate::pcb::{BoardScene, Inputs, ViewOptions};
        use crate::scene::{Emphasis, Handle};

        let board = kelvin_engine::pcb::parse_board(include_str!("../color_preview_board.kicad_pcb")).expect("the preview board parses");
        let plain = Inputs::default();
        let f = board.footprints.iter().position(|fp| fp.reference() == "R74").expect("R74 is on the board");
        let mut deleted = board.clone();
        deleted.footprints.remove(f);
        deleted.tracks.remove(0);
        let removed = vec![board.footprints[f].uuid, board.tracks[0].uuid()];
        let mut moved = board.clone();
        let mut item = BoardItem::Footprint((*moved.footprints[f]).clone());
        move_item(&mut item, V2::new(2_540_000, -1_270_000));
        let BoardItem::Footprint(footprint) = item else { unreachable!("a footprint stays a footprint") };
        moved.footprints[f] = footprint.into();
        let steps: [(&Board, &Board, Vec<kelvin_engine::kiid::Kiid>); 3] = [(&board, &deleted, removed.clone()), (&deleted, &board, removed), (&board, &moved, vec![board.footprints[f].uuid])];
        let size = (240, 160);
        for flipped in [false, true] {
            let view = ViewOptions { flipped, ..ViewOptions::default() };
            let probe = BoardScene::build(&board, &plain, view.clone(), 1e-5);
            let (lo, hi) = probe.bounds().expect("the board has bounds");
            let pixels_per_nm = f64::from(size.0) / f64::from(hi.x - lo.x).max(f64::from(hi.y - lo.y) * 1.5);
            let camera = Camera { center: [(f64::from(lo.x) + f64::from(hi.x)) / 2.0, (f64::from(lo.y) + f64::from(hi.y)) / 2.0], pixels_per_nm, rotation_deg: 0.0 };
            let mut builder = BoardScene::build(&board, &plain, view.clone(), pixels_per_nm);
            let mut scene = std::mem::replace(&mut builder.scene, Scene::new([0.0; 3]));
            let mut waiting: Option<Scene> = None;
            let mut step = |frame: usize, shown: &mut Scene| {
                if let (3, Some(new)) = (frame, waiting.take()) {
                    let uploaded = std::mem::replace(shown, new);
                    shown.inherit_upload(uploaded);
                    (0..shown.slot_count() as u32 / 2).for_each(|h| shown.set_emphasis(Handle(h), Emphasis::Hidden));
                }
                let k = match frame {
                    1 => 0,
                    2 => 1,
                    4 => 2,
                    _ => return,
                };
                let (old, new, ids) = &steps[k];
                let mut copy = builder.clone();
                copy.scene = shown.clone();
                let uploaded = shown.clone();
                let mut patched = copy.patched(old, new, &plain, view.clone(), pixels_per_nm, ids).unwrap_or_else(|_| panic!("step {k} is patched"));
                patched.scene.share_with(&uploaded);
                drop(uploaded);
                let new_scene = std::mem::replace(&mut patched.scene, Scene::new([0.0; 3]));
                builder = patched;
                if frame == 2 {
                    (shown.slot_count() as u32 / 2..shown.slot_count() as u32).for_each(|h| shown.set_emphasis(Handle(h), Emphasis::Hidden));
                    waiting = Some(new_scene);
                } else {
                    let uploaded = std::mem::replace(shown, new_scene);
                    shown.inherit_upload(uploaded);
                }
            };
            let patched = render_rgba_cameras(Frames::Edited(&mut scene, &mut step), &[camera; 8], size, false, None, false).expect("read the rendered image");
            let whole_of = |b: &Board| render_rgba(&BoardScene::build(b, &plain, view.clone(), pixels_per_nm).scene, &camera, size);
            let (before, whole) = (whole_of(&board), whole_of(&moved));
            let differ = |a: &[u8], b: &[u8]| a.chunks(4).zip(b.chunks(4)).filter(|(a, b)| a != b).count();
            assert!(differ(&before, &whole) > 20, "the move changes the picture, flipped {flipped}");
            assert_eq!(differ(&patched, &whole), 0, "pixels that differ between the patched scenes and a whole build, flipped {flipped}");
        }
    }

    #[test]
    #[ignore = "release: Drag offset drawing equals moved-one-by-one in pixels, hits, queries and bounds over probe grid"]
    fn a_drag_drawn_with_the_moving_offset_equals_the_shapes_moved_one_by_one_in_picture_hits_and_queries() {
        let size = (120, 80);
        let camera = Camera { center: [0.0, 0.0], pixels_per_nm: 120.0 / 1_300_000.0, rotation_deg: 0.0 };
        let steps = [V2::new(30_000, 10_000), V2::new(25_000, -40_000), V2::new(-5_000, 60_000)];
        let differ = |a: &[u8], b: &[u8]| a.chunks(4).zip(b.chunks(4)).filter(|(a, b)| a != b).count();
        let points: Vec<V2> = (-20..20).flat_map(|x| (-15..15).map(move |y| V2::new(x * 35_000 + 3_000, y * 30_000 - 7_000))).collect();
        let boxes = [(V2::new(-700_000, -450_000), V2::new(700_000, 450_000)), (V2::new(-300_000, -200_000), V2::new(-100_000, 50_000)), (V2::new(-120_000, -60_000), V2::new(-110_000, -50_000))];
        for mirror in [false, true] {
            for (lo, hi, many) in [(V2::new(-700_000, -450_000), V2::new(0, 0), true), (V2::new(-200_000, -100_000), V2::new(-60_000, 0), false)] {
                let mut eager = busy_scene(mirror);
                let handles = eager.query(lo, hi);
                assert_eq!(handles.len() > 32, many, "{} shapes picked", handles.len());
                let before = render_rgba(&eager, &camera, size);
                for by in steps {
                    handles.iter().for_each(|&h| eager.translate(h, by));
                }
                let mut dragged = busy_scene(mirror);
                dragged.build_hit_index();
                let edited = render_rgba_cameras(Frames::Edited(&mut dragged, &mut |frame, s| if let Some(&by) = steps.get(frame.wrapping_sub(1)) { s.translate_all(&handles, by) }), &[camera; 5], size, false, None, false).expect("read the rendered image");
                let whole = render_rgba(&eager, &camera, size);
                assert!(differ(&before, &whole) > 20, "the drag changes the picture, mirror {mirror}, many {many}");
                assert_eq!(differ(&edited, &whole), 0, "pixels that differ between the drag drawn in place and the shapes moved one by one, mirror {mirror}, many {many}");
                for settled in [false, true] {
                    if settled {
                        dragged.settle();
                    }
                    for &p in &points {
                        assert_eq!(dragged.hit_test(p, 9_000), eager.hit_test(p, 9_000), "hits at {p:?}, settled {settled}");
                    }
                    for (lo, hi) in boxes {
                        assert_eq!(dragged.query(lo, hi), eager.query(lo, hi), "query {lo:?} {hi:?}, settled {settled}");
                    }
                    for &h in &handles {
                        assert_eq!(dragged.bounds(h), eager.bounds(h));
                    }
                }
                assert_eq!(differ(&render_rgba(&dragged, &camera, size), &whole), 0, "the settled scene draws the same picture");
            }
        }
    }

    #[test]
    #[ignore = "release: Layer gaining/losing highlight drawn in place equals whole draw; multi-frame GPU"]
    fn a_layer_that_gains_or_loses_its_highlight_is_drawn_in_place_equal_to_a_whole_draw() {
        for mirror in [false, true] {
            let (changed, wrong) = edited_against_whole(mirror, &mut |frame, scene, handles| {
                use crate::scene::Emphasis;
                match frame {
                    1 => scene.set_emphasis(handles[5], Emphasis::Normal),
                    2 => scene.set_emphasis(handles[2], Emphasis::Highlight),
                    3 => {
                        scene.set_emphasis(handles[2], Emphasis::Normal);
                        scene.set_emphasis(handles[0], Emphasis::Highlight);
                    }
                    4 => {
                        scene.insert(crate::scene::LayerId(0), &Shape::Circle { center: V2::new(450_000, 300_000), radius: 50_000 });
                    }
                    _ => {}
                }
            });
            assert!(changed > 20, "the highlight changes the picture: {changed} pixels, mirror {mirror}");
            assert_eq!(wrong, 0, "pixels that differ between the highlight drawn in place and a whole draw, mirror {mirror}");
        }
    }

    #[test]
    fn a_highlight_lane_taken_by_another_layer_during_a_split_draw_keeps_no_old_highlight() {
        use crate::scene::Emphasis;
        let size = (120, 80);
        let camera = Camera { center: [0.0, 0.0], pixels_per_nm: 120.0 / 1_300_000.0, rotation_deg: 0.0 };
        for mirror in [false, true] {
            let mut scene = Scene::new([0.1, 0.1, 0.1]);
            scene.mirror = mirror;
            scene.dim_normal = true;
            scene.lod_scale = 40.0;
            let first = scene.add_layer(LayerStyle { color: [0.9, 0.2, 0.2], opacity: 0.8, visible: true });
            let second = scene.add_layer(LayerStyle { color: [0.2, 0.5, 0.9], opacity: 0.8, visible: true });
            let old = scene.insert(first, &Shape::Rect { center: V2::new(-200_000, 0), size: V2::new(500_000, 500_000), rotation: 0.0 });
            let under = scene.insert(second, &Shape::Rect { center: V2::new(-200_000, 0), size: V2::new(500_000, 500_000), rotation: 0.0 });
            let new = scene.insert(second, &Shape::Circle { center: V2::new(450_000, 250_000), radius: 40_000 });
            scene.set_emphasis(old, Emphasis::Highlight);
            let mut step = |frame: usize, s: &mut Scene| match frame {
                1 => s.set_emphasis(old, Emphasis::Normal),
                2 => [old, under, new].iter().for_each(|&h| s.translate(h, V2::new(20_000, 10_000))),
                3 => s.set_emphasis(new, Emphasis::Highlight),
                _ => {}
            };
            let drawn = render_rgba_cameras(Frames::Edited(&mut scene, &mut step), &[camera; 4], size, false, Some((2, 40.0)), true).expect("read the rendered image");
            let whole = render_rgba(&scene, &camera, size);
            let wrong = drawn.chunks(4).zip(whole.chunks(4)).filter(|(a, b)| a != b).count();
            assert_eq!(wrong, 0, "pixels that differ from a whole draw after a highlight lane changed layers during a split draw, mirror {mirror}");
        }
    }

    #[test]
    fn a_part_that_draws_many_bands_at_once_leaves_none_of_them_out() {
        let size = (120, 80);
        let camera = Camera { center: [0.0, 0.0], pixels_per_nm: 120.0 / 1_300_000.0, rotation_deg: 0.0 };
        let scene = busy_scene(false);
        let whole = render_rgba(&scene, &camera, size);
        let (device, queue) = headless_device();
        let mut renderer = Renderer::new(&device);
        renderer.upload(&device, &queue, &scene);
        let mut draw = |full_ms, rest| super::draw_frames(&device, &queue, &mut renderer, Frames::Shared(&scene), &[camera], size, false, Some((0, full_ms)), rest).expect("read the rendered image");
        draw(40_000.0, false);
        let rested = draw(10.0, true);
        let wrong = rested.chunks(4).zip(whole.chunks(4)).filter(|(a, b)| a != b).count();
        assert_eq!(wrong, 0, "pixels that differ between a draw whose last part has many bands and a whole draw");
    }

    #[test]
    #[ignore = "release: Pan over 1,000,000-shape culled layer keeps small earlier layer; huge scene GPU render"]
    fn pans_over_a_large_culled_layer_keep_the_small_layer_drawn_before_it() {
        let size = (480, 320);
        let start = Camera { center: [0.0, 0.0], pixels_per_nm: 480.0 / 1_300_000.0, rotation_deg: 0.0 };
        let mut scene = Scene::new([0.1, 0.1, 0.1]);
        let style = |color| LayerStyle { color, opacity: 0.9, visible: true };
        let large = scene.add_layer(style([0.2, 0.9, 0.2]));
        let first = scene.add_layer(style([0.9, 0.2, 0.2]));
        scene.set_layer_order(&[first, large]);
        for k in 0..1_000_000_i32 {
            let side = if k % 2 == 0 { -4_000_000 } else { 4_000_000 };
            let at = V2::new(side, (k % 997) * 800 - 400_000);
            scene.insert(large, &Shape::Segment { a: at, b: V2::new(at.x + 5_000, at.y + 3_000), width: 800 });
        }
        for k in -20..20 {
            scene.insert(first, &Shape::Segment { a: V2::new(-900_000, k * 20_000), b: V2::new(900_000, k * 20_000), width: 4_000 });
        }
        let mut cameras = vec![start];
        for pan in [[17.0, 0.0], [0.0, -11.0], [-9.0, 7.0]] {
            let at: Camera = *cameras.last().expect("a start camera");
            cameras.push(Camera { center: [at.center[0] + pan[0] / at.pixels_per_nm, at.center[1] + pan[1] / at.pixels_per_nm], pixels_per_nm: at.pixels_per_nm, rotation_deg: 0.0 });
        }
        let unchecked = wgpu::InstanceDescriptor::new_without_display_handle().flags - wgpu::InstanceFlags::VALIDATION_INDIRECT_CALL;
        let (device, queue) = super::request_device_flagged(unchecked, false).expect("a device made as Rune makes it, without indirect-call validation");
        let draw = |redraw_all| {
            let mut renderer = Renderer::new(&device);
            renderer.set_full_draw_ms(0.0);
            renderer.upload(&device, &queue, &scene);
            super::draw_frames(&device, &queue, &mut renderer, Frames::Shared(&scene), &cameras, size, redraw_all, None, false).expect("read the rendered image")
        };
        let (panned, whole) = (draw(false), draw(true));
        assert!(whole.chunks(4).filter(|p| p[0] > 150).count() > 1_000, "the first layer draws");
        let different = panned.chunks(4).zip(whole.chunks(4)).filter(|(a, b)| a != b).count();
        assert_eq!(different, 0, "pixels that differ between the panned and the whole frame");
    }

    #[test]
    fn an_edit_that_adds_prims_within_the_room_keeps_the_cull_buffers_and_the_picture_of_a_fresh_renderer() {
        let size = (160, 96);
        let camera = Camera { center: [-700_000.0, -400_000.0], pixels_per_nm: 160.0 / 400_000.0, rotation_deg: 0.0 };
        let mut scene = Scene::new([0.0; 3]);
        let layer = scene.add_layer(LayerStyle { color: [0.9, 0.5, 0.2], opacity: 0.9, visible: true });
        for k in 0..1_000_i32 {
            scene.insert(layer, &Shape::Circle { center: V2::new(k % 40 * 60_000 - 1_200_000, k / 40 * 60_000 - 700_000), radius: 9_000 });
        }
        let (device, queue) = headless_device();
        let mut renderer = Renderer::new(&device);
        renderer.set_full_draw_ms(0.0);
        renderer.sync(&device, &queue, &mut scene);
        let first = draw_frames(&device, &queue, &mut renderer, Frames::Shared(&scene), &[camera], size, true, None, true).expect("read the rendered image");
        let made = renderer.memory().cull_allocations;
        assert!(made >= 1, "the layer is mostly off screen, so it is culled");
        scene.insert(layer, &Shape::Circle { center: V2::new(-700_000, -400_000), radius: 40_000 });
        renderer.sync(&device, &queue, &mut scene);
        let edited = draw_frames(&device, &queue, &mut renderer, Frames::Shared(&scene), &[camera], size, true, None, true).expect("read the rendered image");
        assert_eq!(renderer.memory().cull_allocations, made, "one more prim fits the room");
        assert!(edited != first, "the new circle is drawn");
        assert_eq!(edited, render_rgba(&scene, &camera, size));
    }
