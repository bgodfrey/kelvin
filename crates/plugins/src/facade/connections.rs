use std::collections::HashMap;
use std::num::NonZeroUsize;

use kelvin_engine::ax::{Glob, Kind, Query};
use kelvin_engine::core::Engine;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::Failure;
use crate::policy::{Permission, Permissions};

const NAME: &str = "kelvin.connections";

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Source {
    Schematic,
    Board,
}

#[derive(Default, Deserialize)]
#[serde(untagged)]
enum Filter {
    #[default]
    #[serde(skip)]
    Any,
    One(String),
    Many(Vec<String>),
}

impl Filter {
    fn patterns(&self, key: &str) -> Result<Vec<Glob<'_>>, Failure> {
        let names: Vec<_> = match self {
            Self::Any => return Ok(Vec::new()),
            Self::One(s) if key == "ref" => s.split(',').map(str::trim).collect(),
            Self::One(s) => vec![s.as_str()],
            Self::Many(rows) => rows.iter().map(String::as_str).collect(),
        };
        if names.is_empty() || names.iter().any(|s| s.trim().is_empty()) {
            return Err(Failure::new(
                "bad arguments",
                NAME,
                format!("{key} needs one or more nonempty globs"),
                r#"Use kelvin.connections({ref:["U1","J*"]}) or omit the filter."#,
            ));
        }
        Ok(names.into_iter().map(Glob).collect())
    }
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Options {
    source: Option<Source>,
    #[serde(rename = "ref")]
    reference: Filter,
    net: Filter,
    max_ends: Option<NonZeroUsize>,
}

#[derive(Serialize)]
struct Trace<'a> {
    net: &'a str,
    ends: Vec<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    more: Option<usize>,
}

pub(crate) fn trace(
    engine: &Engine,
    permissions: &Permissions,
    args: Value,
) -> Result<Value, Failure> {
    let options: Options = super::parse(NAME, args)?;
    let open = engine.design();
    let plain = if open.schematic.is_none() && open.board.is_some() { Source::Board } else { Source::Schematic };
    let (source, need, label) = match options.source.unwrap_or(plain) {
        Source::Schematic => (Kind::Pin, Permission::SchematicRead, "pin"),
        Source::Board => (Kind::Pad, Permission::BoardRead, "pad"),
    };
    permissions.require(need, NAME)?;
    let refs = options.reference.patterns("ref")?;
    let nets = options.net.patterns("net")?;
    let query = Query {
        kind: Some(source),
        fields: vec![label.to_owned(), "net".into(), "ref".into()],
        net: match nets.as_slice() {
            [one] => Some(one.0.to_owned()),
            _ => None,
        },
        limit: Some(usize::MAX),
        ..Query::default()
    };
    let found = engine
        .ax()
        .find(&query)
        .map_err(|err| super::failed(NAME, err))?;
    let mut indices = HashMap::new();
    let mut groups = Vec::new();
    for row in &found.rows {
        let Some(net) = row.text("net").filter(|s| !s.is_empty()) else {
            continue;
        };
        if nets.len() > 1 && !nets.iter().any(|pattern| pattern.matches(net)) {
            continue;
        }
        let index = *indices.entry(net).or_insert_with(|| {
            groups.push((net, Vec::new()));
            groups.len() - 1
        });
        let reference = row
            .text("ref")
            .expect("pad and pin rows carry the reference");
        let requested = refs.is_empty() || refs.iter().any(|p| p.matches(reference));
        groups[index]
            .1
            .push((requested, row.text(label).expect("an endpoint has a name")));
    }
    let mut traces = Vec::new();
    for (net, mut ends) in groups {
        if !ends.iter().any(|(yes, _)| *yes) {
            continue;
        }
        let more = options
            .max_ends
            .map(NonZeroUsize::get)
            .filter(|&cap| ends.len() > cap)
            .map(|cap| {
                let remaining = ends.len() - cap;
                ends.sort_by_key(|(requested, _)| !requested);
                ends.truncate(cap);
                remaining
            });
        traces.push(Trace {
            net,
            ends: ends.into_iter().map(|(_, name)| name).collect(),
            more,
        });
    }
    Ok(super::plain(traces))
}
