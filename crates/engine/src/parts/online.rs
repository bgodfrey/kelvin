use serde::Serialize;

use super::PartError;
use super::fetch::Fetcher;
use super::lceda_shop::{self, MallSearch};
use super::partreel::{self, ReelSearch};

pub struct Combined {
    pub mall: Result<MallSearch, PartError>,
    pub reel: Result<ReelSearch, PartError>,
}

impl Combined {
    pub fn pages(&self, per_source: u64) -> u64 {
        let mall = self.mall.as_ref().map_or(0, |found| found.total);
        let reel = self.reel.as_ref().map_or(0, |found| found.total);
        mall.max(reel).div_ceil(per_source.max(1)).max(1)
    }
}

pub fn search_combined(fetcher: &Fetcher, query: &str, page: u64, per_source: u64) -> Result<Combined, PartError> {
    let mall = lceda_shop::search_mall(fetcher, query, None, page, per_source);
    let reel = partreel::search(fetcher, query, page, per_source);
    match (mall, reel) {
        (Err(mall), Err(_)) => Err(mall),
        (mall, reel) => Ok(Combined { mall, reel }),
    }
}

pub fn interleave<T>(first: Vec<T>, second: Vec<T>) -> Vec<T> {
    let mut merged = Vec::with_capacity(first.len() + second.len());
    let (mut first, mut second) = (first.into_iter(), second.into_iter());
    loop {
        let (a, b) = (first.next(), second.next());
        if a.is_none() && b.is_none() {
            return merged;
        }
        merged.extend(a);
        merged.extend(b);
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct OnlineRow {
    pub source: &'static str,
    pub id: String,
    pub name: String,
    pub manufacturer: String,
    pub package: String,
    pub description: String,
    pub stock: Option<u64>,
    pub price: Option<f64>,
    pub import_with: &'static str,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct OnlineSearch {
    pub page: u64,
    pub pages: u64,
    pub lcsc_total: Option<u64>,
    pub partreel_total: Option<u64>,
    pub errors: Vec<String>,
    pub items: Vec<OnlineRow>,
}

pub fn search_online(fetcher: &Fetcher, query: &str, page: u64, limit: u64) -> Result<OnlineSearch, PartError> {
    let per_source = (limit.clamp(2, 50)) / 2;
    let found = search_combined(fetcher, query, page, per_source)?;
    let pages = found.pages(per_source);
    let errors = [found.mall.as_ref().err().map(|error| format!("LCSC: {error}")), found.reel.as_ref().err().map(|error| format!("PartReel: {error}"))];
    let lcsc_total = found.mall.as_ref().ok().map(|found| found.total);
    let partreel_total = found.reel.as_ref().ok().map(|found| found.total);
    let mall = found.mall.map(|found| found.items).unwrap_or_default().into_iter().map(|row| OnlineRow {
        source: "lcsc",
        id: row.number,
        name: if row.mpn.is_empty() { row.name } else { row.mpn },
        manufacturer: row.brand,
        package: row.package,
        description: row.description,
        stock: Some(row.stock),
        price: row.price,
        import_with: "part.import",
    });
    let reel = found.reel.map(|found| found.items).unwrap_or_default().into_iter().map(|row| OnlineRow {
        source: "partreel",
        id: row.id,
        name: row.name,
        manufacturer: row.manufacturer.unwrap_or_default(),
        package: String::new(),
        description: row.family.unwrap_or_default(),
        stock: None,
        price: None,
        import_with: "partreel.import",
    });
    Ok(OnlineSearch { page, pages, lcsc_total, partreel_total, errors: errors.into_iter().flatten().collect(), items: interleave(mall.collect(), reel.collect()) })
}
