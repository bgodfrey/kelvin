use crate::library::{LibraryKind, LibraryManager};

use super::library::{Pick, alternatives, exists, find_footprint, footprint_exists, metric_of, miss, search_names, search_names_to, smd_name};
use super::{AxError, Fault};

const PACKAGES: [&str; 26] = [
    "dip", "pdip", "soic", "soj", "so", "sop", "ssop", "tssop", "msop", "vssop", "qsop", "qfn", "vqfn", "wqfn", "uqfn", "dfn", "wson", "son", "lqfp", "tqfp", "qfp", "bga", "sot", "sc", "to", "plcc",
];
const NOISE: [&str; 22] = [
    "smd", "smt", "tht", "through", "hole", "through-hole", "pin", "pins", "way", "pos", "position", "male", "vertical", "ceramic", "part", "the", "a", "with", "package", "generic", "chip", "ic",
];

struct Need {
    words: Vec<String>,
    lower: Vec<String>,
}

impl Need {
    fn has(&self, names: &[&str]) -> bool {
        self.lower.iter().any(|word| names.contains(&word.replace(['-', '_'], "").as_str()))
    }

    fn through_hole(&self) -> bool {
        self.has(&["tht", "throughhole", "through", "radial", "axial"])
    }

    fn grid(&self) -> Option<(u32, u32)> {
        let number = |text: &str| text.parse::<u32>().ok().filter(|count| (1..=99).contains(count));
        self.lower
            .iter()
            .find_map(|word| {
                let (rows, columns) = word.split_once('x')?;
                Some((number(rows)?, number(columns)?))
            })
            .or_else(|| {
                self.lower.iter().find_map(|word| {
                    let digits = word.trim_end_matches("pins").trim_end_matches("pin").trim_end_matches("way").trim_end_matches("pos").trim_end_matches('p').trim_end_matches('-');
                    number(digits).map(|count| (1, count))
                })
            })
    }

    fn millimetres(&self) -> Option<f64> {
        self.lower.iter().find_map(|word| word.strip_suffix("mm")?.parse().ok())
    }
}

fn package_word(word: &str) -> bool {
    let letters = word.trim_end_matches(|c: char| !c.is_ascii_alphabetic());
    let family = word.split(|c: char| !c.is_ascii_alphabetic()).next().unwrap_or_default();
    PACKAGES.contains(&family) && letters.len() <= family.len() + 2 && word.contains(|c: char| c.is_ascii_digit())
}

struct Made {
    symbol: String,
    footprint: String,
    used: &'static [&'static str],
    assumed: bool,
}

fn made(symbol: &str, footprint: String, used: &'static [&'static str]) -> Made {
    Made { symbol: symbol.to_owned(), footprint, used, assumed: false }
}

fn chip(need: &Need, symbol: &str, library: &str, prefix: &str, leaded: &str, used: &'static [&'static str]) -> Made {
    let size = need.lower.iter().find(|word| metric_of(word).is_some());
    if size.is_none() && need.through_hole() && !leaded.is_empty() {
        return made(symbol, leaded.to_owned(), used);
    }
    Made { symbol: symbol.to_owned(), footprint: format!("{library}:{}", smd_name(prefix, size.map_or("0805", String::as_str))), used, assumed: size.is_none() }
}

fn diode(need: &Need) -> Made {
    let symbol = if need.has(&["schottky"]) {
        "Device:D_Schottky"
    } else if need.has(&["zener"]) {
        "Device:D_Zener"
    } else {
        "Device:D"
    };
    let used = &["diode", "schottky", "zener"];
    let code = need.lower.iter().map(|word| word.replace('-', "")).find_map(|word| match word.as_str() {
        "sma" | "smb" | "smc" => Some(format!("Diode_SMD:D_{}", word.to_uppercase())),
        "do35" => Some("Diode_THT:D_DO-35_SOD27_P7.62mm_Horizontal".to_owned()),
        "do41" => Some("Diode_THT:D_DO-41_SOD81_P10.16mm_Horizontal".to_owned()),
        _ => word.strip_prefix("sod").map(|size| format!("Diode_SMD:D_SOD-{}", size.to_uppercase())),
    });
    match code {
        Some(footprint) => made(symbol, footprint, used),
        None if need.through_hole() => made(symbol, "Diode_THT:D_DO-41_SOD81_P10.16mm_Horizontal".to_owned(), used),
        None => Made { assumed: true, ..made(symbol, "Diode_SMD:D_SOD-123".to_owned(), used) },
    }
}

fn hole(manager: &LibraryManager, need: &Need) -> Result<Made, AxError> {
    let size = need.lower.iter().find(|word| word.starts_with('m') && word[1..].starts_with(|c: char| c.is_ascii_digit())).map_or("m2", String::as_str).to_uppercase();
    let ending = format!("mm_{size}");
    let names: Vec<String> = manager.footprint_library("MountingHole").map(|library| library.infos.iter().map(|info| info.name.clone()).collect()).unwrap_or_default();
    match names.iter().find(|name| name.ends_with(&ending)) {
        Some(name) => Ok(made("Mechanical:MountingHole", format!("MountingHole:{name}"), &["hole", "mounting", "screw"])),
        None => Err(AxError::argument("need", format!("no mounting hole for {size} in the library MountingHole"), "use M2, M2.5, M3, M4, M5, M6 or M8, or give a footprint such as \"MountingHole:MountingHole_2.7mm\"")),
    }
}

fn connector(need: &Need, text: &str) -> Result<Option<Made>, AxError> {
    let row = |count: u32| format!("Connector_Generic:Conn_01x{count:02}");
    if need.has(&["screw", "terminal", "terminalblock"]) {
        let (_, count) = need.grid().unwrap_or((1, 2));
        let footprint = if need.has(&["5mm", "5.0mm", "5.00mm"]) || need.lower.iter().any(|word| matches!(word.as_str(), "5.0" | "5.00")) {
            format!("TerminalBlock_Phoenix:TerminalBlock_Phoenix_MKDS-1,5-{count}_1x{count:02}_P5.00mm_Horizontal")
        } else {
            format!("TerminalBlock_Phoenix:TerminalBlock_Phoenix_MKDS-1,5-{count}-5.08_1x{count:02}_P5.08mm_Horizontal")
        };
        return Ok(Some(made(&format!("Connector:Screw_Terminal_01x{count:02}"), footprint, &["screw", "terminal", "terminalblock", "block", "5.08", "5.08mm", "5.0", "5.00", "5mm", "5.0mm", "5.00mm"])));
    }
    if need.has(&["jst"]) {
        let (_, count) = need.grid().unwrap_or((1, 2));
        let footprint = if need.has(&["xh"]) {
            format!("Connector_JST:JST_XH_B{count}B-XH-A_1x{count:02}_P2.50mm_Vertical")
        } else if need.has(&["sh"]) {
            format!("Connector_JST:JST_SH_SM{count:02}B-SRSS-TB_1x{count:02}-1MP_P1.00mm_Horizontal")
        } else {
            format!("Connector_JST:JST_PH_B{count}B-PH-K_1x{count:02}_P2.00mm_Vertical")
        };
        return Ok(Some(made(&row(count), footprint, &["jst", "ph", "xh", "sh"])));
    }
    if need.has(&["usbc", "typec"]) || need.has(&["usb"]) && need.has(&["c", "type"]) {
        let power = need.has(&["power", "poweronly", "6p", "6pin"]);
        let (symbol, footprint) = if power {
            ("Connector:USB_C_Receptacle_PowerOnly_6P", "Connector_USB:USB_C_Receptacle_GCT_USB4125-xx-x_6P_TopMnt_Horizontal")
        } else {
            ("Connector:USB_C_Receptacle_USB2.0_16P", "Connector_USB:USB_C_Receptacle_GCT_USB4105-xx-A_16P_TopMnt_Horizontal")
        };
        return Ok(Some(made(symbol, footprint.to_owned(), &["usb", "usbc", "c", "type", "typec", "receptacle", "connector", "power", "poweronly", "2.0"])));
    }
    if need.has(&["barrel"]) {
        return Ok(Some(made("Connector:Barrel_Jack", "Connector_BarrelJack:BarrelJack_Horizontal".to_owned(), &["barrel", "jack", "dc", "power"])));
    }
    if need.has(&["header", "pinheader", "socket", "pinsocket"]) {
        let Some((rows, columns)) = need.grid() else {
            return Err(AxError::argument("need", format!("{text:?} names a header with no size"), "write the size, such as \"header 1x04\"; kelvin.lib.find(\"conn 01x04\", {kind: \"symbol\"}) searches them"));
        };
        let symbol = if rows == 1 { row(columns) } else { format!("Connector_Generic:Conn_{rows:02}x{columns:02}_Odd_Even") };
        let kind = if need.has(&["socket", "pinsocket", "female"]) { "PinSocket" } else { "PinHeader" };
        return Ok(Some(made(&symbol, format!("Connector_{kind}_2.54mm:{kind}_{rows}x{columns:02}_P2.54mm_Vertical"), &["header", "pinheader", "socket", "pinsocket", "female", "2.54", "2.54mm"])));
    }
    Ok(None)
}

fn known(manager: &LibraryManager, need: &Need, text: &str) -> Result<Option<Made>, AxError> {
    if need.has(&["mounting"]) || need.has(&["hole"]) && !need.has(&["through"]) {
        return hole(manager, need).map(Some);
    }
    if let Some(found) = connector(need, text)? {
        return Ok(Some(found));
    }
    Ok(Some(if need.has(&["crystal", "xtal"]) {
        let used = &["crystal", "xtal", "hc49", "hc49u", "3225"];
        if need.through_hole() || need.has(&["hc49", "hc49u"]) {
            made("Device:Crystal", "Crystal:Crystal_HC49-4H_Vertical".to_owned(), used)
        } else {
            Made { assumed: true, ..made("Device:Crystal_GND24", "Crystal:Crystal_SMD_3225-4Pin_3.2x2.5mm".to_owned(), used) }
        }
    } else if need.has(&["potentiometer", "trimmer", "trimpot", "pot"]) {
        made("Device:R_Potentiometer", "Potentiometer_THT:Potentiometer_Bourns_3386P_Vertical".to_owned(), &["potentiometer", "trimmer", "trimpot", "pot", "res", "resistor"])
    } else if need.has(&["testpoint"]) || need.has(&["test"]) && need.has(&["point"]) {
        made("Connector:TestPoint", "TestPoint:TestPoint_Pad_D1.5mm".to_owned(), &["test", "point", "testpoint"])
    } else if need.has(&["button", "tactile", "pushbutton"]) || need.has(&["switch"]) && !need.has(&["slide", "toggle", "spdt", "dip", "rotary"]) {
        let footprint = if need.has(&["smd", "smt"]) { "Button_Switch_SMD:SW_SPST_PTS645Sx43SMTR92" } else { "Button_Switch_THT:SW_PUSH_6mm" };
        made("Switch:SW_Push", footprint.to_owned(), &["button", "switch", "tactile", "push", "pushbutton", "6mm"])
    } else if need.has(&["fuse"]) {
        chip(need, "Device:Fuse", "Fuse", "Fuse", "", &["fuse"])
    } else if need.has(&["ferrite", "bead", "ferritebead"]) {
        chip(need, "Device:FerriteBead", "Inductor_SMD", "L", "", &["ferrite", "bead", "ferritebead"])
    } else if need.has(&["ntc", "thermistor"]) {
        chip(need, "Device:Thermistor_NTC", "Resistor_SMD", "R", "", &["ntc", "thermistor", "res", "resistor"])
    } else if need.has(&["led"]) {
        let leaded = if need.millimetres() == Some(3.0) { "LED_THT:LED_D3.0mm" } else { "LED_THT:LED_D5.0mm" };
        if need.millimetres().is_some() { made("Device:LED", leaded.to_owned(), &["led", "3mm", "5mm", "diode"]) } else { chip(need, "Device:LED", "LED_SMD", "LED", leaded, &["led", "diode"]) }
    } else if need.has(&["cap", "capacitor"]) {
        if need.has(&["electrolytic", "polarized", "polarised", "tantalum"]) && !need.lower.iter().any(|word| metric_of(word).is_some()) {
            made("Device:C_Polarized", "Capacitor_THT:CP_Radial_D5.0mm_P2.50mm".to_owned(), &["cap", "capacitor", "electrolytic", "polarized", "polarised", "tantalum", "radial"])
        } else {
            let symbol = if need.has(&["electrolytic", "polarized", "polarised", "tantalum"]) { "Device:C_Polarized" } else { "Device:C" };
            chip(need, symbol, "Capacitor_SMD", "C", "Capacitor_THT:C_Disc_D5.0mm_W2.5mm_P5.00mm", &["cap", "capacitor", "electrolytic", "polarized", "polarised", "tantalum"])
        }
    } else if need.has(&["res", "resistor"]) {
        chip(need, "Device:R", "Resistor_SMD", "R", "Resistor_THT:R_Axial_DIN0207_L6.3mm_D2.5mm_P10.16mm_Horizontal", &["res", "resistor", "axial"])
    } else if need.has(&["ind", "inductor", "inductance"]) {
        chip(need, "Device:L", "Inductor_SMD", "L", "", &["ind", "inductor", "inductance"])
    } else if need.has(&["diode"]) {
        diode(need)
    } else {
        return Ok(None);
    }))
}

fn by_name(manager: &LibraryManager, need: &Need) -> Option<(String, String)> {
    let telling: Vec<&String> = need.lower.iter().filter(|word| !NOISE.contains(&word.as_str())).collect();
    let packages: Vec<&String> = telling.iter().filter(|word| package_word(word)).copied().collect();
    let names: Vec<&str> = telling.iter().filter(|word| !package_word(word)).map(|word| word.as_str()).collect();
    let part = names.iter().find(|word| word.len() > 2 && word.contains(|c: char| c.is_ascii_digit()) && word.contains(|c: char| c.is_ascii_alphabetic()) && metric_of(word).is_none())?;
    let folded = |text: &str| text.to_lowercase().replace(['-', '_'], "");
    let wanted = folded(part);
    let mut hits = search_names(manager, LibraryKind::Symbol, part);
    hits.retain(|(_, name, _)| folded(name).starts_with(&wanted));
    let package = packages.first().map(|word| folded(word));
    let fits = |footprint: &str| package.as_deref().is_none_or(|package| folded(footprint).contains(package));
    hits.sort_by_key(|(_, name, footprint)| (!fits(footprint) || footprint.is_empty(), folded(name) != wanted, name.len()));
    let (symbol, _, footprint) = hits.into_iter().next()?;
    if fits(&footprint) && footprint_exists(manager, &footprint) {
        return Some((symbol, footprint));
    }
    let found = package.and_then(|_| find_footprint(manager, &symbol, packages[0])).unwrap_or_default();
    Some((symbol, found))
}

const STOCKED: [&str; 10] = ["AP2112K", "AMS1117", "MCP1700", "LM7805", "L7805", "LM358", "TP4056", "MCP73831", "2N7002", "MMBT3904"];

fn by_description(manager: &LibraryManager, need: &Need) -> Option<(String, String)> {
    let mut telling: Vec<&str> = need.lower.iter().map(|word| if word == "ldo" { "regulator" } else { word.as_str() }).filter(|word| !NOISE.contains(word) && !package_word(word)).collect();
    telling.sort_unstable();
    telling.dedup();
    if telling.len() < 2 {
        return None;
    }
    let package = need.lower.iter().find(|word| package_word(word));
    let stocked = |name: &str| STOCKED.iter().position(|part| name.starts_with(part));
    let folded = |text: &str| text.to_lowercase().replace(['-', '_'], "");
    let fits = |footprint: &str| package.is_none_or(|package| folded(footprint).split(':').next_back().is_some_and(|name| name == folded(package) || name.starts_with(&folded(package)) && !name[folded(package).len()..].starts_with(|c: char| c.is_ascii_digit())));
    search_names_to(manager, LibraryKind::Symbol, &telling.join(" "), 400)
        .into_iter()
        .filter(|(_, name, footprint)| (package.is_some() || stocked(name).is_some()) && !footprint.is_empty() && fits(footprint) && footprint_exists(manager, footprint))
        .min_by_key(|(_, name, _)| (stocked(name).unwrap_or(STOCKED.len()), name.len()))
        .map(|(symbol, _, footprint)| (symbol, footprint))
}

pub fn pick(manager: &LibraryManager, text: &str) -> Result<Pick, AxError> {
    let words: Vec<String> = text.split_whitespace().map(|word| word.trim_matches(|c: char| !c.is_alphanumeric() && c != '-' && c != '.').to_owned()).filter(|word| !word.is_empty()).collect();
    let need = Need { lower: words.iter().map(|word| word.to_lowercase()).collect(), words };
    let sized = need.lower.iter().any(|word| metric_of(word).is_some() || word.starts_with("sod") || word.starts_with("do-") || word.starts_with("do3") || word.starts_with("do4"));
    let numbered = if need.has(&["diode"]) && !sized { by_name(manager, &need) } else { None };
    let found = match numbered {
        Some((symbol, footprint)) => Made { symbol, footprint, used: &["diode"], assumed: false },
        None => match known(manager, &need, text)? {
            Some(found) => found,
            None => match by_name(manager, &need) {
                Some((symbol, footprint)) => Made { symbol, footprint, used: &[], assumed: false },
                None if let Some((symbol, footprint)) = by_description(manager, &need) => {
                    let model = manager.footprint(&footprint).is_ok_and(|found| !found.models.is_empty());
                    let note = format!("took {symbol}, one of the parts this description fits");
                    let alternatives = alternatives(manager, &symbol, &footprint);
                    return Ok(Pick { symbol, footprint, value: String::new(), model, note, assumed: true, alternatives });
                }
                None => {
                    let telling: Vec<&str> = need.lower.iter().map(String::as_str).filter(|word| !NOISE.contains(word)).collect();
                    let near = (1..=telling.len()).rev().map(|count| search_names(manager, LibraryKind::Symbol, &telling[..count].join(" "))).find(|hits| !hits.is_empty()).unwrap_or_default();
                    return Err(AxError::new(Fault::NotFound, Some("need"), format!("{text:?} does not name one part"), "write a kind and size such as \"10k 0805\" or \"screw terminal 2\", a part number such as \"NE555 DIP-8\", or give symbol and footprint")
                        .choices(near.into_iter().take(5).map(|(id, _, _)| id).collect()));
                }
            },
        },
    };
    let Made { symbol, footprint, used, assumed } = found;
    if !exists(manager, LibraryKind::Symbol, &symbol) {
        return Err(miss(manager, "symbol", &symbol, LibraryKind::Symbol, symbol.rsplit(':').next().unwrap_or(&symbol)));
    }
    if !footprint.is_empty() && !footprint_exists(manager, &footprint) {
        return Err(miss(manager, "footprint", &footprint, LibraryKind::Footprint, footprint.rsplit(':').next().unwrap_or(&footprint)));
    }
    let consumed = |word: &str| {
        let plain = word.replace(['-', '_'], "");
        used.contains(&word)
            || used.contains(&plain.as_str())
            || NOISE.contains(&word)
            || metric_of(word).is_some()
            || package_word(word)
            || plain.starts_with("sod")
            || matches!(plain.as_str(), "sma" | "smb" | "smc" | "do35" | "do41" | "throughhole")
            || word.starts_with('m') && word[1..].parse::<f64>().is_ok()
            || word.split_once('x').is_some_and(|(rows, columns)| rows.parse::<u32>().is_ok() && columns.parse::<u32>().is_ok())
    };
    let connector = symbol.starts_with("Connector");
    let mut rest: Vec<&str> = need.words.iter().zip(&need.lower).filter(|(_, lower)| !consumed(lower) && !(connector && lower.starts_with(|c: char| c.is_ascii_digit()))).map(|(word, _)| word.as_str()).collect();
    if let Some(at) = rest.iter().position(|word| word.starts_with(|c: char| c.is_ascii_digit()) && !word.to_lowercase().ends_with("mm")) {
        let value = rest.remove(at);
        rest.insert(0, value);
    }
    let value = if rest.is_empty() { String::new() } else { rest.remove(0).to_owned() };
    let mut note = rest.join(" ");
    if assumed {
        let name = footprint.rsplit(':').next().unwrap_or(&footprint);
        note = format!("{}no package named, took {name}", if note.is_empty() { String::new() } else { format!("{note}; ") });
    }
    let model = !footprint.is_empty() && manager.footprint(&footprint).is_ok_and(|found| !found.models.is_empty());
    let alternatives = alternatives(manager, &symbol, &footprint);
    Ok(Pick { symbol, footprint, value, model, note, assumed, alternatives })
}
