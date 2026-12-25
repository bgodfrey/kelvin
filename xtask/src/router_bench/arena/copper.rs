use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::{AddAssign, Range};

use kelvin_engine::project::backup::sha256_hex;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Variant {
    All,
    Signals,
    Half,
}

impl Variant {
    pub(super) fn named(name: &str) -> Option<Variant> {
        [Variant::All, Variant::Signals, Variant::Half].into_iter().find(|variant| variant.name() == name)
    }

    pub(super) fn name(self) -> &'static str {
        match self {
            Variant::All => "all",
            Variant::Signals => "signals",
            Variant::Half => "half",
        }
    }
}

fn blocks(list: &str) -> impl Iterator<Item = Range<usize>> + '_ {
    let bytes = list.as_bytes();
    let (mut at, mut depth, mut start, mut quoted) = (0, 0_u32, 0, false);
    std::iter::from_fn(move || {
        while at < bytes.len() {
            let byte = bytes[at];
            at += 1;
            if quoted {
                match byte {
                    b'\\' => at += 1,
                    b'"' => quoted = false,
                    _ => {}
                }
                continue;
            }
            match byte {
                b'"' => quoted = true,
                b'(' => {
                    depth += 1;
                    if depth == 2 {
                        start = at - 1;
                    }
                }
                b')' => {
                    depth -= 1;
                    if depth == 1 {
                        return Some(start..at);
                    }
                }
                _ => {}
            }
        }
        None
    })
}

fn head(block: &str) -> &str {
    let inner = &block[1..];
    &inner[..inner.find(|c: char| c.is_whitespace() || c == '(' || c == ')').unwrap_or(inner.len())]
}

fn field<'a>(block: &'a str, name: &str) -> Option<&'a str> {
    blocks(block).map(|range| &block[range]).find(|child| head(child) == name).map(|child| child[1 + name.len()..child.len() - 1].trim())
}

fn is_copper(block: &str) -> bool {
    matches!(head(block), "segment" | "arc" | "via")
}

fn is_teardrop(block: &str) -> bool {
    head(block) == "zone" && field(block, "attr").is_some_and(|attr| attr.contains("(teardrop"))
}

fn net_of(block: &str) -> &str {
    field(block, "net").unwrap_or("\"\"")
}

fn rewrite<'a>(board: &'a str, mut change: impl FnMut(&'a str) -> Option<Cow<'a, str>>) -> String {
    let mut out = String::with_capacity(board.len());
    let mut copied = 0;
    for range in blocks(board) {
        let block = &board[range.clone()];
        match change(block) {
            Some(Cow::Borrowed(_)) => {}
            changed => {
                let gap = &board[copied..range.start];
                match changed {
                    Some(text) => {
                        out.push_str(gap);
                        out.push_str(&text);
                    }
                    None => out.push_str(gap.trim_end()),
                }
                copied = range.end;
            }
        }
    }
    out.push_str(&board[copied..]);
    out
}

pub(super) fn poured_nets(board: &str) -> BTreeSet<&str> {
    blocks(board).map(|range| &board[range]).filter(|block| head(block) == "zone" && !is_teardrop(block) && field(block, "keepout").is_none()).map(net_of).filter(|net| *net != "\"\"").collect()
}

fn in_locked_half(net: &str) -> bool {
    sha256_hex(net.as_bytes()).as_bytes()[0] % 2 == 0
}

pub(super) fn stripped(board: &str, variant: Variant) -> String {
    let poured = poured_nets(board);
    rewrite(board, |block| {
        if head(block) == "generated" || is_teardrop(block) {
            return None;
        }
        if !is_copper(block) {
            return Some(Cow::Borrowed(block));
        }
        let net = net_of(block);
        match variant {
            Variant::All => None,
            Variant::Signals => poured.contains(net).then_some(Cow::Borrowed(block)),
            Variant::Half if !in_locked_half(net) => None,
            Variant::Half if field(block, "locked").is_some() => Some(Cow::Borrowed(block)),
            Variant::Half => Some(Cow::Owned(format!("{}\n\t\t(locked yes)\n\t)", block[..block.len() - 1].trim_end()))),
        }
    })
}

pub(super) fn without_signs_of_origin(board: &str) -> String {
    rewrite(board, |block| {
        if is_copper(block) && field(block, "locked").is_some() {
            return Some(Cow::Owned(block.replace("(locked yes)", "")));
        }
        (!is_teardrop(block)).then_some(Cow::Borrowed(block))
    })
}

fn copper(board: &str) -> impl Iterator<Item = &str> {
    blocks(board).map(|range| &board[range]).filter(|block| is_copper(block))
}

pub(super) fn transplanted(input: &str, result: &str) -> Result<String, String> {
    let bare = rewrite(input, |block| (!is_copper(block)).then_some(Cow::Borrowed(block)));
    let end = bare.rfind(')').ok_or("the input board does not end")?;
    let mut out = bare[..end].trim_end().to_string();
    for block in copper(result) {
        if field(block, "net").is_some_and(|net| !net.starts_with('"')) {
            return Err("the result numbers its nets instead of naming them".to_string());
        }
        out.push_str("\n\t");
        out.push_str(block);
    }
    out.push_str("\n)\n");
    Ok(out)
}

fn shape(block: &str) -> String {
    blocks(block).map(|range| &block[range]).filter(|child| !matches!(head(child), "uuid" | "tstamp")).flat_map(str::split_whitespace).fold(head(block).to_string(), |out, word| out + " " + word)
}

pub(super) fn digest(board: &str) -> String {
    let mut shapes: Vec<String> = copper(board).map(shape).collect();
    shapes.sort_unstable();
    sha256_hex(shapes.join("\n").as_bytes())
}

pub(super) fn locked_and_missing(input: &str, result: &str) -> usize {
    let kept: BTreeSet<String> = copper(result).map(shape).collect();
    copper(input).filter(|block| field(block, "locked") == Some("yes")).filter(|block| !kept.contains(&shape(block))).count()
}

pub(super) fn only_nets(board: &str, nets: &BTreeSet<&str>) -> String {
    rewrite(board, |block| match head(block) {
        "segment" | "arc" | "via" | "zone" => nets.contains(net_of(block)).then_some(Cow::Borrowed(block)),
        "generated" | "group" => None,
        "footprint" => Some(Cow::Owned(rewrite(block, |child| {
            if head(child) != "pad" {
                return Some(Cow::Borrowed(child));
            }
            Some(Cow::Owned(rewrite(child, |part| (head(part) != "net" || nets.contains(part[4..part.len() - 1].trim())).then_some(Cow::Borrowed(part)))))
        }))),
        _ => Some(Cow::Borrowed(block)),
    })
}

pub(super) fn pads_by_net(board: &str) -> BTreeMap<&str, usize> {
    let mut found = BTreeMap::new();
    for footprint in blocks(board).map(|range| &board[range]).filter(|block| head(block) == "footprint") {
        for net in blocks(footprint).map(|range| &footprint[range]).filter(|child| head(child) == "pad").filter_map(|pad| field(pad, "net")) {
            *found.entry(net).or_insert(0) += 1;
        }
    }
    found
}

pub(super) fn copper_layers(board: &str) -> usize {
    field(board, "layers").map_or(0, |layers| layers.matches(".Cu\"").count())
}

#[derive(Default, Clone, Copy)]
pub(super) struct Amount {
    pub(super) vias: usize,
    pub(super) mm: f64,
}

impl AddAssign for Amount {
    fn add_assign(&mut self, other: Amount) {
        self.vias += other.vias;
        self.mm += other.mm;
    }
}

#[derive(Default)]
pub(super) struct Amounts {
    pub(super) total: Amount,
    pub(super) signals: Amount,
    pub(super) nets: BTreeMap<String, Amount>,
    pub(super) lengths: BTreeMap<String, f64>,
    pub(super) layers: BTreeMap<String, f64>,
}

fn point(block: &str, name: &str) -> Option<(f64, f64)> {
    let mut words = field(block, name)?.split_whitespace().map_while(|word| word.parse().ok());
    Some((words.next()?, words.next()?))
}

fn length(block: &str) -> f64 {
    let (Some(start), Some(end)) = (point(block, "start"), point(block, "end")) else { return 0.0 };
    let gap = |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).hypot(a.1 - b.1);
    let Some(mid) = point(block, "mid") else { return gap(start, end) };
    let (first, second, chord) = (gap(start, mid), gap(mid, end), gap(start, end));
    let area = ((mid.0 - start.0) * (end.1 - start.1) - (mid.1 - start.1) * (end.0 - start.0)).abs() / 2.0;
    if area < 1e-9 {
        return first + second;
    }
    let radius = first * second * chord / (4.0 * area);
    let turn = |chord: f64| 2.0 * radius * (chord / (2.0 * radius)).min(1.0).asin();
    turn(first) + turn(second)
}

pub(super) fn amounts(board: &str) -> Amounts {
    let poured = poured_nets(board);
    let mut found = Amounts::default();
    for block in copper(board) {
        let net = net_of(block);
        let part = if head(block) == "via" { Amount { vias: 1, mm: 0.0 } } else { Amount { vias: 0, mm: length(block) } };
        found.total += part;
        *found.lengths.entry(net.trim_matches('"').to_string()).or_default() += part.mm;
        if !poured.contains(net) {
            found.signals += part;
            *found.nets.entry(net.to_string()).or_default() += part;
        }
        if part.vias == 0 {
            *found.layers.entry(field(block, "layer").unwrap_or_default().trim_matches('"').to_string()).or_default() += part.mm;
        }
    }
    found
}
