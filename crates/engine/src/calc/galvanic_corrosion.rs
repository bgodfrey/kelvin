// Port of KiCad 10.0.8 pcb_calculator/calculator_panels/panel_galvanic_corrosion.cpp.

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct CorrosionEntry {
    pub name: &'static str,
    pub symbol: &'static str,
    pub potential_v: f64,
}

const fn entry(name: &'static str, symbol: &'static str, potential_v: f64) -> CorrosionEntry {
    CorrosionEntry { name, symbol, potential_v }
}

pub const CORROSION_ENTRIES: [CorrosionEntry; 39] = [
    entry("Rhodium", "Rh", -0.60),
    entry("Platinum", "Pt", -0.57),
    entry("Palladium", "Pd", -0.50),
    entry("Gold", "Au", -0.44),
    entry("Stainless steel 316L", "X2CrNiMo17-12-2", -0.35),
    entry("Inconel", "Inconel", -0.35),
    entry("Indium", "In", -0.34),
    entry("Titanium, passive", "Ti", -0.32),
    entry("Stainless steel 18-9", "X8CrNiS18-9", -0.32),
    entry("Silver", "Ag", -0.22),
    entry("Mercury", "Hg", -0.22),
    entry("ENEPIG (Ni/Pd/Au)", "ENEPIG", -0.18),
    entry("ENIG (Ni/Au)", "ENIG", -0.15),
    entry("Nickel", "Ni", -0.14),
    entry("Carbon (Graphitic)", "C", -0.10),
    entry("Copper", "Cu", 0.00),
    entry("Copper-Aluminium", "CuAl10", 0.03),
    entry("Brass", "CuZn39Pb", 0.08),
    entry("Beryllium copper", "CuBe2", 0.15),
    entry("Lead-free Solder", "SAC305", 0.15),
    entry("Phosphor bronze", "CuSnP", 0.15),
    entry("Bronze", "CuSn12", 0.20),
    entry("Tin-Nickel (Sn/Ni)", "SnNi", 0.21),
    entry("Solder 63/37 (Eutectic)", "Sn63Pb37", 0.21),
    entry("Solder 60/40 (Leaded)", "Sn60Pb40", 0.22),
    entry("Tin", "Sn", 0.23),
    entry("Lead", "Pb", 0.27),
    entry("2xxx series Al alloy", "AlCu4Mg", 0.37),
    entry("Cast iron", "Fe-C-Si", 0.38),
    entry("Carbon steel", "Fe–C", 0.43),
    entry("Aluminium, chromated", "Al-Chromate", 0.50),
    entry("Aluminium, pure, passive", "Al", 0.52),
    entry("Cadmium", "Cd", 0.53),
    entry("Iron", "Fe", 0.535),
    entry("Chrome, passive", "Cr", 0.63),
    entry("Zinc", "Zn", 0.83),
    entry("Steel, zinc-plated", "Fe-Zn", 0.83),
    entry("Manganese", "Mn", 0.90),
    entry("Magnesium", "Mg", 1.38),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum CorrosionVerdict {
    SameMetal,
    WithinThreshold,
    RowIsMoreNoble,
    RowIsMoreAnodic,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CorrosionCell {
    pub difference_mv: f64,
    pub difference_mv_text: String,
    pub verdict: CorrosionVerdict,
    pub shade: i32,
}

pub fn corrosion_cell(row: &CorrosionEntry, column: &CorrosionEntry, threshold_mv: f64) -> CorrosionCell {
    let diff = row.potential_v - column.potential_v;
    let shade = (diff * 99.0).abs().round() as i32;
    let difference_mv_text = format!("{:.0}", diff * 1000.0);

    let verdict = if diff.abs() == 0.0 {
        CorrosionVerdict::SameMetal
    } else if (diff * 1000.0).abs().round() > threshold_mv {
        if diff > 0.0 {
            CorrosionVerdict::RowIsMoreNoble
        } else {
            CorrosionVerdict::RowIsMoreAnodic
        }
    } else {
        CorrosionVerdict::WithinThreshold
    };

    CorrosionCell {
        difference_mv: diff * 1000.0,
        difference_mv_text,
        verdict,
        shade,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn find(symbol: &str) -> &'static CorrosionEntry {
        CORROSION_ENTRIES.iter().find(|e| e.symbol == symbol).unwrap()
    }

    #[test]
    fn galvanic_cell_cases() {
        let cases: [(&str, fn()); 3] = [("mil_std_889_gold_against_aluminium_differs_by_nearly_one_volt", || {
                    let cell = corrosion_cell(find("Au"), find("Al"), 0.0);
                    assert_eq!(cell.difference_mv_text, "-960");
                    assert_eq!(cell.verdict, CorrosionVerdict::RowIsMoreAnodic);
                                        }),
            ("same_metal_pair_is_flagged_and_reads_zero", || {
                    let cell = corrosion_cell(find("Cu"), find("Cu"), 0.0);
                    assert_eq!(cell.verdict, CorrosionVerdict::SameMetal);
                    assert_eq!(cell.difference_mv_text, "0");
                                        }),
            ("pair_within_the_threshold_is_acceptable", || {
                    let cell = corrosion_cell(find("Sn"), find("Sn60Pb40"), 50.0);
                    assert_eq!(cell.difference_mv_text, "10");
                    assert_eq!(cell.verdict, CorrosionVerdict::WithinThreshold);
                    let strict = corrosion_cell(find("Sn"), find("Sn60Pb40"), 5.0);
                    assert_eq!(strict.verdict, CorrosionVerdict::RowIsMoreNoble);
                                        }),
        ];
        crate::test_ref::run_cases(&cases);
    }

    #[test]
    fn table_is_antisymmetric_in_potential_difference() {
        for a in &CORROSION_ENTRIES {
            for b in &CORROSION_ENTRIES {
                let ab = corrosion_cell(a, b, 0.0).difference_mv;
                let ba = corrosion_cell(b, a, 0.0).difference_mv;
                assert!((ab + ba).abs() < 1e-9);
            }
        }
    }

    #[test]
    fn potentials_are_sorted_from_noble_to_anodic() {
        let potentials: Vec<f64> = CORROSION_ENTRIES.iter().map(|e| e.potential_v).collect();
        assert!(potentials.windows(2).all(|w| w[0] <= w[1]));
    }
}
