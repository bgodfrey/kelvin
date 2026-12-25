use std::path::PathBuf;

use crate::pcb::board::BoardVariant;
use crate::pcb::embedded::EmbeddedFiles;
use crate::sch::screen::SchItem;
use crate::sch::variants::SchematicVariants;
use crate::sch::LibSymbol;

use super::super::pcb_commit;
use super::super::pcb_item::BoardItem;
use super::types::{BoardSettings, DocId, DsState, Held, Item, List, Slot};
use super::Design;
use super::ScreenSettings;

impl Design {
    pub(crate) fn swap_drawing_sheet(&mut self, state: DsState) -> DsState {
        let document = self.drawing_sheet_doc.as_mut().expect("the drawing sheet document belongs to a loaded drawing sheet");
        std::mem::replace(&mut document.state, state)
    }

    pub(crate) fn swap(&mut self, doc: DocId, slot: Slot, item: Held) -> Held {
        let index = slot.index;
        match (doc, item) {
            (DocId::Screen(_), Held::Item(Item::Sch(item))) => Held::Item(Item::Sch(std::mem::replace(&mut self.screen_mut(doc).items[index], item))),
            (DocId::Board, item) => {
                if let Some((data, board)) = self.live() {
                    pcb_commit::changing(data, board, slot);
                }
                let board = self.pcb_items_mut();
                let old = match slot.list {
                    List::Footprints => Held::Footprint(std::mem::replace(&mut board.footprints[index], item.into_footprint())),
                    _ => Held::Item(Item::Board(match item.into_board() {
                        BoardItem::Footprint(_) => panic!("a footprint goes into the footprint list"),
                        BoardItem::Drawing(item) => BoardItem::Drawing(std::mem::replace(&mut board.drawings[index], item)),
                        BoardItem::Track(item) => BoardItem::Track(std::mem::replace(&mut board.tracks[index], item)),
                        BoardItem::Zone(item) => BoardItem::Zone(std::mem::replace(&mut board.zones[index], item)),
                        BoardItem::Point(item) => BoardItem::Point(std::mem::replace(&mut board.points[index], item)),
                        BoardItem::Group(item) => BoardItem::Group(std::mem::replace(&mut board.groups[index], item)),
                        BoardItem::Generator(item) => BoardItem::Generator(std::mem::replace(&mut board.generators[index], item)),
                    })),
                };
                self.board_swapped(slot, &old);
                let built = self.live().and_then(|(data, board)| pcb_commit::changed(data, board, slot));
                self.keep_built_pad_boxes(slot, built);
                old
            }
            (DocId::Footprint(index), Held::Item(Item::Board(BoardItem::Footprint(footprint)))) => {
                let held = self.library_footprints[index].footprint.as_mut().expect("a library footprint document holds its footprint");
                Held::Item(Item::Board(BoardItem::Footprint(std::mem::replace(held, footprint))))
            }
            _ => panic!("an item goes into a document of its own format"),
        }
    }

    pub(crate) fn swap_screen_settings(&mut self, index: usize, settings: ScreenSettings) -> ScreenSettings {
        let schematic = self.schematic_mut();
        let screen = &mut schematic.screens[index].screen;
        let old = ScreenSettings {
            page: std::mem::replace(&mut screen.page, settings.page),
            title_block: std::mem::replace(&mut screen.title_block, settings.title_block),
            root_page: std::mem::replace(&mut screen.root_page, settings.root_page),
        };
        schematic.refresh_hierarchy();
        old
    }

    pub(crate) fn swap_screen_file(&mut self, index: usize, file: PathBuf) -> PathBuf {
        let schematic = self.schematic_mut();
        std::mem::replace(&mut schematic.screens[index].file, file)
    }

    pub(crate) fn swap_nets(&mut self, nets: Vec<String>) -> Vec<String> {
        std::mem::replace(&mut self.pcb_mut().nets, nets)
    }

    pub(crate) fn swap_board_settings(&mut self, settings: BoardSettings) -> BoardSettings {
        let board = self.pcb_mut();
        BoardSettings {
            layers: std::mem::replace(&mut board.layers, settings.layers),
            enabled_layers: std::mem::replace(&mut board.enabled_layers, settings.enabled_layers),
            copper_layer_count: std::mem::replace(&mut board.copper_layer_count, settings.copper_layer_count),
            design: std::mem::replace(&mut board.design, settings.design),
            plot: std::mem::replace(&mut board.plot_params, settings.plot),
            title_block: std::mem::replace(&mut board.title_block, settings.title_block),
            page: std::mem::replace(&mut board.page, settings.page),
            properties: std::mem::replace(&mut board.properties, settings.properties),
        }
    }

    pub(crate) fn swap_schematic(&mut self, schematic: Option<Box<crate::sch::Schematic>>) -> Option<Box<crate::sch::Schematic>> {
        self.uuid_index_mut().screens.clear();
        std::mem::replace(&mut self.schematic, schematic.map(|schematic| *schematic)).map(Box::new)
    }

    pub(crate) fn holds_document(&self, doc: DocId) -> bool {
        self.schematic.is_some() || !matches!(doc, DocId::Screen(_))
    }

    pub(crate) fn swap_bus_aliases(&mut self, aliases: Vec<crate::sch::items::BusAlias>) -> Vec<crate::sch::items::BusAlias> {
        std::mem::replace(&mut self.schematic_mut().bus_aliases, aliases)
    }

    pub(crate) fn swap_sch_variants(&mut self, variants: SchematicVariants) -> SchematicVariants {
        let schematic = self.schematic_mut();
        std::mem::replace(&mut schematic.variants, variants)
    }

    pub(crate) fn swap_board_variants(&mut self, (variants, current): (Vec<BoardVariant>, String)) -> (Vec<BoardVariant>, String) {
        let board = self.pcb_mut();
        (std::mem::replace(&mut board.variants, variants), std::mem::replace(&mut board.current_variant, current))
    }

    pub(crate) fn swap_repeat_items(&mut self, items: Vec<(SchItem, Option<LibSymbol>)>) -> Vec<(SchItem, Option<LibSymbol>)> {
        std::mem::replace(&mut self.repeat_items, items)
    }

    pub(crate) fn swap_board_markers(&mut self, markers: Vec<crate::pcb::marker::PcbMarker>) -> Vec<crate::pcb::marker::PcbMarker> {
        std::mem::replace(&mut self.pcb_mut().markers, markers)
    }

    pub(crate) fn swap_board_plan(&mut self, plan: std::sync::Arc<crate::pcb::plan::BoardPlan>) -> std::sync::Arc<crate::pcb::plan::BoardPlan> {
        std::mem::replace(&mut self.pcb_mut().plan, plan)
    }

    pub(crate) fn swap_board_embedded_files(&mut self, (files, embedded_fonts): (EmbeddedFiles, bool)) -> (EmbeddedFiles, bool) {
        let board = self.pcb_mut();
        (std::mem::replace(&mut board.embedded_files, files), std::mem::replace(&mut board.embedded_fonts, embedded_fonts))
    }

    pub(crate) fn swap_schematic_embedded_files(
        &mut self,
        (files, embedded_fonts): (crate::pcb::embedded::EmbeddedFiles, bool),
    ) -> (crate::pcb::embedded::EmbeddedFiles, bool) {
        let schematic = self.schematic_mut();
        (std::mem::replace(&mut schematic.embedded_files, files), std::mem::replace(&mut schematic.embedded_fonts, embedded_fonts))
    }
}
