use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::ax::review::{Class, DecouplingPair, Parts, Rail, Rails, decoupling_pairs, ground_named, interface_of, is_crystal, limit_of, volts_of};
use crate::ax::{Names, pad_label};
use crate::font::strings::unescape_string;
use crate::pcb::board::Board;
use crate::pcb::board_connected_item::ItemRef;
use crate::pcb::drc::dp_suffix::match_dp_suffix;
use crate::pcb::layer::PcbLayerId;
use crate::pcb::net_settings::NetSettings;
use crate::project::backup::sha256_hex;

use super::args::Args;
use super::pcb_route::RouterInputs;
use super::pcb_route_auto::{Connection, planes};
use super::{CommandError, Design};

mod evidence;
mod guard;
mod merge;
mod reply;
mod rules;
mod sizing;

pub(super) use guard::Guard;

pub(super) fn rule_constrained_nets(design: &Design, project: Option<&crate::project::Project>, board: &Board) -> BTreeSet<i32> {
    let inputs = RouterInputs::of(design, project, None, None);
    let classes = NetSettings::load(inputs.project_file(), &board.legacy);
    rules::read(board, &inputs, &classes).into_keys().collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Ord, PartialOrd)]
#[serde(rename_all = "snake_case")]
pub(super) enum NetRole {
    Ground,
    Power,
    DiffPair,
    Clock,
    HighSpeedBus,
    ResetStrap,
    Signal,
    AnalogSensitive,
    SwitchNode,
    HighVoltage,
    RfProtected,
}

#[derive(Debug, Serialize)]
struct Evidence {
    source: &'static str,
    detail: String,
    weight: f32,
}

#[derive(Debug)]
pub(super) struct NetIntent {
    pub(super) net: i32,
    name: String,
    pub(super) role: NetRole,
    confidence: f32,
    evidence: Vec<Evidence>,
    tier: u8,
    pub(super) protect: bool,
    pub(super) skip: bool,
    pub(super) pair_mate: Option<i32>,
    pub(super) max_skew_nm: Option<i64>,
    pub(super) forbid_plane_split: bool,
    voltage: Option<f64>,
    pub(super) hard: bool,
    pub(super) min_width_nm: Option<i32>,
    pub(super) width_nm: Option<i32>,
    pub(super) layers: Option<Vec<PcbLayerId>>,
    sizing: sizing::Sizing,
    demoted: bool,
}

#[derive(Debug)]
pub(super) struct DesignIntent {
    nets: BTreeMap<i32, NetIntent>,
    pub(super) decoupling: Vec<DecouplingPair>,
    board_only: bool,
    overridden: Vec<String>,
    pub(super) revision: String,
}

impl DesignIntent {
    pub(super) fn get(&self, net: i32) -> Option<&NetIntent> {
        self.nets.get(&net)
    }

    pub(super) fn tier(&self, connection: &Connection) -> (u8, i64, i32) {
        if super::pcb_route_auto::planes::is_drop(connection) {
            return (0, 0, connection.net);
        }
        let pad = |item| match item {
            ItemRef::Pad { footprint, pad } => Some((footprint as usize, pad as usize)),
            _ => None,
        };
        if let (Some(a), Some(b)) = (pad(connection.source), pad(connection.target)) {
            if let Some(pair) = self.decoupling.iter().find(|p| {
                (p.ic_pad == a && p.cap_pad == b)
                    || (p.ic_pad == b && p.cap_pad == a)
                    || (connection.net == p.ground && ((p.ic_pad.0, p.cap_pad.0) == (a.0, b.0) || (p.ic_pad.0, p.cap_pad.0) == (b.0, a.0)))
            }) {
                return (0, pair.distance_nm, connection.net);
            }
        }
        (self.get(connection.net).map_or(4, |intent| intent.tier), 0, 0)
    }

    pub(super) fn read(design: &Design, inputs: &RouterInputs, args: &Args) -> Result<Option<Arc<Self>>, CommandError> {
        if args.declares("intent") && !args.bool("intent") {
            if args.opt_json("intent_overrides").is_some() || args.opt_text("intent_rev").is_some() {
                return Err(CommandError::argument("intent", "enable intent to use overrides or a revision".into()));
            }
            return Ok(None);
        }
        let board = design.pcb();
        let mut rails = Rails::of(design, board);
        let buses = evidence::resolved_evidence(design, board, &mut rails);
        let parts = Parts::of(design, &Names::for_design(design), board);
        let mut nets = evidence::infer(design, inputs, board, &rails, &parts, &buses);
        let overridden = merge::apply(board, &mut nets, args.opt_json("intent_overrides"))?;
        for row in nets.values() {
            rails.of[row.net as usize] = match row.role {
                NetRole::Ground => Rail::Ground,
                NetRole::Power => Rail::Power(row.voltage),
                NetRole::HighVoltage => rails.rail(row.net),
                _ => Rail::Signal,
            };
        }
        let decoupling = decoupling_pairs(board, &rails, &parts);
        sizing::apply(board, inputs, &parts, &mut nets, args)?;
        let mut intent = Self { nets, decoupling, board_only: design.schematic.is_none(), overridden, revision: String::new() };
        let table = intent.table(board);
        let digest = serde_json::to_vec(&(&table, intent.pairs(board), args.opt_json("intent_overrides"))).map_err(|e| CommandError::Refused(e.to_string()))?;
        intent.revision = sha256_hex(&digest)[..12].to_string();
        if args.declares("intent_rev") && args.opt_text("intent_rev").is_some_and(|rev| rev != intent.revision) {
            return Err(CommandError::Refused(
                serde_json::json!({"kind":"stale_intent","intent_rev":intent.revision,"next":"board.autoroute_intent"}).to_string(),
            ));
        }
        Ok(Some(Arc::new(intent)))
    }
}

impl NetIntent {
    pub(super) fn inferred_role(&self) -> bool {
        !self.evidence.iter().any(|e| matches!(e.source, "override" | "dru_rule" | "netclass"))
    }

    pub(super) fn width(&self, class: i32) -> i32 {
        self.width_nm.unwrap_or(class).max(self.min_width_nm.unwrap_or_default())
    }
}

#[cfg(test)]
mod tests;
