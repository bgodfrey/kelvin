// Port of KiCad 10.0.8 eeschema/sim/spice_generator.cpp.

use super::model::{Category, Kind, SimField, SimModel, SimModelPin};
use super::types::DeviceType;
use super::value;

#[derive(Debug, Clone, Default)]
pub struct SpiceItem {
    pub ref_name: String,
    pub pin_numbers: Vec<String>,
    pub pin_net_names: Vec<String>,
    pub base_model_name: String,
    pub model_name: String,
    pub fields: Vec<SimField>,
}

#[derive(Clone, Copy)]
pub struct SpiceGenerator<'a> {
    pub model: &'a SimModel,
}

impl<'a> SpiceGenerator<'a> {
    pub fn new(model: &'a SimModel) -> SpiceGenerator<'a> {
        SpiceGenerator { model }
    }

    pub fn model_name(&self, item: &SpiceItem) -> String {
        if matches!(self.model.kind, Kind::Ibis(_)) {
            return format!("{}.{}", item.ref_name, item.base_model_name);
        }
        if item.base_model_name.is_empty() {
            return format!("__{}", item.ref_name);
        }
        if self.model.requires_spice_model_line(&item.base_model_name) {
            return format!("{}.{}", item.ref_name, item.base_model_name);
        }
        item.base_model_name.clone()
    }

    pub fn model_line(&self, item: &SpiceItem) -> String {
        match self.model.kind {
            Kind::Ideal | Kind::Behavioral | Kind::Source | Kind::RawSpice | Kind::Subckt | Kind::Ibis(_) => String::new(),
            Kind::RPot => super::r_pot::model_line(self, item),
            Kind::Tline => super::tline::model_line(self, item),
            _ => self.base_model_line(item),
        }
    }

    fn base_model_line(&self, item: &SpiceItem) -> String {
        let model = self.model;
        if !model.requires_spice_model_line(&item.base_model_name) {
            return String::new();
        }
        let mut result = format!(".model {} ", item.model_name);
        let indent_length = result.len();
        let spice_info = model.get_spice_info();
        result.push_str(spice_info.model_type);
        if !spice_info.is_default_level && !spice_info.level.is_empty() {
            result.push_str(&format!(" level={}", spice_info.level));
        }
        if !spice_info.version.is_empty() {
            result.push_str(&format!(" version={}", spice_info.version));
        }
        result.push('\n');
        for ii in 0..model.get_param_count() {
            let param = model.get_param(ii);
            if param.info.is_spice_instance_param {
                continue;
            }
            let name = if !param.info.spice_model_name.is_empty() {
                param.info.spice_model_name.as_ref()
            } else {
                param.info.name.strip_suffix('_').unwrap_or(&param.info.name)
            };
            let value = value::to_spice(&param.value);
            if value.is_empty() {
                continue;
            }
            if param.info.category == Category::Flags {
                if value == "1" {
                    result.push_str(&format!("+{name}\n"));
                }
            } else {
                result.push_str(&format!("+{}{name}={value}\n", " ".repeat(indent_length - 1)));
            }
        }
        if result.len() == indent_length + 1 {
            result.clear();
        }
        result
    }

    pub fn item_line(&self, item: &SpiceItem) -> String {
        match self.model.kind {
            Kind::Ideal => super::ideal::item_line(self, item),
            Kind::Behavioral => super::behavioral::item_line(self, item),
            Kind::Source => super::source::item_line(self, item),
            Kind::Switch => super::switch::item_line(self, item),
            _ => self.base_item_line(item),
        }
    }

    pub fn base_item_line(&self, item: &SpiceItem) -> String {
        let mut result = self.item_name(item);
        result.push_str(&self.item_pins(item));
        result.push_str(&self.item_model_name(item));
        result.push_str(&self.item_params());
        result.push('\n');
        result
    }

    pub fn item_name(&self, item: &SpiceItem) -> String {
        let item_type = match self.model.kind {
            Kind::RawSpice => self.model.get_param(0).value.clone(),
            _ => self.model.get_spice_info().item_type.to_string(),
        };
        if !item.ref_name.is_empty() && item.ref_name.starts_with(&item_type) {
            item.ref_name.clone()
        } else {
            format!("{item_type}{}", item.ref_name)
        }
    }

    fn pins(&self) -> Vec<&'a SimModelPin> {
        match self.model.kind {
            Kind::Switch => super::switch::pins(self),
            _ => self.model.get_pins(),
        }
    }

    pub fn item_pins(&self, item: &SpiceItem) -> String {
        let pins = self.pins();
        if matches!(self.model.kind, Kind::RawSpice) && pins.is_empty() {
            return item.pin_net_names.iter().map(|name| format!(" {name}")).collect();
        }
        let mut result = String::new();
        let mut nc_counter = 0;
        for pin in pins {
            match item.pin_numbers.iter().position(|number| *number == pin.symbol_pin_number) {
                Some(index) => result.push_str(&format!(" {}", item.pin_net_names[index])),
                None => {
                    result.push_str(&format!(" NC-{}-{nc_counter}", item.ref_name));
                    nc_counter += 1;
                }
            }
        }
        result
    }

    pub fn item_model_name(&self, item: &SpiceItem) -> String {
        match self.model.kind {
            Kind::LMutual | Kind::RawSpice => String::new(),
            _ => format!(" {}", item.model_name),
        }
    }

    pub fn item_params(&self) -> String {
        let model = self.model;
        match model.kind {
            Kind::LMutual => return super::l_mutual::item_params(self),
            Kind::Switch => return super::switch::item_params(self),
            Kind::RawSpice => {
                let mut result = String::new();
                for ii in 0..model.get_param_count() {
                    let param = model.get_param(ii);
                    if param.info.is_spice_instance_param && param.info.name == "model" {
                        result.push(' ');
                        result.push_str(&value::to_spice(&param.value));
                    }
                }
                return result;
            }
            _ => {}
        }
        let mut result = String::new();
        for ii in 0..model.get_param_count() {
            let param = model.get_param(ii);
            if !param.info.is_spice_instance_param {
                continue;
            }
            let name = if param.info.spice_instance_name.is_empty() { &param.info.name } else { &param.info.spice_instance_name };
            let value = value::to_spice(&param.value);
            if param.info.category == Category::Flags {
                if value == "1" {
                    result.push_str(&format!(" {name}"));
                }
            } else if !value.is_empty() {
                result.push_str(&format!(" {name}={value}"));
            }
        }
        result
    }

    pub fn tuner_command(&self, item: &SpiceItem, value: f64) -> String {
        match self.model.kind {
            Kind::Ideal => super::ideal::tuner_command(self, item, value),
            Kind::RPot => super::r_pot::tuner_command(self, item, value),
            Kind::Source => super::source::tuner_command(self, item, value),
            _ => String::new(),
        }
    }

    pub fn current_names(&self, item: &SpiceItem) -> Vec<String> {
        let name = self.item_name(item);
        let per_pin = || self.pins().iter().map(|pin| format!("I({name}:{})", pin.model_pin_name)).collect();
        match self.model.kind {
            Kind::Ibis(_) => per_pin(),
            Kind::Subckt if self.pins().len() != 2 => per_pin(),
            Kind::Ngspice => match self.model.get_device_type() {
                DeviceType::Npn | DeviceType::Pnp => vec![format!("I({name}:c)"), format!("I({name}:b)"), format!("I({name}:e)")],
                DeviceType::Njfet | DeviceType::Pjfet | DeviceType::Nmes | DeviceType::Pmes | DeviceType::Nmos | DeviceType::Pmos => {
                    vec![format!("I({name}:d)"), format!("I({name}:g)"), format!("I({name}:s)")]
                }
                DeviceType::R | DeviceType::C | DeviceType::L | DeviceType::D => vec![format!("I({name})")],
                _ => Vec::new(),
            },
            _ => vec![format!("I({name})")],
        }
    }

    pub fn preview(&self, item: &SpiceItem) -> String {
        let model = self.model;
        match model.kind {
            Kind::RawSpice => self.item_params(),
            Kind::Ngspice | Kind::SpiceFallback => {
                let mut spice_code = self.model_line(item);
                if spice_code.is_empty() {
                    spice_code = model.spice_code.clone();
                }
                if spice_code.is_empty()
                    && let Some(base) = model.get_base_model()
                {
                    spice_code = base.spice_code.clone();
                }
                let mut nameless = item.clone();
                nameless.ref_name.clear();
                let item_line = self.item_line(&nameless);
                if !spice_code.is_empty() && !item_line.is_empty() {
                    spice_code.push_str("\n\n");
                }
                spice_code.push_str(&item_line);
                spice_code.trim().to_string()
            }
            _ => {
                let mut spice_code = self.model_line(item);
                let item_line = self.item_line(item);
                if !spice_code.is_empty() {
                    spice_code.push('\n');
                }
                spice_code.push_str(&item_line);
                spice_code.trim().to_string()
            }
        }
    }
}
