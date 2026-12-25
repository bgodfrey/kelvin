// Port of KiCad 10.0.8 common/io/pads/pads_unit_converter.cpp.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PadsUnitType {
    Mils,
    Metric,
    Inches,
}

pub const MILS_TO_NM: f64 = 25400.0;
pub const MM_TO_NM: f64 = 1_000_000.0;
pub const INCHES_TO_NM: f64 = 25_400_000.0;
pub const BASIC_TO_NM: f64 = MILS_TO_NM / 38100.0;

#[derive(Debug, Clone)]
pub struct PadsUnitConverter {
    unit_type: PadsUnitType,
    scale_factor: f64,
    basic_units_mode: bool,
    basic_units_scale: f64,
    unit_override_stack: Vec<PadsUnitType>,
}

impl Default for PadsUnitConverter {
    fn default() -> PadsUnitConverter {
        PadsUnitConverter {
            unit_type: PadsUnitType::Mils,
            scale_factor: MILS_TO_NM,
            basic_units_mode: false,
            basic_units_scale: BASIC_TO_NM,
            unit_override_stack: Vec::new(),
        }
    }
}

impl PadsUnitConverter {
    pub fn set_base_units(&mut self, unit_type: PadsUnitType) {
        self.unit_type = unit_type;
        self.update_scale_factor();
    }

    pub fn set_basic_units_mode(&mut self, enabled: bool) {
        self.basic_units_mode = enabled;
        self.update_scale_factor();
    }

    pub fn parse_file_header(&mut self, header: &str) -> bool {
        if header.contains("BASIC") || header.contains("basic") {
            self.set_basic_units_mode(true);
            return true;
        }
        if header.contains("MILS") || header.contains("mils") {
            self.set_basic_units_mode(false);
            self.set_base_units(PadsUnitType::Mils);
            return true;
        }
        if header.contains("METRIC") || header.contains("metric") {
            self.set_basic_units_mode(false);
            self.set_base_units(PadsUnitType::Metric);
            return true;
        }
        if header.contains("INCHES") || header.contains("inches") {
            self.set_basic_units_mode(false);
            self.set_base_units(PadsUnitType::Inches);
            return true;
        }
        false
    }

    fn update_scale_factor(&mut self) {
        if self.basic_units_mode {
            self.scale_factor = self.basic_units_scale;
            return;
        }
        let effective = self.unit_override_stack.last().copied().unwrap_or(self.unit_type);
        self.scale_factor = match effective {
            PadsUnitType::Mils => MILS_TO_NM,
            PadsUnitType::Metric => MM_TO_NM,
            PadsUnitType::Inches => INCHES_TO_NM,
        };
    }

    pub fn to_nanometers_size(&self, value: f64) -> i64 {
        (value * self.scale_factor).round() as i64
    }
}
