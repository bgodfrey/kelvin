mod package;
mod pins;
pub mod text;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::{Value, json};

use self::package::{Body, Family, Pattern, Wanted, flat};
use self::pins::{PinTable, Row};
use self::text::Page;
use super::PartError;

#[derive(Debug, Clone, Default)]
pub struct Hint<'a> {
    pub package: &'a str,
    pub mpn: &'a str,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Reading {
    pub spec: Value,
    pub package: String,
    pub pin_table_page: usize,
    pub land_pattern_page: usize,
    pub body_page: Option<usize>,
    pub notes: Vec<String>,
}

const SYNONYMS: &[&[&str]] = &[&["SOT235", "SOT25", "SOT5", "DBV"], &["SOT233", "SOT23", "SOT3"], &["SOT236", "SOT26"], &["SOIC8", "SO8", "SOIC", "SOP8"], &["SOIC14", "SO14"], &["SOIC16", "SO16"]];
const GROUNDS: &[&str] = &["GND", "VSS", "AGND", "DGND", "PGND", "SGND", "GNDA", "VEE", "EP", "EPAD"];
const SUPPLIES: &[&str] = &["VCC", "VDD", "VIN", "V+", "AVDD", "DVDD", "AVCC", "PVIN", "VBUS", "VS"];

fn bad(message: impl Into<String>) -> PartError {
    PartError::Datasheet(message.into())
}

fn matches(label: &str, hint: &str) -> bool {
    let hint = flat(hint);
    let parts: Vec<String> = label.split([',', '(', ')']).map(flat).filter(|part| !part.is_empty()).collect();
    let same = |a: &str, b: &str| a == b || SYNONYMS.iter().any(|group| group.contains(&a) && group.contains(&b));
    parts.iter().any(|part| same(part, &hint))
}

struct Chosen<'a> {
    table: &'a PinTable,
    column: usize,
    family: Family,
}

fn choose<'a>(tables: &'a [PinTable], hint: &str) -> Result<Chosen<'a>, PartError> {
    let offered: Vec<String> = tables.iter().flat_map(|table| table.packages.iter().map(|column| column.label.clone())).filter(|label| !label.is_empty()).collect();
    let listed = || if offered.is_empty() { "the pin table names no package".to_string() } else { format!("the pin tables have the columns: {}", offered.join("; ")) };
    for table in tables {
        for (column, found) in table.packages.iter().enumerate() {
            let label = if found.label.is_empty() { hint } else { found.label.as_str() };
            if !hint.is_empty() && !matches(label, hint) {
                continue;
            }
            if let Some(family) = Family::of(hint).or_else(|| label.split(',').find_map(Family::of)) {
                return Ok(Chosen { table, column, family });
            }
        }
    }
    Err(if hint.is_empty() {
        bad(format!("no pin table column is a SOIC or SOT-23 package, the families the reader draws; {}", listed()))
    } else if Family::of(hint).is_none() && SYNONYMS.iter().all(|group| !group.contains(&flat(hint).as_str())) {
        bad(format!("{hint:?} is not a package the reader draws (SOIC or SOT-23 with 3, 5 or 6 pins); {}", listed()))
    } else {
        bad(format!("no pin table column is {hint:?}; {}", listed()))
    })
}

fn package_pins(label: &str, hint: &str, highest: u32) -> usize {
    let counted = [hint, label].iter().flat_map(|text| text.split(',')).find_map(|part| {
        let flat = flat(part);
        let digits = flat.strip_prefix("SOT23").or_else(|| flat.strip_prefix("SOT2")).or_else(|| flat.strip_prefix("SOIC")).or_else(|| flat.strip_prefix("SOP")).or_else(|| flat.strip_prefix("SO"))?;
        digits.parse::<usize>().ok().filter(|count| (3..=64).contains(count))
    });
    let highest = highest as usize;
    counted.unwrap_or(highest + highest % 2).max(highest)
}

fn plain(name: &str) -> String {
    name.trim().replace(' ', "").trim_matches(['{', '}', '~']).to_string()
}

fn kind(name: &str, row: &Row) -> &'static str {
    let upper = name.to_ascii_uppercase();
    let stated = row.kind.to_ascii_lowercase();
    let about = row.description.to_ascii_lowercase();
    let words: Vec<&str> = about.split(|c: char| !c.is_ascii_alphanumeric()).collect();
    let says = |word: &str| words.contains(&word);
    let open = ["open collector", "open-collector", "open drain", "open-drain"].iter().any(|phrase| about.contains(phrase));
    if matches!(upper.as_str(), "NC" | "N/C" | "DNC") {
        "no_connect"
    } else if GROUNDS.contains(&upper.as_str()) || SUPPLIES.contains(&upper.as_str()) {
        "power_in"
    } else if open && (stated.starts_with('o') || says("output")) {
        "open_collector"
    } else if (upper.starts_with("VOUT") || upper.starts_with("VREG") || upper.starts_with("VBAT")) && says("output") {
        "power_out"
    } else {
        match stated.as_str() {
            "i" | "in" | "input" => "input",
            "o" | "out" | "output" => "output",
            "i/o" | "io" | "input/output" => "bidirectional",
            "p" | "power" | "s" | "supply" | "g" | "ground" => "power_in",
            _ if says("enable") || says("reset") => "input",
            _ if says("output") => "output",
            _ if says("input") => "input",
            _ => "passive",
        }
    }
}

fn pins(chosen: &Chosen, count: usize, notes: &mut Vec<String>) -> Result<Vec<Value>, PartError> {
    let mut found: BTreeMap<u32, (String, &'static str)> = BTreeMap::new();
    for row in &chosen.table.rows {
        let Some(numbers) = &row.numbers[chosen.column] else { continue };
        let mut name = plain(&row.name);
        let about = row.description.to_ascii_lowercase();
        let kind = kind(&name, row);
        if about.contains("active low") || about.contains("active-low") {
            name = format!("~{{{name}}}");
        }
        for &number in numbers {
            if number == 0 || number as usize > count {
                return Err(bad(format!("the pin table on page {} names pin {number}, and the package has {count} pins; name another package", chosen.table.page)));
            }
            found.entry(number).or_insert_with(|| (name.clone(), kind));
        }
    }
    if found.len() * 2 < count {
        return Err(bad(format!("only {} of {count} pins were read from the table on page {}", found.len(), chosen.table.page)));
    }
    let missing: Vec<String> = (1..=count as u32).filter(|number| !found.contains_key(number)).map(|number| number.to_string()).collect();
    if !missing.is_empty() {
        notes.push(format!("the pin table lists no pin {}; drawn as no connect, check the pinout drawing", missing.join(", ")));
    }
    Ok((1..=count as u32)
        .map(|number| {
            let (name, kind) = found.get(&number).cloned().unwrap_or_else(|| ("NC".to_string(), "no_connect"));
            json!({ "number": number, "name": name, "type": kind })
        })
        .collect())
}

fn manufacturer(pages: &[Page]) -> &'static str {
    let first: String = pages.iter().take(3).map(Page::text).collect::<Vec<_>>().join("\n").to_ascii_lowercase();
    let all = || pages.iter().map(Page::text).any(|text| text.contains("Microchip Technology"));
    if first.contains("texas instruments") || first.contains("ti.com") {
        "Texas Instruments"
    } else if first.contains("diodes incorporated") || first.contains("diodes.com") {
        "Diodes Incorporated"
    } else if first.contains("microchip") || all() {
        "Microchip Technology"
    } else {
        ""
    }
}

fn spec(chosen: &Chosen, pattern: &Pattern, body: &Body, pins: Vec<Value>, maker: &str, mpn: &str) -> Value {
    let count = pins.len();
    let family = match chosen.family {
        Family::Soic => "soic",
        Family::Sot => "sot",
    };
    let round = |size: f64| (size * 100.0 + 1e-6).round() / 100.0;
    let package = json!({
        "type": family,
        "pins": count,
        "pitch": round(pattern.pitch),
        "body": [round(body.width), round(body.length)],
        "land": { "pad": [round(pattern.pad_length), round(pattern.pad_width)], "spacing": round(pattern.spacing) },
    });
    json!({ "mpn": mpn, "manufacturer": maker, "reference": "U", "package": package, "pins": pins })
}

pub fn interpret(pages: &[Page], hint: &Hint) -> Result<Reading, PartError> {
    let tables = pins::tables(pages);
    if tables.is_empty() {
        return Err(bad("no pin table was found: the reader looks for a header with a pin name and a pin number column"));
    }
    let chosen = choose(&tables, hint.package.trim())?;
    let column = &chosen.table.packages[chosen.column];
    let label = if column.label.is_empty() { hint.package.trim() } else { column.label.as_str() };
    let highest = chosen.table.rows.iter().filter_map(|row| row.numbers[chosen.column].as_ref()).flatten().copied().max().unwrap_or(0);
    let count = package_pins(label, hint.package, highest);
    let wanted = Wanted { family: chosen.family, label, pins: count };
    let pattern = package::pattern(pages, &wanted).ok_or_else(|| {
        bad(format!("the pin table was read (page {}), but no land pattern for {label} with {count} pins: the reader knows TI's example board layout, Microchip's recommended land pattern table and a suggested pad layout table of X, Y and C sizes", chosen.table.page))
    })?;
    let body = package::body(pages, &wanted, &pattern);
    let mut notes = vec![format!("pads from {} on page {}", pattern.from, pattern.page)];
    if body.page.is_none() {
        notes.push(format!("no body size was read; the outline of {} x {} mm is estimated from the pads", body.width, body.length));
    }
    let pins = pins(&chosen, count, &mut notes)?;
    notes.push("pin types follow the names and the table; check them against the datasheet before ERC is trusted".to_string());
    let mpn = hint.mpn.trim();
    if mpn.is_empty() {
        return Err(bad("name the part (mpn); a datasheet covers several order numbers"));
    }
    Ok(Reading { spec: spec(&chosen, &pattern, &body, pins, manufacturer(pages), mpn), package: label.to_string(), pin_table_page: chosen.table.page, land_pattern_page: pattern.page, body_page: body.page, notes })
}
