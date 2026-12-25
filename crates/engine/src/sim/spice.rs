// Port of KiCad 10.0.8 eeschema/sim/sim_model_spice.cpp.

use crate::io_error::IoError;
use super::library::SimLibrary;
use super::model::{Kind, SimModel};

impl SimModel {
    pub fn create_spice(library: &SimLibrary, spice_code: &str, first_pass: bool) -> Result<Option<SimModel>, IoError> {
        let Some(model_type) = super::spice_model_parser::read_type(library, spice_code, first_pass)? else { return Ok(None) };
        let mut model = SimModel::create_type(model_type);
        let read = match model.kind {
            Kind::Subckt => super::subckt::read_model(&mut model, spice_code),
            Kind::Ngspice => super::spice_model_parser::read_model(&mut model, library, spice_code),
            _ => return Ok(Some(SimModel::spice_fallback(model_type, spice_code))),
        };
        Ok(Some(match read {
            Ok(()) => model,
            Err(_) => SimModel::spice_fallback(model_type, spice_code),
        }))
    }
}
