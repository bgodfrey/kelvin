use std::time::SystemTime;

use super::{
    BTreeMap, Datasheet, Evidence, Intent, Library, Offer, Plan, PlanError, unique, valid,
};
use crate::parts::{
    Fetcher, PartNumber,
    datasheet::text,
    fetch::{Freshness, Request},
    jlc,
};
use crate::project::platform::LocalTime;
use serde_json::{Value, json};

pub enum Quote<'a> {
    Live(&'a Fetcher),
    Saved {
        response: &'a [u8],
        observed: SystemTime,
    },
}

pub struct Source<'a> {
    pub reference: &'a str,
    pub mpn: &'a str,
    pub package: &'a str,
    pub symbol: &'a str,
    pub footprint: &'a str,
    pub number: PartNumber,
    pub pdf: &'a [u8],
    pub filename: &'a str,
    pub quote: Quote<'a>,
}

pub struct Checked {
    pub evidence: Evidence,
    pub bom_csv: String,
    pub has_saved_quotes: bool,
}

fn date(time: SystemTime) -> String {
    let t = LocalTime::at(time);
    format!("{:04}-{:02}-{:02}", t.year, t.month, t.day)
}

fn offer(s: &Source, quantity: u32) -> Result<(Offer, u64), PlanError> {
    let number = &s.number;
    let missing = |why: &str| PlanError(format!("{} {number}: {why}", s.mpn));
    let fetched;
    let (bytes, observed, kind) = match &s.quote {
        Quote::Saved { response, observed } => (*response, *observed, "Saved"),
        Quote::Live(client) => {
            if crate::offline::network_is_forbidden() {
                return Err(missing("live lookup unavailable offline"));
            }
            let body = json!({"keyword":number.as_str(),"pageSize":10,"currentPage":1}).to_string();
            let client = Fetcher {
                cache: client.cache.clone(),
                refresh: true,
            };
            let (_, result) = client
                .fetch(
                    &format!("data/{number}.json"),
                    "JLCPCB quote",
                    Freshness::Day,
                    || Ok(Request::PostJson(jlc::SEARCH_URL, &body)),
                    |b| jlc::parse_search(b, "JLCPCB quote"),
                )
                .map_err(|e| missing(&e.to_string()))?;
            if result.stale_since.is_some() {
                return Err(missing("stale fallback"));
            }
            fetched = result.bytes;
            (fetched.as_slice(), SystemTime::now(), "Live")
        }
    };
    if !observed.elapsed().is_ok_and(|age| age.as_secs() < 86400) {
        return Err(missing("quote expired or future dated"));
    }
    let search = jlc::parse_search(bytes, "JLCPCB quote").map_err(|e| missing(&e.to_string()))?;
    let part = unique(
        search.parts.iter().filter(|p| p.number == number.as_str()),
        "catalog entry",
        number.as_str(),
    )?;
    if part.mpn != s.mpn || part.package != s.package {
        return Err(missing("MPN or package mismatch"));
    }
    let stock = u32::try_from(part.stock).map_err(|_| missing("stock overflow"))?;
    if stock < quantity {
        return Err(missing("insufficient stock"));
    }
    let root: Value = serde_json::from_slice(bytes).map_err(|e| missing(&e.to_string()))?;
    let rows = root["data"]["componentPageInfo"]["list"]
        .as_array()
        .ok_or_else(|| missing("missing list"))?;
    let row = unique(
        rows.iter()
            .filter(|r| r["componentCode"] == number.as_str()),
        "price record",
        number.as_str(),
    )?;
    let bad = || missing("invalid price tier");
    let mut tiers = BTreeMap::new();
    for t in row["componentPrices"].as_array().ok_or_else(bad)? {
        let start = t["startNumber"]
            .as_u64()
            .filter(|n| *n > 0)
            .ok_or_else(bad)?;
        if tiers.insert(start, t).is_some() {
            return Err(bad());
        }
    }
    let (&tier, t) = tiers
        .range(..=u64::from(quantity))
        .next_back()
        .ok_or_else(|| missing("no applicable tier"))?;
    if let Some(end) = t.get("endNumber") {
        let open = end.as_i64() == Some(-1) && tiers.last_key_value().is_some_and(|(&last, _)| last == tier);
        if !open && end.as_u64().ok_or_else(bad)? < u64::from(quantity) {
            return Err(bad());
        }
    }
    let micros = t["productPrice"].as_f64().ok_or_else(bad)? * 1e6;
    if !(1.0..=9007199254740991.0).contains(&micros) || (micros.round() - micros).abs() > 1e-6 {
        return Err(bad());
    }
    Ok((
        Offer {
            mpn: s.mpn.into(),
            source: format!("{kind} JLCPCB {number}"),
            date: date(observed),
            stock,
            quantity,
            currency: "USD".into(),
            unit_price_micros: micros.round() as u64,
        },
        tier,
    ))
}

pub fn check(
    plan: &Plan,
    sources: &[Source],
    libraries: Vec<Library>,
    intent: Vec<Intent>,
) -> Result<Checked, PlanError> {
    if sources.len() != plan.parts.len() || plan.quantity == 0 {
        return Err(PlanError(
            "Expected one source per reference and positive quantity".into(),
        ));
    }
    let mut groups = BTreeMap::new();
    for p in &plan.parts {
        let s = unique(
            sources.iter().filter(|s| s.reference == p.reference),
            "source",
            &p.reference,
        )?;
        if s.mpn != p.mpn
            || s.symbol != p.symbol
            || s.footprint != p.footprint
            || !valid(s.package)
            || !valid(s.mpn)
        {
            return Err(PlanError(format!(
                "{} differs from pinned source",
                p.reference
            )));
        }
        let (first, refs) = groups.entry(s.mpn).or_insert((s, Vec::new()));
        let same = match (&first.quote, &s.quote) {
            (Quote::Live(_), Quote::Live(_)) => true,
            (
                Quote::Saved {
                    response: a,
                    observed: x,
                },
                Quote::Saved {
                    response: b,
                    observed: y,
                },
            ) => a == b && x == y,
            _ => false,
        };
        if !same
            || first.number.as_str() != s.number.as_str()
            || first.package != s.package
            || first.symbol != s.symbol
            || first.footprint != s.footprint
            || first.pdf != s.pdf
            || first.filename != s.filename
        {
            return Err(PlanError(format!("Conflicting sources for {}", s.mpn)));
        }
        refs.push(s.reference);
    }
    let mut evidence = Evidence {
        quantity: plan.quantity,
        libraries,
        intent,
        datasheets: vec![],
        offers: vec![],
    };
    let mut bom_csv = String::from(
        "References,MPN,Package,Footprint,Quantity,Stock,Tier,Currency,Unit price,Total,Source,Date\r\n",
    );
    let mut has_saved_quotes = false;
    for (mpn, (s, refs)) in groups {
        let quantity = u32::try_from(refs.len())
            .ok()
            .and_then(|n| n.checked_mul(plan.quantity))
            .ok_or_else(|| PlanError(format!("{mpn} quantity overflow")))?;
        let drawing = super::drawings::by_mpn(mpn);
        if let Some(record) = drawing {
            record.verify(s)?;
        }
        let pages = if drawing.is_some_and(|record| !record.has_text()) {
            Vec::new()
        } else {
            text::pages(s.pdf).map_err(|e| PlanError(format!("{mpn}: {e}")))?.iter().map(text::Page::text).collect::<Vec<_>>()
        };
        for key in [mpn, s.package].into_iter().filter(|_| drawing.is_none()) {
            if !pages.iter().any(|page| {
                page.split(|c: char| !c.is_alphanumeric() && !"-_/+".contains(c))
                    .any(|word| word == key)
            }) {
                return Err(PlanError(format!("{} lacks exact {key}", s.filename)));
            }
        }
        evidence.datasheets.push(Datasheet {
            mpn: mpn.into(),
            symbol: s.symbol.into(),
            footprint: s.footprint.into(),
            source: s.filename.into(),
            date: date(SystemTime::now()),
            pages,
            drawing,
        });
        let (o, tier) = offer(s, quantity)?;
        has_saved_quotes |= matches!(s.quote, Quote::Saved { .. });
        let money = |n: u128| format!("{}.{:06}", n / 1000000, n % 1000000);
        let unit = u128::from(o.unit_price_micros);
        let fields = [
            refs.join(" "),
            mpn.into(),
            s.package.into(),
            s.footprint.into(),
            quantity.to_string(),
            o.stock.to_string(),
            tier.to_string(),
            o.currency.clone(),
            money(unit),
            money(unit * u128::from(quantity)),
            o.source.clone(),
            o.date.clone(),
        ];
        bom_csv.push_str(
            &fields
                .iter()
                .map(|v| format!("\"{}\"", v.replace('"', "\"\"")))
                .collect::<Vec<_>>()
                .join(","),
        );
        bom_csv.push_str("\r\n");
        evidence.offers.push(o);
    }
    plan.check(&evidence)?;
    Ok(Checked {
        evidence,
        bom_csv,
        has_saved_quotes,
    })
}
