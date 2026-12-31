use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, SystemTime};

use kelvin_engine::fab::parts_order::{MOST_BOARDS, Supply, dollars};
use kelvin_engine::parts::jlc::Wanted;
use kelvin_engine::parts::{Fetcher, PartNumber};
use rune::TextEdit;
use serde_json::{Value, json};

use super::panel::Foot;
use super::groups::{Group, Member, Row};
use super::{Column, FieldsTable, INDETERMINATE, table};
use crate::shell::State;

pub const SECTION: &str = "bom";
const SHOWN: &str = "supplier_columns";
const OPEN: &str = "open_sections";
const FIT: &str = "fit_columns";
const AT_ONCE: usize = 4;
const NEW_FOR: Duration = Duration::from_secs(10 * 60);
const DAY_SECONDS: u64 = 24 * 60 * 60;
const MAKER_FIELDS: [&str; 9] = ["mpn", "manufacturerpartnumber", "manufacturerpartno", "manufacturerpart", "mfrpartnumber", "mfgpartnumber", "mfrpn", "mfgpn", "partnumber"];

pub const NAMES: [&str; 3] = ["Stock", "Unit price", "Line total"];

#[derive(Clone, Debug, PartialEq)]
pub struct Offer {
    pub supply: Option<Supply>,
    read: SystemTime,
}

enum Heard {
    Offer(Wanted, Offer),
    Failed(String),
    Done,
}

struct Job {
    heard: Receiver<Heard>,
    stop: Arc<AtomicBool>,
    asks: bool,
    total: usize,
    answered: usize,
    failed: usize,
    problem: Option<String>,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

pub struct Supplies {
    offers: HashMap<Wanted, Offer>,
    job: Option<Job>,
    pub last: Option<Member>,
    pub boards: TextEdit,
    pub shown: [bool; 3],
    pub foot: Foot,
    pub fit: bool,
}

impl Default for Supplies {
    fn default() -> Supplies {
        Supplies { offers: HashMap::new(), job: None, last: None, boards: TextEdit::new("1"), shown: [true; 3], foot: Foot::default(), fit: true }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Known {
    Nothing,
    NotFetched,
    NotSold,
    Sold { stock: u64, short: bool, unit: Option<f64>, total: Option<f64> },
    Mixed { total: Option<f64> },
}

impl Known {
    pub fn total(&self) -> Option<f64> {
        match self {
            Known::Sold { total, .. } | Known::Mixed { total } => *total,
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cost {
    pub total: f64,
    pub priced: usize,
    pub unpriced: usize,
    pub oldest_days: Option<u64>,
}

impl Supplies {
    pub fn learn(&mut self, part: Wanted, supply: Option<Supply>, read: SystemTime) {
        self.offers.insert(part, Offer { supply, read });
    }

    pub fn boards(&self) -> u32 {
        self.boards.text.trim().parse().unwrap_or(1).clamp(1, MOST_BOARDS)
    }

    pub fn progress(&self) -> Option<(usize, usize)> {
        self.job.as_ref().filter(|job| job.asks).map(|job| (job.answered + job.failed, job.total))
    }
}

fn plain(name: &str) -> String {
    name.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

pub struct Maker {
    numbers: Vec<usize>,
    names: Vec<usize>,
}

impl Maker {
    pub fn of(columns: &[Column]) -> Maker {
        let fields: Vec<(usize, String)> = columns.iter().enumerate().filter(|(_, column)| column.user_field()).map(|(at, column)| (at, plain(&column.name))).collect();
        let places = |choose: &dyn Fn(&str) -> bool| fields.iter().filter(|(_, name)| choose(name)).map(|(at, _)| *at).collect::<Vec<_>>();
        let listed = |name: &str| name.contains("lcsc") || name.contains("jlc");
        let mut numbers = places(&listed);
        numbers.extend(places(&|name| !listed(name) && name.starts_with("supplierpart")));
        Maker { numbers, names: MAKER_FIELDS.iter().flat_map(|maker| places(&|name| name == *maker)).collect() }
    }

    pub fn part(&self, cells: &[String]) -> Option<Wanted> {
        let cell = |at: &usize| cells.get(*at).map(|cell| cell.trim());
        let number = self.numbers.iter().filter_map(cell).find_map(|cell| PartNumber::parse(cell).ok()).map(Wanted::Number);
        number.or_else(|| self.names.iter().filter_map(cell).find(|cell| !matches!(*cell, "" | "-" | "~" | INDETERMINATE)).map(|cell| Wanted::Mpn(cell.to_owned())))
    }
}

pub fn price_text(value: f64) -> String {
    if value >= 1.0 {
        return format!("${value:.2}");
    }
    let digits = format!("{value:.4}");
    format!("${}", digits.trim_end_matches('0').trim_end_matches('.'))
}

pub fn total_text(value: f64) -> String {
    if value >= 0.01 { dollars(value) } else { price_text(value) }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lines {
    pub shown: usize,
    pub all: usize,
    pub out: usize,
}

impl Supplies {
    pub fn knows_any(&self, parts: &[Wanted]) -> bool {
        parts.iter().any(|part| self.offers.contains_key(part))
    }
}

impl FieldsTable {
    pub fn lines(&self) -> Lines {
        let shown = || self.groups.iter().filter(|group| !group.hidden);
        let counted = |group: &&Group| !group.row.out_of_bom();
        Lines { shown: shown().filter(counted).count(), all: self.groups.iter().filter(counted).count(), out: shown().filter(|group| !counted(group)).count() }
    }

    pub(super) fn wanted(&self) -> Vec<Wanted> {
        let mut seen = HashSet::new();
        let rows = self.groups.iter().flat_map(|group| std::iter::once(&group.row).chain(&group.children));
        rows.filter_map(|row| row.part.as_ref()).filter(|part| seen.insert(*part)).cloned().collect()
    }

    fn known_of(&self, row: &Row, supplies: &Supplies) -> Known {
        let Some(part) = &row.part else { return Known::Nothing };
        let Some(offer) = supplies.offers.get(part) else { return Known::NotFetched };
        let Some(supply) = &offer.supply else { return Known::NotSold };
        let need = row.populated as u64 * u64::from(supplies.boards());
        let unit = supply.each(need.max(1));
        Known::Sold { stock: supply.stock, short: supply.stock < need, unit, total: unit.map(|unit| unit * need as f64) }
    }

    pub fn known(&self, row: &Row, supplies: &Supplies) -> Known {
        if !row.mixed {
            return self.known_of(row, supplies);
        }
        let children = self.groups.iter().find(|group| group.row.members == row.members).map_or(&[][..], |group| &group.children);
        Known::Mixed { total: children.iter().filter(|child| child.populated > 0).map(|child| self.known_of(child, supplies).total()).sum() }
    }

    pub fn cost(&self, supplies: &Supplies) -> Cost {
        let mut cost = Cost::default();
        for row in self.groups.iter().map(|group| &group.row).filter(|row| row.populated > 0) {
            match self.known(row, supplies).total() {
                Some(total) => {
                    cost.total += total;
                    cost.priced += 1;
                }
                None => cost.unpriced += 1,
            }
        }
        let read = self.parts.iter().filter_map(|part| supplies.offers.get(part)).map(|offer| offer.read).min();
        cost.oldest_days = read.map(|read| read.elapsed().map_or(0, |age| age.as_secs() / DAY_SECONDS));
        cost
    }

    pub fn pieces(&self) -> usize {
        self.groups.iter().filter(|group| !group.hidden).map(|group| group.row.populated).sum()
    }
}

fn read_saved(wanted: Vec<Wanted>) -> Vec<(Wanted, Offer)> {
    let Some(cache) = Fetcher::default_cache() else { return Vec::new() };
    let fetcher = Fetcher::new(cache);
    let saved = |part: Wanted| part.saved(&fetcher).map(|(data, read)| (part, Offer { supply: data.map(Supply::from), read }));
    wanted.into_iter().filter_map(saved).collect()
}

pub fn restore(s: &mut State, section: &serde_json::Map<String, Value>) {
    let flags = |key: &str| -> Option<[bool; 3]> { section.get(key)?.as_array()?.iter().map(Value::as_bool).collect::<Option<Vec<bool>>>()?.try_into().ok() };
    let supplies = &mut s.workspace.supplies;
    if let Some(shown) = flags(SHOWN) {
        supplies.shown = shown;
    }
    supplies.fit = section.get(FIT).and_then(Value::as_bool).unwrap_or(true);
    if let Some([presets, supplier, options]) = flags(OPEN) {
        supplies.foot = Foot { presets, supplier, options };
    }
}

impl State {
    pub fn supplies_keep(&mut self, change: impl FnOnce(&mut Supplies)) {
        let supplies = &mut self.workspace.supplies;
        change(supplies);
        let Foot { presets, supplier, options } = supplies.foot;
        let kept = [(SHOWN, json!(supplies.shown)), (OPEN, json!([presets, supplier, options])), (FIT, json!(supplies.fit))];
        if let Some(dir) = kelvin_engine::project::user_settings_dir().filter(|_| !crate::dialogs::session_only()) {
            for (key, value) in kept {
                crate::update_notice::remember_in(&dir, SECTION, key, value);
            }
        }
    }

    fn supply_job(&mut self, wanted: Vec<Wanted>, asks: bool, work: impl FnOnce(Vec<Wanted>, &AtomicBool, &(dyn Fn(Heard) + Sync)) + Send + 'static) {
        let (send, heard) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let total = wanted.len();
        let (waker, stopped) = (self.waker.clone(), stop.clone());
        let send = std::sync::Mutex::new(send);
        let run = move || {
            let tell = |news: Heard| {
                let open = send.lock().is_ok_and(|send| send.send(news).is_ok());
                if let Some(waker) = waker.as_ref().filter(|_| open) {
                    waker();
                }
            };
            work(wanted, &stopped, &tell);
            tell(Heard::Done);
        };
        self.workspace.supplies.job = Some(Job { heard, stop, asks, total, answered: 0, failed: 0, problem: None });
        if self.waker.is_some() {
            std::thread::Builder::new().name("kelvin-supplies".into()).spawn(run).expect("the supplies thread starts");
        } else {
            run();
            self.supplies_poll();
        }
    }

    pub(super) fn supplies_read(&mut self) {
        if self.workspace.supplies.job.is_some() {
            return;
        }
        let mut unread = table(self).parts.clone();
        unread.retain(|part| !self.workspace.supplies.offers.contains_key(part));
        if unread.is_empty() {
            return;
        }
        self.supply_job(unread, false, |wanted, _, tell| {
            for (part, offer) in read_saved(wanted) {
                tell(Heard::Offer(part, offer));
            }
        });
    }

    pub fn supplies_refresh(&mut self) {
        if let Some(job) = self.workspace.supplies.job.take().filter(|job| job.asks) {
            self.fields_table_say("Stopped. Prices of %s of %s parts are new.", &[&job.answered.to_string(), &job.total.to_string()], false);
            return;
        }
        let wanted = table(self).parts.clone();
        if wanted.is_empty() {
            self.fields_table_refuse("No symbol has an LCSC number or a manufacturer part number.", &[]);
            return;
        }
        table(self).status = None;
        self.supply_job(wanted, true, |wanted, stop, tell| {
            let mut fetcher = Fetcher::for_user();
            fetcher.refresh = true;
            let next = AtomicUsize::new(0);
            std::thread::scope(|scope| {
                for _ in 0..AT_ONCE.min(wanted.len()) {
                    scope.spawn(|| {
                        while let Some(part) = wanted.get(next.fetch_add(1, Ordering::Relaxed)).filter(|_| !stop.load(Ordering::Relaxed)) {
                            tell(match part.ask(&fetcher) {
                                Ok(data) => match part.saved(&fetcher).filter(|(_, read)| read.elapsed().is_ok_and(|age| age > NEW_FOR)) {
                                    Some(_) => Heard::Failed("The supplier did not answer, so the last prices stay.".to_owned()),
                                    None => Heard::Offer(part.clone(), Offer { supply: data.map(Supply::from), read: SystemTime::now() }),
                                },
                                Err(error) => Heard::Failed(error.to_string()),
                            });
                        }
                    });
                }
            });
        });
    }

    pub fn supplies_poll(&mut self) -> bool {
        let supplies = &mut self.workspace.supplies;
        let Some(job) = supplies.job.as_mut() else { return false };
        let mut changed = false;
        let mut done = false;
        let news: Vec<Heard> = job.heard.try_iter().collect();
        let mut learnt = Vec::new();
        for news in news {
            changed = true;
            match news {
                Heard::Offer(part, offer) => {
                    job.answered += 1;
                    learnt.push((part, offer));
                }
                Heard::Failed(problem) => {
                    job.failed += 1;
                    job.problem.get_or_insert(problem);
                }
                Heard::Done => done = true,
            }
        }
        for (part, offer) in learnt {
            supplies.learn(part, offer.supply, offer.read);
        }
        if done && let Some(job) = supplies.job.take().filter(|job| job.asks) && self.fields_table.is_some() {
            match &job.problem {
                Some(problem) => {
                    let problem = self.tr(problem).to_owned();
                    self.fields_table_refuse("No new price for %s of %s parts. %s", &[&job.failed.to_string(), &job.total.to_string(), &problem]);
                }
                None => self.fields_table_say("Prices of %s parts read.", &[&job.total.to_string()], false),
            }
        }
        changed
    }
}
