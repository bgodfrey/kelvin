use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::AtomicBool;

use kelvin_engine::core::Engine;
use kelvin_engine::datasheet_check::sheets;
use kelvin_engine::fab::parts_order::{self as order, Order, Supply};
use kelvin_engine::parts::Fetcher;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::error::Failure;
use crate::host::parse;
use crate::policy::{Permission, Permissions};

const MOST_LINES: usize = 80;
const NEXT: &str = "Offer a replacement for each short part, each part that is going out of production, and each costly line with an equal, cheaper part: kelvin.order.swap({parts, to, why}). A basic part has no fee; every other part type adds $3 at JLCPCB. Search with kelvin.parts.search or the web. Compare pins, package and ratings with the datasheet first. Change nothing: the person picks in Kelvin.";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Boards {
    boards: u32,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Offer {
    parts: Vec<String>,
    to: String,
    why: String,
}

type Work = Box<dyn FnOnce(&AtomicBool) -> Result<Value, Failure> + Send>;

fn failed(op: &str, cause: String) -> Failure {
    Failure::new("the order check stopped", op, cause, "read the message and call again")
}

fn allowed(permissions: &Permissions, project: &Path) -> bool {
    permissions.has(Permission::Network) || permissions.level().is_some() && sheets::downloads_allowed(project)
}

fn refused(op: &str) -> Failure {
    Failure::new("the user has not allowed lookups", op, "Kelvin may not look up stock and prices for this project yet", "end your turn: Kelvin shows the user a button that allows it. Say what you checked without it")
}

fn money(usd: f64) -> f64 {
    (usd * 10_000.0).round() / 10_000.0
}

fn cents(usd: f64) -> f64 {
    (usd * 100.0).round() / 100.0
}

fn listed(order: &Order) -> Value {
    let none = |_: usize| false;
    let short: BTreeMap<usize, u64> = order.short(order.boards, &none).into_iter().map(|short| (short.line, short.need)).collect();
    let mut rows: Vec<(bool, f64, Value)> = order.lines.iter().enumerate().map(|(index, line)| {
        let need = order.need(&line.number, order.boards, &none);
        let mut row = json!({ "parts": line.parts, "value": line.value, "number": line.number, "need": need });
        let mut cost = 0.0;
        match &line.supply {
            Some(supply) => {
                let each = supply.each(need);
                cost = each.unwrap_or_default() * need as f64;
                for (key, value) in [("mpn", json!(supply.mpn)), ("package", json!(supply.package)), ("stock", json!(supply.stock)), ("each", json!(each.map(money))), ("cost", json!(cents(cost))), ("basic", json!(supply.basic))] {
                    row[key] = value;
                }
                if short.contains_key(&index) {
                    row["short"] = json!(true);
                }
            }
            None => row["not_at_lcsc"] = json!(true),
        }
        (short.contains_key(&index) || line.supply.is_none(), cost, row)
    }).collect();
    rows.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.total_cmp(&a.1)));
    let more = rows.len().saturating_sub(MOST_LINES);
    let mut reply = json!({
        "boards": order.boards, "parts_cost": cents(order.cost(order.boards, &none)),
        "lines": rows.into_iter().take(MOST_LINES).map(|(_, _, row)| row).collect::<Vec<_>>(), "no_number": order.unnumbered,
        "swaps": order.swaps.iter().map(|swap| json!({ "parts": swap.parts, "to": swap.to.number })).collect::<Vec<_>>(), "next": NEXT,
    });
    if more > 0 {
        reply["cheaper_lines_left_out"] = json!(more);
    }
    reply
}

fn check(engine: &Engine, permissions: &Permissions, args: Boards) -> Result<Work, Failure> {
    const OP: &str = "kelvin.order.check";
    permissions.require(Permission::BoardRead, OP)?;
    let project = engine.design().dir.clone();
    let order = Order::of(engine, args.boards).map_err(|cause| failed(OP, cause))?;
    if !allowed(permissions, &project) {
        order.save(&project).map_err(|cause| failed(OP, cause))?;
        return Err(refused(OP));
    }
    Ok(Box::new(move |stop| {
        let order = order.look_up(&Fetcher::for_user(), stop).and_then(|order| order.save(&project).map(|()| order)).map_err(|cause| failed(OP, cause))?;
        Ok(listed(&order))
    }))
}

fn swap(engine: &Engine, permissions: &Permissions, args: Offer) -> Result<Work, Failure> {
    const OP: &str = "kelvin.order.swap";
    permissions.require(Permission::BoardRead, OP)?;
    let project = engine.design().dir.clone();
    if !allowed(permissions, &project) {
        return Err(refused(OP));
    }
    let why = args.why.trim().to_owned();
    if why.is_empty() {
        return Err(Failure::new("bad arguments", OP, "`why` is empty", "say in one plain sentence why this part is the better one"));
    }
    let mut order = order::load(&project).map_err(|cause| failed(OP, cause))?.filter(|order| order.allowed)
        .ok_or_else(|| Failure::new("no order check", OP, "there is no order check of this board yet", "call kelvin.order.check({boards: 30}) first"))?;
    Ok(Box::new(move |_| {
        let to: Supply = order::supply(&Fetcher::for_user(), &args.to).map_err(|cause| failed(OP, cause))?
            .ok_or_else(|| Failure::new("no such part", OP, format!("LCSC does not list {}", args.to), "search with kelvin.parts.search"))?;
        let index = order.offer(args.parts, to, why).map_err(|cause| failed(OP, cause))?;
        order.save(&project).map_err(|cause| failed(OP, cause))?;
        let swap = &order.swaps[index];
        let mut reply = json!({ "offered": swap.to.mpn, "package": swap.to.package, "stock": swap.to.stock, "saves": cents(order.saving(index, order.boards)) });
        if !swap.same_package {
            reply["check"] = json!("the package is named differently from the present one; compare the two footprints");
        }
        Ok(reply)
    }))
}

pub(crate) fn begin(op: &str, engine: &Engine, permissions: &Permissions, args: Value) -> Option<Result<Work, Failure>> {
    Some(match op {
        "order_check" => parse(op, args).and_then(|args| check(engine, permissions, args)),
        "order_swap" => parse(op, args).and_then(|args| swap(engine, permissions, args)),
        _ => return None,
    })
}
