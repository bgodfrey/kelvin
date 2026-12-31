use std::collections::BTreeMap;

use super::coedit_stale::*;
use super::plan::send_as;
use super::*;
use crate::coedit::Holds;
use crate::kiapi::backplane::coedit as co;
use crate::kiapi::schematic::types as st;
use kelvin_engine::core::Call;
use kelvin_engine::kiid::Kiid;
use prost_types::Any;
use serde_json::json;

const AGENTS: [&str; 2] = ["agent:one", "agent:two"];
const ITEMS: [&str; 4] = [PARTS[0], PARTS[1], TRACK, LABEL];

type Values = BTreeMap<&'static str, i64>;

struct Dice(u64);

impl Dice {
    fn below(&mut self, end: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 20) as usize % end
    }
}

struct Sent {
    item: usize,
    field: &'static str,
    value: i64,
    saw: i64,
}

struct Play {
    server: ApiServer,
    dice: Dice,
    next: i64,
    copies: BTreeMap<(usize, usize), Any>,
    commits: [[Option<ct::Kiid>; 2]; 2],
    sent: Vec<Sent>,
    staged: BTreeMap<(usize, usize, &'static str), i64>,
    told: Vec<(usize, String)>,
    deletes: Vec<(usize, usize)>,
    held: Option<usize>,
    log: Vec<String>,
}

fn values(item: &Any) -> Values {
    if let Some(part) = unpack_any::<bt::FootprintInstance>(item) {
        let at = part.position.unwrap();
        for pad in part.definition.unwrap().items.iter().filter_map(unpack_any::<bt::Pad>) {
            let pad = pad.position.unwrap();
            assert_eq!((pad.x_nm - at.x_nm).abs() + (pad.y_nm - at.y_nm).abs(), MM, "a pad left its part");
        }
        return [("x", at.x_nm), ("angle", part.orientation.unwrap().value_degrees.round() as i64)].into();
    }
    if let Some(track) = unpack_any::<bt::Track>(item) {
        return [("start", x(&track.start)), ("end", x(&track.end)), ("width", track.width.unwrap().value_nm)].into();
    }
    let text = unpack_any::<st::SchematicText>(item).unwrap().text.unwrap();
    [("x", x(&text.position)), ("text", text.text.parse().unwrap_or(0))].into()
}

fn with(item: &Any, field: &str, value: i64) -> Any {
    if let Some(mut part) = unpack_any::<bt::FootprintInstance>(item) {
        if field == "angle" {
            part.orientation = Some(ct::Angle { value_degrees: value as f64 });
            return pack_any(&part);
        }
        let by = value - x(&part.position);
        part.position.as_mut().unwrap().x_nm = value;
        for child in &mut part.definition.as_mut().unwrap().items {
            if let Some(mut pad) = unpack_any::<bt::Pad>(child) {
                pad.position.as_mut().unwrap().x_nm += by;
                *child = pack_any(&pad);
            }
        }
        return pack_any(&part);
    }
    if let Some(mut track) = unpack_any::<bt::Track>(item) {
        match field {
            "start" => track.start.as_mut().unwrap().x_nm = value,
            "end" => track.end.as_mut().unwrap().x_nm = value,
            _ => track.width = Some(ct::Distance { value_nm: value }),
        }
        return pack_any(&track);
    }
    let mut text = unpack_any::<st::SchematicText>(item).unwrap();
    let inner = text.text.as_mut().unwrap();
    match field {
        "x" => inner.position.as_mut().unwrap().x_nm = value,
        _ => inner.text = value.to_string(),
    }
    pack_any(&text)
}

impl Play {
    fn document(&self, item: usize) -> ct::DocumentSpecifier {
        if item == 3 { schematic(&self.server) } else { board_document(BOARD) }
    }

    fn get(&mut self, client: &str, item: usize) -> Option<Any> {
        let request = cmd::GetItemsById { header: header(self.document(item), None), items: vec![ct::Kiid { value: ITEMS[item].to_owned() }] };
        let response = send_as(&mut self.server, client, &request);
        let found: cmd::GetItemsResponse = decoded(&response)?;
        found.items.into_iter().next()
    }

    fn live(&mut self) -> Vec<Option<Values>> {
        (0..ITEMS.len()).map(|item| self.get("host", item).map(|found| values(&found))).collect()
    }

    fn fresh_value(&mut self, field: &str) -> i64 {
        match field {
            "angle" => self.next % 360,
            "text" => self.next,
            "width" => 200_000 + self.next * 100,
            _ => 50 * MM + self.next * 10_000,
        }
    }

    fn field(&mut self, item: &Any) -> &'static str {
        let fields: Vec<&'static str> = values(item).into_keys().collect();
        fields[self.dice.below(fields.len())]
    }

    fn write(&mut self, client: &str, item: usize, changed: &Any) -> Option<(cmd::ItemStatusCode, Any)> {
        let request = cmd::UpdateItems { header: header(self.document(item), None), items: vec![changed.clone()] };
        let response = send_as(&mut self.server, client, &request);
        let done = decoded::<cmd::UpdateItemsResponse>(&response)?.updated_items.remove(0);
        Some((done.status.unwrap().code(), done.item.unwrap_or_default()))
    }

    fn person(&mut self) {
        let item = self.dice.below(ITEMS.len());
        let ids = json!([ITEMS[item]]);
        let run = |play: &mut Play, command: &str, args| drop(play.server.engine.apply_batch(&[Call { command: command.to_owned(), args }]));
        match self.dice.below(12) {
            0..=2 => {
                self.log.push(format!("person moves {item}"));
                run(self, "item.move", json!({ "ids": ids, "dx": self.next * 10_000, "dy": 0 }));
            }
            3..=5 if self.held.is_none() => {
                let Some(old) = self.get("person:x", item) else { return };
                let field = self.field(&old);
                let value = self.fresh_value(field);
                self.log.push(format!("person sets {item}.{field} = {value}"));
                assert_eq!(self.write("person:x", item, &with(&old, field, value)).unwrap().0, cmd::ItemStatusCode::IscOk);
            }
            6 | 7 => {
                self.log.push("person undoes".to_owned());
                self.server.engine.undo();
            }
            8 => {
                self.log.push("person redoes".to_owned());
                self.server.engine.redo();
            }
            9 => {
                self.held = if self.held.is_some() { None } else { Some(item) };
                self.log.push(format!("person holds {:?}", self.held));
                let hold = |doc: bool| {
                    let mine = self.held.filter(|item| (*item == 3) == doc).and_then(|item| Kiid::parse(ITEMS[item]));
                    Holds { items: mine.into_iter().collect(), ..Holds::default() }
                };
                let holds = [hold(false), hold(true)];
                self.server.set_holds(Some(holds));
            }
            10 if self.dice.below(6) == 0 => {
                self.log.push(format!("person deletes {item}"));
                run(self, "item.delete", json!({ "ids": ids }));
            }
            _ => {
                let choice = [co::CollisionChoice::CcKeepMine, co::CollisionChoice::CcTakeAgents][self.dice.below(2)];
                if self.server.collision().is_some() {
                    self.log.push(format!("person answers {choice:?}"));
                    let document = self.document(item);
                    send_as(&mut self.server, "person:x", &co::ResolveCollision { document: Some(document), choice: choice as i32 });
                }
            }
        }
    }

    fn agent(&mut self) {
        let (client, item) = (self.dice.below(AGENTS.len()), self.dice.below(ITEMS.len()));
        let (name, doc) = (AGENTS[client], usize::from(item == 3));
        match self.dice.below(10) {
            0..=2 => {
                self.log.push(format!("{name} reads {item}"));
                match self.get(name, item) {
                    Some(copy) => drop(self.copies.insert((client, item), copy)),
                    None => drop(self.copies.remove(&(client, item))),
                }
            }
            3..=6 => {
                let Some(copy) = self.copies.get(&(client, item)).cloned() else { return };
                let field = self.field(&copy);
                let value = self.fresh_value(field);
                let changed = with(&copy, field, value);
                let done = self.write(name, item, &changed);
                let code = done.as_ref().map(|(code, _)| *code);
                let uses_answer = self.dice.below(2) == 0;
                self.log.push(format!("{name} sets {item}.{field} = {value} (saw {}): {code:?}, uses the answer {uses_answer}", values(&copy)[field]));
                if !matches!(code, Some(cmd::ItemStatusCode::IscOk | cmd::ItemStatusCode::IscDeferred)) {
                    return;
                }
                self.sent.push(Sent { item, field, value, saw: values(&copy)[field] });
                let answered = done.filter(|_| uses_answer && code == Some(cmd::ItemStatusCode::IscOk)).map(|(_, item)| item);
                if let Some(answered) = &answered {
                    let landed = values(answered);
                    let known: Vec<Sent> = landed.into_iter().filter(|(field, now)| values(&changed)[field] != *now).map(|(field, now)| Sent { item, field, value: now, saw: now }).collect();
                    self.log.push(format!("  and learns {:?}", known.iter().map(|sent| (sent.field, sent.value)).collect::<Vec<_>>()));
                }
                self.copies.insert((client, item), answered.unwrap_or(changed));
                if code == Some(cmd::ItemStatusCode::IscOk) {
                    self.staged.insert((client, item, field), value);
                    if self.commits[client][doc].is_none() {
                        self.landed(client, doc);
                    }
                } else {
                    self.staged.remove(&(client, item, field));
                }
            }
            7 | 8 => {
                let document = self.document(item);
                let Some(id) = self.commits[client][doc].take() else {
                    if self.commits[client].iter().any(Option::is_some) {
                        return;
                    }
                    self.log.push(format!("{name} begins {doc}"));
                    self.commits[client][doc] = begin(&mut self.server, name, document);
                    return;
                };
                let action = if self.dice.below(4) == 0 { cmd::CommitAction::CmaDrop } else { cmd::CommitAction::CmaCommit };
                let response = send_as(&mut self.server, name, &cmd::EndCommit { header: header(document, None), id: Some(id), action: action as i32, message: "agent".to_owned() });
                self.log.push(format!("{name} ends {doc} with {action:?}: {:?}", response.status));
                assert_eq!(status_of(&response), ApiStatusCode::AsOk as i32, "a commit fails");
                if action == cmd::CommitAction::CmaCommit {
                    self.landed(client, doc);
                } else {
                    self.staged.retain(|(of, item, _), _| *of != client || usize::from(*item == 3) != doc);
                }
            }
            _ if self.dice.below(8) == 0 => {
                self.log.push(format!("{name} deletes {item}"));
                self.deletes.push((client, item));
                let document = self.document(item);
                send_as(&mut self.server, name, &cmd::DeleteItems { header: header(document, None), item_ids: vec![ct::Kiid { value: ITEMS[item].to_owned() }] });
            }
            _ => {}
        }
    }

    fn landed(&mut self, client: usize, doc: usize) {
        let notices = self.server.engine.coedit().log().notices_for(AGENTS[client], true);
        self.told.extend(notices.iter().filter(|notice| notice.kind != "collision_resolved").map(|notice| (client, notice.details.to_string())));
        let mine = std::mem::take(&mut self.told);
        let told = |item: usize| mine.iter().any(|(of, details)| *of == client && details.contains(ITEMS[item]));
        let live = self.live();
        for ((of, item, field), value) in std::mem::take(&mut self.staged) {
            if of != client || usize::from(item == 3) != doc {
                self.staged.insert((of, item, field), value);
            } else if let Some(live) = &live[item] {
                assert!(live[field] == value || told(item), "{}'s {item}.{field} = {value} is gone without a word", AGENTS[client]);
            }
        }
        self.told = mine.into_iter().filter(|(of, details)| *of != client || self.staged.keys().any(|(by, item, _)| by == of && details.contains(ITEMS[*item]))).collect();
    }

    fn run(&mut self, seed: u64, steps: &[u64]) {
        let mut owned: BTreeMap<(usize, &'static str), i64> = BTreeMap::new();
        let mut before = self.live();
        for step in steps {
            self.dice = Dice((seed << 20 | (step + 1)).wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
            self.next = *step as i64 + 1;
            let person = self.dice.below(2) == 0;
            if person { self.person() } else { self.agent() }
            let mut after = self.live();
            if person {
                for (item, new) in after.iter().enumerate() {
                    for (field, value) in new.iter().flatten() {
                        if before[item].as_ref().is_none_or(|old| old[field] != *value) {
                            let answered = self.log.last().is_some_and(|line| line.starts_with("person answers"));
                            if answered { drop(owned.remove(&(item, *field))) } else { drop(owned.insert((item, *field), *value)) }
                        }
                    }
                }
            } else {
                self.check(&before, &after, &owned);
            }
            if self.server.process_deferred() {
                self.log.push("what waited goes on".to_owned());
                let done = self.live();
                self.check(&after, &done, &owned);
                after = done;
            }
            before = after;
        }
    }

    fn knew(&self, item: usize, field: &str, value: i64, before: i64) -> bool {
        let of_field = |sent: &&Sent| sent.item == item && sent.field == field;
        let mut value = value;
        for _ in 0..=self.sent.len() {
            let Some(sent) = self.sent.iter().filter(of_field).find(|sent| sent.value == value) else { return false };
            if sent.saw == before {
                return true;
            }
            value = sent.saw;
        }
        false
    }

    fn check(&self, before: &[Option<Values>], after: &[Option<Values>], owned: &BTreeMap<(usize, &'static str), i64>) {
        for (item, (old, new)) in before.iter().zip(after).enumerate() {
            let (Some(old), Some(new)) = (old, new) else {
                assert!(new.is_none() || old.is_some(), "an agent brought {item} back");
                assert!(new.is_some() || old.is_none() || self.deletes.iter().any(|(_, gone)| *gone == item), "an agent lost {item}");
                continue;
            };
            for (field, now) in new.iter().filter(|(field, now)| old[*field] != **now) {
                assert_ne!(self.held, Some(item), "an agent changed {item}.{field} while the person holds it");
                let sent = |value: i64| self.sent.iter().any(|sent| (sent.item, sent.field, sent.value) == (item, *field, value));
                assert!(sent(*now) || sent(old[field]), "{item}.{field} became {now}, which no agent sent");
                if owned.get(&(item, *field)) == Some(&old[field]) && !sent(old[field]) {
                    assert!(self.knew(item, field, *now, old[field]), "{item}.{field}: {now} replaced {} of the person unseen", old[field]);
                }
            }
        }
    }
}

fn decoded<M: prost::Name + Default>(response: &ApiResponse) -> Option<M> {
    (status_of(response) == ApiStatusCode::AsOk as i32).then(|| M::decode(response.message.as_ref().unwrap().value.as_slice()).unwrap())
}

fn play(seed: u64, steps: &[u64], log: &mut Vec<String>) -> Result<(), String> {
    let Some(server) = opened("coedit-random") else { return Ok(()) };
    let directory = server.engine.design().dir.clone();
    let mut play = Play { server, dice: Dice(1), next: 0, copies: BTreeMap::new(), commits: Default::default(), sent: Vec::new(), staged: BTreeMap::new(), told: Vec::new(), deletes: Vec::new(), held: None, log: Vec::new() };
    let played = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| play.run(seed, steps)));
    log.append(&mut play.log);
    let _ = fs::remove_dir_all(&directory);
    played.map_err(|panic| panic.downcast_ref::<String>().cloned().or_else(|| panic.downcast_ref::<&str>().map(|text| (*text).to_owned())).unwrap_or_default())
}

fn kind(message: &str) -> String {
    let told = ["unseen", "without a word", "no agent sent", "holds it", "back", "lost"].into_iter().find(|told| message.contains(told));
    told.map_or_else(|| message.chars().take(60).collect(), str::to_owned)
}

fn shortest(seed: u64, mut steps: Vec<u64>, message: &str) -> (Vec<String>, String) {
    let (mut log, mut said) = (Vec::new(), message.to_owned());
    let _ = play(seed, &steps, &mut log);
    let mut at = steps.len();
    while at > 0 {
        at -= 1;
        let mut fewer = steps.clone();
        fewer.remove(at);
        let mut shorter = Vec::new();
        if let Err(again) = play(seed, &fewer, &mut shorter)
            && kind(&again) == kind(message)
        {
            (steps, log, said) = (fewer, shorter, again);
        }
    }
    (log, said)
}

#[test]
fn random_edits_of_a_person_and_two_agents_never_replace_what_the_person_did_unseen() {
    let number = |name: &str, usual: u64| std::env::var(name).ok().and_then(|value| value.parse().ok()).unwrap_or(usual);
    let (first, count, steps) = (number("KELVIN_PLAY_FIRST", 1), number("KELVIN_PLAY_COUNT", 60), number("KELVIN_PLAY_STEPS", 40));
    let mut failed: BTreeMap<String, Vec<(u64, String)>> = BTreeMap::new();
    for seed in first..first + count {
        if let Err(message) = play(seed, &(0..steps).collect::<Vec<_>>(), &mut Vec::new()) {
            failed.entry(kind(&message)).or_default().push((seed, message));
        }
    }
    let told: Vec<String> = failed.values().map(|plays| {
        let shrunk = plays.iter().take(4).map(|(seed, message)| (seed, shortest(*seed, (0..steps).collect(), message)));
        let (seed, (log, message)) = shrunk.min_by_key(|(_, (log, _))| log.len()).unwrap();
        format!("{} plays, such as seed {seed}: {message}\n  {}", plays.len(), log.join("\n  "))
    }).collect();
    assert!(told.is_empty(), "of {count} plays failed\n{}", told.join("\n"));
}
