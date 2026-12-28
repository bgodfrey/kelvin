use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::core::Engine;
use crate::parts::jlc::{PartData, part_data};
use crate::parts::{Fetcher, PartNumber};

use super::assembly::parts;

pub const EXTENDED_FEE: f64 = 3.0;
pub const MOST_BOARDS: u32 = 10_000;
const FILE: [&str; 2] = [".kelvin", "order.json"];
const AT_ONCE: usize = 8;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Supply {
    pub number: String,
    pub mpn: String,
    pub maker: String,
    pub package: String,
    pub stock: u64,
    pub basic: bool,
    pub prices: Vec<(u64, f64)>,
}

impl From<PartData> for Supply {
    fn from(data: PartData) -> Supply {
        Supply { number: data.number, mpn: data.mpn, maker: data.manufacturer, package: data.package, stock: data.stock, basic: data.basic, prices: data.prices }
    }
}

impl Supply {
    pub fn each(&self, count: u64) -> Option<f64> {
        self.prices.iter().rev().find(|(from, _)| *from <= count).or(self.prices.first()).map(|(_, price)| *price)
    }

    fn cost(&self, count: u64) -> f64 {
        self.each(count).unwrap_or_default() * count as f64 + if self.basic { 0.0 } else { EXTENDED_FEE }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Line {
    pub parts: Vec<String>,
    pub value: String,
    pub number: String,
    pub supply: Option<Supply>,
}

impl Line {
    pub fn name(&self) -> &str {
        self.supply.as_ref().map(|supply| supply.mpn.as_str()).filter(|name| !name.is_empty()).unwrap_or(&self.value)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Swap {
    pub parts: Vec<String>,
    pub from: String,
    pub to: Supply,
    pub why: String,
    pub same_package: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Order {
    pub at: u64,
    pub boards: u32,
    pub allowed: bool,
    pub lines: Vec<Line>,
    pub swaps: Vec<Swap>,
    pub unnumbered: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Short {
    pub line: usize,
    pub need: u64,
    pub stock: u64,
}

type Basket<'a> = BTreeMap<&'a str, (u64, Option<&'a Supply>)>;

impl Order {
    pub fn of(engine: &Engine, boards: u32) -> Result<Order, String> {
        if boards == 0 || boards > MOST_BOARDS {
            return Err(format!("boards is a whole number from 1 to {MOST_BOARDS}"));
        }
        let (path, board) = engine.design().board.as_ref().ok_or("The project has no board to order.")?;
        let mut lines: Vec<Line> = Vec::new();
        let mut unnumbered = Vec::new();
        for part in parts(board, path).into_iter().filter(|part| !part.dnp && !part.excluded_from_bom && part.has_pads) {
            let Some(number) = [&part.lcsc, &part.mpn].into_iter().find_map(|text| PartNumber::parse(text).ok()) else {
                unnumbered.push(part.reference);
                continue;
            };
            match lines.iter_mut().find(|line| line.number == number.as_str() && line.value == part.value) {
                Some(line) => line.parts.push(part.reference),
                None => lines.push(Line { parts: vec![part.reference], value: part.value, number: number.as_str().to_owned(), supply: None }),
            }
        }
        let known = load(&engine.design().dir)?.map(|order| order.swaps).unwrap_or_default();
        let mut order = Order { at: now(), boards, allowed: false, lines, swaps: Vec::new(), unnumbered };
        order.swaps = known.into_iter().filter(|swap| swap.parts.iter().all(|part| order.line_of(part).is_some_and(|line| line.number == swap.from))).collect();
        Ok(order)
    }

    pub fn look_up(mut self, fetcher: &Fetcher, stop: &AtomicBool) -> Result<Order, String> {
        let numbers: Vec<String> = self.lines.iter().map(|line| line.number.clone()).chain(self.swaps.iter().map(|swap| swap.to.number.clone())).collect::<BTreeSet<_>>().into_iter().collect();
        let next = AtomicUsize::new(0);
        let looked = |found: &mut Vec<Result<(usize, Option<Supply>), String>>| {
            while !stop.load(Ordering::Relaxed)
                && let index = next.fetch_add(1, Ordering::Relaxed)
                && let Some(number) = numbers.get(index)
            {
                found.push(supply(fetcher, number).map(|supply| (index, supply)));
            }
        };
        let found: Vec<_> = std::thread::scope(|scope| {
            let workers: Vec<_> = (0..AT_ONCE.min(numbers.len())).map(|_| scope.spawn(|| {
                let mut found = Vec::new();
                looked(&mut found);
                found
            })).collect();
            workers.into_iter().flat_map(|worker| worker.join().expect("a part lookup does not panic")).collect()
        });
        if stop.load(Ordering::Relaxed) {
            return Err("The part lookup was stopped.".to_owned());
        }
        let known: BTreeMap<&str, Supply> = found.into_iter().collect::<Result<Vec<_>, _>>()?.into_iter().filter_map(|(index, supply)| Some((numbers[index].as_str(), supply?))).collect();
        for line in &mut self.lines {
            line.supply = known.get(line.number.as_str()).cloned();
        }
        self.swaps.retain_mut(|swap| known.get(swap.to.number.as_str()).map(|supply| swap.to = supply.clone()).is_some());
        self.allowed = true;
        Ok(self)
    }

    pub fn line_of(&self, part: &str) -> Option<&Line> {
        self.lines.iter().find(|line| line.parts.iter().any(|known| known == part))
    }

    fn basket<'a>(&'a self, boards: u32, taken: &dyn Fn(usize) -> bool) -> Basket<'a> {
        let mut basket = Basket::new();
        for line in &self.lines {
            for part in &line.parts {
                let swap = self.swaps.iter().enumerate().find(|(index, swap)| swap.parts.contains(part) && taken(*index)).map(|(_, swap)| swap);
                let (number, supply) = swap.map_or((line.number.as_str(), line.supply.as_ref()), |swap| (swap.to.number.as_str(), Some(&swap.to)));
                basket.entry(number).or_insert((0, supply)).0 += u64::from(boards);
            }
        }
        basket
    }

    pub fn cost(&self, boards: u32, taken: &dyn Fn(usize) -> bool) -> f64 {
        self.basket(boards, taken).values().filter_map(|(count, supply)| Some(supply.as_ref()?.cost(*count))).sum()
    }

    pub fn saving(&self, swap: usize, boards: u32) -> f64 {
        self.cost(boards, &|_| false) - self.cost(boards, &|index| index == swap)
    }

    pub fn short(&self, boards: u32, taken: &dyn Fn(usize) -> bool) -> Vec<Short> {
        let basket = self.basket(boards, taken);
        self.lines.iter().enumerate().filter_map(|(line, known)| {
            let (need, supply) = basket.get(known.number.as_str())?;
            let stock = supply.as_ref()?.stock;
            (stock < *need).then_some(Short { line, need: *need, stock })
        }).collect()
    }

    pub fn need(&self, number: &str, boards: u32, taken: &dyn Fn(usize) -> bool) -> u64 {
        self.basket(boards, taken).get(number).map_or(0, |(need, _)| *need)
    }

    pub fn offer(&mut self, mut named: Vec<String>, to: Supply, why: String) -> Result<usize, String> {
        named.sort();
        named.dedup();
        let first = named.first().ok_or("Name at least one part in `parts`.")?;
        let line = self.line_of(first).ok_or_else(|| format!("{first} is not a part with an LCSC number in this order."))?;
        if let Some(other) = named.iter().find(|part| !line.parts.contains(part)) {
            return Err(format!("{other} is not the same part as {first}. Offer each part on its own."));
        }
        if to.number == line.number {
            return Err(format!("{first} already is {}.", to.number));
        }
        let package = |text: &str| text.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_ascii_uppercase();
        let swap = Swap { same_package: line.supply.as_ref().is_some_and(|supply| package(&supply.package) == package(&to.package)), from: line.number.clone(), parts: named, to, why };
        self.swaps.retain(|known| !known.parts.iter().any(|part| swap.parts.contains(part)));
        self.swaps.push(swap);
        let index = self.swaps.len() - 1;
        let to = &self.swaps[index].to;
        let need = self.need(&to.number, self.boards, &|other| other == index);
        if to.stock < need {
            return Err(format!("LCSC has {} of {} and {} boards need {need}. Find another part.", to.stock, to.number, self.boards));
        }
        Ok(index)
    }

    pub fn save(&self, project: &Path) -> Result<(), String> {
        let path = file(project);
        let folder = path.parent().expect("the file has a folder");
        let refused = |error: std::io::Error| format!("{}: {error}", path.display());
        if folder.is_symlink() || path.is_symlink() {
            return Err(format!("{} is a link to another place, so Kelvin leaves it alone.", path.display()));
        }
        std::fs::create_dir_all(folder).map_err(refused)?;
        crate::atomic_file::write(&path, &serde_json::to_vec_pretty(self).expect("an order serializes")).map_err(refused)
    }
}

pub fn dollars(usd: f64) -> String {
    format!("${usd:.2}")
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs())
}

fn file(project: &Path) -> PathBuf {
    project.join(FILE[0]).join(FILE[1])
}

pub fn load(project: &Path) -> Result<Option<Order>, String> {
    let path = file(project);
    match std::fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map(Some).map_err(|error| format!("{}: {error}", path.display())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("{}: {error}", path.display())),
    }
}

pub fn supply(fetcher: &Fetcher, number: &str) -> Result<Option<Supply>, String> {
    let number = PartNumber::parse(number).map_err(|error| error.to_string())?;
    Ok(part_data(fetcher, &number).map_err(|error| error.to_string())?.map(|(data, _, _)| Supply::from(data)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn savings_and_shortages_count_a_shared_part_number_once() {
        let supply = |number: &str, stock, basic, prices: &[(u64, f64)]| Supply { number: number.into(), mpn: number.into(), maker: String::new(), package: "0603".into(), stock, basic, prices: prices.to_vec() };
        let line = |part: &str, supply: &Supply| Line { parts: vec![part.into()], value: part.into(), number: supply.number.clone(), supply: Some(supply.clone()) };
        let (dear, cheap) = (supply("C1", 15, false, &[(1, 0.5), (20, 0.4)]), supply("C2", 1000, true, &[(1, 0.1)]));
        let mut order = Order { boards: 10, lines: vec![line("R1", &dear), line("R2", &dear)], ..Order::default() };
        for part in ["R1", "R2"] {
            order.offer(vec![part.into()], cheap.clone(), "cheaper".into()).unwrap();
        }
        let cost = |taken: &dyn Fn(usize) -> bool| (order.cost(10, taken) * 100.0).round();
        assert_eq!([cost(&|_| false), cost(&|index| index == 0), cost(&|_| true)], [1100.0, 900.0, 200.0]);
        assert_eq!(order.short(10, &|_| false).iter().map(|short| (short.need, short.stock)).collect::<Vec<_>>(), [(20, 15), (20, 15)]);
        assert!(order.short(10, &|index| index == 0).is_empty());
    }
}
