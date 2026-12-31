// Port of KiCad 83bc97c5452a84f29d4cd13f8a84cbf570fe5c95 common/io/easyedapro/easyedapro_v3_parser.cpp,
// common/io/easyedapro/easyedapro_import_utils.cpp,
// pcbnew/pcb_io/easyedapro/pcb_io_easyedapro_v3_parser.cpp and eeschema/sch_io/easyedapro/sch_easyedapro_v3_parser.cpp.

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::{Value, json};

use crate::io_error::IoError;
use super::import_utils::zip_entries;
use super::json::{key, string};

pub(super) fn is_library(path: &Path) -> bool {
    path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("elibz2"))
}

pub(super) struct Document {
    rows: Vec<Row>,
}

struct Row {
    ty: String,
    id: String,
    ticket: i64,
    inner: Value,
}

pub(super) fn library(path: &Path, kind: &str) -> Result<BTreeMap<String, Document>, IoError> {
    let mut docs = BTreeMap::<String, Vec<Row>>::new();
    let mut index = serde_json::Map::new();
    let section = if kind == "FOOTPRINT" { "footprints" } else { "symbols" };
    for entry in zip_entries(path)? {
        let name = entry.name.rsplit(['/', '\\']).next().unwrap_or_default().to_ascii_lowercase();
        if matches!(name.as_str(), "footprint2.json" | "symbol2.json" | "device2.json") {
            let mut metadata = super::import_utils::parse_json(&entry.data)?;
            if let Some(items) = metadata.get_mut(section).and_then(Value::as_object_mut) {
                index.append(items);
            }
            continue;
        }
        if !name.ends_with(".elibu") {
            continue;
        }
        let text = std::str::from_utf8(&entry.data).map_err(|e| IoError::new(e.to_string()))?;
        let mut current = None;
        let mut indices = BTreeMap::<String, usize>::new();
        for (i, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
            let Some((outer, inner)) = line.strip_suffix('|').unwrap_or(line).split_once("||") else { continue };
            let parse = |s: &str| serde_json::from_str::<Value>(s).map_err(|e| IoError::new(format!("{}:{}: {e}", entry.name, i + 1)));
            let header = parse(outer)?;
            let row = if inner.is_empty() { Value::Null } else { parse(inner)? };
            let ty = string(key(&header, "type")?)?;
            if ty == "DOCHEAD" {
                indices.clear();
                current = if row["docType"] == kind {
                    let rows = docs.entry(string(key(&row, "uuid")?)?).or_default();
                    rows.clear();
                    Some(rows)
                } else {
                    None
                };
                continue;
            }
            let Some(rows) = current.as_deref_mut() else { continue };
            let id = header["id"].as_str().unwrap_or_default().to_owned();
            let ticket = header["ticket"].as_i64().unwrap_or_default();
            let index = if id.is_empty() { rows.len() } else { *indices.entry(id.clone()).or_insert(rows.len()) };
            let next = Row { ty, id, ticket, inner: row };
            if index == rows.len() {
                rows.push(next);
            } else if ticket >= rows[index].ticket {
                rows[index] = next;
            }
        }
    }
    let mut titles = BTreeMap::new();
    for (key, item) in &index {
        let uuid = item["uuid"].as_str().unwrap_or(key);
        let title = ["display_title", "title"].into_iter()
            .filter_map(|field| item[field].as_str()).find(|name| !name.is_empty()).unwrap_or(uuid);
        titles.insert(uuid, title);
    }
    let mut result = BTreeMap::new();
    for (uuid, rows) in docs {
        let base = titles.get(uuid.as_str()).copied().unwrap_or(&uuid);
        let mut title = base.to_owned();
        let mut suffix = 2;
        while result.contains_key(&title) {
            title = format!("{base}_{suffix}");
            suffix += 1;
        }
        result.insert(title, Document { rows });
    }
    if result.is_empty() {
        return Err(IoError::new(format!("No {kind} document in '{}'", path.display())));
    }
    Ok(result)
}

impl Document {
    pub(super) fn footprint_lines(self) -> Result<Vec<Value>, IoError> {
        let mut lines = Vec::new();
        for row in self.rows {
            if !row.inner.is_null() && let Some(line) = footprint_row(&row.ty, &row.id, &row.inner)? {
                lines.push(line);
            }
        }
        Ok(lines)
    }

    pub(super) fn symbol_lines(self, name: &str) -> Result<Vec<Value>, IoError> {
        let mut lines = Vec::new();
        let mut parts = Vec::new();
        let mut units = BTreeMap::<String, Vec<Value>>::new();
        for Row { ty, id, inner: row, .. } in self.rows {
            if row.is_null() {
                continue;
            }
            if ty == "META" {
                if row["docType"].is_number() {
                    lines.push(json!(["HEAD", {"symbolType":row["docType"]}]));
                }
            } else if ty == "PART" {
                parts.push((id, row["title"].as_str().unwrap_or_default().to_owned()));
            } else if let Some(line) = symbol_row(&ty, &id, &row) {
                if let Some(style) = symbol_style(&ty, &id, &row) {
                    lines.push(style);
                }
                let part = row["partId"].as_str().unwrap_or_default();
                units.entry(part.to_owned()).or_default().push(line);
            }
        }
        lines.extend(units.remove("").unwrap_or_default());
        for (part, title) in &parts {
            lines.push(json!(["PART", part]));
            lines.extend(units.remove(part).unwrap_or_default());
            lines.extend(units.remove(title).unwrap_or_default());
        }
        if !units.is_empty() {
            return Err(IoError::new(format!("Unknown part in symbol {name}")));
        }
        Ok(lines)
    }
}

fn footprint_row(ty: &str, id: &str, r: &Value) -> Result<Option<Value>, IoError> {
    let layer = &r["layerId"];
    Ok(Some(match ty {
        "POLY" => json!([ty, id, null, "", layer, r["width"], r["path"]]),
        "FILL" => json!([ty, id, null, "", layer, r["width"], r["fillStyle"], r["path"]]),
        "ATTR" if r["key"] == "Designator" => json!([ty, id, null, "", layer, r["x"], r["y"], r["key"], r["value"],
            r["keyVisible"], r["valueVisible"], r["fontFamily"], r["fontSize"], r["strokeWidth"], null, null, null, r["angle"], null]),
        "PAD" => {
            let pad = key(r, "defaultPad")?;
            let width = &pad["width"];
            let height = &pad["height"];
            let shape = match pad["padType"].as_str().unwrap_or("RECT") {
                "RECT" => json!(["RECT", width, height, pad["radius"].as_f64().unwrap_or_default().clamp(0.0, 100.0) / 2.0]),
                "ELLIPSE" if width == height => json!(["ELLIPSE", width, height]),
                "OVAL" | "ELLIPSE" => json!(["OVAL", width, height]),
                "POLY" | "POLYGON" => json!(["POLY", pad["path"]]),
                other => return Err(IoError::new(format!("Unsupported pad shape {other}"))),
            };
            let hole = &r["hole"];
            let drill = if hole.is_object() {
                let kind = if hole["holeType"] == "RECT" || hole["holeType"] == "SLOT" { "SLOT" } else { "ROUND" };
                json!([kind, hole["width"], hole["height"]])
            } else {
                Value::Null
            };
            json!([ty, id, null, "", layer, r["num"], r["centerX"], r["centerY"], r["padAngle"], drill, shape, null, null, null, r["relativeAngle"]])
        }
        _ => return Ok(None),
    }))
}

fn symbol_style(ty: &str, id: &str, r: &Value) -> Option<Value> {
    if ty == "PIN" {
        return None;
    }
    if matches!(ty, "TEXT" | "ATTR") {
        let align = r["align"].as_str().unwrap_or("LEFT_BOTTOM");
        let vertical = if align.contains("TOP") { 0 } else if align.contains("MIDDLE") { 1 } else { 2 };
        let horizontal = if align.starts_with("LEFT") { 0 } else if align.starts_with("CENTER") { 1 } else { 2 };
        let size = r["fontSize"].as_f64().filter(|v| *v > 0.0);
        let color = r["color"].as_str().filter(|v| v.starts_with('#'));
        return Some(json!(["FONTSTYLE", id, null, color, r["fontFamily"], size, null, null, null, null, vertical, horizontal]));
    }
    let dash = match r["strokeStyle"].as_str() {
        Some("DASH") => 1,
        Some("DOT") => 2,
        Some("DASH_DOT" | "DASHDOT") => 3,
        _ => r["strokeStyle"].as_i64().filter(|v| (1..=3).contains(v)).unwrap_or_default(),
    };
    let width = r["strokeWidth"].as_f64().filter(|v| *v != 0.0);
    Some(json!(["LINESTYLE", id, r["strokeColor"], dash, null, width]))
}

fn symbol_row(ty: &str, id: &str, r: &Value) -> Option<Value> {
    Some(match ty {
        "PIN" => json!([ty, id, null, null, r["x"], r["y"], r["length"], r["rotation"], null, null]),
        "ATTR" => json!([ty, id, r["parentId"].as_str().unwrap_or_default(), r["key"], r["value"], r["keyVisible"], r["valueVisible"], r["x"], r["y"], r["rotation"], id]),
        "RECT" => json!([ty, id, r["dotX1"], r["dotY1"], r["dotX2"], r["dotY2"], null, null, null, id]),
        "CIRCLE" => json!([ty, id, r["centerX"], r["centerY"], r["radius"], id]),
        "ARC" => json!([ty, id, r["startX"], r["startY"], r["referX"], r["referY"], r["endX"], r["endY"], id]),
        "BEZIER" => json!([ty, id, r["controls"], id]),
        "POLY" => json!([ty, id, r["points"], null, id]),
        "TEXT" => json!([ty, id, r["x"], r["y"], r["rotation"], r["value"], id]),
        _ => return None,
    })
}
