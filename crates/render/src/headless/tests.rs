    use kelvin_engine::geom::V2;

    use super::*;
    use crate::scene::{LayerStyle, Shape};

    fn centre_pixel(scene: &Scene) -> [u8; 3] {
        let size = (64, 64);
        let camera = Camera { center: [0.0, 0.0], pixels_per_nm: 64.0 / 1_000_000.0 };
        let rgba = render_rgba(scene, &camera, size);
        let at = ((size.1 / 2 * size.0 + size.0 / 2) * 4) as usize;
        [rgba[at], rgba[at + 1], rgba[at + 2]]
    }

    fn parallel_stage_scene() -> Scene {
        let mut scene = Scene::new([0.05, 0.05, 0.08]);
        let layers: Vec<_> = (0..6u32)
            .map(|k| scene.add_layer(LayerStyle { color: [0.2 + 0.1 * k as f32, 0.7 - 0.1 * k as f32, 0.4], opacity: 0.8, visible: k != 3 }))
            .collect();
        scene.set_layer_palette(layers[1], vec![[1.0, 0.0, 0.0, 1.0], [0.0, 1.0, 0.0, 1.0]]);
        for i in 0..300i32 {
            let layer = layers[(i % 6) as usize];
            let at = V2::new((i % 20) * 40_000 - 400_000, (i / 20) * 40_000 - 300_000);
            let handle = scene.insert(layer, &Shape::Segment { a: at, b: at + V2::new(30_000, 15_000), width: 6_000 });
            scene.insert(layer, &Shape::Circle { center: at, radius: 9_000 });
            scene.insert(layer, &Shape::Polygon { outline: vec![at, at + V2::new(20_000, 0), at + V2::new(10_000, 25_000)], holes: Vec::new() });
            if i % 7 == 0 {
                scene.set_tint(handle, 1);
            }
        }
        scene
    }

    #[test]
    #[ignore = "release: Parallel-staged layers must pixel-match direct upload; busy GPU frame, no gate reaches the stager"]
    fn layers_staged_in_parallel_draw_the_same_pixels_as_layers_uploaded_one_after_the_other() {
        let camera = Camera { center: [0.0, 0.0], pixels_per_nm: 400.0 / 1_000_000.0 };
        let mut direct = parallel_stage_scene();
        let drawn = Headless::new().expect("a headless device").rgba(&mut direct, &camera, (400, 300), false);
        let mut staged = parallel_stage_scene();
        let mut headless = Headless::new().expect("a headless device");
        let mut renderer = Renderer::new(&headless.device);
        renderer.set_full_draw_ms(0.0);
        renderer.stager(&headless.device, &headless.queue).stage_whole(&mut staged);
        assert!(staged.staged.is_some());
        renderer.sync(&headless.device, &headless.queue, &mut staged);
        let id = staged.id;
        headless.renderers.push((id, renderer));
        let drawn_staged = headless.rgba(&mut staged, &camera, (400, 300), false);
        assert!(drawn.iter().any(|&b| b != drawn[0]), "the scene draws something");
        assert_eq!(drawn, drawn_staged);
    }

    #[test]
    fn reordering_two_overlapping_layers_flips_the_pixel_that_shows() {
        let mut scene = Scene::new([0.0; 3]);
        let red = scene.add_layer(LayerStyle { color: [1.0, 0.0, 0.0], opacity: 1.0, visible: true });
        let blue = scene.add_layer(LayerStyle { color: [0.0, 0.0, 1.0], opacity: 1.0, visible: true });
        for layer in [red, blue] {
            scene.insert(layer, &Shape::Rect { center: V2::new(0, 0), size: V2::new(500_000, 500_000), rotation: 0.0 });
        }
        let created = centre_pixel(&scene);
        scene.set_layer_order(&[blue, red]);
        let reordered = centre_pixel(&scene);
        assert!(created[2] > 200 && created[0] < 50, "the layer made last draws on top: {created:?}");
        assert!(reordered[0] > 200 && reordered[2] < 50, "after the reorder the first made layer draws on top: {reordered:?}");
    }

    fn lit_box(rgba: &[u8], size: (u32, u32)) -> Option<[u32; 4]> {
        let lit: Vec<(u32, u32)> = (0..size.1).flat_map(|y| (0..size.0).map(move |x| (x, y))).filter(|&(x, y)| rgba[((y * size.0 + x) * 4) as usize] > 127).collect();
        let (x0, x1) = (lit.iter().map(|p| p.0).min()?, lit.iter().map(|p| p.0).max()?);
        let (y0, y1) = (lit.iter().map(|p| p.1).min()?, lit.iter().map(|p| p.1).max()?);
        Some([x0, y0, x1 + 1, y1 + 1])
    }

    #[test]
    fn a_rotated_rectangle_one_metre_from_the_origin_keeps_its_corners_within_a_pixel() {
        let size = (200, 200);
        let far = 1_000_000_000;
        let ppnm = 100.0 / 1_000_000.0;
        let camera = Camera { center: [f64::from(far), 0.0], pixels_per_nm: ppnm };
        let mut scene = Scene::new([0.0; 3]);
        let layer = scene.add_layer(LayerStyle { color: [1.0, 0.0, 0.0], opacity: 1.0, visible: true });
        let rotation = 30.0_f64.to_radians();
        scene.insert(layer, &Shape::Rect { center: V2::new(far, 0), size: V2::new(1_000_000, 400_000), rotation });
        let found = lit_box(&render_rgba(&scene, &camera, size), size).expect("the rectangle draws");
        let (sin, cos) = rotation.sin_cos();
        let half = [500_000.0, 200_000.0];
        let reach = [half[0] * cos.abs() + half[1] * sin.abs(), half[0] * sin.abs() + half[1] * cos.abs()];
        let expected = [100.0 - reach[0] * ppnm, 100.0 - reach[1] * ppnm, 100.0 + reach[0] * ppnm, 100.0 + reach[1] * ppnm];
        for (found, expected) in found.iter().zip(expected) {
            assert!((f64::from(*found) - expected).abs() <= 1.0, "the lit box {found:?} against the expected {expected:?}");
        }
    }

    fn coverage_of_a_disc(radius_px: f64, size: (u32, u32)) -> f64 {
        let ppnm = 100.0 / 1_000_000.0;
        let camera = Camera { center: [0.0, 0.0], pixels_per_nm: ppnm };
        let mut scene = Scene::new([0.0; 3]);
        let layer = scene.add_layer(LayerStyle { color: [1.0, 0.0, 0.0], opacity: 1.0, visible: true });
        scene.insert(layer, &Shape::Circle { center: V2::new(0, 0), radius: (radius_px / ppnm).round() as i32 });
        let rgba = render_rgba(&scene, &camera, size);
        rgba.chunks(4).map(|pixel| f64::from(pixel[0]) / 255.0).sum()
    }

    #[test]
    fn a_disc_smaller_than_a_pixel_adds_the_light_of_its_area_within_the_ramp_error() {
        let area = |radius: f64| std::f64::consts::PI * radius * radius;
        let at_pixel_centre = coverage_of_a_disc(0.15, (33, 33));
        assert!((at_pixel_centre - area(0.15)).abs() <= area(0.15) * 0.3, "on a pixel centre: the light {at_pixel_centre} against the area {}", area(0.15));
        let at_pixel_corner = coverage_of_a_disc(0.15, (32, 32));
        assert!((at_pixel_corner - area(0.15)).abs() <= area(0.15) * 0.6, "on a pixel corner: the light {at_pixel_corner} against the area {}", area(0.15));
        let big = coverage_of_a_disc(4.0, (32, 32));
        assert!((big - area(4.0)).abs() <= area(4.0) * 0.03, "a disc of 4 px: the light {big} against the area {}", area(4.0));
    }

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

    fn pixel(rgba: &[u8], size: (u32, u32), x: u32, y: u32) -> [u8; 3] {
        let at = ((y * size.0 + x) * 4) as usize;
        [rgba[at], rgba[at + 1], rgba[at + 2]]
    }

    fn near(found: [u8; 3], wanted: [u8; 3]) -> bool {
        found.iter().zip(wanted).all(|(f, w)| f.abs_diff(w) <= 2)
    }

    #[test]
    fn a_hidden_tinted_shape_leaves_the_colour_of_the_shape_under_it() {
        let size = (64, 64);
        let camera = Camera { center: [0.0, 0.0], pixels_per_nm: 64.0 / 1_000_000.0 };
        let mut scene = Scene::new([0.0; 3]);
        let layer = tinted_layer(&mut scene, 2);
        let under = scene.insert(layer, &Shape::Rect { center: V2::new(0, 0), size: V2::new(500_000, 500_000), rotation: 0.0 });
        let over = scene.insert(layer, &Shape::Rect { center: V2::new(0, 0), size: V2::new(300_000, 300_000), rotation: 0.0 });
        scene.set_tint(under, 1);
        scene.set_tint(over, 2);
        assert!(near(pixel(&render_rgba(&scene, &camera, size), size, 32, 32), tint_colour(2)));
        scene.set_emphasis(over, crate::scene::Emphasis::Hidden);
        let found = pixel(&render_rgba(&scene, &camera, size), size, 32, 32);
        assert!(near(found, tint_colour(1)), "{found:?} against {:?}", tint_colour(1));
    }

    #[test]
    #[ignore = "release: Release-targets memory plus redraw pixel equality across mirrors and full-draw timings on GPU"]
    fn released_targets_keep_only_the_shown_picture_which_stays_up_until_a_redraw_with_the_same_pixels() {
        let size = (120, 80);
        let camera = Camera { center: [0.0, 0.0], pixels_per_nm: 120.0 / 1_300_000.0 };
        let differ = |a: &[u8], b: &[u8]| a.chunks(4).zip(b.chunks(4)).filter(|(a, b)| a != b).count();
        for mirror in [false, true] {
            let mut scene = busy_scene(mirror);
            let mut headless = Headless::new().expect("a GPU");
            headless.rgba(&mut scene, &camera, size, false);
            let shown = headless.rgba(&mut scene, &camera, size, false);
            let held = headless.renderers[0].1.memory();
            assert_eq!(held.coverage, [size.0, size.1, 2], "five layers take two slices");
            let board = u64::from(size.0 * size.1 * 4);
            for full_ms in [0.0, 40.0] {
                let renderer = &mut headless.renderers[0].1;
                renderer.release_targets();
                renderer.set_full_draw_ms(full_ms);
                let parked = renderer.memory();
                assert_eq!((parked.coverage_bytes(), parked.targets), (0, board), "one board picture stays: {parked:?}");
                assert!(parked.buffers > 0 && parked.buffers <= held.buffers, "the scene buffers stay: {parked:?} against {held:?}");
                let returned = draw_frames(&headless.device, &headless.queue, &mut headless.renderers[0].1, Frames::Shared(&scene), &[camera], size, false, None, false);
                assert_eq!(differ(&shown, &returned), 0, "the first frame after a release shows the picture, mirror {mirror}, full draw {full_ms} ms");
                let redrawn = headless.rgba(&mut scene, &camera, size, false);
                assert_eq!(headless.renderers[0].1.memory().coverage, held.coverage);
                assert_eq!(differ(&shown, &redrawn), 0, "pixels that differ after the redraw, mirror {mirror}, full draw {full_ms} ms");
            }
        }
    }

    #[test]
    #[ignore = "release: Still frame from board cache must equal first frame pixels; multi-frame GPU render"]
    fn a_still_frame_drawn_again_from_the_board_cache_has_the_pixels_of_the_first_frame() {
        use crate::scene::{Emphasis, Knockout};
        let size = (96, 64);
        let camera = Camera { center: [0.0, 0.0], pixels_per_nm: 96.0 / 1_000_000.0 };
        let mut scene = Scene::new([0.1, 0.1, 0.1]);
        let style = |color| LayerStyle { color, opacity: 0.8, visible: true };
        let plain = scene.add_layer(style([0.9, 0.2, 0.2]));
        let lit = scene.add_layer(style([0.2, 0.9, 0.2]));
        let fill = scene.add_layer(style([0.2, 0.2, 0.9]));
        let hidden = scene.add_layer(style([0.9, 0.9, 0.2]));
        let hole = scene.add_layer(style([0.9, 0.2, 0.9]));
        let tinted = tinted_layer(&mut scene, 2);
        scene.set_layer_knockout(fill, Some(Knockout { group: 1, clear: false }));
        scene.set_layer_knockout(hole, Some(Knockout { group: 1, clear: true }));
        for (k, layer) in [plain, lit, fill, hidden, hole, tinted].into_iter().enumerate() {
            let center = V2::new(k as i32 * 120_000 - 300_000, (k as i32 % 2) * 80_000 - 40_000);
            let shape = Shape::Circle { center, radius: 150_000 };
            let handle = if layer == hidden { scene.insert_lod(layer, &shape, 2.0, 0.0) } else { scene.insert(layer, &shape) };
            if layer == lit {
                scene.set_emphasis(handle, Emphasis::Highlight);
            }
            if layer == tinted {
                scene.set_tint(handle, 1);
            }
        }
        let drawn = render_rgba_frames(&scene, &camera, size, 1);
        let cached = render_rgba_frames(&scene, &camera, size, 3);
        assert!(drawn.chunks(4).any(|p| p[1] > 200), "the highlighted disc draws");
        let different = drawn.chunks(4).zip(cached.chunks(4)).filter(|(a, b)| a != b).count();
        assert_eq!(different, 0, "pixels that differ between the drawn and the cached frame");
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
        let start = Camera { center: [0.0, 0.0], pixels_per_nm: 120.0 / 1_300_000.0 };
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
                cameras.push(Camera { center: [at.center[0] + pan[0] / at.pixels_per_nm, at.center[1] + pan[1] / at.pixels_per_nm], pixels_per_nm: at.pixels_per_nm });
            }
            let last = cameras.last().expect("a gesture");
            let whole = render_rgba(&scene, last, size);
            let preview = render_rgba_cameras(Frames::Shared(&scene), &cameras, size, false, Some((1, 40.0)), false);
            let rested = render_rgba_cameras(Frames::Shared(&scene), &cameras, size, false, Some((1, 40.0)), true);
            let differ = |a: &[u8], b: &[u8]| a.chunks(4).zip(b.chunks(4)).filter(|(a, b)| a != b).count();
            assert!(differ(&preview, &whole) > 100, "the gesture's last frame shows the preview, mirror {mirror}");
            assert_eq!(differ(&rested, &whole), 0, "pixels that differ between the rested and the whole frame, mirror {mirror}");
        }
    }

    #[test]
    #[ignore = "release: Panned frames equal whole draws over seven pans and both mirrors; multi-frame GPU"]
    fn frames_after_pans_equal_whole_draws_of_the_same_pixel_snapped_views() {
        let size = (120, 80);
        let start = Camera { center: [0.0, 0.0], pixels_per_nm: 120.0 / 1_300_000.0 };
        for mirror in [false, true] {
            let scene = busy_scene(mirror);
            let mut cameras = vec![start];
            for pan in [[7.0, 0.0], [0.0, -5.0], [-3.0, 4.0], [12.0, 9.0], [-30.0, -2.0], [2.4, -1.7], [0.3, 0.2]] {
                let at: Camera = *cameras.last().expect("a start camera");
                cameras.push(Camera { center: [at.center[0] + pan[0] / at.pixels_per_nm, at.center[1] + pan[1] / at.pixels_per_nm], pixels_per_nm: at.pixels_per_nm });
            }
            let panned = render_rgba_cameras(Frames::Shared(&scene), &cameras, size, false, None, false);
            let whole = render_rgba_cameras(Frames::Shared(&scene), &cameras, size, true, None, false);
            assert!(whole.chunks(4).filter(|p| p[1] > 150).count() > 50, "the scene draws");
            let different = panned.chunks(4).zip(whole.chunks(4)).filter(|(a, b)| a != b).count();
            assert_eq!(different, 0, "pixels that differ between the panned and the whole frame, mirror {mirror}");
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
        let camera = Camera { center: [0.0, 0.0], pixels_per_nm: 120.0 / 1_300_000.0 };
        let (mut scene, handles) = probed_scene(mirror);
        let before = render_rgba(&scene, &camera, size);
        let mut step = |frame: usize, s: &mut Scene| edit(frame.saturating_sub(1), s, &handles);
        let edited = render_rgba_cameras(Frames::Edited(&mut scene, &mut step), &[camera; 6], size, false, None, false);
        let whole = render_rgba(&scene, &camera, size);
        let differ = |a: &[u8], b: &[u8]| a.chunks(4).zip(b.chunks(4)).filter(|(a, b)| a != b).count();
        (differ(&before, &whole), differ(&edited, &whole))
    }

    #[test]
    #[ignore = "release: Selection drawn in place equals whole draw; multi-frame GPU equivalence not covered by gates"]
    fn a_selection_drawn_in_place_equals_a_whole_draw_of_the_selected_scene() {
        for mirror in [false, true] {
            let (changed, wrong) = edited_against_whole(mirror, &mut |frame, scene, handles| {
                use crate::scene::Emphasis;
                match frame {
                    1 => scene.set_emphasis(handles[0], Emphasis::Highlight),
                    2 => {
                        scene.set_emphasis(handles[0], Emphasis::Normal);
                        scene.set_emphasis(handles[3], Emphasis::Highlight);
                    }
                    _ => {}
                }
            });
            assert!(changed > 20, "the selection changes the picture: {changed} pixels, mirror {mirror}");
            assert_eq!(wrong, 0, "pixels that differ between the selection drawn in place and a whole draw, mirror {mirror}");
        }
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
        let camera = Camera { center: [0.0, 0.0], pixels_per_nm: 120.0 / 1_300_000.0 };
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
                let at_edit = render_rgba_cameras(Frames::Edited(&mut scene.clone(), &mut step), &[camera; 3], size, false, Some((1, 40.0)), false);
                let rested = render_rgba_cameras(Frames::Edited(&mut scene.clone(), &mut step), &[camera; 3], size, false, Some((1, 40.0)), true);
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
            let camera = Camera { center: [(f64::from(lo.x) + f64::from(hi.x)) / 2.0, (f64::from(lo.y) + f64::from(hi.y)) / 2.0], pixels_per_nm };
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
            let patched = render_rgba_cameras(Frames::Edited(&mut scene, &mut step), &[camera; 8], size, false, None, false);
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
        let camera = Camera { center: [0.0, 0.0], pixels_per_nm: 120.0 / 1_300_000.0 };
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
                let edited = render_rgba_cameras(Frames::Edited(&mut dragged, &mut |frame, s| if let Some(&by) = steps.get(frame.wrapping_sub(1)) { s.translate_all(&handles, by) }), &[camera; 5], size, false, None, false);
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
        let camera = Camera { center: [0.0, 0.0], pixels_per_nm: 120.0 / 1_300_000.0 };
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
            let drawn = render_rgba_cameras(Frames::Edited(&mut scene, &mut step), &[camera; 4], size, false, Some((2, 40.0)), true);
            let whole = render_rgba(&scene, &camera, size);
            let wrong = drawn.chunks(4).zip(whole.chunks(4)).filter(|(a, b)| a != b).count();
            assert_eq!(wrong, 0, "pixels that differ from a whole draw after a highlight lane changed layers during a split draw, mirror {mirror}");
        }
    }

    fn probed(mirror: bool, select: bool) -> (Scene, Vec<crate::scene::Handle>) {
        let mut scene = busy_scene(mirror);
        let probe = scene.add_layer(LayerStyle { color: [0.9, 0.9, 0.2], opacity: 0.9, visible: true });
        let handles: Vec<crate::scene::Handle> = (0..4).map(|k| scene.insert(probe, &Shape::Circle { center: V2::new(-500_000 + k * 190_000, 300_000), radius: 30_000 })).collect();
        scene.dim_normal = !select;
        if !select {
            scene.set_emphasis(handles[0], crate::scene::Emphasis::Highlight);
        }
        (scene, handles)
    }

    fn dim_step(frame: usize, scene: &mut Scene, handles: &[crate::scene::Handle], select: bool) {
        use crate::scene::Emphasis;
        match frame {
            2 => {
                scene.dim_normal = select;
                scene.set_emphasis(handles[0], if select { Emphasis::Highlight } else { Emphasis::Normal });
            }
            3 => {
                scene.translate(handles[2], V2::new(40_000, -30_000));
                scene.insert(crate::scene::LayerId(0), &Shape::Circle { center: V2::new(-200_000, -250_000), radius: 60_000 });
            }
            _ => {}
        }
    }

    fn dimmed_in_parts(mirror: bool, select: bool) -> (usize, usize, usize) {
        let size = (120, 80);
        let camera = Camera { center: [0.0, 0.0], pixels_per_nm: 120.0 / 1_300_000.0 };
        let (mut first, handles) = probed(mirror, select);
        let before = render_rgba(&first, &camera, size);
        let between = render_rgba_cameras(Frames::Edited(&mut first, &mut |frame, s| dim_step(frame, s, &handles, select)), &[camera; 3], size, false, Some((2, 40.0)), false);
        let (mut scene, handles) = probed(mirror, select);
        let rested = render_rgba_cameras(Frames::Edited(&mut scene, &mut |frame, s| dim_step(frame, s, &handles, select)), &[camera; 4], size, false, Some((2, 40.0)), true);
        let whole = render_rgba(&scene, &camera, size);
        let differ = |a: &[u8], b: &[u8]| a.chunks(4).zip(b.chunks(4)).filter(|(a, b)| a != b).count();
        (differ(&before, &whole), differ(&between, &before), differ(&rested, &whole))
    }

    #[test]
    #[ignore = "release: First selection/deselection shows old picture until parts end, then equals whole draw; multi-frame GPU"]
    fn a_first_selection_and_a_deselection_show_the_old_picture_until_their_parts_end_and_then_equal_a_whole_draw() {
        for mirror in [false, true] {
            for select in [true, false] {
                let (changed, between, wrong) = dimmed_in_parts(mirror, select);
                assert!(changed > 1000, "dimming changes the picture: {changed} pixels, mirror {mirror}, select {select}");
                assert_eq!(between, 0, "the frame of the first part shows the old picture, mirror {mirror}, select {select}");
                assert_eq!(wrong, 0, "pixels that differ between the rest frame and a whole draw, mirror {mirror}, select {select}");
            }
        }
    }

    #[test]
    #[ignore = "release: First picture after open draws in parts over background then equals whole draw; GPU sequence"]
    fn the_first_picture_after_open_is_drawn_in_parts_over_the_background_and_then_equals_a_whole_draw() {
        let size = (120, 80);
        let camera = Camera { center: [0.0, 0.0], pixels_per_nm: 120.0 / 1_300_000.0 };
        for mirror in [false, true] {
            let scene = busy_scene(mirror);
            let whole = render_rgba(&scene, &camera, size);
            let first = render_rgba_cameras(Frames::Shared(&scene), &[camera], size, false, Some((0, 40.0)), false);
            let rested = render_rgba_cameras(Frames::Shared(&scene), &[camera], size, false, Some((0, 40.0)), true);
            assert!(first.chunks(4).all(|p| p == &first[..4]), "the first part shows only the background colour, mirror {mirror}");
            assert!(first.chunks(4).zip(whole.chunks(4)).filter(|(a, b)| a != b).count() > 100, "the first part is not the picture yet, mirror {mirror}");
            let different = rested.chunks(4).zip(whole.chunks(4)).filter(|(a, b)| a != b).count();
            assert_eq!(different, 0, "pixels that differ between the first picture and a whole draw, mirror {mirror}");
        }
    }

    #[test]
    fn a_part_that_draws_many_bands_at_once_leaves_none_of_them_out() {
        let size = (120, 80);
        let camera = Camera { center: [0.0, 0.0], pixels_per_nm: 120.0 / 1_300_000.0 };
        let scene = busy_scene(false);
        let whole = render_rgba(&scene, &camera, size);
        let (device, queue) = headless_device();
        let mut renderer = Renderer::new(&device);
        renderer.upload(&device, &queue, &scene);
        let mut draw = |full_ms, rest| super::draw_frames(&device, &queue, &mut renderer, Frames::Shared(&scene), &[camera], size, false, Some((0, full_ms)), rest);
        draw(40_000.0, false);
        let rested = draw(10.0, true);
        let wrong = rested.chunks(4).zip(whole.chunks(4)).filter(|(a, b)| a != b).count();
        assert_eq!(wrong, 0, "pixels that differ between a draw whose last part has many bands and a whole draw");
    }

    #[test]
    #[ignore = "release: Pan over 1,000,000-shape culled layer keeps small earlier layer; huge scene GPU render"]
    fn pans_over_a_large_culled_layer_keep_the_small_layer_drawn_before_it() {
        let size = (480, 320);
        let start = Camera { center: [0.0, 0.0], pixels_per_nm: 480.0 / 1_300_000.0 };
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
            cameras.push(Camera { center: [at.center[0] + pan[0] / at.pixels_per_nm, at.center[1] + pan[1] / at.pixels_per_nm], pixels_per_nm: at.pixels_per_nm });
        }
        let unchecked = wgpu::InstanceDescriptor::new_without_display_handle().flags - wgpu::InstanceFlags::VALIDATION_INDIRECT_CALL;
        let (device, queue) = super::request_device_flagged(unchecked).expect("a device made as Rune makes it, without indirect-call validation");
        let draw = |redraw_all| {
            let mut renderer = Renderer::new(&device);
            renderer.set_full_draw_ms(0.0);
            renderer.upload(&device, &queue, &scene);
            super::draw_frames(&device, &queue, &mut renderer, Frames::Shared(&scene), &cameras, size, redraw_all, None, false)
        };
        let (panned, whole) = (draw(false), draw(true));
        assert!(whole.chunks(4).filter(|p| p[0] > 150).count() > 1_000, "the first layer draws");
        let different = panned.chunks(4).zip(whole.chunks(4)).filter(|(a, b)| a != b).count();
        assert_eq!(different, 0, "pixels that differ between the panned and the whole frame");
    }

    #[test]
    #[ignore = "release: LOD detail change during split draw rests on whole draw of new level; multi-frame GPU"]
    fn a_detail_level_that_changes_during_a_split_draw_rests_on_a_whole_draw_of_the_new_level() {
        let size = (120, 80);
        let camera = Camera { center: [0.0, 0.0], pixels_per_nm: 120.0 / 1_300_000.0 };
        let differ = |a: &[u8], b: &[u8]| a.chunks(4).zip(b.chunks(4)).filter(|(a, b)| a != b).count();
        for mirror in [false, true] {
            let mut coarse = busy_scene(mirror);
            let points = coarse.add_layer(LayerStyle { color: [0.9, 0.9, 0.2], opacity: 0.9, visible: true });
            coarse.insert(points, &Shape::Cross { center: V2::new(0, 0) });
            coarse.lod_scale = 40.0;
            let mut fine = coarse.clone();
            fine.lod_scale = 10.0;
            let (before, after) = (render_rgba(&coarse, &camera, size), render_rgba(&fine, &camera, size));
            assert!(differ(&before, &after) > 10, "the detail level changes the picture, mirror {mirror}");
            let mut step = |frame: usize, s: &mut Scene| {
                if frame == 1 {
                    s.lod_scale = 10.0;
                }
            };
            let rested = render_rgba_cameras(Frames::Edited(&mut coarse.clone(), &mut step), &[camera; 2], size, false, Some((0, 40.0)), true);
            assert_eq!(differ(&rested, &after), 0, "pixels that differ between the rested frame and a whole draw at the new level, mirror {mirror}");
        }
    }

    fn picture_with(scene: &Scene, camera: &Camera, size: (u32, u32), set: impl FnOnce(&mut Renderer, &wgpu::Device, &wgpu::Queue)) -> Vec<u8> {
        let (device, queue) = headless_device();
        let mut renderer = Renderer::new(&device);
        renderer.set_full_draw_ms(0.0);
        renderer.upload(&device, &queue, scene);
        set(&mut renderer, &device, &queue);
        draw_frames(&device, &queue, &mut renderer, Frames::Shared(scene), &[*camera], size, false, None, true)
    }

    fn visibility_scene(with_hideable: bool) -> (Scene, Option<crate::scene::Handle>) {
        let mut scene = Scene::new([0.05, 0.05, 0.08]);
        let layer = scene.add_layer(LayerStyle { color: [0.9, 0.4, 0.2], opacity: 0.8, visible: true });
        scene.insert(layer, &Shape::Rect { center: V2::new(-200_000, 0), size: V2::new(300_000, 300_000), rotation: 0.0 });
        let hideable = with_hideable.then(|| scene.insert_lod(layer, &Shape::Circle { center: V2::new(200_000, 0), radius: 150_000 }, 0.5, 0.0));
        (scene, hideable)
    }

    #[test]
    fn a_visibility_predicate_hides_a_look_until_its_layers_are_seen_and_a_forced_shape_ignores_it() {
        use crate::renderer::VisPred;
        let size = (96, 64);
        let camera = Camera { center: [0.0, 0.0], pixels_per_nm: 96.0 / 1_000_000.0 };
        let (plain, _) = visibility_scene(false);
        let (mut scene, hideable) = visibility_scene(true);
        let shown = picture_with(&scene, &camera, size, |_, _, _| {});
        let alone = picture_with(&plain, &camera, size, |_, _, _| {});
        assert!(shown != alone, "the circle is drawn");
        let hideable = hideable.expect("built with the shape");
        scene.set_look_pred(hideable, 1);
        let preds = [VisPred { layers: [1, 0, 0, 0], any_a: [0; 4], any_b: [0; 4], elements: 0, pad: [0; 3] }];
        let with = |seen: [u32; 4], scene: &Scene| picture_with(scene, &camera, size, |r, _, q| {
            r.set_vis_preds(q, &preds);
            r.set_visible_sets(seen, u32::MAX);
        });
        assert_eq!(with([1, 0, 0, 0], &scene), shown, "the layer is seen, so the predicate passes");
        assert_eq!(with([0; 4], &scene), alone, "the layer is not seen, so the shape draws nothing");
        scene.force_visible(hideable);
        assert_eq!(with([0; 4], &scene), shown, "a forced shape draws whatever the predicate says");
        let off = picture_with(&scene, &camera, size, |_, _, _| {});
        assert_eq!(off, shown, "no predicates uploaded: a look that names one is drawn");
    }

    #[test]
    fn a_page_table_that_undoes_swapped_pages_draws_a_tinted_layer_in_its_logical_order() {
        let size = (160, 96);
        let camera = Camera { center: [0.0, 0.0], pixels_per_nm: 160.0 / 1_600_000.0 };
        let circle = |k: i32| Shape::Circle { center: V2::new((k - 256) * 2_500, 0), radius: 9_000 };
        let tint = |k: i32| (k % 7 + 1) as u32;
        let build = |order: &dyn Fn(i32) -> i32| {
            let mut scene = Scene::new([0.0; 3]);
            let layer = tinted_layer(&mut scene, 7);
            for p in 0..512 {
                let k = order(p);
                let handle = scene.insert(layer, &circle(k));
                scene.set_tint(handle, tint(k));
            }
            scene
        };
        let logical = build(&|p| p);
        let swapped = build(&|p| (p + 256) % 512);
        let want = picture_with(&logical, &camera, size, |_, _, _| {});
        let without = picture_with(&swapped, &camera, size, |_, _, _| {});
        assert!(without != want, "the swapped scene draws the tints in another order without the table");
        let with = picture_with(&swapped, &camera, size, |r, d, q| r.set_page_table(d, q, 0, &[1, 0]));
        assert_eq!(with, want);
        let identity = picture_with(&logical, &camera, size, |r, d, q| r.set_page_table(d, q, 0, &[0, 1]));
        assert_eq!(identity, want);
    }

    #[test]
    fn an_edit_that_adds_prims_within_the_room_keeps_the_cull_buffers_and_the_picture_of_a_fresh_renderer() {
        let size = (160, 96);
        let camera = Camera { center: [-700_000.0, -400_000.0], pixels_per_nm: 160.0 / 400_000.0 };
        let mut scene = Scene::new([0.0; 3]);
        let layer = scene.add_layer(LayerStyle { color: [0.9, 0.5, 0.2], opacity: 0.9, visible: true });
        for k in 0..1_000_i32 {
            scene.insert(layer, &Shape::Circle { center: V2::new(k % 40 * 60_000 - 1_200_000, k / 40 * 60_000 - 700_000), radius: 9_000 });
        }
        let (device, queue) = headless_device();
        let mut renderer = Renderer::new(&device);
        renderer.set_full_draw_ms(0.0);
        renderer.sync(&device, &queue, &mut scene);
        let first = draw_frames(&device, &queue, &mut renderer, Frames::Shared(&scene), &[camera], size, true, None, true);
        let made = renderer.memory().cull_allocations;
        assert!(made >= 1, "the layer is mostly off screen, so it is culled");
        scene.insert(layer, &Shape::Circle { center: V2::new(-700_000, -400_000), radius: 40_000 });
        renderer.sync(&device, &queue, &mut scene);
        let edited = draw_frames(&device, &queue, &mut renderer, Frames::Shared(&scene), &[camera], size, true, None, true);
        assert_eq!(renderer.memory().cull_allocations, made, "one more prim fits the room");
        assert!(edited != first, "the new circle is drawn");
        assert_eq!(edited, render_rgba(&scene, &camera, size));
    }

    #[test]
    #[ignore = "release: Batched highlights equal single writes and whole draw across steps, mirrors and split modes; long GPU loops"]
    fn kux_batched_highlights_draw_the_pixels_of_single_writes_and_of_a_whole_draw() {
        use crate::scene::{Emphasis, Handle};
        let size = (160, 100);
        let camera = Camera { center: [0.0, 0.0], pixels_per_nm: 160.0 / 1_300_000.0 };
        let build = |mirror: bool| {
            let mut scene = busy_scene(mirror);
            let layers = [[0.9, 0.9, 0.2], [0.2, 0.9, 0.9]].map(|color| scene.add_layer(LayerStyle { color, opacity: 0.9, visible: true }));
            let handles: Vec<Handle> = (0..30).map(|k| scene.insert(layers[k % 2], &Shape::Circle { center: V2::new(-550_000 + (k as i32 % 10) * 120_000, -250_000 + (k as i32 / 10) * 220_000), radius: 35_000 })).collect();
            (scene, handles)
        };
        let step = |frame: usize, scene: &mut Scene, handles: &[Handle], batched: bool| {
            let all = |e: Emphasis| handles.iter().map(|&h| (h, e)).collect::<Vec<_>>();
            let (changes, dim, batch): (Vec<(Handle, Emphasis)>, bool, bool) = match frame {
                1 => (all(Emphasis::Highlight), true, true),
                2 => (all(Emphasis::Normal), false, true),
                3 => (vec![(handles[7], Emphasis::Highlight)], true, false),
                4 => (handles.iter().step_by(3).map(|&h| (h, Emphasis::Highlight)).collect(), true, true),
                5 => (vec![(handles[7], Emphasis::Normal), (handles[8], Emphasis::Highlight)], true, false),
                6 => (all(Emphasis::Hidden), true, true),
                7 => (all(Emphasis::Normal), false, true),
                8 => (vec![(handles[2], Emphasis::Highlight)], true, false),
                _ => return,
            };
            scene.dim_normal = dim;
            if batched && batch {
                scene.set_emphasis_of_many(changes.into_iter());
            } else {
                changes.into_iter().for_each(|(h, e)| scene.set_emphasis(h, e));
            }
        };
        for mirror in [false, true] {
            for split in [None, Some((2, 40.0))] {
                for last in 1..=8usize {
                    let run = |batched: bool| {
                        let (mut scene, handles) = build(mirror);
                        let drawn = render_rgba_cameras(Frames::Edited(&mut scene, &mut |f, s| step(f, s, &handles, batched)), &vec![camera; last + 1], size, false, split, true);
                        (drawn, render_rgba(&scene, &camera, size))
                    };
                    let (batched, whole) = run(true);
                    let (single, _) = run(false);
                    let differ = |a: &[u8], b: &[u8]| a.chunks(4).zip(b.chunks(4)).filter(|(a, b)| a != b).count();
                    assert_eq!(differ(&batched, &whole), 0, "batched against a whole draw, mirror {mirror}, split {split:?}, after step {last}");
                    assert_eq!(differ(&batched, &single), 0, "batched against single writes, mirror {mirror}, split {split:?}, after step {last}");
                }
            }
        }
    }
