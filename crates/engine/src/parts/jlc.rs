use std::time::SystemTime;

use serde::Serialize;
use serde_json::{Value, json};

use super::fetch::{Freshness, Request};
use super::{Fetcher, PartError, PartNumber, file_safe_name};
use crate::project::backup::sha256_hex;
use crate::project::platform::LocalTime;

pub const SEARCH_URL: &str = "https://jlcpcb.com/api/overseas-pcb-order/v1/shoppingCart/smtGood/selectSmtComponentList";
pub const SEARCH_LIMIT: usize = 50;
const NO_DRAWING_BRAND: &str = "JLCPCB Assembly";
const NO_DRAWING_MARK: &str = "[JLCSMT]";

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PartData {
    pub number: String,
    pub mpn: String,
    pub manufacturer: String,
    pub package: String,
    pub category: String,
    pub description: String,
    pub datasheet: String,
    pub stock: u64,
    pub basic: bool,
    pub price: Option<f64>,
    #[serde(skip_serializing)]
    pub prices: Vec<(u64, f64)>,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SearchResult {
    pub total: u64,
    pub exact: bool,
    pub parts: Vec<PartData>,
    pub stale: bool,
}

fn search_request(query: &str) -> (String, String) {
    let body = json!({ "keyword": query, "pageSize": SEARCH_LIMIT, "currentPage": 1 }).to_string();
    let digest: String = sha256_hex(body.as_bytes()).chars().take(12).collect();
    let slug: String = file_safe_name(&query.to_lowercase(), &digest).chars().take(40).collect();
    (format!("search/{slug}-{digest}.json"), body)
}

fn data_key(number: &PartNumber) -> String {
    format!("data/{number}.json")
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Wanted {
    Number(PartNumber),
    Mpn(String),
}

impl Wanted {
    fn pick(&self, parts: Vec<PartData>) -> Option<PartData> {
        match self {
            Wanted::Number(number) => parts.into_iter().find(|part| part.number == number.as_str()),
            Wanted::Mpn(mpn) => parts.into_iter().filter(|part| part.mpn.eq_ignore_ascii_case(mpn)).max_by_key(|part| part.stock),
        }
    }

    pub fn saved(&self, fetcher: &Fetcher) -> Option<(Option<PartData>, SystemTime)> {
        let key = match self {
            Wanted::Number(number) => data_key(number),
            Wanted::Mpn(mpn) => search_request(mpn).0,
        };
        let (bytes, read) = fetcher.cached(&key)?;
        Some((self.pick(parse_search(&bytes, "saved prices").ok()?.parts), read))
    }

    pub fn ask(&self, fetcher: &Fetcher) -> Result<Option<PartData>, PartError> {
        match self {
            Wanted::Number(number) => Ok(part_data(fetcher, number)?.map(|(part, _, _)| part)),
            Wanted::Mpn(mpn) => Ok(self.pick(search(fetcher, mpn, SEARCH_LIMIT)?.parts)),
        }
    }
}

pub fn search(fetcher: &Fetcher, query: &str, limit: usize) -> Result<SearchResult, PartError> {
    let query = query.trim();
    if query.is_empty() {
        return Err(PartError::EmptyQuery);
    }
    let limit = limit.clamp(1, SEARCH_LIMIT);
    let (key, body) = search_request(query);
    let what = format!("the search for {query:?}");
    let (mut result, fetched) = fetcher
        .fetch(&key, &what, Freshness::Day, || Ok(Request::PostJson(SEARCH_URL, &body)), |bytes| parse_search(bytes, &what))
        .map_err(|error| error.recover(&format!("kelvin lib search {query:?} --refresh")))?;
    result.stale = fetched.stale_since.is_some();
    rank(&mut result, query);
    result.parts.truncate(limit);
    Ok(result)
}

fn closeness(part: &PartData, query: &str) -> u8 {
    if part.number.eq_ignore_ascii_case(query) || part.mpn.eq_ignore_ascii_case(query) {
        0
    } else if part.mpn.to_ascii_lowercase().starts_with(&query.to_ascii_lowercase()) {
        1
    } else {
        2
    }
}

pub fn rank(result: &mut SearchResult, query: &str) {
    result.parts.sort_by_key(|part| (closeness(part, query), std::cmp::Reverse(part.stock)));
    result.exact = result.parts.first().is_some_and(|part| closeness(part, query) == 0);
}

pub fn part_data(fetcher: &Fetcher, number: &PartNumber) -> Result<Option<(PartData, bool, String)>, PartError> {
    let body = json!({ "keyword": number.as_str(), "pageSize": 10, "currentPage": 1 }).to_string();
    let key = data_key(number);
    let what = format!("stock and price of {number}");
    let (result, fetched) = fetcher
        .fetch(&key, &what, Freshness::Day, || Ok(Request::PostJson(SEARCH_URL, &body)), |bytes| parse_search(bytes, &what))
        .map_err(|error| error.recover(&format!("kelvin lib import {number} --refresh")))?;
    let read = std::fs::metadata(fetcher.path_of(&key)).and_then(|cached| cached.modified()).unwrap_or_else(|_| SystemTime::now());
    let read = LocalTime::at(read);
    let read = format!("{:04}-{:02}-{:02}", read.year, read.month, read.day);
    Ok(result.parts.into_iter().find(|part| part.number == number.as_str()).map(|part| (part, fetched.stale_since.is_some(), read)))
}

pub fn parse_search(bytes: &[u8], what: &str) -> Result<SearchResult, PartError> {
    let bad = |message: &str| PartError::BadResponse { what: what.to_string(), message: message.to_string() };
    let root: Value = serde_json::from_slice(bytes).map_err(|error| bad(&error.to_string()))?;
    if root["code"].as_i64() != Some(200) {
        return Err(bad(root["message"].as_str().unwrap_or("the reply carries no code 200")));
    }
    let page = &root["data"]["componentPageInfo"];
    let list = page["list"].as_array().ok_or_else(|| bad("the reply has no part list"))?;
    let parts: Vec<PartData> = list.iter().filter_map(part_of).collect();
    let hidden = (list.len() - parts.len()) as u64;
    let total = page["total"].as_u64().unwrap_or(list.len() as u64).saturating_sub(hidden);
    Ok(SearchResult { total, exact: false, parts, stale: false })
}

pub(super) fn stroke_font_text(text: &str) -> String {
    text.replace('\u{2103}', "\u{b0}C")
        .replace('\u{2109}', "\u{b0}F")
        .replace('\u{2126}', "\u{3a9}")
        .replace(['\u{3001}', '\u{ff0c}'], ", ")
        .replace('\u{ff08}', " (")
        .replace('\u{ff09}', ")")
}

fn part_of(entry: &Value) -> Option<PartData> {
    let text = |key: &str| entry[key].as_str().unwrap_or_default().trim().to_string();
    let number = PartNumber::parse(&text("componentCode")).ok()?.as_str().to_string();
    if text("componentBrandEn") == NO_DRAWING_BRAND || text("componentModelEn").starts_with(NO_DRAWING_MARK) {
        return None;
    }
    let mut prices: Vec<(u64, f64)> = entry["componentPrices"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|price| Some((price["startNumber"].as_u64()?, price["productPrice"].as_f64()?)))
        .collect();
    prices.sort_by_key(|(from, _)| *from);
    let datasheet = [text("dataManualUrl"), text("dataManualOfficialLink")].into_iter().find(|url| url.starts_with("http")).unwrap_or_default();
    Some(PartData {
        number,
        mpn: text("componentModelEn"),
        manufacturer: text("componentBrandEn"),
        package: text("componentSpecificationEn"),
        category: text("componentTypeEn"),
        description: stroke_font_text(&text("describe")),
        datasheet,
        stock: entry["stockCount"].as_u64().unwrap_or(0),
        basic: entry["componentLibraryType"].as_str() == Some("base"),
        price: prices.first().map(|(_, usd)| *usd),
        prices,
        url: text("lcscGoodsUrl"),
    })
}
