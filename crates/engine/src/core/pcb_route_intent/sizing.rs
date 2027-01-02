use super::*;
use crate::calc::{electrical_spacing_iec60664 as iec, track_width, via_size};
use crate::pcb::board_stackup::{board_stackup, copper_default_thickness};
use crate::pcb::layer::{B_CU, F_CU, PcbLayerId};

#[derive(Debug, Default)]
pub(super) struct Sizing {
    pub(super) current_a: Option<f64>,
    pub(super) min_vias_per_jump: Option<u32>,
    pub(super) clearance_nm: Option<i32>,
    pub(super) widths: BTreeMap<PcbLayerId, i32>,
}

fn spacing(volts: f64) -> Option<i32> {
    let rms = volts.abs();
    let impulse = iec::rated_impulse_withstand_voltage_v(iec::OvervoltageCategory::OvII, rms)?;
    let result = iec::compute(&iec::Iec60664Input {
        pollution_degree: iec::PollutionDegree::Pd2,
        material_group: iec::MaterialGroup::MgIIIa,
        insulation_type: iec::InsulationType::Basic,
        field: iec::Field::Inhomogeneous,
        altitude_m: 2000.0,
        transient_overvoltage_kv: impulse / 1000.0,
        peak_voltage_kv: rms * std::f64::consts::SQRT_2 / 1000.0,
        rms_voltage_v: rms,
        pcb_material: true,
    });
    Some((result.creepage_mm?.max(result.clearance_mm?) * 1e6).ceil() as i32)
}

fn amperes(value: &str) -> Option<f64> {
    let suffix = value.trim().strip_suffix('A')?;
    let (amount, scale) = suffix.strip_suffix('m').map_or((suffix, 1.0), |n| (n, 0.001));
    let amps = amount.trim().parse::<f64>().ok()? * scale;
    (amps.is_finite() && amps > 0.0).then_some(amps)
}

fn ratings(board: &Board, parts: &Parts) -> BTreeMap<i32, (u8, f64, String)> {
    let mut found = BTreeMap::new();
    for (i, fp) in board.footprints.iter().enumerate() {
        let field = |name| fp.field_by_name(name).and_then(|at| amperes(&fp.fields[at].text.base.text));
        let fuse = fp.reference().trim_end_matches(|c: char| c.is_ascii_digit()) == "F";
        let connector = parts.is(i, Class::Connector);
        for pad in fp.pads.iter().filter(|p| p.net > 0) {
            let (rank, amps) = if pad.pin_type == "power_out" {
                (3, field("Output Current"))
            } else if connector {
                (2, field("Current per Pin").or_else(|| field("Current Rating")))
            } else if fuse {
                (1, field("Current Rating").or_else(|| amperes(fp.value())))
            } else {
                continue;
            };
            if let Some(amps) = amps {
                let rating = (rank, amps, fp.reference().to_owned());
                let entry = found.entry(pad.net).or_insert_with(|| rating.clone());
                if rating > *entry {
                    *entry = rating;
                }
            }
        }
    }
    found
}

pub(super) fn apply(board: &Board, inputs: &RouterInputs, parts: &Parts, nets: &mut BTreeMap<i32, NetIntent>, args: &Args) -> Result<(), CommandError> {
    let guard_widths = args.declares("retry") && (args.bool("retry") || args.opt_texts("nets").is_some());
    let selected = if guard_widths && args.opt_texts("nets").is_some() {
        Some(super::super::pcb_route_protect::nets(board, args, "nets")?)
    } else {
        None
    };
    let classes = NetSettings::load(inputs.project_file(), &board.legacy);
    let stackup = board_stackup(board);
    let ratings = ratings(board, parts);
    for net in nets.values_mut().filter(|net| !net.demoted) {
        let class = classes.effective_net_class(&net.name);
        if guard_widths && !net.skip && selected.as_ref().is_none_or(|nets| nets.contains(&net.net))
            && let (Some(mate), Some(width), Some(target)) = (net.pair_mate, net.width_nm, class.diff_pair_width.value)
            && width < target && class.sets_pair_sizes(&classes.default_net_class)
        {
            return Err(CommandError::argument("intent_overrides", format!(
                "{} and {} use a {} mm pair width. Requesting {} mm can change impedance. Remove width_mm from pair overrides and retry with pairs:true. Only use soft:true to allow narrowing and relax plane protection on that net.",
                net.name, board.net_name(mate), f64::from(target) / 1e6, f64::from(width) / 1e6,
            )));
        }
        if net.role == NetRole::HighVoltage {
            let voltage = net.voltage.unwrap_or(230.0);
            net.sizing.clearance_nm = spacing(voltage).map(|nm| nm.max(class.clearance.get()));
            net.evidence.push(Evidence {
                source: "spacing",
                detail: format!("IEC 60664, {voltage} V RMS, larger of clearance and creepage as copper spacing"),
                weight: 1.0,
            });
            continue;
        }
        if !matches!(net.role, NetRole::Ground | NetRole::Power | NetRole::SwitchNode) {
            continue;
        }
        let current = *net.sizing.current_a.get_or_insert_with(|| {
            if let Some((_, amps, reference)) = ratings.get(&net.net) {
                net.evidence.push(Evidence {
                    source: "footprint",
                    detail: format!("{reference} rated {amps} A"),
                    weight: 0.75,
                });
                return *amps;
            }
            net.evidence.push(Evidence {
                source: "default",
                detail: "default current of 1 A".into(),
                weight: 0.0,
            });
            1.0
        });
        let via = via_size::calculate(&via_size::ViaSizeInput {
            hole_diameter_m: f64::from(class.via_drill.get()) / 1e9,
            pad_diameter_m: f64::from(class.via_diameter.get()) / 1e9,
            ..Default::default()
        });
        if via.estimated_ampacity_a > 0.0 {
            net.sizing.min_vias_per_jump = Some((current / via.estimated_ampacity_a).ceil().max(1.0) as u32);
        }
        if net.width_nm.is_some() || !class.is_default() {
            continue;
        }
        for layer in board.enabled_layers.cu_stack() {
            let thickness = stackup
                .items
                .iter()
                .find(|item| item.layer == layer)
                .and_then(|item| item.sublayers.first())
                .map(|s| s.thickness)
                .filter(|&t| t > 0)
                .unwrap_or_else(copper_default_thickness);
            let width = if net.role == NetRole::SwitchNode {
                500_000
            } else {
                let m = track_width::calculate_width_m(current, f64::from(thickness) / 1e9, 10.0, layer != F_CU && layer != B_CU);
                ((m * 1e9).ceil() as i32).clamp(300_000, 1_500_000)
            };
            net.sizing.widths.insert(layer, width.max(class.track_width.get()));
        }
    }
    Ok(())
}

impl NetIntent {
    pub(in crate::core) fn vias(&self) -> u32 {
        self.sizing.min_vias_per_jump.unwrap_or(1)
    }

    pub(in crate::core) fn preferred(&self, layer: PcbLayerId, base: i32) -> i32 {
        self.width(base.max(self.sizing.widths.get(&layer).copied().unwrap_or_default()))
    }

    pub(in crate::core) fn high_voltage_spacing(&self) -> Option<i32> {
        self.sizing.clearance_nm.filter(|_| self.role == NetRole::HighVoltage && !self.demoted)
    }

    fn needs_confirmation(&self) -> bool {
        self.role == NetRole::HighVoltage && !self.hard && !self.demoted
    }
}

impl DesignIntent {
    pub(in crate::core) fn blocking(&self) -> Vec<Value> {
        self.nets
            .values()
            .filter(|n| n.needs_confirmation())
            .map(|n| json!({"net":n.name,"reason":format!("may carry {} V; confirm or demote", n.voltage.unwrap_or(230.0))}))
            .collect()
    }

    pub(in crate::core) fn clearance_rules(&self, args: &Args) -> Result<String, CommandError> {
        let confirmed = args.opt_texts("confirm_hv").unwrap_or_default();
        let mut rules = BTreeMap::<i32, Vec<&str>>::new();
        let mut pending = Vec::new();
        for net in self.nets.values().filter(|net| net.role == NetRole::HighVoltage && !net.demoted) {
            if net.needs_confirmation() && !confirmed.contains(&net.name) {
                pending.push(net.name.as_str());
                continue;
            }
            if net.name.contains(['*', '?', '\'', '"', '\\', '\n', '\r']) {
                return Err(CommandError::Refused(format!("cannot express a literal clearance rule for {:?}", net.name)));
            }
            let clearance = net
                .sizing
                .clearance_nm
                .ok_or_else(|| CommandError::Refused(format!("no spacing value for {}", net.name)))?;
            rules.entry(clearance).or_default().push(&net.name);
        }
        if !pending.is_empty() {
            return Err(CommandError::argument(
                "confirm_hv",
                format!("confirm or demote these possible high-voltage nets: {}; confirm_hv: [names] keeps IEC 60664 spacing around them, intent_overrides: [{{net, soft: true}}] keeps only the project's own rules", pending.join(", ")),
            ));
        }
        let mut extra = String::new();
        for (nm, names) in rules {
            let when = names
                .iter()
                .map(|name| format!("A.NetName == '{name}' || B.NetName == '{name}'"))
                .collect::<Vec<_>>()
                .join(" || ");
            extra.push_str(&format!(
                "\n(rule \"Routing clearance {nm}\" (constraint clearance (min {:.6}mm)) (condition \"{when}\"))\n",
                f64::from(nm) / 1e6
            ));
        }
        Ok(extra)
    }
}
