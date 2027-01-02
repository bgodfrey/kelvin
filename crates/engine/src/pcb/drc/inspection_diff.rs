// Port of KiCad 10.0.8 pcbnew/tools/board_inspection_tool.cpp (DiffFootprint): the Summary page of the board and
// library compare. The Visual page, which draws the two footprints, is not part of the report.

use super::super::expr::item::ItemId;
use crate::font::strings::escape_html;
use super::footprint_diff::footprint_diff;
use super::inspection::{InspectError, Inspector, ReportPage};
use super::library_parity::Lookup;

const MANAGE: &str = "&nbsp;&nbsp;&nbsp<a href='$CONFIG'>Manage Footprint Libraries</a>";

impl Inspector<'_> {
    pub fn diff_footprint(&self, item: ItemId) -> Result<Vec<ReportPage>, InspectError> {
        let ItemId::Footprint(index) = item else { return Err(InspectError::NoReport) };
        let board = self.board.board;
        let footprint = board.footprint(index);
        let lib_name = &footprint.fpid.library;
        let fp_name = &footprint.fpid.item;
        let mut page = ReportPage::new("Summary");
        let lines = &mut page.lines;
        lines.push("<h7>Board vs library diff for:</h7>".to_string());
        lines.push(format!(
            "<ul><li>{}</li><li>Library: {}</li><li>Library item: {}</li></ul>",
            escape_html(&self.item_description(item)),
            escape_html(lib_name),
            escape_html(fp_name)
        ));
        lines.push(String::new());
        match self.libraries.lookup(lib_name) {
            Lookup::NoRow => lines.push(format!("The library is not included in the current configuration.{MANAGE}")),
            Lookup::NotEnabled => lines.push(format!("The library is not enabled in the current configuration.{MANAGE}")),
            found @ (Lookup::Loaded(_) | Lookup::Foreign(_)) => match found.footprint(lib_name, fp_name) {
                None => lines.push(format!("The library no longer contains the item {fp_name}.")),
                Some(library) => {
                    if footprint_diff(board, footprint, &library, self.board.design.max_error, 0, Some(lines)) == Some(false) {
                        lines.push("No relevant differences detected.".to_string());
                    }
                }
            },
        }
        Ok(vec![page])
    }
}
