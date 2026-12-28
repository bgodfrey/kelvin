use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Read;
use std::path::Path;
use std::time::SystemTime;

use super::drawings::{self, Drawing};
use super::sources::{self, Checked, Quote, Source};
use super::{Intent, Library, Part, Plan, PlanError, unique};
use crate::parts::{Fetcher, PartData, PartNumber, datasheet::text, jlc};
use crate::project::{backup::sha256_hex, env_vars::stock_data_dir};

fn error(e: impl std::fmt::Display) -> PlanError {
    PlanError(e.to_string())
}

fn id(name: &str) -> Result<(&str, &str), PlanError> {
    let safe = |s: &str| {
        !s.is_empty()
            && !s.starts_with('.')
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_.+-(),".contains(&b))
    };
    name.split_once(':')
        .filter(|(lib, item)| safe(lib) && safe(item))
        .ok_or_else(|| error(format!("Invalid stock library ID {name}")))
}

fn stock(root: &Path, relative: String) -> Result<String, PlanError> {
    let path = root.join(relative).canonicalize().map_err(error)?;
    if !path.starts_with(root) {
        return Err(error("Library outside KiCad stock directory"));
    }
    fs::read_to_string(path).map_err(error)
}

fn footprint(root: &Path, part: &Part, package: &str) -> Result<(), PlanError> {
    let (lib, item) = id(&part.footprint)?;
    let drawing = drawings::by_mpn(&part.mpn);
    if !item.split('_').any(|field| field == package) && !drawing.is_some_and(|d| d.footprint == part.footprint && d.package == package) {
        return Err(error(format!(
            "{} does not identify package {package}",
            part.footprint
        )));
    }
    let file = stock(root, format!("footprints/{lib}.pretty/{item}.kicad_mod"))?;
    let fp = crate::pcb::parse_footprint(&file).map_err(error)?;
    if let Some(drawing) = drawing {
        drawing.check_footprint(&fp)?;
    }
    let pads: BTreeSet<_> = fp
        .pads
        .iter()
        .map(|p| &p.number)
        .filter(|n| !n.is_empty())
        .collect();
    if fp.fpid.item != item || pads != part.pins.iter().map(|p| &p.number).collect() {
        return Err(error(format!(
            "{} footprint or pad mismatch",
            part.reference
        )));
    }
    Ok(())
}

struct Entry {
    number: PartNumber,
    part: PartData,
    saved: Option<(Vec<u8>, SystemTime)>,
}

fn lookup(client: &Fetcher, number: PartNumber, offline: bool) -> Result<Entry, PlanError> {
    let (part, saved) = if offline {
        let mut file =
            fs::File::open(client.path_of(&format!("data/{number}.json"))).map_err(error)?;
        let observed = file.metadata().and_then(|m| m.modified()).map_err(error)?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).map_err(error)?;
        let search = jlc::parse_search(&bytes, "Saved JLCPCB quote").map_err(error)?;
        let part = unique(
            search.parts.iter().filter(|p| p.number == number.as_str()),
            "catalog entry",
            number.as_str(),
        )?;
        (part.clone(), Some((bytes, observed)))
    } else {
        let (part, stale, _) = jlc::part_data(&Fetcher::new(client.cache.clone()), &number)
            .map_err(error)?
            .ok_or_else(|| error(format!("Missing JLCPCB part {number}")))?;
        if stale {
            return Err(error(format!("Stale JLCPCB entry {number}")));
        }
        (part, None)
    };
    Ok(Entry {
        number,
        part,
        saved,
    })
}

pub fn reviewed_parts() -> Vec<serde_json::Value> {
    drawings::REVIEWED.iter().map(|d| serde_json::json!({
        "role": d.description, "code": d.code, "mpn": d.mpn,
        "symbol": d.symbol, "footprint": d.footprint, "signals_by_pin": d.signals,
    })).collect()
}

pub fn supplier_pdf(url: &str) -> Result<(), PlanError> {
    if drawings::REVIEWED.iter().any(|d| d.pdf == url) {
        return Ok(());
    }
    let Some(("datasheet.lcsc.com" | "wmsc.lcsc.com" | "jlcpcb.com", path)) =
        url.strip_prefix("https://").and_then(|s| s.split_once('/'))
    else {
        return Err(error("Unsupported supplier datasheet host"));
    };
    if !path
        .bytes()
        .all(|b| b.is_ascii_graphic() && !b"\\?#".contains(&b))
        || !path.to_ascii_lowercase().ends_with(".pdf")
    {
        return Err(error("Expected a direct supplier PDF"));
    }
    Ok(())
}

fn pdf(client: &Fetcher, url: &str, offline: bool, drawing: Option<&Drawing>) -> Result<Vec<u8>, PlanError> {
    supplier_pdf(url)?;
    let file = client.path_of(&format!("datasheets/{}.pdf", sha256_hex(url.as_bytes())));
    if offline || (!client.refresh && file.is_file()) {
        return fs::read(file).map_err(error);
    }
    let (status, _, body) =
        crate::http_lib::transport::get_with_headers(url, &[], false, 64 * 1024 * 1024)
            .map_err(error)?;
    let (200, Some(bytes)) = (status, body) else {
        return Err(error(format!("Supplier PDF unavailable (HTTP {status})")));
    };
    if let Some(drawing) = drawing {
        if !drawing.exact_copy(&bytes) {
            return Err(error(format!("The manufacturer drawing for {} has changed.", drawing.mpn)));
        }
    } else {
        text::pages(&bytes).map_err(error)?;
    }
    fs::create_dir_all(client.path_of("datasheets")).map_err(error)?;
    crate::atomic_file::write(&file, &bytes).map_err(error)?;
    Ok(bytes)
}

pub fn verify(
    plan: &Plan,
    intent: Vec<Intent>,
    codes: &BTreeMap<String, String>,
    client: &Fetcher,
) -> Result<(Plan, Checked), PlanError> {
    if plan.parts.is_empty() || plan.quantity == 0 || codes.len() != plan.parts.len() {
        return Err(error(
            "Expected positive quantity and one LCSC code per part",
        ));
    }
    let offline = cfg!(test) || crate::offline::network_is_forbidden();
    let root = stock_data_dir()
        .ok_or_else(|| error("KiCad stock libraries unavailable"))?
        .canonicalize()
        .map_err(error)?;
    let mut plan = plan.clone();
    let mut libraries = BTreeMap::new();
    let mut entries = BTreeMap::new();
    let mut sheets = BTreeMap::new();
    for part in &mut plan.parts {
        let code = codes
            .get(&part.reference)
            .ok_or_else(|| error(format!("Missing code for {}", part.reference)))?;
        let (lib, _) = id(&part.symbol)?;
        if !libraries.contains_key(lib) {
            libraries.insert(
                lib.to_owned(),
                Library {
                    nickname: lib.into(),
                    text: stock(&root, format!("symbols/{lib}.kicad_sym"))?,
                },
            );
        }
        if !entries.contains_key(code) {
            let number = PartNumber::parse(code).map_err(error)?;
            if number.as_str() != code {
                return Err(error("Expected a canonical LCSC code"));
            }
            entries.insert(code.clone(), lookup(client, number, offline)?);
        }
        let data = &mut entries.get_mut(code).expect("catalog entry was loaded").part;
        if data.mpn != part.mpn || data.package.is_empty() {
            return Err(error(format!("{code} MPN mismatch or missing package")));
        }
        footprint(&root, part, &data.package)?;
        let drawing = drawings::by_mpn(&data.mpn);
        if let Some(record) = drawing {
            if record.code != code || record.symbol != part.symbol || record.footprint != part.footprint || record.package != data.package {
                return Err(error(format!("{} does not match the reviewed part and package.", part.reference)));
            }
            data.datasheet = record.pdf.into();
        }
        if !sheets.contains_key(&data.datasheet) {
            let bytes = pdf(client, &data.datasheet, offline, drawing)?;
            let pages = if drawing.is_some() {
                Vec::new()
            } else {
                text::pages(&bytes).map_err(error)?.iter().map(text::Page::text).collect::<Vec<_>>()
            };
            sheets.insert(data.datasheet.clone(), (bytes, pages));
        }
        let pages = &sheets[&data.datasheet].1;
        for pin in &mut part.pins {
            if let Some(record) = drawing {
                record.cite(pin);
                continue;
            }
            let found = pages.iter().enumerate().find_map(|(i, page)| {
                page.lines().enumerate().find_map(|(j, line)| {
                    let mut words = line.split_whitespace();
                    (words.next() == Some(pin.number.as_str())
                        && words.next() == Some(pin.signal.as_str()))
                    .then_some((i + 1, j + 1, line))
                })
            });
            let (page, line, quote) = found.ok_or_else(|| {
                error(format!(
                    "{} pin {} {} lacks a datasheet line",
                    part.reference, pin.number, pin.signal
                ))
            })?;
            pin.page = page;
            pin.line = line;
            pin.quote = quote.into();
        }
    }
    let sources = plan
        .parts
        .iter()
        .map(|part| {
            let entry = &entries[&codes[&part.reference]];
            let data = &entry.part;
            Source {
                reference: &part.reference,
                mpn: &data.mpn,
                package: &data.package,
                symbol: &part.symbol,
                footprint: &part.footprint,
                number: entry.number.clone(),
                pdf: &sheets[&data.datasheet].0,
                filename: &data.datasheet,
                quote: match &entry.saved {
                    Some((response, observed)) => Quote::Saved {
                        response,
                        observed: *observed,
                    },
                    None => Quote::Live(client),
                },
            }
        })
        .collect::<Vec<_>>();
    let checked = sources::check(&plan, &sources, libraries.into_values().collect(), intent)?;
    Ok((plan, checked))
}
