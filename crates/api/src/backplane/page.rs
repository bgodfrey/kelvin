// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) common/api/api_handler_editor.cpp (handleGetPageSettings, handleSetPageSettings).

use kelvin_engine::core::{Call, Engine};
use kelvin_engine::pcb::page::{PageInfo, PageSizeType};
use serde_json::json;

use crate::editor::apply_as;
use crate::kiapi::common::types as ct;
use crate::kiapi::common::ApiResponseStatus;
use crate::server::bad_request;
use ct::PageSize;

const NM_PER_MIL: f64 = 25_400.0;
const NM_PER_MM: f64 = 1e6;

const SIZES: [(PageSize, &str); 15] = [
    (PageSize::PsA5, "A5"),
    (PageSize::PsA4, "A4"),
    (PageSize::PsA3, "A3"),
    (PageSize::PsA2, "A2"),
    (PageSize::PsA1, "A1"),
    (PageSize::PsA0, "A0"),
    (PageSize::PsAnsiA, "A"),
    (PageSize::PsAnsiB, "B"),
    (PageSize::PsAnsiC, "C"),
    (PageSize::PsAnsiD, "D"),
    (PageSize::PsAnsiE, "E"),
    (PageSize::PsUsLetter, "USLetter"),
    (PageSize::PsUsLegal, "USLegal"),
    (PageSize::PsUsLedger, "USLedger"),
    (PageSize::PsUser, "User"),
];

fn whole_mils(nm: i64) -> f64 {
    (nm as f64 / NM_PER_MIL).trunc() * NM_PER_MIL / NM_PER_MM
}

fn message(page: &PageInfo, drawing_sheet: String) -> ct::PageSettings {
    let nm = |mils: f64| (mils * NM_PER_MIL).round() as i64;
    ct::PageSettings {
        page_size: SIZES.iter().find(|(_, name)| *name == page.type_name()).map_or(PageSize::PsUnknown, |(size, _)| *size) as i32,
        user_page_size: (page.page_type == PageSizeType::User).then(|| ct::Vector2 { x_nm: nm(page.width_mils), y_nm: nm(page.height_mils) }),
        orientation: if page.portrait { ct::PageOrientation::PoPortrait } else { ct::PageOrientation::PoLandscape } as i32,
        drawing_sheet,
    }
}

pub(crate) fn get(engine: &Engine) -> Result<ct::PageSettings, ApiResponseStatus> {
    let Some((_, board)) = &engine.design().board else {
        return Err(bad_request("this editor does not support page settings"));
    };
    let sheet = engine.project.as_ref().map(|project| project.file.board_drawing_sheet_file()).unwrap_or_default();
    Ok(message(&board.page, sheet))
}

pub(crate) fn set(engine: &mut Engine, client: &str, given: Option<&ct::PageSettings>) -> Result<ct::PageSettings, ApiResponseStatus> {
    let given = given.ok_or_else(|| bad_request("SetPageSettings requires page_settings"))?;
    if given.page_size() == PageSize::PsUnknown {
        return Err(bad_request("SetPageSettings requires page_size"));
    }
    let (_, paper) = SIZES.iter().find(|(size, _)| *size == given.page_size()).ok_or_else(|| bad_request("Kelvin has no page of this size"))?;
    let mut args = json!({ "paper": paper });
    if given.page_size() == PageSize::PsUser {
        let size = given.user_page_size.as_ref().ok_or_else(|| bad_request("custom page size requires user_page_size"))?;
        args["width"] = json!(whole_mils(size.x_nm));
        args["height"] = json!(whole_mils(size.y_nm));
    } else {
        args["portrait"] = json!(given.orientation() == ct::PageOrientation::PoPortrait);
    }
    if given.drawing_sheet != get(engine)?.drawing_sheet {
        args["drawing_sheet"] = json!(given.drawing_sheet);
    }
    let call = Call { command: "board.set_page_settings".to_string(), args };
    apply_as(engine, client, &[call]).map_err(|error| bad_request(error.to_string()))?;
    get(engine)
}
