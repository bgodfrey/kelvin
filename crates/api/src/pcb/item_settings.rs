use kelvin_engine::core::Engine;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::dimension::DimUnits;

use super::PcbHandler;
use crate::kiapi::board::commands as bc;
use crate::kiapi::board::types as bt;
use crate::kiapi::common::ApiResponseStatus;
use crate::server::{bad_request, unhandled};

#[derive(Default)]
pub(super) struct ItemSettings {
    pub(super) text_box: Option<bc::KelvinTextBoxSettings>,
    pub(super) dimension_units: Option<DimUnits>,
}

impl PcbHandler {
    pub(super) fn handle_set_item_settings(&mut self, engine: &Engine, request: &bc::KelvinSetItemSettings) -> Result<(), ApiResponseStatus> {
        Self::validate_item_header_document(engine, request.header.as_ref()).map_err(|_| unhandled())?;
        let id = request.item.as_ref().and_then(|item| Kiid::parse(&item.value)).ok_or_else(|| bad_request("the item has no valid id"))?;
        let settings = self.item_settings.entry(id).or_default();
        if request.text_box.is_some() {
            settings.text_box = request.text_box;
        }
        settings.dimension_units = match request.dimension_units() {
            bt::DimensionUnit::DuInches => Some(DimUnits::Inch),
            bt::DimensionUnit::DuMils => Some(DimUnits::Mils),
            bt::DimensionUnit::DuMillimeters => Some(DimUnits::Mm),
            bt::DimensionUnit::DuUnknown | bt::DimensionUnit::DuAutomatic => settings.dimension_units,
        };
        Ok(())
    }
}
