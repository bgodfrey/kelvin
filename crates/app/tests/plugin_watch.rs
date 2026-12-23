#[path = "../src/shell/plugins/watch.rs"]
mod watch;

use std::sync::Arc;
use std::time::Duration;

use kelvin_plugins::Registry;
use watch::Watch;

fn watched(name: &str) -> (std::path::PathBuf, std::path::PathBuf, Registry) {
    let project = std::env::temp_dir().join(format!("kelvin-app-plugin-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&project);
    let plugin = kelvin_plugins::scaffold(&kelvin_plugins::project_plugins(&project), "probe", None, "", kelvin_plugins::Runtime::Js).unwrap().dir;
    let registry = Registry::at(Some(kelvin_plugins::project_plugins(&project)), project.join("user"));
    (project, plugin, registry)
}

fn read_after(watch: &Watch, plugin: &std::path::Path, source: &str) {
    std::fs::write(plugin.join("index.js"), source).unwrap();
    let found = watch.found.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(found.changed, ["probe"]);
    assert!(found.removed.is_empty() && found.broken.is_empty());
    assert_eq!(found.plugins[0].source, source);
}

#[test]
fn an_ordinary_edit_reaches_a_hot_watcher() {
    let (project, plugin, registry) = watched("hot");
    let watch = Watch::start(registry, Arc::new(|| {})).unwrap();
    read_after(&watch, &plugin, "return 'first'");
    for round in 0..20 {
        std::thread::sleep(Duration::from_millis(7));
        read_after(&watch, &plugin, &format!("return {round}"));
    }
    let _ = std::fs::remove_dir_all(project);
}
