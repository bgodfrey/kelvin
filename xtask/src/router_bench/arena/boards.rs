use std::env;
use std::path::PathBuf;

use serde::Deserialize;

use super::input::read;

pub(super) struct Entry {
    pub(super) name: String,
    pub(super) source: PathBuf,
}

const CORE: [(&str, &str); 21] = [
    ("vme", "demos/vme-wren/vme-wren"),
    ("thor", "demos/jetson-agx-thor-baseboard/jetson-agx-thor-baseboard"),
    ("video", "demos/video/video"),
    ("tinytapeout", "demos/tiny_tapeout/tinytapeout-demo"),
    ("coldfire", "demos/kit-dev-coldfire-xilinx_5213/kit-dev-coldfire-xilinx_5213"),
    ("onair", "demos/openair-max/One-Air-Max"),
    ("cm5", "demos/cm5_minima/CM5_MINIMA_3"),
    ("royalblue", "demos/royalblue54L_feather/RoyalBlue54L-Feather"),
    ("qa8909", "qa/data/pcbnew/issue8909"),
    ("qa22475", "qa/data/pcbnew/issue22475/issue22475"),
    ("qa14559", "qa/data/pcbnew/issue14559"),
    ("qa5102", "qa/data/pcbnew/issue5102"),
    ("qa11814", "qa/data/pcbnew/issue11814"),
    ("qa22826", "qa/data/pcbnew/issue22826/issue22826"),
    ("connect", "qa/data/pcbnew/connect/connect"),
    ("qa6039", "qa/data/pcbnew/issue6039"),
    ("qa25101", "qa/data/pcbnew/issue25101"),
    ("mixer", "demos/multichannel/multichannel_mixer"),
    ("stickhub", "demos/stickhub/StickHub"),
    ("pic", "demos/pic_programmer/pic_programmer"),
    ("sonde", "demos/sonde xilinx/sonde xilinx"),
];
const LOOP: [&str; 4] = ["sonde", "pic", "mixer", "stickhub"];

#[derive(Deserialize)]
struct Found {
    name: String,
    board: PathBuf,
}

pub(super) fn home(part: &str) -> Result<PathBuf, String> {
    Ok(PathBuf::from(env::var_os("KELVIN_ARENA").ok_or("KELVIN_ARENA is not set: name a folder for the arena's boards, prepared inputs and runs")?).join(part))
}

fn downloaded(set: &str) -> Result<Vec<Entry>, String> {
    let folder = home(set)?;
    let list: Vec<Found> = serde_json::from_str(&read(&folder.join("boards.json"))?).map_err(|e| format!("the list of set {set}: {e}"))?;
    Ok(list.into_iter().map(|found| Entry { name: found.name, source: folder.join(found.board) }).collect())
}

pub(super) fn of_set(set: &str) -> Result<Vec<Entry>, String> {
    let kicad = PathBuf::from(env::var_os("KELVIN_REF").ok_or("KELVIN_REF is not set")?).join("kicad");
    let named = |wanted: &dyn Fn(&str) -> bool| CORE.iter().filter(|(name, _)| wanted(name)).map(|(name, path)| Entry { name: name.to_string(), source: kicad.join(format!("{path}.kicad_pcb")) }).collect();
    match set {
        "loop" => Ok(named(&|name| LOOP.contains(&name))),
        "core" => Ok(named(&|_| true)),
        "open" | "sealed" => downloaded(set),
        other => Err(format!("no set {other}: use loop, core, open or sealed")),
    }
}
