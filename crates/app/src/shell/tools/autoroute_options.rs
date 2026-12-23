use std::collections::BTreeSet;

use kelvin_engine::kiid::Kiid;
use serde_json::{Value, json};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Scope {
    Whole,
    Selected,
    Nets(BTreeSet<String>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Favour {
    FewerVias,
    Balanced,
    ShorterTracks,
}

impl Favour {
    pub(super) fn via_cost(self) -> i64 {
        match self {
            Favour::FewerVias => 60_000_000,
            Favour::Balanced => 30_000_000,
            Favour::ShorterTracks => 12_000_000,
        }
    }

    pub(super) fn index(self) -> usize {
        match self {
            Favour::FewerVias => 0,
            Favour::Balanced => 1,
            Favour::ShorterTracks => 2,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Limit {
    None,
    Minute,
    FiveMinutes,
    QuarterHour,
}

impl Limit {
    pub(super) fn seconds(self) -> i64 {
        match self {
            Limit::None => 0,
            Limit::Minute => 60,
            Limit::FiveMinutes => 300,
            Limit::QuarterHour => 900,
        }
    }

    pub(super) fn index(self) -> usize {
        match self {
            Limit::None => 0,
            Limit::Minute => 1,
            Limit::FiveMinutes => 2,
            Limit::QuarterHour => 3,
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct Options {
    pub(super) scope: Scope,
    pub(super) intent: super::autoroute_intent::Choices,
    pub(super) preset: Option<usize>,
    pub(super) limit_set: bool,
    pub(super) check_set: bool,
    pub(super) shove: bool,
    pub(super) pairs: bool,
    pub(super) vias: bool,
    pub(super) favour: Favour,
    pub(super) limit: Limit,
    pub(super) preview: bool,
    pub(super) full_check: bool,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            intent: Default::default(),
            preset: None,
            limit_set: false,
            check_set: false,
            scope: Scope::Whole,
            shove: false,
            pairs: false,
            vias: true,
            favour: Favour::Balanced,
            limit: Limit::None,
            preview: true,
            full_check: true,
        }
    }
}

impl Options {
    pub(super) fn scope_arguments(&self, selected: &[Kiid]) -> Value {
        match &self.scope {
            Scope::Whole => json!({}),
            Scope::Selected => json!({ "items": selected.iter().map(Kiid::to_string).collect::<Vec<_>>() }),
            Scope::Nets(nets) => json!({ "nets": nets.iter().collect::<Vec<_>>() }),
        }
    }

    pub(super) fn arguments(&self, selected: &[Kiid]) -> Value {
        let mut args = self.scope_arguments(selected);
        self.intent.apply(&mut args);
        if let Some(index) = self.preset {
            args["preset"] = json!(["fast", "balanced", "thorough"][index]);
        }
        if self.shove {
            args["shove"] = Value::Bool(true);
        }
        if self.pairs {
            args["pairs"] = Value::Bool(true);
        }
        if !self.vias {
            args["vias"] = Value::Bool(false);
        }
        if self.favour != Favour::Balanced {
            args["via_cost"] = json!(self.favour.via_cost());
        }
        if self.limit_set || self.limit != Limit::None {
            args["max_seconds"] = json!(self.limit.seconds());
        }
        if self.check_set || !self.full_check {
            args["check"] = json!(if self.full_check { "full" } else { "fast" });
        }
        args
    }
}
