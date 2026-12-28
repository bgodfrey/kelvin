use kelvin_engine::parts::lceda_shop::MallRow;
use kelvin_engine::parts::online::{interleave, search_combined};
use kelvin_engine::parts::partreel::{self, PREFIX, ReelRow};
use kelvin_engine::parts::{Fetcher, PartError};

use super::{PAGE_SIZE, PartRow, PreviewPayload, SearchPayload, mall_part_row};

pub(super) fn is_partreel(number: &str) -> bool {
    number.starts_with(PREFIX)
}

pub(super) fn number_label(number: &str) -> &str {
    if is_partreel(number) { "PartReel" } else { number }
}

pub(super) fn part_name(number: &str) -> &str {
    number.strip_prefix(PREFIX).unwrap_or(number)
}

pub(super) fn source_name(number: &str) -> &'static str {
    if is_partreel(number) { "PartReel" } else { "LCEDA" }
}

fn reel_part_row(row: ReelRow) -> PartRow {
    PartRow {
        number: format!("{PREFIX}{}", row.id),
        title: row.name.clone(),
        mpn: row.name,
        package: row.pins.map_or_else(String::new, |pins| format!("{pins} pins")),
        manufacturer: row.manufacturer.unwrap_or_default(),
        library_class: if row.verified { String::new() } else { "Unverified".to_owned() },
        price: None,
        stock: None,
        image: None,
        description: row.family.unwrap_or_default(),
    }
}

pub(super) fn search_reel(fetcher: &Fetcher, query: &str, page: u64) -> Result<SearchPayload, PartError> {
    let found = partreel::search(fetcher, query, page, PAGE_SIZE)?;
    Ok(SearchPayload { total: found.total, pages: None, note: None, rows: found.items.into_iter().map(reel_part_row).collect() })
}

pub(super) fn search_all(fetcher: &Fetcher, query: &str, page: u64) -> Result<SearchPayload, PartError> {
    let per_source = PAGE_SIZE / 2;
    let found = search_combined(fetcher, query, page, per_source)?;
    let pages = found.pages(per_source);
    let note = found
        .mall
        .as_ref()
        .err()
        .map(|error| format!("LCSC could not be searched: {error}."))
        .or_else(|| found.reel.as_ref().err().map(|error| format!("PartReel could not be searched: {error}.")));
    let (mall_total, mall): (u64, Vec<MallRow>) = found.mall.map(|found| (found.total, found.items)).unwrap_or_default();
    let (reel_total, reel): (u64, Vec<ReelRow>) = found.reel.map(|found| (found.total, found.items)).unwrap_or_default();
    let rows = interleave(mall.into_iter().map(mall_part_row).collect(), reel.into_iter().map(reel_part_row).collect());
    Ok(SearchPayload { total: mall_total + reel_total, pages: Some(pages), note, rows })
}

pub(super) fn preview(fetcher: &Fetcher, number: &str) -> Result<PreviewPayload, String> {
    let found = partreel::preview(fetcher, number).map_err(|error| error.to_string())?;
    Ok(PreviewPayload { symbol: Box::new(found.symbol), footprint: Box::new(found.footprint), model: None, photo: None, notes: found.notes })
}
