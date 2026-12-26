// Port of KiCad 10.0.8 pcbnew/pcb_io/eagle/pcb_io_eagle.cpp: ERULES.

use crate::pcb::units::mils_to_iu;

use super::parser::*;
use super::xml::XmlNode;

#[derive(Debug, Clone)]
pub(super) struct Erules {
    pub ps_elongation_long: i32,
    pub ps_elongation_offset: i32,
    pub mv_stop_frame: f64,
    pub mv_cream_frame: f64,
    pub ml_min_stop_frame: i32,
    pub ml_max_stop_frame: i32,
    pub ml_min_cream_frame: i32,
    pub ml_max_cream_frame: i32,
    pub ps_top: i32,
    pub ps_bottom: i32,
    pub ps_first: i32,
    pub sr_roundness: f64,
    pub sr_min_roundness: i32,
    pub sr_max_roundness: i32,
    pub rv_pad_top: f64,
    pub rl_min_pad_top: f64,
    pub rl_max_pad_top: f64,
    pub rl_min_pad_inner: f64,
    pub rl_max_pad_inner: f64,
    pub rl_min_pad_bottom: f64,
    pub rl_max_pad_bottom: f64,
    pub rv_via_outer: f64,
    pub rl_min_via_outer: f64,
    pub rl_max_via_outer: f64,
    pub md_wire_wire: f64,
    pub md_copper_dimension: f64,
}

impl Default for Erules {
    fn default() -> Erules {
        Erules {
            ps_elongation_long: 100,
            ps_elongation_offset: 0,
            mv_stop_frame: 1.0,
            mv_cream_frame: 0.0,
            ml_min_stop_frame: mils_to_iu(4.0),
            ml_max_stop_frame: mils_to_iu(4.0),
            ml_min_cream_frame: 0,
            ml_max_cream_frame: 0,
            ps_top: PAD_UNDEF,
            ps_bottom: PAD_UNDEF,
            ps_first: PAD_UNDEF,
            sr_roundness: 0.0,
            sr_min_roundness: 0,
            sr_max_roundness: 0,
            rv_pad_top: 0.25,
            rl_min_pad_top: f64::from(mils_to_iu(10.0)),
            rl_max_pad_top: f64::from(mils_to_iu(20.0)),
            rl_min_pad_inner: 0.0,
            rl_max_pad_inner: 0.0,
            rl_min_pad_bottom: 0.0,
            rl_max_pad_bottom: 0.0,
            rv_via_outer: 0.25,
            rl_min_via_outer: f64::from(mils_to_iu(10.0)),
            rl_max_via_outer: f64::from(mils_to_iu(20.0)),
            md_wire_wire: 0.0,
            md_copper_dimension: 0.0,
        }
    }
}

fn parse_eagle(distance: &str) -> Result<i32> {
    let unit = if distance.contains("mil") { EagleUnit::Mil } else { EagleUnit::Mm };
    Ok(Ecoord::parse(distance, unit)?.to_pcb_units())
}

impl Erules {
    pub(super) fn parse(&mut self, rules: &XmlNode) -> Result<()> {
        let double = |value: &str, target: &mut f64| {
            if let Some(v) = to_c_double(value) {
                *target = v;
            }
        };
        for child in rules.children.iter().filter(|c| c.name == "param") {
            let value = child.attr("value");
            match child.attr("name") {
                "psElongationLong" => self.ps_elongation_long = atoi(value),
                "psElongationOffset" => self.ps_elongation_offset = atoi(value),
                "mvStopFrame" => double(value, &mut self.mv_stop_frame),
                "mvCreamFrame" => double(value, &mut self.mv_cream_frame),
                "mlMinStopFrame" => self.ml_min_stop_frame = parse_eagle(value)?,
                "mlMaxStopFrame" => self.ml_max_stop_frame = parse_eagle(value)?,
                "mlMinCreamFrame" => self.ml_min_cream_frame = parse_eagle(value)?,
                "mlMaxCreamFrame" => self.ml_max_cream_frame = parse_eagle(value)?,
                "srRoundness" => double(value, &mut self.sr_roundness),
                "srMinRoundness" => self.sr_min_roundness = parse_eagle(value)?,
                "srMaxRoundness" => self.sr_max_roundness = parse_eagle(value)?,
                "psTop" => self.ps_top = atoi(value),
                "psBottom" => self.ps_bottom = atoi(value),
                "psFirst" => self.ps_first = atoi(value),
                "rvPadTop" => double(value, &mut self.rv_pad_top),
                "rlMinPadTop" => self.rl_min_pad_top = f64::from(parse_eagle(value)?),
                "rlMaxPadTop" => self.rl_max_pad_top = f64::from(parse_eagle(value)?),
                "rlMinPadInner" => self.rl_min_pad_inner = f64::from(parse_eagle(value)?),
                "rlMaxPadInner" => self.rl_max_pad_inner = f64::from(parse_eagle(value)?),
                "rlMinPadBottom" => self.rl_min_pad_bottom = f64::from(parse_eagle(value)?),
                "rlMaxPadBottom" => self.rl_max_pad_bottom = f64::from(parse_eagle(value)?),
                "rvViaOuter" => double(value, &mut self.rv_via_outer),
                "rlMinViaOuter" => self.rl_min_via_outer = f64::from(parse_eagle(value)?),
                "rlMaxViaOuter" => self.rl_max_via_outer = f64::from(parse_eagle(value)?),
                "mdWireWire" => self.md_wire_wire = f64::from(parse_eagle(value)?),
                "mdCopperDimension" => self.md_copper_dimension = f64::from(parse_eagle(value)?),
                _ => {}
            }
        }
        Ok(())
    }
}
