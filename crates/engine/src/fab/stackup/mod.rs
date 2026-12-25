mod widths;

use serde_json::{json, Value};

use crate::pcb::layer::PcbLayerId;

use super::house::House;
pub use widths::{default_planes, widths, Differential, Layer, Line};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Dielectric {
    pub core: bool,
    pub material: &'static str,
    pub thickness: i32,
    pub epsilon_r: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mask {
    pub thickness: i32,
    pub epsilon_r: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Preset {
    pub id: &'static str,
    pub name: &'static str,
    pub house: House,
    pub copper: &'static [i32],
    pub between: &'static [Dielectric],
    pub mask: Option<Mask>,
    pub finish: Option<&'static str>,
    pub source: &'static str,
    pub note: &'static str,
}

const fn prepreg(material: &'static str, thickness: i32, epsilon_r: f64) -> Dielectric {
    Dielectric { core: false, material, thickness, epsilon_r }
}

const fn core(material: &'static str, thickness: i32, epsilon_r: f64) -> Dielectric {
    Dielectric { core: true, material, thickness, epsilon_r }
}

const JLC_MASK: Option<Mask> = Some(Mask { thickness: 15_240, epsilon_r: Some(3.8) });
const OSH_MASK: Option<Mask> = Some(Mask { thickness: 15_200, epsilon_r: None });
const JLC_IMPEDANCE: &str = "https://jlcpcb.com/impedance";
const PCBWAY_STACKUPS: &str = "https://www.pcbway.com/multi-layer-laminated-structure.html";
pub const PRESETS: [Preset; 9] = [
    Preset {
        id: "jlcpcb-2",
        name: "JLCPCB 2 layers, 1.6 mm",
        house: House::Jlcpcb,
        copper: &[35_000, 35_000],
        between: &[core("FR4", 1_500_000, 4.5)],
        mask: JLC_MASK,
        finish: None,
        source: "https://jlcpcb.com/capabilities/pcb-capabilities",
        note: "FR4 2 layers, 1.6 mm, 1 oz: JLCPCB publishes only Dk 4.5 for 2 layers, so the core is 1.6 mm less copper and mask",
    },
    Preset {
        id: "jlcpcb-4-7628",
        name: "JLC04161H-7628: 4 layers, 1.6 mm, 1 oz outer, 0.5 oz inner",
        house: House::Jlcpcb,
        copper: &[35_000, 15_200, 15_200, 35_000],
        between: &[prepreg("7628", 210_400, 4.4), core("FR4", 1_065_000, 4.6), prepreg("7628", 210_400, 4.4)],
        mask: JLC_MASK,
        finish: None,
        source: JLC_IMPEDANCE,
        note: "JLC04161H-7628, 1.6 mm, 1 oz outer, 0.5 oz inner; JLCPCB's default 4 layer stackup",
    },
    Preset {
        id: "jlcpcb-4-3313",
        name: "JLC04161H-3313: 4 layers, 1.6 mm, 1 oz outer, 0.5 oz inner",
        house: House::Jlcpcb,
        copper: &[35_000, 15_200, 15_200, 35_000],
        between: &[prepreg("3313", 99_400, 4.1), core("FR4", 1_265_000, 4.6), prepreg("3313", 99_400, 4.1)],
        mask: JLC_MASK,
        finish: None,
        source: JLC_IMPEDANCE,
        note: "JLC04161H-3313, 1.6 mm, 1 oz outer, 0.5 oz inner",
    },
    Preset {
        id: "jlcpcb-6-3313",
        name: "JLC06161H-3313: 6 layers, 1.6 mm, 1 oz outer, 0.5 oz inner",
        house: House::Jlcpcb,
        copper: &[35_000, 15_200, 15_200, 15_200, 15_200, 35_000],
        between: &[prepreg("3313", 99_400, 4.1), core("FR4", 550_000, 4.6), prepreg("2116", 108_800, 4.16), core("FR4", 550_000, 4.6), prepreg("3313", 99_400, 4.1)],
        mask: JLC_MASK,
        finish: None,
        source: JLC_IMPEDANCE,
        note: "JLC06161H-3313, 1.6 mm, 1 oz outer, 0.5 oz inner",
    },
    Preset {
        id: "jlcpcb-6-7628",
        name: "JLC06161H-7628: 6 layers, 1.6 mm, 1 oz outer, 0.5 oz inner",
        house: House::Jlcpcb,
        copper: &[35_000, 15_200, 15_200, 15_200, 15_200, 35_000],
        between: &[prepreg("7628", 210_400, 4.4), core("FR4", 400_000, 4.6), prepreg("7628", 202_800, 4.4), core("FR4", 400_000, 4.6), prepreg("7628", 210_400, 4.4)],
        mask: JLC_MASK,
        finish: None,
        source: JLC_IMPEDANCE,
        note: "JLC06161H-7628, 1.6 mm, 1 oz outer, 0.5 oz inner",
    },
    Preset {
        id: "pcbway-4",
        name: "PCBWay 4 layers, 1.6 mm, 1 oz",
        house: House::Pcbway,
        copper: &[35_000, 35_000, 35_000, 35_000],
        between: &[prepreg("7628", 185_500, 4.74), core("FR4", 1_030_000, 4.6), prepreg("7628", 185_500, 4.74)],
        mask: None,
        finish: None,
        source: PCBWAY_STACKUPS,
        note: "4 layers, 1.6 mm, 1 oz outer, 1 oz inner, 70 % residual copper (PP 7628 RC46%): 1.51 mm after lamination, 1.61 mm finished; PCBWay publishes no mask figures, the board keeps its own",
    },
    Preset {
        id: "pcbway-6",
        name: "PCBWay 6 layers, 1.6 mm, 1 oz",
        house: House::Pcbway,
        copper: &[35_000, 35_000, 35_000, 35_000, 35_000, 35_000],
        between: &[prepreg("2116", 119_500, 4.45), core("FR4", 430_000, 4.6), prepreg("7628", 175_000, 4.74), core("FR4", 430_000, 4.6), prepreg("2116", 119_500, 4.45)],
        mask: None,
        finish: None,
        source: PCBWAY_STACKUPS,
        note: "6 layers, 1.6 mm, 1 oz outer, 1 oz inner, 70 % residual copper (PP 2116 RC58%, 7628 RC46%, 2116 RC58%): 1.45 mm after lamination, 1.55 mm finished; PCBWay publishes no mask figures, the board keeps its own",
    },
    Preset {
        id: "oshpark-2",
        name: "OSH Park 2 layers, 1.6 mm, 1 oz",
        house: House::Oshpark,
        copper: &[35_600, 35_600],
        between: &[core("KB6167F FR4", 1_524_000, 4.5)],
        mask: OSH_MASK,
        finish: Some("ENIG"),
        source: "https://docs.oshpark.com/services/two-layer/",
        note: "2 layer service, 1.6 mm, 1 oz, Kingboard KB6167F core, Dk 4.5 at 10 MHz",
    },
    Preset {
        id: "oshpark-4",
        name: "OSH Park 4 layers, 1.6 mm, 1 oz outer, 0.5 oz inner",
        house: House::Oshpark,
        copper: &[43_200, 17_500, 17_500, 43_200],
        between: &[prepreg("FR408HR 2113", 199_900, 3.61), core("FR408HR", 990_600, 3.61), prepreg("FR408HR 2113", 199_900, 3.61)],
        mask: OSH_MASK,
        finish: Some("ENIG"),
        source: "https://docs.oshpark.com/services/four-layer/",
        note: "4 layer service, 1.6 mm, 1 oz outer, 0.5 oz inner, FR408HR, Dk 3.61 at 1 GHz",
    },
];

pub const IDS: [&str; PRESETS.len()] = {
    let mut ids = [""; PRESETS.len()];
    let mut index = 0;
    while index < PRESETS.len() {
        ids[index] = PRESETS[index].id;
        index += 1;
    }
    ids
};

impl Preset {
    pub fn find(id: &str) -> Option<&'static Preset> {
        PRESETS.iter().find(|preset| preset.id == id)
    }

    pub fn layer(&self, index: usize) -> PcbLayerId {
        crate::pcb::layer::Lset::all_cu_mask(self.copper.len() as i32).cu_stack()[index]
    }

    pub fn thickness(&self) -> i32 {
        let copper: i32 = self.copper.iter().sum();
        let between: i32 = self.between.iter().map(|dielectric| dielectric.thickness).sum();
        copper + between + 2 * self.mask.map_or(0, |mask| mask.thickness)
    }

    pub fn stackup_arguments(&self) -> Value {
        let mut items: Vec<Value> = (0..self.copper.len()).map(|index| json!({ "layer": self.layer(index).name(), "sublayers": [{ "thickness": self.copper[index] }] })).collect();
        items.extend(self.between.iter().enumerate().map(|(index, dielectric)| {
            json!({
                "dielectric_id": index + 1,
                "type_name": if dielectric.core { "core" } else { "prepreg" },
                "sublayers": [{ "material": dielectric.material, "thickness": dielectric.thickness, "epsilon_r": dielectric.epsilon_r }],
            })
        }));
        if let Some(mask) = self.mask {
            let mut sublayer = json!({ "thickness": mask.thickness });
            if let Some(epsilon_r) = mask.epsilon_r {
                sublayer["epsilon_r"] = json!(epsilon_r);
            }
            items.extend(["F.Mask", "B.Mask"].map(|layer| json!({ "layer": layer, "sublayers": [sublayer] })));
        }
        json!({ "copper_layers": self.copper.len(), "items": items })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_preset_passes_its_own_houses_thickness_check() {
        use crate::fab::checks::{Level, board_checks};

        for preset in PRESETS {
            let (_, board) = crate::fab::house_rules::tests::board("preset-house-check", Some(preset.id), &[]);
            let check = board_checks(preset.house, &board).into_iter().find(|check| check.title == "Board thickness").unwrap();
            assert_eq!(check.level, Level::Pass, "{}: {}", preset.id, check.detail);
        }
        let (_, mut board) = crate::fab::house_rules::tests::board("preset-house-check", Some("oshpark-2"), &[]);
        board.design.board_thickness = 2_400_000;
        let check = board_checks(House::Oshpark, &board).into_iter().find(|check| check.title == "Board thickness").unwrap();
        assert_eq!(check.level, Level::Warn, "2.4 mm on a 1.6 mm class warns: {}", check.detail);
    }

}
