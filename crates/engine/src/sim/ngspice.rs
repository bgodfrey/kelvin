// Port of KiCad 10.0.8 eeschema/sim/sim_model_ngspice.cpp.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock};

use crate::io_error::IoError;
use super::model::{Category, Kind, ParamInfo, SimModel};
use super::ngspice_data::{MODELS, ModelData, ModelType, P};
use super::types::{DeviceType, Type};
use super::value::Notation;

pub struct ModelInfo {
    pub data: &'static ModelData,
    pub model_params: Vec<Arc<ParamInfo>>,
    pub instance_params: Vec<Arc<ParamInfo>>,
}

fn param_info(p: &P) -> Arc<ParamInfo> {
    Arc::new(ParamInfo {
        name: p.0.into(),
        id: p.1,
        dir: p.2,
        value_type: p.3,
        unit: p.4.into(),
        category: p.5,
        default_value: p.6.into(),
        description: p.8.into(),
        is_spice_instance_param: p.9,
        ..ParamInfo::default()
    })
}

static MODEL_INFOS: LazyLock<HashMap<ModelType, ModelInfo>> = LazyLock::new(|| {
    MODELS
        .iter()
        .map(|data| {
            let info = ModelInfo {
                data,
                model_params: data.model_params.iter().map(param_info).collect(),
                instance_params: data.instance_params.iter().map(param_info).collect(),
            };
            (data.model_type, info)
        })
        .collect()
});

pub fn model_info(model_type: ModelType) -> Option<&'static ModelInfo> {
    MODEL_INFOS.get(&model_type)
}

pub fn param_infos(model_type: Type) -> Vec<Arc<ParamInfo>> {
    let Some(info) = model_info(get_model_type(model_type)) else { return Vec::new() };
    let instance = info
        .instance_params
        .iter()
        .filter(|p| matches!(p.category, Category::Principal | Category::Geometry | Category::Flags));
    instance.chain(info.model_params.iter()).cloned().collect()
}

pub fn pin_names(model_type: Type) -> Vec<&'static str> {
    model_info(get_model_type(model_type)).map_or(Vec::new(), |info| info.data.pin_names.to_vec())
}

pub fn get_model_type(model_type: Type) -> ModelType {
    use Type::*;
    match model_type {
        D => ModelType::Diode,
        NpnVbic | PnpVbic => ModelType::Vbic,
        NpnGummelpoon | PnpGummelpoon => ModelType::Bjt,
        NpnHicum2 | PnpHicum2 => ModelType::Hicum2,
        NjfetShichmanhodges | PjfetShichmanhodges => ModelType::Jfet,
        NjfetParkerskellern | PjfetParkerskellern => ModelType::Jfet2,
        NmesStatz | PmesStatz => ModelType::Mes,
        NmesYtterdal | PmesYtterdal => ModelType::Mesa,
        NmesHfet1 | PmesHfet1 => ModelType::Hfet1,
        NmesHfet2 | PmesHfet2 => ModelType::Hfet2,
        NmosVdmos | PmosVdmos => ModelType::Vdmos,
        NmosMos1 | PmosMos1 => ModelType::Mos1,
        NmosMos2 | PmosMos2 => ModelType::Mos2,
        NmosMos3 | PmosMos3 => ModelType::Mos3,
        NmosBsim1 | PmosBsim1 => ModelType::Bsim1,
        NmosBsim2 | PmosBsim2 => ModelType::Bsim2,
        NmosMos6 | PmosMos6 => ModelType::Mos6,
        NmosBsim3 | PmosBsim3 => ModelType::Bsim3,
        NmosMos9 | PmosMos9 => ModelType::Mos9,
        NmosB4soi | PmosB4soi => ModelType::B4soi,
        NmosBsim4 | PmosBsim4 => ModelType::Bsim4,
        NmosB3soifd | PmosB3soifd => ModelType::B3soifd,
        NmosB3soidd | PmosB3soidd => ModelType::B3soidd,
        NmosB3soipd | PmosB3soipd => ModelType::B3soipd,
        NmosHisim2 | PmosHisim2 => ModelType::Hisim2,
        NmosHisimhv1 | PmosHisimhv1 => ModelType::Hisimhv1,
        NmosHisimhv2 | PmosHisimhv2 => ModelType::Hisimhv2,
        _ => ModelType::None,
    }
}

impl SimModel {
    pub fn set_param_from_spice_code(&mut self, name: &str, value: &str, notation: Notation) -> Result<(), IoError> {
        if !matches!(self.kind, Kind::Ngspice) {
            return self.set_param_value_by_name(name, value, notation);
        }
        if name.eq_ignore_ascii_case("level") || name.eq_ignore_ascii_case("version") {
            return Ok(());
        }
        let settable = |model: &SimModel, ii: usize| {
            let info = &model.get_param(ii).info;
            !info.is_spice_instance_param && info.category != Category::Superfluous
        };
        let count = self.get_param_count();
        if let Some(ii) = (0..count).find(|&ii| settable(self, ii) && self.get_param(ii).matches(name)) {
            self.set_param_value(ii, value, notation);
            return Ok(());
        }
        let escaped = format!("{name}_");
        if let Some(ii) =
            (0..count).find(|&ii| settable(self, ii) && self.get_param(ii).info.name.ends_with('_') && self.get_param(ii).matches(&escaped))
        {
            self.set_param_value(ii, value, notation);
            return Ok(());
        }
        if let Some(info) = model_info(get_model_type(self.get_type()))
            && let Some(alias) = info.model_params.iter().find(|p| p.matches(name))
        {
            let target = (0..count).find(|&ii| {
                let info = &self.get_param(ii).info;
                info.category != Category::Superfluous && info.id == alias.id
            });
            if let Some(ii) = target {
                self.set_param_value(ii, value, notation);
                return Ok(());
            }
        }
        if self.can_silently_ignore_param(name) {
            return Ok(());
        }
        Err(IoError::new(format!("Unknown simulation model parameter '{name}'")))
    }

    fn can_silently_ignore_param(&self, name: &str) -> bool {
        let any = |names: &[&str]| names.iter().any(|n| name.eq_ignore_ascii_case(n));
        if any(&["mfg", "type"]) {
            return true;
        }
        let device_type = self.get_device_type();
        if device_type == DeviceType::D && any(&["perim", "isw", "ns", "rsw", "cjsw", "vjsw", "mjsw", "fcs"]) {
            return true;
        }
        if matches!(device_type, DeviceType::Npn | DeviceType::Pnp) && any(&["icrating", "vceo"]) {
            return true;
        }
        if matches!(self.get_type(), Type::NpnGummelpoon | Type::PnpGummelpoon)
            && any(&["bvcbo", "nbvcbo", "tbvcbo1", "tbvcbo2", "bvbe", "ibvbe", "nbvbe"])
        {
            return true;
        }
        matches!(self.get_type(), Type::NmosVdmos | Type::PmosVdmos) && any(&["vds", "ron", "qg"])
    }
}
