// Port of KiCad 10.0.8 eeschema/sim/kibis/kibis.h and eeschema/sim/kibis/kibis.cpp.

pub mod ibis_parser;
pub mod ibis_types;
mod pin;
pub mod waveform;

#[cfg(test)]
mod tests;

use crate::io_error::IoError;
use crate::sim::{Reporter, Severity};

use ibis_parser::IbisParser;
use ibis_types::*;
use waveform::KibisWaveform;

pub fn simplify_bit_sequence(bits: &[(i32, f64)]) -> Vec<(i32, f64)> {
    let mut result = Vec::new();
    let mut prevbit = -1;
    for &bit in bits {
        if prevbit != bit.0 {
            result.push(bit);
        }
        prevbit = bit.0;
    }
    result
}

#[derive(Debug, Clone, Default)]
pub struct KibisParameter {
    pub rpin: IbisCorner,
    pub lpin: IbisCorner,
    pub cpin: IbisCorner,
    pub supply: IbisCorner,
    pub waveform: Option<KibisWaveform>,
}

pub fn corner_from_string(text: &str) -> IbisCorner {
    match text {
        "MIN" => IbisCorner::Min,
        "MAX" => IbisCorner::Max,
        _ => IbisCorner::Typ,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct KibisFile {
    pub file_name: String,
    pub file_rev: f64,
    pub ibis_version: f64,
    pub date: String,
    pub source: String,
    pub notes: String,
    pub disclaimer: String,
    pub copyright: String,
}

impl KibisFile {
    fn init(header: &IbisHeader) -> KibisFile {
        KibisFile {
            file_name: header.file_name.clone(),
            file_rev: header.file_revision,
            ibis_version: header.ibis_version,
            date: header.date.clone(),
            source: String::new(),
            notes: header.notes.clone(),
            disclaimer: header.disclaimer.clone(),
            copyright: header.copyright.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct KibisSubmodel {
    pub name: String,
    pub submodel_type: IbisSubmodelType,
    pub mode: IbisSubmodelMode,
    pub gnd_clamp: IvTable,
    pub power_clamp: IvTable,
}

impl KibisSubmodel {
    pub fn has_gnd_clamp(&self) -> bool {
        !self.gnd_clamp.entries.is_empty()
    }

    pub fn has_power_clamp(&self) -> bool {
        !self.power_clamp.entries.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct KibisModel {
    pub name: String,
    pub description: String,
    pub model_type: IbisModelType,
    pub vinl: f64,
    pub vinh: f64,
    pub vref: f64,
    pub rref: f64,
    pub cref: f64,
    pub vmeas: f64,
    pub enable: IbisModelEnable,
    pub polarity: IbisModelPolarity,
    pub c_comp: TypMinMaxValue,
    pub voltage_range: TypMinMaxValue,
    pub temperature_range: TypMinMaxValue,
    pub pullup_reference: TypMinMaxValue,
    pub pulldown_reference: TypMinMaxValue,
    pub gnd_clamp_reference: TypMinMaxValue,
    pub power_clamp_reference: TypMinMaxValue,
    pub rgnd: TypMinMaxValue,
    pub rpower: TypMinMaxValue,
    pub rac: TypMinMaxValue,
    pub cac: TypMinMaxValue,
    pub gnd_clamp: IvTable,
    pub power_clamp: IvTable,
    pub pullup: IvTable,
    pub pulldown: IvTable,
    pub rising_waveforms: Vec<IbisWaveform>,
    pub falling_waveforms: Vec<IbisWaveform>,
    pub ramp: IbisRamp,
    pub submodels: Vec<KibisSubmodel>,
}

impl KibisModel {
    fn new(source: &IbisModel, file: &IbisFile) -> KibisModel {
        let mut description = "No description available.".to_string();
        for entry in file.model_selectors.iter().flat_map(|selector| &selector.models) {
            if entry.model_name == source.name {
                description = entry.model_description.clone();
            }
        }
        let c_comp = if source.c_comp.is_na() {
            let mut sum = TypMinMaxValue { value: [0.0; 3] };
            sum.add(&source.c_comp_pullup);
            sum.add(&source.c_comp_pulldown);
            sum.add(&source.c_comp_gnd_clamp);
            sum.add(&source.c_comp_power_clamp);
            sum
        } else {
            source.c_comp
        };
        let mut submodels = Vec::new();
        for added in &source.submodels {
            let Some(submodel) = file.submodels.get(&added.name) else { continue };
            if submodel.submodel_type != IbisSubmodelType::DynamicClamp || !submodel.v_trigger_r.is_na() || !submodel.v_trigger_f.is_na() {
                break;
            }
            submodels.push(KibisSubmodel {
                name: submodel.name.clone(),
                submodel_type: submodel.submodel_type,
                mode: added.mode,
                gnd_clamp: submodel.gnd_clamp.clone(),
                power_clamp: submodel.power_clamp.clone(),
            });
        }
        KibisModel {
            name: source.name.clone(),
            description,
            model_type: source.model_type,
            vinl: source.vinl,
            vinh: source.vinh,
            vref: source.vref,
            rref: source.rref,
            cref: source.cref,
            vmeas: source.vmeas,
            enable: source.enable,
            polarity: source.polarity,
            c_comp,
            voltage_range: source.voltage_range,
            temperature_range: source.temperature_range,
            pullup_reference: source.pullup_reference,
            pulldown_reference: source.pulldown_reference,
            gnd_clamp_reference: source.gnd_clamp_reference,
            power_clamp_reference: source.power_clamp_reference,
            rgnd: source.rgnd,
            rpower: source.rpower,
            rac: source.rac,
            cac: source.cac,
            gnd_clamp: source.gnd_clamp.clone(),
            power_clamp: source.power_clamp.clone(),
            pullup: source.pullup.clone(),
            pulldown: source.pulldown.clone(),
            rising_waveforms: source.rising_waveforms.clone(),
            falling_waveforms: source.falling_waveforms.clone(),
            ramp: source.ramp,
            submodels,
        }
    }

    pub fn has_pulldown(&self) -> bool {
        !self.pulldown.entries.is_empty()
    }

    pub fn has_pullup(&self) -> bool {
        !self.pullup.entries.is_empty()
    }

    pub fn has_gnd_clamp(&self) -> bool {
        !self.gnd_clamp.entries.is_empty()
    }

    pub fn has_power_clamp(&self) -> bool {
        !self.power_clamp.entries.is_empty()
    }

    pub fn waveform_pairs(&self) -> Vec<(&IbisWaveform, &IbisWaveform)> {
        let mut pairs = Vec::new();
        for wf1 in &self.rising_waveforms {
            for wf2 in &self.falling_waveforms {
                if wf1.r_fixture == wf2.r_fixture
                    && wf1.l_fixture == wf2.l_fixture
                    && wf1.c_fixture == wf2.c_fixture
                    && wf1.v_fixture == wf2.v_fixture
                    && wf1.v_fixture_min == wf2.v_fixture_min
                    && wf1.v_fixture_max == wf2.v_fixture_max
                {
                    pairs.push((wf1, wf2));
                }
            }
        }
        pairs
    }

    pub fn spice_die(&self, param: &KibisParameter, index: i32, driver: bool) -> String {
        let supply = param.supply;
        let mut index = index;
        let mut gc_gnd = format!("GC_GND{index}");
        let mut pc_pwr = format!("PC_PWR{index}");
        let pu_pwr = format!("PU_PWR{index}");
        let pd_gnd = format!("PD_GND{index}");
        let die = format!("DIE{index}");
        let diebuff = format!("DIEBUFF{index}");
        let mut gc = format!("GC{index}");
        let mut pc = format!("PC{index}");
        let pu = format!("PU{index}");
        let pd = format!("PD{index}");
        let mut result = "\n".to_string();
        result += "VPWR POWER GND ";
        result += &double_to_string(self.voltage_range.get(supply));
        result += "\n";
        result += &format!("CCPOMP {die} GND ");
        result += &double_to_string(self.c_comp.get(IbisCorner::Typ));
        result += "\n";
        if self.has_gnd_clamp() {
            result += &self.gnd_clamp.spice(index * 4 + 1, &die, &gc_gnd, false, &gc, supply);
            result += &format!("Vmeas{gc} GND {gc_gnd} 0\n");
        }
        if self.has_power_clamp() {
            result += &self.power_clamp.spice(index * 4 + 2, &pc_pwr, &die, true, &pc, supply);
            result += &format!("Vmeas{pc} POWER {pc_pwr} 0\n");
        }
        if driver && self.has_pulldown() {
            result += &self.pulldown.spice(index * 4 + 3, &diebuff, &pd_gnd, false, &pd, supply);
            result += &format!("VmeasPD GND {pd_gnd} 0\n");
            result += &format!("BKD GND {die} i=( i(VmeasPD) * v(KD) )\n");
        }
        if driver && self.has_pullup() {
            result += &self.pullup.spice(index * 4 + 4, &pu_pwr, &diebuff, false, &pu, supply);
            result += &format!("VmeasPU POWER {pu_pwr} 0\n");
            result += &format!("BKU POWER {die} i=( -i(VmeasPU) * v(KU) )\n");
        }
        if driver && (self.has_pullup() || self.has_pulldown()) {
            result += &format!("BDIEBUFF {diebuff} GND v=v({die})\n");
        }
        for submodel in &self.submodels {
            if driver && submodel.mode == IbisSubmodelMode::NonDriving {
                continue;
            }
            if !driver && submodel.mode == IbisSubmodelMode::Driving {
                continue;
            }
            index += 1;
            gc_gnd = format!("GC_GND{index}");
            pc_pwr = format!("PC_PWR{index}");
            gc = format!("GC{index}");
            pc = format!("PC{index}");
            if submodel.has_gnd_clamp() {
                result += &submodel.gnd_clamp.spice(index * 4 + 1, &die, &gc_gnd, false, &gc, supply);
                result += &format!("Vmeas{gc} GND {gc_gnd} 0\n");
            }
            if submodel.has_power_clamp() {
                result += &submodel.power_clamp.spice(index * 4 + 2, &pc_pwr, &die, true, &pc, supply);
                result += &format!("Vmeas{pc} POWER {pc_pwr} 0\n");
            }
        }
        result
    }

    pub fn trim_waveform(&self, input: &IbisWaveform, reporter: &mut Reporter) -> IbisWaveform {
        let mut out = IbisWaveform::default();
        let entries = &input.table.entries;
        if entries.len() < 2 {
            reporter.report("waveform has less than two points", Severity::Error);
            return out;
        }
        if entries.len() == 2 {
            return out;
        }
        let dc = entries[0].v;
        for entry in entries {
            let mut v = entry.v;
            for corner in 0..3 {
                v.value[corner] -= dc.value[corner];
            }
            out.table.entries.push(VtTableEntry { t: entry.t, v });
        }
        out
    }

    pub fn generate_square_wave(
        &self,
        node1: &str,
        node2: &str,
        bits: &[(i32, f64)],
        pair: (&IbisWaveform, &IbisWaveform),
        param: &KibisParameter,
        reporter: &mut Reporter,
    ) -> Result<String, IoError> {
        let supply = param.supply;
        let rising_wf = self.trim_waveform(pair.0, reporter);
        let falling_wf = self.trim_waveform(pair.1, reporter);
        let span = |wf: &IbisWaveform| match (wf.table.entries.first(), wf.table.entries.last()) {
            (Some(first), Some(last)) => last.v.get(supply) - first.v.get(supply),
            _ => f64::NAN,
        };
        let delta = span(&rising_wf) + span(&falling_wf);
        let mut simul = String::new();
        let mut stimuli_index = Vec::new();
        let mut prev_bit = 2;
        for (i, &(level, timing)) in bits.iter().enumerate() {
            if level != prev_bit {
                let wf = if level == 1 { &rising_wf } else { &falling_wf };
                stimuli_index.push(i);
                simul += &format!("Vstimuli{i} stimuli{i} {node2} pwl ( \n+");
                if i != 0 {
                    simul += "0 0 ";
                    let entry0 = wf.table.entries.first().ok_or_else(out_of_range)?;
                    let entry1 = wf.table.entries.get(1).ok_or_else(out_of_range)?;
                    let delta_t = entry1.t - entry0.t;
                    simul += &double_to_string(entry0.t + timing - delta_t);
                    simul += " 0\n+";
                }
                for entry in &wf.table.entries {
                    simul += &double_to_string(entry.t + timing);
                    simul += " ";
                    simul += &double_to_string(entry.v.get(supply) - delta);
                    simul += "\n+";
                }
                simul += ")\n";
            }
            prev_bit = level;
        }
        simul += &format!("bin {node1} {node2} v=(");
        for ii in stimuli_index {
            simul += &format!(" v( stimuli{ii} ) +\n+");
        }
        let first = if bits.first().is_some_and(|bit| bit.0 == 0) { pair.1 } else { pair.0 };
        simul += &double_to_string(first.table.entries.first().ok_or_else(out_of_range)?.v.get(supply));
        simul += ")\n";
        Ok(simul)
    }
}

fn out_of_range() -> IoError {
    IoError::new("invalid vector subscript")
}

#[derive(Debug, Clone, PartialEq)]
pub struct KibisPin {
    pub signal_name: String,
    pub pin_number: String,
    pub rpin: TypMinMaxValue,
    pub lpin: TypMinMaxValue,
    pub cpin: TypMinMaxValue,
    pub models: Vec<usize>,
    pub complementary_pin: Option<usize>,
}

impl KibisPin {
    fn new(pin: &IbisComponentPin, package: &IbisComponentPackage, file: &IbisFile, models: &[KibisModel]) -> KibisPin {
        let own = |value: f64, package_value: TypMinMaxValue| if value.is_nan() { package_value } else { TypMinMaxValue { value: [value; 3] } };
        let list_of_models: Vec<&str> = match file.model_selectors.iter().find(|selector| selector.name == pin.model_name) {
            Some(selector) => selector.models.iter().map(|model| model.model_name.as_str()).collect(),
            None => vec![pin.model_name.as_str()],
        };
        let mut pin_models = Vec::new();
        for model_name in list_of_models {
            pin_models.extend(models.iter().enumerate().filter(|(_, model)| model.name == model_name).map(|(index, _)| index));
        }
        KibisPin {
            signal_name: pin.signal_name.clone(),
            pin_number: pin.pin_name.clone(),
            rpin: own(pin.r_pin, package.r_pkg),
            lpin: own(pin.l_pin, package.l_pkg),
            cpin: own(pin.c_pin, package.c_pkg),
            models: pin_models,
            complementary_pin: None,
        }
    }

    pub fn is_diff_pin(&self) -> bool {
        self.complementary_pin.is_some()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct KibisComponent {
    pub name: String,
    pub manufacturer: String,
    pub pins: Vec<KibisPin>,
}

impl KibisComponent {
    pub fn get_pin(&self, pin_number: &str) -> Option<usize> {
        self.pins.iter().position(|pin| pin.pin_number == pin_number)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Kibis {
    pub components: Vec<KibisComponent>,
    pub models: Vec<KibisModel>,
    pub file: KibisFile,
    pub cache_dir: String,
    pub valid: bool,
}

impl Kibis {
    pub fn new(file_name: &str, reporter: &mut Reporter) -> Kibis {
        let mut parser = IbisParser::new(reporter);
        let valid = parser.parse_file(file_name);
        let ibis_file = std::mem::take(&mut parser.ibis_file);
        let file = KibisFile::init(&ibis_file.header);
        let models: Vec<KibisModel> = ibis_file.models.iter().map(|model| KibisModel::new(model, &ibis_file)).collect();
        let mut components = Vec::new();
        for i_component in &ibis_file.components {
            let mut component = KibisComponent {
                name: i_component.name.clone(),
                manufacturer: i_component.manufacturer.clone(),
                pins: i_component
                    .pins
                    .iter()
                    .filter(|pin| !pin.dummy)
                    .map(|pin| KibisPin::new(pin, &i_component.package, &ibis_file, &models))
                    .collect(),
            };
            for entry in &i_component.diff_pin {
                if let (Some(pin_a), Some(pin_b)) = (component.get_pin(&entry.pin_a), component.get_pin(&entry.pin_b)) {
                    component.pins[pin_a].complementary_pin = Some(pin_b);
                    component.pins[pin_b].complementary_pin = Some(pin_a);
                }
            }
            components.push(component);
        }
        Kibis { components, models, file, cache_dir: String::new(), valid }
    }

    pub fn get_model(&self, name: &str) -> Option<usize> {
        self.models.iter().position(|model| model.name == name)
    }

    pub fn get_component(&self, name: &str) -> Option<usize> {
        self.components.iter().position(|component| component.name == name)
    }
}
