use serde::Serialize;
use serde_json::Value;

use super::fetch::{Fetcher, Freshness, Request};
use super::{PartError, file_safe_name};
use crate::project::backup::sha256_hex;
use crate::remote_provider::utils::url_encode;

const CATALOG_URL: &str = "https://pro.lceda.cn/api/eda/catalog/tree";
const MALL_SEARCH_URL: &str = "https://pro.lceda.cn/api/eda/product/search";
const MALL_LIST_URL: &str = "https://pro.lceda.cn/api/eda/product/list";

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CatalogNode {
    pub id: i64,
    pub name: String,
    pub children: Vec<CatalogNode>,
}

pub fn catalog_tree(fetcher: &Fetcher) -> Result<Vec<CatalogNode>, PartError> {
    let what = "the LCSC catalog tree";
    let key = "lceda/catalog-tree.json";
    let (tree, _) = fetcher.fetch(key, what, Freshness::Day, || Ok(Request::Get(CATALOG_URL.to_string())), |bytes| parse_catalog(bytes, what))?;
    Ok(tree)
}

fn parse_catalog(bytes: &[u8], what: &str) -> Result<Vec<CatalogNode>, PartError> {
    let root: Value = serde_json::from_slice(bytes).map_err(|error| PartError::BadResponse { what: what.to_string(), message: error.to_string() })?;
    let list = root.get("result").and_then(Value::as_array).ok_or_else(|| PartError::BadResponse { what: what.to_string(), message: "the answer holds no category list".to_string() })?;
    Ok(list.iter().map(catalog_node).collect())
}

fn catalog_node(item: &Value) -> CatalogNode {
    let children = item.get("sonList").and_then(Value::as_array).map(|list| list.iter().map(catalog_node).collect()).unwrap_or_default();
    CatalogNode {
        id: item.get("catalogId").and_then(Value::as_i64).unwrap_or(0),
        name: item.get("catalogName").and_then(Value::as_str).unwrap_or_default().trim().to_string(),
        children,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct MallRow {
    pub number: String,
    pub mpn: String,
    pub name: String,
    pub brand: String,
    pub package: String,
    pub description: String,
    pub library_class: String,
    pub price: Option<f64>,
    pub stock: u64,
    pub image: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MallSearch {
    pub total: u64,
    pub items: Vec<MallRow>,
}

pub fn search_mall(fetcher: &Fetcher, keyword: &str, catalog: Option<&str>, page: u64, page_size: u64) -> Result<MallSearch, PartError> {
    let keyword = keyword.trim();
    let page = page.max(1);
    let page_size = page_size.clamp(1, 50);
    let catalog = catalog.map(str::trim).filter(|value| !value.is_empty());
    if keyword.is_empty() && catalog.is_none() {
        return Err(PartError::EmptyQuery);
    }
    let (base, query) = if keyword.is_empty() {
        (MALL_LIST_URL, format!("catalog={}&currPage={page}&pageSize={page_size}", url_encode(catalog.unwrap_or_default())))
    } else {
        let mut query = format!("keyword={}&currPage={page}&pageSize={page_size}", url_encode(keyword));
        if let Some(catalog) = catalog {
            query.push_str(&format!("&catalog={}", url_encode(catalog)));
        }
        (MALL_SEARCH_URL, query)
    };
    let url = format!("{base}?{query}");
    let what = if keyword.is_empty() { format!("the LCSC mall category {}", catalog.unwrap_or_default()) } else { format!("the LCSC mall search for {keyword:?}") };
    let digest: String = sha256_hex(url.as_bytes()).chars().take(12).collect();
    let slug: String = file_safe_name(&format!("mall-{keyword}-{page}-{page_size}").to_lowercase(), &digest).chars().take(44).collect();
    let key = format!("lceda/{slug}-{digest}.json");
    let (result, _) = fetcher.fetch(&key, &what, Freshness::Day, || Ok(Request::Get(url.clone())), |bytes| parse_mall(bytes, &what))?;
    Ok(result)
}

fn parse_mall(bytes: &[u8], what: &str) -> Result<MallSearch, PartError> {
    let root: Value = serde_json::from_slice(bytes).map_err(|error| PartError::BadResponse { what: what.to_string(), message: error.to_string() })?;
    let ok = root.get("ok").and_then(Value::as_bool).unwrap_or(false) || root.get("code").and_then(Value::as_i64) == Some(200);
    let result = root.get("result").filter(|result| result.is_object());
    let Some(result) = result.filter(|_| ok) else {
        let message = root.get("msg").and_then(Value::as_str).unwrap_or("the API refused the request");
        return Err(PartError::BadResponse { what: what.to_string(), message: message.to_string() });
    };
    let items = result.get("productList").and_then(Value::as_array).into_iter().flatten().filter_map(mall_row).collect();
    Ok(MallSearch { total: result.get("total").and_then(Value::as_u64).unwrap_or(0), items })
}

fn mall_row(item: &Value) -> Option<MallRow> {
    let text = |key: &str| item.get(key).map(|value| match value {
        Value::String(text) => text.trim().to_string(),
        Value::Number(number) => number.to_string(),
        _ => String::new(),
    }).unwrap_or_default();
    let number = text("code");
    if number.is_empty() {
        return None;
    }
    let price = item.get("priceList").and_then(Value::as_array).and_then(|list| list.first()).and_then(|first| first.get("price")).and_then(Value::as_f64);
    let stock = text("stockNumber").parse::<u64>().unwrap_or(0);
    let image = text("image").split("<$>").map(str::trim).find(|url| !url.is_empty()).map(str::to_string);
    let description = {
        let plain = text("desc");
        if plain.is_empty() {
            text("highlightDesc")
        } else {
            plain
        }
    };
    let library_class = match text("JLCPCB Part Class").as_str() {
        "Basic Part" => "Basic".to_string(),
        "Extended Part" => "Extended".to_string(),
        other => other.to_string(),
    };
    Some(MallRow {
        number,
        mpn: text("model"),
        name: text("name"),
        brand: text("brandName"),
        package: text("standard"),
        description,
        library_class,
        price,
        stock,
        image,
    })
}

pub fn fetch_image(fetcher: &Fetcher, url: &str) -> Result<Vec<u8>, PartError> {
    let url = url.trim();
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err(PartError::BadResponse { what: "a product photo".to_string(), message: format!("{url:?} is not a web address") });
    }
    let digest: String = sha256_hex(url.as_bytes()).chars().take(16).collect();
    let key = format!("lceda/image-{digest}.bin");
    let what = format!("the product photo {url}");
    let (bytes, _) = fetcher.fetch(&key, &what, Freshness::Day, || Ok(Request::Get(url.to_string())), |bytes| {
        let jpeg = bytes.starts_with(&[0xFF, 0xD8]);
        let png = bytes.starts_with(&[0x89, b'P', b'N', b'G']);
        if jpeg || png {
            Ok(bytes.to_vec())
        } else {
            Err(PartError::BadResponse { what: what.clone(), message: "the file is not a JPEG or PNG image".to_string() })
        }
    })?;
    Ok(bytes)
}
