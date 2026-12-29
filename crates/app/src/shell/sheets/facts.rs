use std::path::PathBuf;

use kelvin_engine::drawing_sheet::PageInfo;
use kelvin_engine::drawing_sheet::TitleBlock;
use kelvin_engine::sch::field::FieldId;
use kelvin_engine::sch::hierarchy::Schematic;
use kelvin_engine::sch::items::LineLayer;
use kelvin_engine::sch::screen::SchItem;

#[derive(Clone)]
pub struct SheetFacts {
    pub file: PathBuf,
    pub page: PageInfo,
    pub title_block: TitleBlock,
    pub symbols: usize,
    pub wires: usize,
    pub buses: usize,
    pub labels: usize,
    pub no_connects: usize,
    pub subsheets: usize,
}

impl SheetFacts {
    pub(super) fn of(schematic: &Schematic, index: usize) -> SheetFacts {
        let loaded = &schematic.screens[schematic.hierarchy[index].screen];
        let count = |counts: fn(&SchItem) -> bool| loaded.screen.items.iter().filter(|item| counts(item)).count();
        SheetFacts {
            file: loaded.file.clone(),
            page: loaded.screen.page.clone(),
            title_block: loaded.screen.title_block.clone(),
            symbols: count(|item| matches!(item, SchItem::Symbol(symbol) if !symbol.fields.iter().any(|field| field.id == FieldId::Reference && field.text.text.starts_with('#')))),
            wires: count(|item| matches!(item, SchItem::Line(line) if line.layer == LineLayer::Wire)),
            buses: count(|item| matches!(item, SchItem::Line(line) if line.layer == LineLayer::Bus)),
            labels: count(|item| matches!(item, SchItem::Label(_))),
            no_connects: count(|item| matches!(item, SchItem::NoConnect(_))),
            subsheets: count(|item| matches!(item, SchItem::Sheet(_))),
        }
    }
}
