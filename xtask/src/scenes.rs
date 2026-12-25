use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use kelvin_engine::geom::md5_hash::Md5Hash;

mod env;
mod run;
mod seed_config;
mod seed_git;

pub use run::run;
pub(crate) use run::{SceneFixtures, list_scenes};

const DESIGNS: [&str; 6] = ["pic_programmer", "none", "blank", "cm5_minima", "longname", "sim-rc"];
const SEEDS: [&str; 5] = ["git", "autosave", "recents", "templates", "output"];
const EXTRAS: [&str; 5] = ["small", "wide", "dark", "x2", "matrix"];
const NEED_VALUES: [&str; 2] = ["ngspice", "models"];
const FAIL_LINE: &str = "kelvin: scene set-up";

#[derive(Clone, Debug)]
struct Differs {
    base: String,
    region: [f64; 4],
    min: f64,
}

#[derive(Clone, Default)]
struct SceneRule {
    design: Option<String>,
    seeds: Vec<String>,
    aliases: Vec<String>,
    differs: Vec<Differs>,
    shows: Vec<String>,
    absent: Vec<String>,
    extras: BTreeSet<String>,
    envs: Vec<(String, String)>,
    args: Vec<String>,
    needs: BTreeSet<String>,
    grade_skip_onboarding: bool,
}

impl SceneRule {
    fn design(&self) -> &str {
        self.design.as_deref().unwrap_or("pic_programmer")
    }
}

fn parse_contract(text: &str) -> Result<BTreeMap<String, SceneRule>, String> {
    let mut rules: BTreeMap<String, SceneRule> = BTreeMap::new();
    for (index, line) in text.lines().enumerate() {
        let number = index + 1;
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let bad = |what: &str| format!("scene-contract.tsv:{number}: {what}");
        let mut fields = line.split('\t');
        let scene = fields.next().unwrap_or_default();
        let rule = fields
            .next()
            .ok_or_else(|| bad("wants scene, rule, args and reason"))?;
        let args = fields
            .next()
            .ok_or_else(|| bad("wants scene, rule, args and reason"))?;
        let reason = fields.next().unwrap_or_default();
        if fields.next().is_some() {
            return Err(bad("a tab inside a field"));
        }
        if scene.is_empty() || scene.contains(' ') {
            return Err(bad("the scene name is empty or holds a space"));
        }
        let entry = rules.entry(scene.to_string()).or_default();
        match rule {
            "design" => {
                if entry.design.is_some() {
                    return Err(bad("a second design line for one scene"));
                }
                let mut parts = args.split('+');
                let name = parts.next().unwrap_or_default();
                if !DESIGNS.contains(&name) {
                    return Err(bad(&format!("unknown design {name}")));
                }
                let mut seeds = Vec::new();
                for seed in parts {
                    if !SEEDS.contains(&seed) {
                        return Err(bad(&format!("unknown seed {seed}")));
                    }
                    if seeds.contains(&seed.to_string()) {
                        return Err(bad(&format!("the seed {seed} twice")));
                    }
                    seeds.push(seed.to_string());
                }
                entry.design = Some(name.to_string());
                entry.seeds = seeds;
            }
            "alias" => {
                if args.is_empty() || args.contains(' ') {
                    return Err(bad("alias wants one scene name"));
                }
                if reason.trim().is_empty() {
                    return Err(bad("alias wants a reason"));
                }
                entry.aliases.push(args.to_string());
            }
            "differs" => {
                let stated: Vec<&str> = args.split_whitespace().collect();
                if stated.len() != 3 {
                    return Err(bad("differs wants BASE x,y,w,h MIN"));
                }
                let parts: Vec<&str> = stated[1].split(',').collect();
                if parts.len() != 4 {
                    return Err(bad("differs wants a region x,y,w,h"));
                }
                let mut region = [0.0; 4];
                for (slot, part) in region.iter_mut().zip(parts) {
                    *slot = part
                        .parse::<f64>()
                        .map_err(|_| bad("differs wants numbers"))?;
                }
                let valid = region[0] >= 0.0
                    && region[1] >= 0.0
                    && region[2] > 0.0
                    && region[3] > 0.0
                    && region[0] + region[2] <= 1.0
                    && region[1] + region[3] <= 1.0;
                if !valid {
                    return Err(bad("differs region is outside the picture"));
                }
                let min: f64 = stated[2]
                    .parse()
                    .map_err(|_| bad("differs wants a percent"))?;
                if !(0.0..=100.0).contains(&min) {
                    return Err(bad("differs percent is outside 0 to 100"));
                }
                entry.differs.push(Differs {
                    base: stated[0].to_string(),
                    region,
                    min,
                });
            }
            "shows" => {
                if args.is_empty() {
                    return Err(bad("shows wants text"));
                }
                entry.shows.push(args.to_string());
            }
            "absent" => {
                if args.is_empty() {
                    return Err(bad("absent wants text"));
                }
                entry.absent.push(args.to_string());
            }
            "extra" => {
                if !EXTRAS.contains(&args) {
                    return Err(bad(&format!("unknown extra {args}")));
                }
                entry.extras.insert(args.to_string());
            }
            "env" => {
                let Some((key, value)) = args.split_once('=') else {
                    return Err(bad("env wants KEY=VALUE"));
                };
                if key.is_empty() || key.contains(' ') {
                    return Err(bad("env wants KEY=VALUE"));
                }
                entry.envs.push((key.to_string(), value.to_string()));
            }
            "arg" => {
                if args.is_empty() {
                    return Err(bad("arg wants a command line argument"));
                }
                entry.args.push(args.to_string());
            }
            "needs" => {
                if !NEED_VALUES.contains(&args) {
                    return Err(bad(&format!("unknown need {args}")));
                }
                entry.needs.insert(args.to_string());
            }
            "grade" => {
                if args != "skip onboarding" {
                    return Err(bad("grade knows only skip onboarding"));
                }
                entry.grade_skip_onboarding = true;
            }
            other => return Err(bad(&format!("unknown rule {other}"))),
        }
    }
    Ok(rules)
}

struct IdenticalLine {
    scenes: Vec<String>,
    package: String,
}

fn parse_identical(text: &str) -> Result<Vec<IdenticalLine>, String> {
    let mut lines = Vec::new();
    for (index, line) in text.lines().enumerate() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let bad = |what: &str| format!("scene-identical.txt:{}: {what}", index + 1);
        let mut fields = line.split('\t');
        let names = fields.next().unwrap_or_default();
        let package = fields
            .next()
            .ok_or_else(|| bad("wants scenes and the package that removes the line"))?;
        if package.is_empty() || package.contains(' ') {
            return Err(bad("the package name is empty or holds a space"));
        }
        let mut scenes: Vec<String> = names.split_whitespace().map(str::to_string).collect();
        if scenes.len() < 2 {
            return Err(bad("a line names at least two scenes"));
        }
        scenes.sort();
        scenes.dedup();
        if scenes.len() < 2 {
            return Err(bad("a line names at least two scenes"));
        }
        lines.push(IdenticalLine {
            scenes,
            package: package.to_string(),
        });
    }
    Ok(lines)
}

fn md5_of(path: &Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    let mut hash = Md5Hash::new();
    hash.hash(&bytes);
    hash.finalize();
    hash.valid().then(|| hash.format(true))
}

pub(crate) fn decode_rgba(path: &Path) -> Option<(usize, usize, Vec<u8>)> {
    let file = std::fs::File::open(path).ok()?;
    let mut decoder = png::Decoder::new(std::io::BufReader::new(file));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let mut buffer = vec![0u8; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buffer).ok()?;
    let channels = info.color_type.samples();
    let (width, height) = (info.width as usize, info.height as usize);
    let mut rgba = Vec::with_capacity(width * height * 4);
    for pixel in buffer[..width * height * channels].chunks_exact(channels) {
        match channels {
            1 => rgba.extend_from_slice(&[pixel[0], pixel[0], pixel[0], 255]),
            2 => rgba.extend_from_slice(&[pixel[0], pixel[0], pixel[0], pixel[1]]),
            3 => rgba.extend_from_slice(&[pixel[0], pixel[1], pixel[2], 255]),
            _ => rgba.extend_from_slice(&pixel[..4]),
        }
    }
    Some((width, height, rgba))
}

fn region_difference(
    first: &[u8],
    second: &[u8],
    width: usize,
    height: usize,
    region: [f64; 4],
) -> f64 {
    let x0 = (region[0] * width as f64) as usize;
    let y0 = (region[1] * height as f64) as usize;
    let x1 = ((region[0] + region[2]) * width as f64).ceil() as usize;
    let y1 = ((region[1] + region[3]) * height as f64).ceil() as usize;
    let (x1, y1) = (x1.min(width), y1.min(height));
    if x1 <= x0 || y1 <= y0 {
        return 0.0;
    }
    let mut differing = 0usize;
    for y in y0..y1 {
        for x in x0..x1 {
            let at = (y * width + x) * 4;
            if first[at..at + 4] != second[at..at + 4] {
                differing += 1;
            }
        }
    }
    100.0 * differing as f64 / ((x1 - x0) * (y1 - y0)) as f64
}

fn collect_texts(value: &serde_json::Value, out: &mut Vec<String>) {
    match value {
        serde_json::Value::Object(map) => {
            if map.get("role").and_then(|role| role.as_str()) == Some("switch")
                && let Some(key) = map.get("key").and_then(|k| k.as_str())
                && let Some(states) = map.get("states").and_then(|s| s.as_array()) {
                for state in states.iter().filter_map(|state| state.as_str()).filter(|state| matches!(*state, "checked" | "unchecked")) {
                    out.push(format!("{key}={state}"));
                }
            }
            for (key, item) in map {
                let lowered = key.to_lowercase();
                if (lowered.contains("text") || lowered.contains("label") || lowered == "name")
                    && let serde_json::Value::String(text) = item
                {
                    out.push(text.clone());
                } else {
                    collect_texts(item, out);
                }
            }
        }
        serde_json::Value::Array(items) => {
            for item in items {
                collect_texts(item, out);
            }
        }
        _ => {}
    }
}

fn tree_texts(path: &Path) -> Option<Vec<String>> {
    let text = std::fs::read_to_string(path).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    let mut out = Vec::new();
    collect_texts(&value, &mut out);
    Some(out)
}

fn stacked_dialogs(tree: &serde_json::Value) -> Option<usize> {
    let elements = tree.get("elements")?.as_array()?;
    Some(elements
        .iter()
        .filter(|element| {
            matches!(element.get("role").and_then(|role| role.as_str()), Some("dialog" | "alertdialog"))
                && element.get("label").and_then(|label| label.as_str()).is_some_and(|label| !label.is_empty())
        })
        .count())
}

fn dialog_count(path: &Path) -> Option<usize> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok().and_then(|value| stacked_dialogs(&value))
}

fn parse_two_dialogs(text: &str) -> Result<BTreeSet<String>, String> {
    let mut listed = BTreeSet::new();
    for (index, line) in text.lines().enumerate().filter(|(_, line)| !line.is_empty() && !line.starts_with('#')) {
        let Some((scene, _)) = line.split_once('\t').filter(|(scene, package)| !scene.is_empty() && !package.is_empty()) else {
            return Err(format!("scene-two-dialogs.txt:{}: wants a scene and the package that removes the line", index + 1));
        };
        listed.insert(scene.to_owned());
    }
    Ok(listed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dialog_made_inert_by_a_modal_over_it_still_counts_on_screen() {
        let stacked = serde_json::json!({"elements": [
            {"path": "1/2", "role": "dialog", "label": "Library Tables", "inert": true},
            {"path": "1/3", "role": "dialog", "label": "Options for Library 'x'", "inert": false},
            {"path": "1/4", "role": "region", "label": "Simulator"}
        ]});
        assert_eq!(stacked_dialogs(&stacked), Some(2));
        let single = serde_json::json!({"elements": [{"path": "1/2", "role": "alertdialog", "label": "Confirm"}]});
        assert_eq!(stacked_dialogs(&single), Some(1));
        let none = serde_json::json!({"elements": [{"path": "1/2", "role": "region", "label": "Simulator"}]});
        assert_eq!(stacked_dialogs(&none), Some(0));
    }

    #[test]
    fn contract_lines_parse_and_reject() {
        let good = "vcs-changes\talias\tvcs-clean\tsame state on purpose\n\
ds-line\targ\t--new-drawing-sheet\topens the editor\n\
ds-line\tdesign\tnone\t\n\
board-new\textra\tx2\t\n\
simulator\tneeds\tngspice\t\n\
board-x\tdiffers\tdefault 0.25,0.25,0.5,0.5 5\ta reason\n\
welcome\tgrade\tskip onboarding\t\n\
sheet-a\tshows\tCommit\t\n\
sheet-a\tabsent\t% s\t\n\
sheet-a\tenv\tFOO=bar\t\n\
sheet-a\tdesign\tpic_programmer+git+output\t\n";
        let rules = parse_contract(good).expect("the good lines parse");
        assert_eq!(rules["ds-line"].design(), "none");
        assert!(
            rules["ds-line"]
                .args
                .iter()
                .any(|arg| arg == "--new-drawing-sheet")
        );
        assert_eq!(rules["vcs-changes"].aliases, ["vcs-clean"]);
        assert!(rules["board-new"].extras.contains("x2"));
        assert!(rules["simulator"].needs.contains("ngspice"));
        assert_eq!(rules["board-x"].differs.len(), 1);
        assert_eq!(rules["board-x"].differs[0].region, [0.25, 0.25, 0.5, 0.5]);
        assert_eq!(rules["board-x"].differs[0].min, 5.0);
        assert!(rules["welcome"].grade_skip_onboarding);
        assert_eq!(rules["sheet-a"].shows, ["Commit"]);
        assert_eq!(rules["sheet-a"].absent, ["% s"]);
        assert_eq!(
            rules["sheet-a"].envs,
            [("FOO".to_string(), "bar".to_string())]
        );
        assert_eq!(rules["sheet-a"].seeds, ["git", "output"]);
        let rejected = [
            "a\talias\tb\t\n",
            "a\tbogus\tx\t\n",
            "a\tdesign\tnope\t\n",
            "a\tdesign\tblank+nope\t\n",
            "a\tdesign\tblank\t\na\tdesign\tnone\t\n",
            "a\textra\thuge\t\n",
            "a\tneeds\tgpu\t\n",
            "a\tdiffers\tb 0.5,0.5,0.9,0.5 5\t\n",
            "a\tdiffers\tb 0.5,0.5,0.5,0.5 150\t\n",
            "a\tgrade\tskip everything\t\n",
            "a\tenv\tNOEQUALS\t\n",
            "a\tshows\t\n",
            "a\tonlytwo\t\n",
        ];
        for line in rejected {
            assert!(parse_contract(line).is_err(), "must reject: {line:?}");
        }
    }
}
