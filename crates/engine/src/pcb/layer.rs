// Port of KiCad 10.0.8 include/layer_ids.h, common/lset.cpp and include/layer_range.h.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PcbLayerId(pub i32);

pub const UNDEFINED_LAYER: PcbLayerId = PcbLayerId(-1);
pub const F_CU: PcbLayerId = PcbLayerId(0);
pub const B_CU: PcbLayerId = PcbLayerId(2);
pub const IN1_CU: PcbLayerId = PcbLayerId(4);
pub const IN15_CU: PcbLayerId = PcbLayerId(32);
pub const IN30_CU: PcbLayerId = PcbLayerId(62);
pub const F_MASK: PcbLayerId = PcbLayerId(1);
pub const B_MASK: PcbLayerId = PcbLayerId(3);
pub const F_SILKS: PcbLayerId = PcbLayerId(5);
pub const B_SILKS: PcbLayerId = PcbLayerId(7);
pub const F_ADHES: PcbLayerId = PcbLayerId(9);
pub const B_ADHES: PcbLayerId = PcbLayerId(11);
pub const F_PASTE: PcbLayerId = PcbLayerId(13);
pub const B_PASTE: PcbLayerId = PcbLayerId(15);
pub const DWGS_USER: PcbLayerId = PcbLayerId(17);
pub const CMTS_USER: PcbLayerId = PcbLayerId(19);
pub const ECO1_USER: PcbLayerId = PcbLayerId(21);
pub const ECO2_USER: PcbLayerId = PcbLayerId(23);
pub const EDGE_CUTS: PcbLayerId = PcbLayerId(25);
pub const MARGIN: PcbLayerId = PcbLayerId(27);
pub const B_CRTYD: PcbLayerId = PcbLayerId(29);
pub const F_CRTYD: PcbLayerId = PcbLayerId(31);
pub const B_FAB: PcbLayerId = PcbLayerId(33);
pub const F_FAB: PcbLayerId = PcbLayerId(35);
pub const RESCUE: PcbLayerId = PcbLayerId(37);
pub const USER_1: PcbLayerId = PcbLayerId(39);
pub const PCB_LAYER_ID_COUNT: i32 = 128;
pub const MAX_CU_LAYERS: i32 = 32;

impl PcbLayerId {
    pub fn is_copper(self) -> bool {
        self.0 >= 0 && self.0 & 1 == 0 && self.0 < PCB_LAYER_ID_COUNT
    }

    pub fn is_external_copper(self) -> bool {
        self == F_CU || self == B_CU
    }

    pub fn is_back(self) -> bool {
        matches!(self, B_CU | B_MASK | B_SILKS | B_ADHES | B_PASTE | B_CRTYD | B_FAB)
    }

    pub fn is_front(self) -> bool {
        matches!(self, F_CU | F_MASK | F_SILKS | F_ADHES | F_PASTE | F_CRTYD | F_FAB)
    }

    pub fn name(self) -> String {
        let fixed = match self {
            F_CU => "F.Cu",
            B_CU => "B.Cu",
            B_ADHES => "B.Adhes",
            F_ADHES => "F.Adhes",
            B_PASTE => "B.Paste",
            F_PASTE => "F.Paste",
            B_SILKS => "B.SilkS",
            F_SILKS => "F.SilkS",
            B_MASK => "B.Mask",
            F_MASK => "F.Mask",
            DWGS_USER => "Dwgs.User",
            CMTS_USER => "Cmts.User",
            ECO1_USER => "Eco1.User",
            ECO2_USER => "Eco2.User",
            EDGE_CUTS => "Edge.Cuts",
            MARGIN => "Margin",
            F_CRTYD => "F.CrtYd",
            B_CRTYD => "B.CrtYd",
            F_FAB => "F.Fab",
            B_FAB => "B.Fab",
            RESCUE => "Rescue",
            _ if self.0 < 0 => "UNDEFINED",
            _ if self.0 & 1 == 1 => return format!("User.{}", (self.0 - RESCUE.0) / 2),
            _ => return format!("In{}.Cu", (self.0 - B_CU.0) / 2),
        };
        fixed.to_string()
    }

    pub fn standard_name(self) -> String {
        let fixed = match self {
            B_ADHES => "B.Adhesive",
            F_ADHES => "F.Adhesive",
            B_SILKS => "B.Silkscreen",
            F_SILKS => "F.Silkscreen",
            DWGS_USER => "User.Drawings",
            CMTS_USER => "User.Comments",
            ECO1_USER => "User.Eco1",
            ECO2_USER => "User.Eco2",
            F_CRTYD => "F.Courtyard",
            B_CRTYD => "B.Courtyard",
            _ => return self.name(),
        };
        fixed.to_string()
    }

    pub fn name_to_layer(name: &str) -> Option<PcbLayerId> {
        PcbLayerId::numbered_by_name(name).filter(|layer| layer.0 < PCB_LAYER_ID_COUNT)
    }

    pub(super) fn numbered_by_name(name: &str) -> Option<PcbLayerId> {
        let fixed = [
            F_CU, B_CU, F_ADHES, B_ADHES, F_PASTE, B_PASTE, F_SILKS, B_SILKS, F_MASK, B_MASK, DWGS_USER, CMTS_USER,
            ECO1_USER, ECO2_USER, EDGE_CUTS, MARGIN, F_CRTYD, B_CRTYD, F_FAB, B_FAB, RESCUE,
        ];
        if let Some(layer) = fixed.into_iter().find(|l| l.name() == name) {
            return Some(layer);
        }
        let numbered = |first: PcbLayerId, number: &str| {
            let offset = number.parse::<i32>().ok().filter(|n| *n > 0)?;
            Some(PcbLayerId(first.0.wrapping_add((offset - 1).wrapping_mul(2)))).filter(|layer| layer.0 >= 0)
        };
        if let Some(layer) = name.strip_prefix("User.").and_then(|number| numbered(USER_1, number)) {
            return Some(layer);
        }
        let rest = name.strip_prefix("In")?;
        numbered(IN1_CU, &rest[..rest.char_indices().rev().nth(2).map_or(0, |(at, _)| at)])
    }
}

pub fn copper_stack(copper_layer_count: i32) -> Vec<PcbLayerId> {
    let count = copper_layer_count.max(2);
    let mut layers = vec![F_CU];
    layers.extend((0..count - 2).map(|i| PcbLayerId(IN1_CU.0 + 2 * i)));
    layers.push(B_CU);
    layers
}

pub fn is_copper_layer_lower_than(a: PcbLayerId, b: PcbLayerId) -> bool {
    if a == b {
        false
    } else if a == B_CU {
        true
    } else if b == B_CU {
        false
    } else {
        a.0 > b.0
    }
}

#[derive(Debug, Clone)]
pub struct LayerSeq(u128);

impl Iterator for LayerSeq {
    type Item = PcbLayerId;

    fn next(&mut self) -> Option<PcbLayerId> {
        let layer = Lset(self.0).first();
        self.0 &= self.0.wrapping_sub(1);
        (layer != UNDEFINED_LAYER).then_some(layer)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let count = self.0.count_ones() as usize;
        (count, Some(count))
    }
}

impl ExactSizeIterator for LayerSeq {}

impl DoubleEndedIterator for LayerSeq {
    fn next_back(&mut self) -> Option<PcbLayerId> {
        let bit = self.0.checked_ilog2()?;
        self.0 ^= 1 << bit;
        Some(PcbLayerId(bit as i32))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Lset(pub u128);

impl Lset {
    pub const EMPTY: Lset = Lset(0);

    pub fn of(layers: &[PcbLayerId]) -> Lset {
        let mut set = Lset(0);
        for layer in layers {
            set.set(*layer);
        }
        set
    }

    pub fn contains(self, layer: PcbLayerId) -> bool {
        layer.0 >= 0 && layer.0 < PCB_LAYER_ID_COUNT && self.0 & (1u128 << layer.0) != 0
    }

    pub fn set(&mut self, layer: PcbLayerId) -> &mut Lset {
        if layer.0 >= 0 && layer.0 < PCB_LAYER_ID_COUNT {
            self.0 |= 1u128 << layer.0;
        }
        self
    }

    pub fn reset(&mut self, layer: PcbLayerId) -> &mut Lset {
        if layer.0 >= 0 && layer.0 < PCB_LAYER_ID_COUNT {
            self.0 &= !(1u128 << layer.0);
        }
        self
    }

    pub fn count(self) -> u32 {
        self.0.count_ones()
    }

    pub fn any(self) -> bool {
        self.0 != 0
    }

    pub fn and(self, other: Lset) -> Lset {
        Lset(self.0 & other.0)
    }

    pub fn or(self, other: Lset) -> Lset {
        Lset(self.0 | other.0)
    }

    pub fn without(self, other: Lset) -> Lset {
        Lset(self.0 & !other.0)
    }

    pub fn all_cu_mask(copper_layer_count: i32) -> Lset {
        let mut set = Lset::of(&[F_CU, B_CU]);
        for inner in 0..copper_layer_count.max(2) - 2 {
            set.set(PcbLayerId(IN1_CU.0 + 2 * inner));
        }
        set
    }

    pub fn all_cu() -> Lset {
        Lset::all_cu_mask(MAX_CU_LAYERS)
    }

    pub fn internal_cu() -> Lset {
        Lset::all_cu().without(Lset::of(&[F_CU, B_CU]))
    }

    pub fn clear_non_copper_layers(self) -> Lset {
        Lset(self.0 & (u128::MAX / 3))
    }

    pub fn copper_only(self) -> Lset {
        self.and(Lset::all_cu())
    }

    pub fn user_defined_layers() -> Lset {
        let mut set = Lset(0);
        let mut layer = USER_1.0;
        while layer < PCB_LAYER_ID_COUNT {
            set.set(PcbLayerId(layer));
            layer += 2;
        }
        set
    }

    pub fn seq(self) -> LayerSeq {
        LayerSeq(self.0)
    }

    pub fn seq_of(self, order: &[PcbLayerId]) -> Vec<PcbLayerId> {
        order.iter().copied().filter(|l| self.contains(*l)).collect()
    }

    pub fn cu_stack(self) -> Vec<PcbLayerId> {
        let mut layers = Vec::new();
        if self.contains(F_CU) {
            layers.push(F_CU);
        }
        let mut layer = IN1_CU.0;
        while layer < PCB_LAYER_ID_COUNT {
            if self.contains(PcbLayerId(layer)) {
                layers.push(PcbLayerId(layer));
            }
            layer += 2;
        }
        if self.contains(B_CU) {
            layers.push(B_CU);
        }
        layers
    }

    pub fn tech_and_user_ui_order(self) -> Vec<PcbLayerId> {
        let mut layers = self.seq_of(&[
            F_ADHES, B_ADHES, F_PASTE, B_PASTE, F_SILKS, B_SILKS, F_MASK, B_MASK, DWGS_USER, CMTS_USER, ECO1_USER, ECO2_USER,
            EDGE_CUTS, MARGIN, F_CRTYD, B_CRTYD, F_FAB, B_FAB,
        ]);
        let mut layer = USER_1.0;
        while layer < PCB_LAYER_ID_COUNT {
            if self.contains(PcbLayerId(layer)) {
                layers.push(PcbLayerId(layer));
            }
            layer += 2;
        }
        layers
    }

    pub fn ui_order(self) -> Vec<PcbLayerId> {
        let mut layers = self.cu_stack();
        layers.extend(self.tech_and_user_ui_order());
        layers
    }

    pub fn front_mask() -> Lset {
        Lset::of(&[F_SILKS, F_MASK, F_ADHES, F_PASTE, F_CRTYD, F_FAB, F_CU])
    }

    pub fn back_mask() -> Lset {
        Lset::of(&[B_SILKS, B_MASK, B_ADHES, B_PASTE, B_CRTYD, B_FAB, B_CU])
    }

    pub fn first(self) -> PcbLayerId {
        if self.0 == 0 { UNDEFINED_LAYER } else { PcbLayerId(self.0.trailing_zeros() as i32) }
    }

    pub fn fmt_hex(self) -> String {
        let nibbles = (PCB_LAYER_ID_COUNT as usize).div_ceil(4);
        let mut text = String::new();
        for nibble in (0..nibbles).rev() {
            text.push(char::from_digit(((self.0 >> (nibble * 4)) & 0xf) as u32, 16).expect("a nibble"));
            if nibble > 0 && nibble % 8 == 0 {
                text.push('_');
            }
        }
        text
    }
}

pub fn parse_hex_bits(text: &str, bit_count: u32) -> Option<u128> {
    if text.is_empty() {
        return None;
    }
    let mut bits = 0u128;
    let mut bit = 0;
    for c in text.bytes().rev() {
        if c == b'_' {
            continue;
        }
        let Some(nibble) = (c as char).to_digit(16) else {
            break;
        };
        for index in 0..4 {
            if bit < bit_count && nibble & (1 << index) != 0 {
                bits |= 1 << bit;
            }
            if bit < bit_count {
                bit += 1;
            }
        }
        if bit >= bit_count {
            break;
        }
    }
    Some(bits)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayerType {
    Undefined,
    Signal,
    Power,
    Mixed,
    Jumper,
    Aux,
    Front,
    Back,
}

impl LayerType {
    pub fn parse(text: &str) -> LayerType {
        match text {
            "signal" => LayerType::Signal,
            "power" => LayerType::Power,
            "mixed" => LayerType::Mixed,
            "jumper" => LayerType::Jumper,
            "auxiliary" => LayerType::Aux,
            "front" => LayerType::Front,
            "back" => LayerType::Back,
            _ => LayerType::Undefined,
        }
    }

    pub fn show(self) -> &'static str {
        match self {
            LayerType::Power => "power",
            LayerType::Mixed => "mixed",
            LayerType::Jumper => "jumper",
            LayerType::Aux => "auxiliary",
            LayerType::Front => "front",
            LayerType::Back => "back",
            LayerType::Signal | LayerType::Undefined => "signal",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_layer_number_past_the_layer_set_is_a_load_error_not_a_panic() {
        let board = |layers: &str| crate::pcb::parse_board(&format!("(kicad_pcb (version 20241229) (generator \"test\") (layers {layers}))"));
        let four = |inner: &str| format!("(0 \"F.Cu\" signal) (4 \"{inner}\" signal) (6 \"In2.Cu\" signal) (2 \"B.Cu\" signal)");
        assert!(board(&four("In40.Cu")).is_ok());
        assert!(board(&four("In62.Cu")).is_ok());
        assert!(board(&four("In63.Cu")).is_err());
        assert!(board(&four("In100.Cu")).is_err());
        let many = |count: usize| board(&(0..count).map(|index| format!("({index} \"c{index}\" signal)")).collect::<String>());
        assert!(many(64).is_ok());
        assert!(many(66).is_err());
        assert_eq!(PcbLayerId::name_to_layer("In2000000000.Cu"), None);
        assert_eq!(PcbLayerId::name_to_layer("User.2000000000"), None);
    }

    #[test]
    fn a_non_ascii_inner_layer_name_loses_three_characters_not_three_bytes() {
        assert_eq!(PcbLayerId::name_to_layer("In\u{e9}\u{e9}"), None);
        assert_eq!(PcbLayerId::name_to_layer("In2\u{e9}.C"), Some(PcbLayerId(6)));
    }

}
