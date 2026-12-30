#![cfg(windows)]

use kelvin_engine::geom::V2;
use kelvin_render::{Camera, LayerStyle, Scene, Shape, render_rgba};

#[test]
fn a_picture_is_the_same_without_a_shader_cache_with_a_kept_one_and_with_a_damaged_one() {
    let directory = std::env::temp_dir().join(format!("kelvin-shader-cache-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    kelvin_render::keep_compiled_shaders_in(directory.clone());
    let mut scene = Scene::new([0.0; 3]);
    let layer = scene.add_layer(LayerStyle { color: [1.0, 0.5, 0.0], opacity: 0.8, visible: true });
    scene.insert(layer, &Shape::Circle { center: V2::new(-200_000, 0), radius: 150_000 });
    scene.insert(layer, &Shape::Rect { center: V2::new(200_000, 0), size: V2::new(300_000, 120_000), rotation: 0.4 });
    scene.insert(layer, &Shape::Polygon { outline: vec![V2::new(0, 300_000), V2::new(300_000, 400_000), V2::new(-300_000, 450_000)], holes: Vec::new() });
    let (camera, size) = (Camera { center: [0.0, 0.0], pixels_per_nm: 100.0 / 1_000_000.0, rotation_deg: 0.0 }, (120, 120));
    let read = |paths: &[std::path::PathBuf]| -> Vec<(std::path::PathBuf, Vec<u8>)> { paths.iter().map(|path| (path.clone(), std::fs::read(path).expect("a kept shader reads"))).collect() };
    let compiled = render_rgba(&scene, &camera, size);
    let mut paths: Vec<_> = std::fs::read_dir(&directory).into_iter().flatten().flatten().map(|entry| entry.path()).filter(|path| path.extension().is_some_and(|x| x == "fxc")).collect();
    paths.sort();
    let kept = read(&paths);
    assert!(!kept.is_empty(), "the compile keeps its shaders in {}", directory.display());
    let from_cache = render_rgba(&scene, &camera, size);
    assert_eq!(kept, read(&paths), "a picture from the cache leaves the files as they were");
    let mut damaged_files = Vec::new();
    for (k, (path, bytes)) in kept.iter().enumerate() {
        let mut damaged = bytes.clone();
        match k % 3 {
            0 => damaged.truncate(bytes.len() / 2),
            1 => damaged[bytes.len() - 20] ^= 0x40,
            _ => *damaged.last_mut().expect("a kept shader has bytes") ^= 0x01,
        }
        std::fs::write(path, &damaged).expect("the damaged file writes");
        damaged_files.push((path.clone(), damaged));
    }
    let after_damage = render_rgba(&scene, &camera, size);
    let repaired = read(&paths);
    let from_repaired = render_rgba(&scene, &camera, size);
    let reread = read(&paths);
    let _ = std::fs::remove_dir_all(&directory);
    assert!(compiled == from_cache, "the picture from the cache equals the compiled one");
    assert!(compiled == after_damage, "the picture after a damaged cache equals the compiled one");
    assert!(compiled == from_repaired, "the picture from the repaired cache equals the compiled one");
    for ((path, damaged), (_, now)) in damaged_files.iter().zip(&repaired) {
        assert!(damaged != now, "{} is compiled again and replaced", path.display());
    }
    assert_eq!(repaired, reread, "a repaired cache is read as it is, so each replaced file is a valid entry");
}
