use crate::geom::V2;
use crate::pcb::{footprint::Footprint, layer::F_CU, pad::PadAttrib};
use crate::project::backup::sha256_hex;

use super::{Part, Pin, PlanError, sources::Source};

#[derive(Debug)]
pub(super) struct Drawing {
    pub description: &'static str,
    pub code: &'static str,
    pub mpn: &'static str,
    pub package: &'static str,
    pub symbol: &'static str,
    pub footprint: &'static str,
    pub signals: &'static [&'static str],
    pub pdf: &'static str,
    digest: &'static str,
    page: usize,
    line: usize,
    title: &'static str,
    pub basis: &'static str,
    positions: &'static [[i32; 2]],
    pad: [i32; 2],
    drill: i32,
}

pub(super) const REVIEWED: &[Drawing] = &[
    Drawing {
        description: "1 kΩ resistor",
        code: "C21190", mpn: "0603WAF1001T5E", package: "0603",
        symbol: "Device:R", footprint: "Resistor_SMD:R_0603_1608Metric", signals: &["Passive", "Passive"],
        pdf: "https://datasheet.lcsc.com/datasheet/pdf/0a975aaa49b7c97f38a963127be4a823.pdf",
        digest: "11cd644d5d8a34a6d12775afb80bf58d8fc11f0c3b700dbd0f7a59942ceaa5ef",
        page: 6, line: 2, title: "10. Structure",
        basis: "The resistor has two interchangeable ends. KiCad numbers the pads. The supplier identifies this 1 kΩ part in the 0603 family.",
        positions: &[[0, 0], [1_650_000, 0]], pad: [800_000, 950_000], drill: 0,
    },
    Drawing {
        description: "4.7 kΩ resistor",
        code: "C23162", mpn: "0603WAF4701T5E", package: "0603",
        symbol: "Device:R", footprint: "Resistor_SMD:R_0603_1608Metric", signals: &["Passive", "Passive"],
        pdf: "https://datasheet.lcsc.com/datasheet/pdf/0a975aaa49b7c97f38a963127be4a823.pdf",
        digest: "11cd644d5d8a34a6d12775afb80bf58d8fc11f0c3b700dbd0f7a59942ceaa5ef",
        page: 6, line: 2, title: "10. Structure",
        basis: "The resistor has two interchangeable ends. KiCad numbers the pads. The supplier identifies this 4.7 kΩ part in the 0603 family.",
        positions: &[[0, 0], [1_650_000, 0]], pad: [800_000, 950_000], drill: 0,
    },
    Drawing {
        description: "100 nF capacitor",
        code: "C14663", mpn: "CC0603KRX7R9BB104", package: "0603",
        symbol: "Device:C", footprint: "Capacitor_SMD:C_0603_1608Metric", signals: &["Passive", "Passive"],
        pdf: "https://datasheet.lcsc.com/datasheet/pdf/23ccee80ee542e7cf156a772bb589942.pdf",
        digest: "61a606825ab314ea318cfb5362848a62fdffb851efa9818d642e9a541c56a648",
        page: 3, line: 0, title: "DIMENSION",
        basis: "The capacitor has two interchangeable ends. KiCad numbers the pads. The dimension table gives the DA 0603 body as 1.6 × 0.8 mm.",
        positions: &[[0, 0], [1_550_000, 0]], pad: [900_000, 950_000], drill: 0,
    },
    Drawing {
        description: "Red indicator LED",
        code: "C94869", mpn: "LTST-C190KRKT", package: "0603",
        symbol: "Device:LED", footprint: "LED_SMD:LED_0603_1608Metric", signals: &["K", "A"],
        pdf: "https://datasheet.lcsc.com/datasheet/pdf/327c012096cf0777f9485f1aab85d9c6.pdf",
        digest: "282d3d94ceb9ca4b2b929a4816edfcea35a17a0e55394d91d3c5b11f31e81aec",
        page: 2, line: 11, title: "Package  Dimensions",
        basis: "The drawing marks the cathode with a minus sign. KiCad assigns the cathode to pad 1 and the anode to pad 2.",
        positions: &[[0, 0], [1_575_000, 0]], pad: [875_000, 950_000], drill: 0,
    },
    Drawing {
        description: "Vertical 2-pin header, 2.54 mm pitch",
        code: "C2905434", mpn: "KH-2.54PH180-1X2P-L11.5", package: "Plugin,P=2.54mm",
        symbol: "Connector_Generic:Conn_01x02", footprint: "Connector_PinHeader_2.54mm:PinHeader_1x02_P2.54mm_Vertical", signals: &["Pin_1", "Pin_2"],
        pdf: "https://datasheet.lcsc.com/datasheet/pdf/fb28c8970380038cb9b16e54b65ed2fc.pdf",
        digest: "001f4bbb7eb27a0ffef5dd5b18d0ec1bda6f54b4ad6c8f9102d96cd07d52cbe4",
        page: 1, line: 0, title: "RECOMMEND P.C.B LAYOUT",
        basis: "The header has no key. The drawing specifies 2.54 mm spacing and 1.02 ± 0.05 mm holes. KiCad uses 1 mm holes and marks pad 1 with a square.",
        positions: &[[0, 0], [0, 2_540_000]], pad: [1_700_000, 1_700_000], drill: 1_000_000,
    },
    Drawing {
        description: "Vertical 4-pin header, 2.54 mm pitch",
        code: "C2905435", mpn: "KH-2.54PH180-1X4P-L11.5", package: "Plugin,P=2.54mm",
        symbol: "Connector_Generic:Conn_01x04", footprint: "Connector_PinHeader_2.54mm:PinHeader_1x04_P2.54mm_Vertical", signals: &["Pin_1", "Pin_2", "Pin_3", "Pin_4"],
        pdf: "https://datasheet.lcsc.com/datasheet/pdf/24e4870a97042626677cd3bafb8f315b.pdf",
        digest: "6c11078dacb13ca2d8672a61ff555c97ec2cfdc14a84b18e25b9577d3059b7b2",
        page: 1, line: 0, title: "RECOMMEND P.C.B LAYOUT",
        basis: "The header has no key. The drawing specifies 2.54 mm spacing and 1.02 ± 0.05 mm holes. KiCad uses 1 mm holes and marks pad 1 with a square.",
        positions: &[[0, 0], [0, 2_540_000], [0, 5_080_000], [0, 7_620_000]], pad: [1_700_000, 1_700_000], drill: 1_000_000,
    },
    Drawing {
        description: "Humidity and temperature sensor",
        code: "C2909890", mpn: "SHT40-AD1B-R2", package: "DFN-4-EP(1.5x1.5)",
        symbol: "Sensor_Humidity:SHT4x", footprint: "Sensor_Humidity:Sensirion_DFN-4_1.5x1.5mm_P0.8mm_SHT4x_NoCentralPad", signals: &["SDA", "SCL", "VDD", "VSS"],
        pdf: "https://sensirion.com/media/documents/33FD6951/6A7C10A0/HT_DS_Datasheet_SHT4x_V7.3.pdf",
        digest: "8db4a43f17149b76811cfb504caaeca4ef844ddc710cb9b45905c51c7ddfe3c2",
        page: 17, line: 0, title: "Pin assignment",
        basis: "Figure 18 assigns pin 1 SDA, pin 2 SCL, pin 3 VDD and pin 4 VSS. The die pad is not connected. No copper belongs under the sensor outside the four pads.",
        positions: &[[0, 0], [0, 800_000], [1_400_000, 800_000], [1_400_000, 0]], pad: [500_000, 300_000], drill: 0,
    },
];

pub(super) fn by_mpn(mpn: &str) -> Option<&'static Drawing> {
    REVIEWED.iter().find(|part| part.mpn == mpn)
}

impl Drawing {
    pub(super) fn check_footprint(&self, actual: &Footprint) -> Result<(), PlanError> {
        let attribute = if self.drill == 0 { PadAttrib::Smd } else { PadAttrib::Pth };
        let first = actual.pads.iter().find(|pad| pad.number == "1");
        let valid = actual.pads.len() == self.positions.len()
            && first.is_some_and(|first| self.positions.iter().enumerate().all(|(index, at)| {
                actual.pads.iter().find(|pad| pad.number == (index + 1).to_string()).is_some_and(|pad| {
                    pad.attribute == attribute && pad.size(F_CU) == V2::new(self.pad[0], self.pad[1])
                        && (self.drill == 0 || pad.padstack.drill.size == V2::new(self.drill, self.drill))
                        && pad.pos.x.checked_sub(first.pos.x) == Some(at[0])
                        && pad.pos.y.checked_sub(first.pos.y) == Some(at[1])
                })
            }));
        if valid {
            return Ok(());
        }
        Err(PlanError(format!("{} pads differ from the reviewed footprint.", self.mpn)))
    }

    pub(super) fn exact_copy(&self, pdf: &[u8]) -> bool {
        sha256_hex(pdf) == self.digest
    }

    pub(super) fn has_text(&self) -> bool {
        self.line != 0
    }

    pub(super) fn verify(&self, source: &Source) -> Result<(), PlanError> {
        if source.number.as_str() != self.code || source.package != self.package || source.symbol != self.symbol
            || source.footprint != self.footprint || source.filename != self.pdf || !self.exact_copy(source.pdf) {
            return Err(PlanError(format!("{} needs a fresh check of its package and manufacturer drawing.", self.mpn)));
        }
        Ok(())
    }

    pub(super) fn cite(&self, pin: &mut Pin) {
        pin.page = self.page;
        pin.line = self.line;
        pin.quote = self.title.into();
    }

    pub(super) fn confirms(&self, part: &Part, pin: &Pin, source: &str, line: Option<&str>) -> bool {
        let Ok(number) = pin.number.parse::<usize>() else { return false };
        let Some(&signal) = number.checked_sub(1).and_then(|index| self.signals.get(index)) else { return false };
        source == self.pdf && part.mpn == self.mpn && part.symbol == self.symbol && part.footprint == self.footprint
            && pin.signal == signal && pin.page == self.page && pin.line == self.line && pin.quote == self.title
            && (self.line == 0 || line == Some(self.title))
    }
}
