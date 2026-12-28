use std::collections::{BTreeMap, HashMap};
use std::io::Read;

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use serde::Serialize;
use serde_json::{Value, json};

use super::check::verify;
use super::fetch::{Fetcher, Freshness, Request};
use super::import::ImportReport;
use super::library::{FileWrite, PartLibrary, Written};
use super::{LIBRARY_NICKNAME, PartError, file_safe_name};
use crate::import::altium::sch_records::sch_lib_id;
use crate::import::easyeda::base::{to_c_double, wx_split};
use crate::import::easyedapro::import_utils::{any_map_to_string_map, to_kicad_lib_id};
use crate::import::easyedapro::pcb_parser::{parse_footprint, reference_field, scale_size};
use crate::import::easyedapro::sch_parser::{SchParser, field_of, replace_celsius};
use crate::pcb::footprint::{Footprint, LibId, Model3d};
use crate::project::backup::sha256_hex;
use crate::pcb::text::FieldId as PcbFieldId;
use crate::sch::field::{Field, FieldId};
use crate::sch::lib_symbol::LibSymbol;

const BASE: &str = "https://pro.lceda.cn";
const DEVICE_SEARCH_URL: &str = "https://pro.lceda.cn/api/v5/devices/search";
const COMPONENT_SEARCH_URL: &str = "https://pro.lceda.cn/api/v5/components/search";
const SYSTEM_LIBRARY_UUID: &str = "0819f05c4eef4c71ace90d822a990e87";
const DATASTR_ROOT: &str = "https://modules.lceda.cn/datastr";
const MODEL_ROOT: &str = "https://modules.lceda.cn/3dmodel";
const SOURCE: &str = "JLCEDA/EasyEDA Pro official library, https://pro.lceda.cn";

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DeviceRow {
    pub uuid: String,
    pub title: String,
    pub number: String,
    pub mpn: String,
    pub manufacturer: String,
    pub package: String,
    pub description: String,
    pub datasheet: String,
    pub symbol_uuid: String,
    pub footprint_uuid: String,
    #[serde(skip)]
    pub raw: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DeviceSearch {
    pub total: u64,
    pub page: u64,
    pub page_size: u64,
    pub stale: bool,
    pub items: Vec<DeviceRow>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FootprintRow {
    pub uuid: String,
    pub title: String,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FootprintSearch {
    pub total: u64,
    pub page: u64,
    pub page_size: u64,
    pub stale: bool,
    pub items: Vec<FootprintRow>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BlockRow {
    pub uuid: String,
    pub name: String,
    pub description: String,
    pub library_uuid: String,
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BlockSearch {
    pub total: u64,
    pub page: u64,
    pub page_size: u64,
    pub stale: bool,
    pub items: Vec<BlockRow>,
}

pub struct Imported {
    pub report: ImportReport,
    pub writes: Vec<FileWrite>,
}

fn text_of(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        _ => String::new(),
    }
}

fn field_text(value: Option<&Value>) -> String {
    value.map(text_of).unwrap_or_default().trim().to_string()
}

fn parse_result(bytes: &[u8], what: &str) -> Result<Value, PartError> {
    let root: Value = serde_json::from_slice(bytes).map_err(|error| PartError::BadResponse { what: what.to_string(), message: error.to_string() })?;
    if root.get("success").and_then(Value::as_bool) != Some(true) {
        let message = root.get("message").or_else(|| root.get("msg")).and_then(Value::as_str).unwrap_or("the API refused the request");
        let code = root.get("code").and_then(Value::as_i64).unwrap_or(0);
        return Err(PartError::BadResponse { what: what.to_string(), message: format!("{message} (code {code})") });
    }
    Ok(root.get("result").cloned().unwrap_or(Value::Null))
}

fn list_rows(result: &Value) -> &[Value] {
    result.get("lists").and_then(|lists| lists.get("lcsc")).and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[])
}

fn total_of(result: &Value) -> u64 {
    result.get("count").and_then(Value::as_u64).unwrap_or(0)
}

fn cache_key(kind: &str, query: &str, page: u64, page_size: u64, body: &str) -> String {
    let digest: String = sha256_hex(body.as_bytes()).chars().take(12).collect();
    let slug: String = file_safe_name(&format!("{kind}-{query}-{page}-{page_size}").to_lowercase(), &digest).chars().take(48).collect();
    format!("lceda/{kind}-{slug}-{digest}.json")
}

fn device_row(item: &Value) -> DeviceRow {
    let attributes = item.get("attributes").and_then(Value::as_object);
    let attr = |key: &str| attributes.and_then(|map| map.get(key)).map(text_of).unwrap_or_default().trim().to_string();
    let number = {
        let product = field_text(item.get("product_code"));
        if product.is_empty() { attr("Supplier Part") } else { product }
    };
    let title = {
        let display = field_text(item.get("display_title"));
        if display.is_empty() { field_text(item.get("title")) } else { display }
    };
    DeviceRow {
        uuid: field_text(item.get("uuid")),
        title,
        number,
        mpn: attr("Manufacturer Part"),
        manufacturer: attr("Manufacturer"),
        package: attr("Supplier Footprint"),
        description: attr("Description"),
        datasheet: attr("Datasheet"),
        symbol_uuid: field_text(item.pointer("/symbol/uuid")),
        footprint_uuid: field_text(item.pointer("/footprint/uuid")),
        raw: item.clone(),
    }
}

pub fn search_devices(fetcher: &Fetcher, query: &str, page: u64, page_size: u64) -> Result<DeviceSearch, PartError> {
    let query = query.trim();
    if query.is_empty() {
        return Err(PartError::EmptyQuery);
    }
    let page = page.max(1);
    let page_size = page_size.clamp(1, 50);
    let body = json!({ "wd": query, "page": page, "pageSize": page_size }).to_string();
    let what = format!("the LCEDA device search for {query:?}");
    let key = cache_key("devices", query, page, page_size, &body);
    let (mut result, fetched) = fetcher.fetch(
        &key,
        &what,
        Freshness::Day,
        || Ok(Request::PostJson(DEVICE_SEARCH_URL, &body)),
        |bytes| {
            let parsed = parse_result(bytes, &what)?;
            let items = list_rows(&parsed).iter().map(device_row).collect();
            Ok(DeviceSearch { total: total_of(&parsed), page, page_size, stale: false, items })
        },
    )?;
    result.stale = fetched.stale_since.is_some();
    Ok(result)
}

fn footprint_row(item: &Value) -> FootprintRow {
    let title = {
        let display = field_text(item.get("display_title"));
        if display.is_empty() { field_text(item.get("title")) } else { display }
    };
    FootprintRow { uuid: field_text(item.get("uuid")), title, description: field_text(item.get("description")) }
}

pub fn search_footprints(fetcher: &Fetcher, query: &str, page: u64, page_size: u64) -> Result<FootprintSearch, PartError> {
    let query = query.trim();
    if query.is_empty() {
        return Err(PartError::EmptyQuery);
    }
    let page = page.max(1);
    let page_size = page_size.clamp(1, 50);
    let body = json!({ "wd": query, "page": page, "pageSize": page_size, "docType": [4] }).to_string();
    let what = format!("the LCEDA footprint search for {query:?}");
    let key = cache_key("footprints", query, page, page_size, &body);
    let (mut result, fetched) = fetcher.fetch(
        &key,
        &what,
        Freshness::Day,
        || Ok(Request::PostJson(COMPONENT_SEARCH_URL, &body)),
        |bytes| {
            let parsed = parse_result(bytes, &what)?;
            let items = list_rows(&parsed).iter().map(footprint_row).collect();
            Ok(FootprintSearch { total: total_of(&parsed), page, page_size, stale: false, items })
        },
    )?;
    result.stale = fetched.stale_since.is_some();
    Ok(result)
}

fn parse_tags(value: &str) -> Vec<String> {
    serde_json::from_str::<Vec<String>>(value).unwrap_or_else(|_| {
        let text = value.trim();
        if text.is_empty() { Vec::new() } else { vec![text.to_string()] }
    })
}

fn block_row(item: &Value) -> BlockRow {
    let name = {
        let field = field_text(item.get("name"));
        if field.is_empty() { field_text(item.get("title")) } else { field }
    };
    let description = {
        let content = field_text(item.get("content"));
        if content.is_empty() { field_text(item.get("description")) } else { content }
    };
    BlockRow {
        uuid: field_text(item.get("uuid")),
        name,
        description,
        library_uuid: field_text(item.get("path")),
        tags: parse_tags(&field_text(item.get("custom_tags"))),
    }
}

pub fn search_blocks(fetcher: &Fetcher, query: &str, page: u64, page_size: u64) -> Result<BlockSearch, PartError> {
    let query = query.trim();
    let page = page.max(1);
    let page_size = page_size.clamp(1, 50);
    let body = json!({
        "uid": SYSTEM_LIBRARY_UUID,
        "wd": query,
        "page": page,
        "pageSize": page_size,
        "path": SYSTEM_LIBRARY_UUID,
        "needStr": false,
        "returnListStyle": "classifyarr",
        "docType": [17],
        "isProject": false,
    })
    .to_string();
    let what = format!("the LCEDA block search for {query:?}");
    let key = cache_key("blocks", query, page, page_size, &body);
    let (mut result, fetched) = fetcher.fetch(
        &key,
        &what,
        Freshness::Day,
        || Ok(Request::PostJson(COMPONENT_SEARCH_URL, &body)),
        |bytes| {
            let parsed = parse_result(bytes, &what)?;
            let items = list_rows(&parsed).iter().map(block_row).collect();
            Ok(BlockSearch { total: total_of(&parsed), page, page_size, stale: false, items })
        },
    )?;
    result.stale = fetched.stale_since.is_some();
    Ok(result)
}

struct DocSource {
    inline: Option<String>,
    url: String,
    key: String,
    iv: String,
}

fn doc_source(info: &Value, what: &str) -> Result<DocSource, PartError> {
    let get = |name: &str| info.get(name).and_then(Value::as_str).unwrap_or("").trim().to_string();
    let inline = get("dataStr");
    if inline.starts_with('[') {
        return Ok(DocSource { inline: Some(inline), url: String::new(), key: String::new(), iv: String::new() });
    }
    let id = get("dataStrId");
    let key = get("key");
    let iv = get("iv");
    if id.is_empty() || key.is_empty() || iv.is_empty() {
        return Err(PartError::BadResponse { what: what.to_string(), message: "the document has neither plain text nor an encrypted source".to_string() });
    }
    let url = if id.starts_with("http://") || id.starts_with("https://") {
        if !allowed_source(&id) {
            return Err(PartError::BadResponse { what: what.to_string(), message: format!("the document address {id:?} is not an LCEDA host over https") });
        }
        id
    } else if id.len() > 8 && id.is_ascii() {
        format!("{DATASTR_ROOT}/{}/{}/{}/{}/{}", &id[0..2], &id[2..4], &id[4..6], &id[6..8], &id[8..])
    } else {
        return Err(PartError::BadResponse { what: what.to_string(), message: format!("the document id {id:?} is not a usable path") });
    };
    Ok(DocSource { inline: None, url, key, iv })
}

fn looks_like_path_part(text: &str) -> bool {
    !text.is_empty() && text.len() <= 64 && text.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

fn allowed_source(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else { return false };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = authority.split(':').next().unwrap_or("").to_ascii_lowercase();
    ["lceda.cn", "easyeda.com"].iter().any(|allowed| host == *allowed || host.ends_with(&format!(".{allowed}")))
}

fn hex_bytes(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) || !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    (0..text.len()).step_by(2).map(|at| u8::from_str_radix(&text[at..at + 2], 16).ok()).collect()
}

const MAX_DOC_BYTES: u64 = 64 * 1024 * 1024;

fn decrypt_doc(bytes: &[u8], key_hex: &str, iv_hex: &str, what: &str) -> Result<String, PartError> {
    let bad = |message: String| PartError::BadResponse { what: what.to_string(), message };
    let key = hex_bytes(key_hex).ok_or_else(|| bad("the document key is not hexadecimal".to_string()))?;
    let iv = hex_bytes(iv_hex).ok_or_else(|| bad("the document IV is not hexadecimal".to_string()))?;
    if key.len() != 32 || iv.len() != 12 {
        return Err(bad(format!("unexpected key or IV length ({} and {})", key.len(), iv.len())));
    }
    let cipher = Aes256Gcm::new_from_slice(&key).map_err(|_| bad("the document key is not 32 bytes".to_string()))?;
    let plain = cipher.decrypt(Nonce::from_slice(&iv), bytes).map_err(|_| bad("the document did not decrypt".to_string()))?;
    let mut out = Vec::new();
    flate2::read::GzDecoder::new(&plain[..]).take(MAX_DOC_BYTES + 1).read_to_end(&mut out).map_err(|error| bad(format!("the document did not decompress: {error}")))?;
    if out.len() as u64 > MAX_DOC_BYTES {
        return Err(bad("the document decompresses past the size limit".to_string()));
    }
    String::from_utf8(out).map_err(|error| bad(error.to_string()))
}

fn fetch_doc_text(fetcher: &Fetcher, info: Option<&Value>, what: &str) -> Result<String, PartError> {
    let info = info.filter(|value| value.is_object()).ok_or_else(|| PartError::NotFound(format!("{what} is missing from the LCEDA answer")))?;
    let source = doc_source(info, what)?;
    if let Some(text) = source.inline {
        return Ok(text);
    }
    let tail = source.url.rsplit('/').next().unwrap_or("doc").to_string();
    let key = format!("lceda/doc-{}", file_safe_name(&tail, "doc"));
    let (text, _) = fetcher.fetch(
        &key,
        what,
        Freshness::Forever,
        || Ok(Request::Get(source.url.clone())),
        |bytes| decrypt_doc(bytes, &source.key, &source.iv, what),
    )?;
    Ok(text)
}

fn json_lines(text: &str) -> Result<Vec<Value>, PartError> {
    text.replace("\r\n", "\n").replace('\r', "\n").split('\n').filter(|line| !line.trim().is_empty()).map(|line| {
        serde_json::from_str::<Value>(line).map_err(|error| PartError::BadResponse { what: "an LCEDA document".to_string(), message: error.to_string() })
    }).collect()
}

fn fetch_lines(fetcher: &Fetcher, info: Option<&Value>, what: &str) -> Result<Vec<Value>, PartError> {
    let text = fetch_doc_text(fetcher, info, what)?;
    json_lines(&text)
}

fn find_device(fetcher: &Fetcher, id: &str) -> Result<DeviceRow, PartError> {
    let id = id.trim();
    if id.is_empty() {
        return Err(PartError::EmptyQuery);
    }
    let search = search_devices(fetcher, id, 1, 10)?;
    let exact = |row: &DeviceRow| row.uuid.eq_ignore_ascii_case(id) || row.number.eq_ignore_ascii_case(id) || row.mpn.eq_ignore_ascii_case(id) || row.title.eq_ignore_ascii_case(id);
    let first = search.items.first().cloned();
    search.items.into_iter().find(exact).ok_or_else(|| {
        let clue = first.map(|row| format!("; the closest is {:?} ({})", row.title, row.number)).unwrap_or_default();
        PartError::NotFound(format!("LCEDA has no device that matches {id:?}{clue}"))
    })
}

fn fetch_component_document(fetcher: &Fetcher, uuid: &str, what: &str) -> Result<Value, PartError> {
    if !looks_like_path_part(uuid) {
        return Err(PartError::BadResponse { what: what.to_string(), message: format!("the LCEDA id {uuid:?} is not a usable path") });
    }
    let url = format!("{BASE}/api/v5/components/{uuid}");
    let key = format!("lceda/component-{}.json", file_safe_name(uuid, "component"));
    let (detail, _) = fetcher.fetch(&key, what, Freshness::Day, || Ok(Request::Get(url.clone())), |bytes| parse_result(bytes, what))?;
    Ok(detail)
}

fn fetch_footprint_detail(fetcher: &Fetcher, uuid: &str, title: &str) -> Result<Value, PartError> {
    let detail = fetch_component_document(fetcher, uuid, &format!("the LCEDA footprint {title}"))?;
    if !detail.is_object() {
        return Err(PartError::NotFound(format!("LCEDA has no footprint document for {uuid:?}")));
    }
    Ok(detail)
}

fn looks_like_uuid(text: &str) -> bool {
    text.len() == 32 && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn find_footprint(fetcher: &Fetcher, id: &str) -> Result<Value, PartError> {
    let id = id.trim();
    if id.is_empty() {
        return Err(PartError::EmptyQuery);
    }
    if looks_like_uuid(id) {
        return fetch_footprint_detail(fetcher, id, id);
    }
    let search = search_footprints(fetcher, id, 1, 10)?;
    let row = search.items.iter().find(|row| row.uuid.eq_ignore_ascii_case(id) || row.title.eq_ignore_ascii_case(id)).cloned().ok_or_else(|| {
        let clue = search.items.first().map(|row| format!("; the closest is {:?}", row.title)).unwrap_or_default();
        PartError::NotFound(format!("LCEDA has no footprint that matches {id:?}{clue}"))
    })?;
    fetch_footprint_detail(fetcher, &row.uuid, &row.title)
}

#[derive(Debug, Clone)]
pub struct ModelRef {
    uri: String,
    title: String,
    transform: String,
}

fn model_ref(info: &Value) -> Option<ModelRef> {
    let model = info.get("model_3d")?.as_object()?;
    let uri = field_text(model.get("uri"));
    if uri.is_empty() {
        return None;
    }
    Some(ModelRef { uri, title: field_text(model.get("title")), transform: field_text(model.get("transform")) })
}

struct CompactMaterial {
    name: String,
    diffuse: [f64; 3],
    specular: [f64; 3],
}

type CompactFaces = Vec<(String, Vec<usize>)>;

fn compact_color(text: &str, what: &str) -> Result<[f64; 3], PartError> {
    let values: Vec<f64> = text.split_whitespace().filter_map(|value| value.parse::<f64>().ok()).collect();
    if values.len() != 3 || values.iter().any(|value| !value.is_finite()) {
        return Err(PartError::BadResponse { what: what.to_string(), message: format!("a material colour is not three numbers: {text:?}") });
    }
    Ok(values.iter().map(|value| value.clamp(0.0, 1.0)).collect::<Vec<_>>().try_into().expect("three values"))
}

fn parse_compact_model(text: &str, what: &str) -> Result<(Vec<[f64; 3]>, Vec<CompactMaterial>, CompactFaces), PartError> {
    let bad = |message: String| PartError::BadResponse { what: what.to_string(), message };
    let mut vertices: Vec<[f64; 3]> = Vec::new();
    let mut materials: Vec<CompactMaterial> = Vec::new();
    let mut faces: CompactFaces = Vec::new();
    let mut current = String::new();
    let mut open: Option<CompactMaterial> = None;
    for (number, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        let key = line.split_whitespace().next().unwrap_or_default();
        let rest = line[key.len()..].trim();
        match key {
            "v" => {
                let values: Vec<f64> = rest.split_whitespace().filter_map(|value| value.parse::<f64>().ok()).collect();
                if values.len() != 3 || values.iter().any(|value| !value.is_finite()) {
                    return Err(bad(format!("vertex {} is not three numbers", number + 1)));
                }
                vertices.push([values[0], values[1], values[2]]);
            }
            "newmtl" => open = Some(CompactMaterial { name: rest.to_string(), diffuse: [0.8; 3], specular: [0.0; 3] }),
            "Kd" => {
                if let Some(material) = open.as_mut() {
                    material.diffuse = compact_color(rest, what)?;
                }
            }
            "Ks" => {
                if let Some(material) = open.as_mut() {
                    material.specular = compact_color(rest, what)?;
                }
            }
            "endmtl" => {
                if let Some(material) = open.take() {
                    materials.push(material);
                }
            }
            "usemtl" => current = rest.to_string(),
            "f" => {
                let mut face = Vec::new();
                for token in rest.split_whitespace() {
                    let head = token.split('/').next().unwrap_or("");
                    let index = head.parse::<i64>().map_err(|_| bad(format!("face {} has a bad corner {token:?}", number + 1)))?;
                    let resolved = if index < 0 { vertices.len() as i64 + index } else { index - 1 };
                    if resolved < 0 || resolved as usize >= vertices.len() {
                        return Err(bad(format!("face {} points past the {} vertices", number + 1, vertices.len())));
                    }
                    face.push(resolved as usize);
                }
                if face.len() < 3 {
                    return Err(bad(format!("face {} has fewer than three corners", number + 1)));
                }
                faces.push((current.clone(), face));
            }
            _ => {}
        }
    }
    if vertices.is_empty() || faces.is_empty() {
        return Err(bad("the file holds no triangles".to_string()));
    }
    Ok((vertices, materials, faces))
}

fn format_compact_number(value: f64) -> String {
    let rounded = (value * 1e6).round() / 1e6;
    if rounded == 0.0 { "0".to_string() } else { format!("{rounded}") }
}

pub(crate) fn compact_to_vrml(text: &str, what: &str) -> Result<String, PartError> {
    let (vertices, materials, faces) = parse_compact_model(text, what)?;
    let mut order: Vec<String> = Vec::new();
    for (name, _) in &faces {
        if !order.contains(name) {
            order.push(name.clone());
        }
    }
    let mut out = String::from("#VRML V2.0 utf8\n");
    for name in order {
        let (diffuse, specular) = materials.iter().find(|material| material.name == name).map_or(([0.8; 3], [0.0; 3]), |material| (material.diffuse, material.specular));
        let mut remap: HashMap<usize, usize> = HashMap::new();
        let mut points: Vec<[f64; 3]> = Vec::new();
        let mut indices: Vec<i64> = Vec::new();
        for (_, face) in faces.iter().filter(|(material, _)| material == &name) {
            for &vertex in face {
                let mapped = match remap.get(&vertex) {
                    Some(&at) => at,
                    None => {
                        let at = points.len();
                        points.push(vertices[vertex]);
                        remap.insert(vertex, at);
                        at
                    }
                };
                indices.push(mapped as i64);
            }
            indices.push(-1);
        }
        out.push_str("Shape {\n  appearance Appearance {\n    material Material {\n");
        out.push_str(&format!("      ambientIntensity 0.2\n      diffuseColor {} {} {}\n      specularColor {} {} {}\n      shininess 0.2\n      transparency 0\n", format_compact_number(diffuse[0]), format_compact_number(diffuse[1]), format_compact_number(diffuse[2]), format_compact_number(specular[0]), format_compact_number(specular[1]), format_compact_number(specular[2])));
        out.push_str("    }\n  }\n  geometry IndexedFaceSet {\n    ccw TRUE\n    coord Coordinate {\n      point [\n");
        for point in &points {
            out.push_str(&format!("        {} {} {},\n", format_compact_number(point[0] / 2.54), format_compact_number(point[1] / 2.54), format_compact_number(point[2] / 2.54)));
        }
        out.push_str("      ]\n    }\n    coordIndex [\n");
        for chunk in indices.chunks(24) {
            let line: Vec<String> = chunk.iter().map(|index| index.to_string()).collect();
            out.push_str(&format!("      {},\n", line.join(", ")));
        }
        out.push_str("    ]\n  }\n}\n");
    }
    Ok(out)
}

fn fetch_model_vrml(fetcher: &Fetcher, reference: &ModelRef) -> Result<String, PartError> {
    let title = if reference.title.is_empty() { reference.uri.as_str() } else { reference.title.as_str() };
    let what = format!("the LCEDA 3D model {title}");
    let detail = fetch_component_document(fetcher, &reference.uri, &what)?;
    let inline = detail.get("dataStr").and_then(Value::as_str).map(str::trim).unwrap_or("");
    let text = if inline.starts_with('{') { inline.to_string() } else { fetch_doc_text(fetcher, Some(&detail), &what)? };
    let descriptor: Value = serde_json::from_str(&text).map_err(|error| PartError::BadResponse { what: what.clone(), message: error.to_string() })?;
    let id = field_text(descriptor.get("model"));
    let kind = field_text(descriptor.get("type"));
    if id.is_empty() {
        return Err(PartError::BadResponse { what: what.clone(), message: "the 3D model document names no file".to_string() });
    }
    if !id.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err(PartError::BadResponse { what: what.clone(), message: format!("{id:?} is not a model id") });
    }
    if !kind.is_empty() && kind != "wrl" {
        return Err(PartError::BadResponse { what: what.clone(), message: format!("the 3D model is a {kind} file; only wrl models are downloaded") });
    }
    let key = format!("lceda/model-{id}.txt");
    let url = format!("{MODEL_ROOT}/{id}");
    let (vrml, _) = fetcher.fetch(&key, &what, Freshness::Forever, || Ok(Request::Get(url.clone())), |bytes| {
        let text = std::str::from_utf8(bytes).map_err(|error| PartError::BadResponse { what: what.clone(), message: error.to_string() })?;
        compact_to_vrml(text, &what)
    })?;
    Ok(vrml)
}

fn model_placement(transform: &str) -> ([f64; 3], [f64; 3]) {
    let parts = wx_split(transform, ',');
    let value = |index: usize| parts.get(index).and_then(|text| to_c_double(text));
    let (Some(turn), Some(tilt_x), Some(tilt_y)) = (value(3), value(4), value(5)) else {
        return ([0.0; 3], [0.0; 3]);
    };
    let offset = [0usize, 1, 2].map(|index| value(6 + index).map_or(0.0, |raw| scale_size(raw) / 1_000_000.0));
    (offset, [-tilt_x, -tilt_y, -turn])
}

type FetchedModel = Result<(ModelRef, String), String>;

fn fetch_model(info: &Value, fetcher: &Fetcher) -> FetchedModel {
    let reference = model_ref(info).ok_or_else(|| "the part has no 3D model in the LCEDA library".to_string())?;
    let vrml = fetch_model_vrml(fetcher, &reference).map_err(|error| format!("no 3D model: {error}"))?;
    Ok((reference, vrml))
}

fn attach_model(library: &PartLibrary, footprint: &mut Footprint, fetched: &FetchedModel, writes: &mut Vec<FileWrite>, notes: &mut Vec<String>) {
    let (reference, vrml) = match fetched {
        Ok((reference, vrml)) => (reference, vrml),
        Err(note) => {
            notes.push(note.clone());
            return;
        }
    };
    let title = if reference.title.is_empty() { reference.uri.clone() } else { reference.title.clone() };
    match library.model_file_as(&title, "wrl", vrml.as_bytes()) {
        Ok((file, write)) => {
            writes.extend(write);
            let (offset, rotation) = model_placement(&reference.transform);
            footprint.models.push(Model3d { filename: PartLibrary::model_uri(&file), offset, scale: [1.0; 3], rotation, opacity: 1.0, show: true });
        }
        Err(error) => notes.push(format!("no 3D model: {error}")),
    }
}

fn add_hidden_field(symbol: &mut LibSymbol, name: &str, value: &str) {
    let value = value.trim();
    if value.is_empty() {
        return;
    }
    let ordinal = symbol.next_field_ordinal();
    let mut field = Field::new(FieldId::User, name, ordinal);
    field.set_text(value);
    field.text.visible = false;
    symbol.fields.push(field);
}

fn finish_symbol(symbol: &mut LibSymbol, name: &str, row: &DeviceRow, footprint_name: &str, attributes: &BTreeMap<String, String>) {
    symbol.name = name.to_string();
    symbol.lib_id = sch_lib_id(&to_kicad_lib_id(LIBRARY_NICKNAME, name));
    let value = if row.mpn.is_empty() { row.title.clone() } else { row.mpn.clone() };
    field_of(symbol, FieldId::Value).set_text(&value);
    field_of(symbol, FieldId::Footprint).set_text(&format!("{LIBRARY_NICKNAME}:{footprint_name}"));
    field_of(symbol, FieldId::Datasheet).set_text(&row.datasheet);
    field_of(symbol, FieldId::Description).set_text(&replace_celsius(&row.description));
    symbol.keywords = format!("{} {} {}", row.number, row.mpn, row.package).split_whitespace().collect::<Vec<_>>().join(" ");
    symbol.fp_filters = vec![footprint_name.to_string()];
    add_hidden_field(symbol, "LCSC", &row.number);
    add_hidden_field(symbol, "MPN", &row.mpn);
    add_hidden_field(symbol, "Manufacturer", &row.manufacturer);
    add_hidden_field(symbol, "Package", &row.package);
    add_hidden_field(symbol, "Source", SOURCE);
    for (key, value) in attributes {
        if matches!(key.as_str(), "Supplier Part" | "Manufacturer Part" | "Manufacturer" | "Supplier Footprint" | "Datasheet" | "Description" | "Symbol" | "Footprint" | "Designator" | "Add into BOM" | "Convert to PCB") {
            continue;
        }
        add_hidden_field(symbol, key, value);
    }
}

fn build_device_symbol(fetcher: &Fetcher, row: &DeviceRow) -> Result<(LibSymbol, BTreeMap<String, String>), PartError> {
    let attributes_value = row.raw.get("attributes").cloned().unwrap_or(Value::Null);
    let attributes = attributes_value.as_object().map(any_map_to_string_map).unwrap_or_default();
    let lines = fetch_lines(fetcher, row.raw.get("symbol_info"), &format!("the symbol of {}", row.number))?;
    let parsed = SchParser::default().parse_symbol(&lines, &attributes).map_err(|error| PartError::BadResponse { what: format!("the symbol of {}", row.number), message: error.to_string() })?;
    Ok((parsed.lib_symbol, attributes))
}

fn build_footprint_from_info(fetcher: &Fetcher, info: &Value, what: &str) -> Result<(crate::pcb::footprint::Footprint, String), PartError> {
    let lines = fetch_lines(fetcher, Some(info), what)?;
    let uuid = field_text(info.get("uuid"));
    let title = {
        let display = field_text(info.get("display_title"));
        if display.is_empty() { field_text(info.get("title")) } else { display }
    };
    let title = if title.is_empty() { uuid.clone() } else { title };
    let mut footprint = parse_footprint(&json!({}), &uuid, &lines).map_err(|error| PartError::BadResponse { what: what.to_string(), message: error.to_string() })?;
    let reference = reference_field(&mut footprint);
    if reference.text.base.text.contains('?') || reference.text.base.text.is_empty() {
        reference.text.base.text = "REF**".to_string();
    }
    Ok((footprint, title))
}

pub struct DevicePreview {
    pub symbol: LibSymbol,
    pub footprint: Footprint,
    pub model: Option<ModelRef>,
    pub photo: Option<String>,
}

pub fn preview_device(fetcher: &Fetcher, id: &str) -> Result<DevicePreview, PartError> {
    let row = find_device(fetcher, id)?;
    let (mut symbol, _attributes) = build_device_symbol(fetcher, &row)?;
    symbol.name = if row.mpn.is_empty() { row.title.clone() } else { row.mpn.clone() };
    let footprint_info = row.raw.get("footprint_info").cloned().unwrap_or(Value::Null);
    let (footprint, _title) = build_footprint_from_info(fetcher, &footprint_info, &format!("the footprint of {}", row.number))?;
    let model = model_ref(&footprint_info);
    let photo = row.raw.get("images").and_then(Value::as_array).and_then(|list| list.iter().filter_map(Value::as_str).find(|url| !url.trim().is_empty())).map(str::to_string);
    Ok(DevicePreview { symbol, footprint, model, photo })
}

pub fn preview_model(fetcher: &Fetcher, reference: &ModelRef) -> Result<Model3d, PartError> {
    let vrml = fetch_model_vrml(fetcher, reference)?;
    let title = if reference.title.is_empty() { reference.uri.as_str() } else { reference.title.as_str() };
    let dir = fetcher.cache.join("lceda").join("preview");
    let stamp = sha256_hex(reference.uri.as_bytes());
    let path = dir.join(format!("{}-{}.wrl", file_safe_name(title, "model"), &stamp[..8]));
    std::fs::create_dir_all(&dir)
        .and_then(|()| crate::atomic_file::write(&path, vrml.as_bytes()))
        .map_err(|error| PartError::Library { path: path.clone(), message: error.to_string() })?;
    let (offset, rotation) = model_placement(&reference.transform);
    Ok(Model3d { filename: path.to_string_lossy().into_owned(), offset, scale: [1.0; 3], rotation, opacity: 1.0, show: true })
}

pub struct FetchedDevice {
    row: DeviceRow,
    symbol: LibSymbol,
    attributes: BTreeMap<String, String>,
    footprint: Footprint,
    fp_title: String,
    model: FetchedModel,
}

pub fn fetch_device(fetcher: &Fetcher, id: &str) -> Result<FetchedDevice, PartError> {
    let row = find_device(fetcher, id)?;
    let (symbol, attributes) = build_device_symbol(fetcher, &row)?;
    let footprint_info = row.raw.get("footprint_info").cloned().unwrap_or(Value::Null);
    let (footprint, fp_title) = build_footprint_from_info(fetcher, &footprint_info, &format!("the footprint of {}", row.number))?;
    let model = fetch_model(&footprint_info, fetcher);
    Ok(FetchedDevice { row, symbol, attributes, footprint, fp_title, model })
}

pub fn plan_device_import(library: &PartLibrary, fetcher: &Fetcher, id: &str, replace: bool) -> Result<Imported, PartError> {
    library.check_tables()?;
    plan_fetched_device(library, fetch_device(fetcher, id)?, replace)
}

pub fn plan_fetched_device(library: &PartLibrary, fetched: FetchedDevice, replace: bool) -> Result<Imported, PartError> {
    library.check_tables()?;
    let FetchedDevice { row, mut symbol, attributes, mut footprint, fp_title, model } = fetched;
    let fp_wanted = file_safe_name(&fp_title, &row.number);
    footprint.fpid = LibId { library: String::new(), item: fp_wanted.clone() };
    footprint.lib_description = replace_celsius(&row.description);
    let (footprint_name, footprint_written) = library.free_footprint_name(&footprint, &row.number, &row.number, replace);
    if let Some(value) = footprint.fields.iter_mut().find(|field| field.id == PcbFieldId::Value) {
        value.text.base.text = footprint_name.clone();
    }
    let sym_source = if row.mpn.is_empty() { &row.title } else { &row.mpn };
    let sym_wanted = file_safe_name(sym_source, &row.number);
    finish_symbol(&mut symbol, &sym_wanted, &row, &footprint_name, &attributes);
    let (symbol_name, existing) = library.free_symbol_name(&symbol)?;
    symbol.name = symbol_name.clone();
    symbol.lib_id.item_name = symbol_name.clone();
    let already_present = existing.is_some();
    let mut writes = Vec::new();
    let mut notes = Vec::new();
    let kept_footprint = match footprint_written {
        Written::Kept => library.footprint(&footprint_name),
        _ => None,
    };
    if kept_footprint.is_none() {
        attach_model(library, &mut footprint, &model, &mut writes, &mut notes);
        writes.push(library.footprint_write(&footprint, &footprint_name)?);
    }
    let downloaded_id = format!("{LIBRARY_NICKNAME}:{footprint_name}");
    let saved_symbol = match existing {
        Some(existing) if !replace => existing,
        _ => {
            writes.push(library.symbol_write(symbol.clone())?);
            symbol
        }
    };
    let footprint_id = saved_symbol.field(FieldId::Footprint).map(|field| field.text.text.clone()).unwrap_or_default();
    let linked = if footprint_id == downloaded_id {
        Some(kept_footprint.unwrap_or(footprint))
    } else {
        notes.push(format!("the symbol keeps its footprint link {footprint_id:?}, not {downloaded_id}"));
        footprint_id.strip_prefix(&format!("{LIBRARY_NICKNAME}:")).and_then(|name| library.footprint(name))
    };
    writes.extend(library.table_writes()?);
    let verification = verify(Some(&saved_symbol), linked.as_ref());
    if already_present && !replace {
        notes.push("the symbol is already in the library and is kept; set replace to draw it again".to_string());
    }
    let report = ImportReport {
        number: row.number.clone(),
        mpn: row.mpn.clone(),
        manufacturer: row.manufacturer.clone(),
        package: row.package.clone(),
        description: replace_celsius(&row.description),
        datasheet: row.datasheet.clone(),
        supply: None,
        data_is_old: false,
        symbol_id: format!("{LIBRARY_NICKNAME}:{symbol_name}"),
        footprint_id,
        already_present,
        units: saved_symbol.unit_count,
        model: linked.as_ref().and_then(|footprint| footprint.models.first()).map(|model| model.filename.clone()),
        verification,
        notes,
        written: writes.iter().map(|write| write.path.clone()).collect(),
    };
    Ok(Imported { report, writes })
}

pub fn plan_footprint_import(library: &PartLibrary, fetcher: &Fetcher, id: &str, replace: bool) -> Result<Imported, PartError> {
    library.check_tables()?;
    let detail = find_footprint(fetcher, id)?;
    let title = {
        let display = field_text(detail.get("display_title"));
        if display.is_empty() { field_text(detail.get("title")) } else { display }
    };
    let (mut footprint, _) = build_footprint_from_info(fetcher, &detail, &format!("the LCEDA footprint {title}"))?;
    let wanted = file_safe_name(&title, "footprint");
    footprint.fpid = LibId { library: String::new(), item: wanted.clone() };
    footprint.lib_description = replace_celsius(&field_text(detail.get("description")));
    let (footprint_name, footprint_written) = library.free_footprint_name(&footprint, &title, &title, replace);
    if let Some(value) = footprint.fields.iter_mut().find(|field| field.id == PcbFieldId::Value) {
        value.text.base.text = footprint_name.clone();
    }
    let mut writes = Vec::new();
    let mut notes = Vec::new();
    let kept_footprint = match footprint_written {
        Written::Kept => library.footprint(&footprint_name),
        _ => None,
    };
    let already_present = kept_footprint.is_some();
    let footprint = match kept_footprint {
        Some(kept) => {
            notes.push("the footprint is already in the library and is kept; set replace to draw it again".to_string());
            kept
        }
        None => {
            attach_model(library, &mut footprint, &fetch_model(&detail, fetcher), &mut writes, &mut notes);
            writes.push(library.footprint_write(&footprint, &footprint_name)?);
            footprint
        }
    };
    writes.extend(library.table_writes()?);
    let verification = verify(None, Some(&footprint));
    let report = ImportReport {
        number: field_text(detail.get("uuid")),
        mpn: String::new(),
        manufacturer: String::new(),
        package: String::new(),
        description: replace_celsius(&field_text(detail.get("description"))),
        datasheet: String::new(),
        supply: None,
        data_is_old: false,
        symbol_id: String::new(),
        footprint_id: format!("{LIBRARY_NICKNAME}:{footprint_name}"),
        already_present,
        units: 0,
        model: footprint.models.first().map(|model| model.filename.clone()),
        verification,
        notes,
        written: writes.iter().map(|write| write.path.clone()).collect(),
    };
    Ok(Imported { report, writes })
}
