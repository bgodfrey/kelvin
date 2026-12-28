use kelvin_engine::parts::lceda::DeviceRow;
use kelvin_engine::parts::lceda_shop::MallRow;
use kelvin_engine::parts::{PartData, SearchResult};
use serde_json::Value;

use super::PartRow;

pub(super) fn mall_part_row(row: MallRow) -> PartRow {
    let title = if row.mpn.is_empty() { row.name.clone() } else { row.mpn.clone() };
    let description = if row.description.is_empty() { row.name } else { row.description };
    PartRow {
        number: row.number,
        title,
        mpn: row.mpn,
        package: row.package,
        manufacturer: row.brand,
        library_class: row.library_class,
        price: row.price,
        stock: Some(row.stock),
        image: row.image,
        description,
    }
}

pub(super) fn join_rows(items: Vec<DeviceRow>, lookup: Option<&SearchResult>) -> Vec<PartRow> {
    let find = |number: &str| -> Option<&PartData> { lookup.and_then(|found| found.parts.iter().find(|part| part.number.eq_ignore_ascii_case(number))) };
    items
        .into_iter()
        .map(|device| {
            let supply = find(&device.number);
            let class = device.raw.get("attributes").and_then(|attributes| attributes.get("JLCPCB Part Class")).and_then(Value::as_str).unwrap_or("").trim();
            let library_class = match (supply, class) {
                (Some(part), _) if part.basic => "Basic".to_owned(),
                (Some(_), _) => "Extended".to_owned(),
                (None, "Basic Part") => "Basic".to_owned(),
                (None, "Extended Part") => "Extended".to_owned(),
                _ => String::new(),
            };
            let image = device.raw.get("images").and_then(Value::as_array).and_then(|list| list.iter().filter_map(Value::as_str).find(|url| !url.trim().is_empty())).map(str::to_string);
            PartRow {
                number: device.number,
                title: if device.title.is_empty() { device.mpn.clone() } else { device.title },
                mpn: device.mpn,
                package: device.package,
                manufacturer: device.manufacturer,
                library_class,
                price: supply.and_then(|part| part.price),
                stock: supply.map(|part| part.stock),
                image,
                description: device.description,
            }
        })
        .collect()
}
