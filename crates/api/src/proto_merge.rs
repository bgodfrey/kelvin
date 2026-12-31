// Port of Backplane_KiCad bp.17.3 common/api/proto_merge.cpp: a person's and an agent's edit of one item merged field by field.

use std::collections::{BTreeMap, HashMap};
use std::sync::OnceLock;

use kelvin_engine::backplane;
use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;
use prost::Message as _;
use prost::encoding::{decode_varint, encode_varint};
use prost_types::field_descriptor_proto::{Label, Type};
use prost_types::{Any, DescriptorProto, FieldDescriptorProto, FileDescriptorSet};

use crate::kiapi::common::types as ct;

#[derive(Debug, Default, PartialEq)]
pub struct Merged {
    pub item: Any,
    pub from_agent: Vec<String>,
    pub kept_from_person: Vec<String>,
}

type Fields = BTreeMap<u32, Vec<u8>>;

fn types() -> &'static HashMap<String, DescriptorProto> {
    static TYPES: OnceLock<HashMap<String, DescriptorProto>> = OnceLock::new();
    TYPES.get_or_init(|| {
        let set = FileDescriptorSet::decode(&include_bytes!(concat!(env!("OUT_DIR"), "/schema.bin"))[..]).expect("the build wrote the schema");
        let mut types = HashMap::new();
        for file in set.file {
            for message in file.message_type {
                add_type(&mut types, format!(".{}", file.package.as_deref().unwrap_or_default()), message);
            }
        }
        types
    })
}

fn add_type(types: &mut HashMap<String, DescriptorProto>, scope: String, message: DescriptorProto) {
    let name = format!("{scope}.{}", message.name());
    for nested in &message.nested_type {
        add_type(types, name.clone(), nested.clone());
    }
    types.insert(name, message);
}

fn put_key(out: &mut Vec<u8>, number: u32, wire: u8) {
    encode_varint(u64::from(number) << 3 | u64::from(wire), out);
}

fn take<'a>(input: &mut &'a [u8], length: usize) -> Option<&'a [u8]> {
    let (head, rest) = input.split_at_checked(length)?;
    *input = rest;
    Some(head)
}

fn value_of<'a>(input: &mut &'a [u8], wire: u8) -> Option<&'a [u8]> {
    match wire {
        0 => {
            let start = *input;
            decode_varint(input).ok()?;
            Some(&start[..start.len() - input.len()])
        }
        1 => take(input, 8),
        2 => {
            let length = usize::try_from(decode_varint(input).ok()?).ok()?;
            take(input, length)
        }
        5 => take(input, 4),
        _ => None,
    }
}

fn wire_of(kind: Type) -> u8 {
    match kind {
        Type::Double | Type::Fixed64 | Type::Sfixed64 => 1,
        Type::String | Type::Bytes | Type::Message | Type::Group => 2,
        Type::Float | Type::Fixed32 | Type::Sfixed32 => 5,
        _ => 0,
    }
}

fn has_presence(field: &FieldDescriptorProto) -> bool {
    field.r#type() == Type::Message || field.oneof_index.is_some()
}

fn put(out: &mut Vec<u8>, number: u32, wire: u8, value: &[u8]) {
    put_key(out, number, wire);
    if wire == 2 {
        encode_varint(value.len() as u64, out);
    }
    out.extend_from_slice(value);
}

fn fields(message: &DescriptorProto, mut input: &[u8]) -> Option<Fields> {
    let mut values: BTreeMap<u32, Vec<&[u8]>> = BTreeMap::new();
    while !input.is_empty() {
        let key = decode_varint(&mut input).ok()?;
        let (number, wire) = (u32::try_from(key >> 3).ok()?, (key & 7) as u8);
        let mut value = value_of(&mut input, wire)?;
        let Some(field) = message.field.iter().find(|field| field.number() as u32 == number) else { continue };
        let expected = wire_of(field.r#type());
        let list = values.entry(number).or_default();
        if wire == expected {
            list.push(value);
        } else {
            while !value.is_empty() {
                list.push(value_of(&mut value, expected)?);
            }
        }
    }
    let mut out = Fields::new();
    for (number, list) in values {
        let field = message.field.iter().find(|field| field.number() as u32 == number)?;
        let wire = wire_of(field.r#type());
        let mut bytes = Vec::new();
        if field.r#type() == Type::Message {
            let inner = types().get(field.type_name())?;
            if field.label() == Label::Repeated {
                let mut items = list.into_iter().map(|item| Some(encode(&fields(inner, item)?))).collect::<Option<Vec<_>>>()?;
                if inner.options.as_ref().is_some_and(|options| options.map_entry()) {
                    items.sort();
                }
                items.iter().for_each(|item| put(&mut bytes, number, 2, item));
            } else {
                put(&mut bytes, number, 2, &encode(&fields(inner, &list.concat())?));
            }
        } else if field.label() == Label::Repeated {
            if wire == 2 {
                list.iter().for_each(|item| put(&mut bytes, number, 2, item));
            } else if !list.is_empty() {
                put(&mut bytes, number, 2, &list.concat());
            }
        } else if let Some(last) = list.last()
            && (has_presence(field) || last.iter().any(|byte| *byte != 0))
        {
            put(&mut bytes, number, wire, last);
        }
        if !bytes.is_empty() {
            out.insert(number, bytes);
        }
    }
    Some(out)
}

fn encode(fields: &Fields) -> Vec<u8> {
    fields.values().flatten().copied().collect()
}

fn inner<'a>(fields: &'a Fields, number: u32) -> Option<&'a [u8]> {
    let mut input = fields.get(&number)?.as_slice();
    decode_varint(&mut input).ok()?;
    value_of(&mut input, 2)
}

fn atomic(message: &DescriptorProto) -> bool {
    message.field.iter().all(|field| field.r#type() != Type::Message)
}

#[derive(Default)]
struct Items {
    named: Vec<(Kiid, Any)>,
    at: HashMap<Kiid, usize>,
    nameless: Vec<Any>,
}

impl Items {
    fn get(&self, id: &Kiid) -> Option<&Any> {
        self.at.get(id).map(|&at| &self.named[at].1)
    }
}

fn items_of(fields: &Fields, number: u32) -> Items {
    let mut found = Items::default();
    let mut input = fields.get(&number).map_or(&[][..], Vec::as_slice);
    while decode_varint(&mut input).is_ok() {
        let Some(item) = value_of(&mut input, 2).and_then(|bytes| Any::decode(bytes).ok()) else { break };
        match item_id(&item) {
            Some(id) => {
                found.at.insert(id, found.named.len());
                found.named.push((id, item));
            }
            None => found.nameless.push(item),
        }
    }
    found
}

fn same_item(a: &Any, b: &Any) -> bool {
    let plain = |item: &Any| types().get(&format!(".{}", item.type_url.rsplit('/').next()?)).and_then(|message| fields(message, &item.value));
    a.type_url == b.type_url && (a.value == b.value || plain(a) == plain(b))
}

struct Merge {
    from_agent: Vec<String>,
    kept_from_person: Vec<String>,
    agent_wins: bool,
}

impl Merge {
    fn run(&mut self, message: &DescriptorProto, [base, person, agent]: [&[u8]; 3], path: &str) -> Option<Vec<u8>> {
        let [base, person, agent] = [fields(message, base)?, fields(message, person)?, fields(message, agent)?];
        let mut out = person.clone();
        let mut oneofs = Vec::new();
        for field in &message.field {
            let mut group = vec![field.number() as u32];
            let mut name = field.name();
            if let (Some(index), false) = (field.oneof_index, field.proto3_optional()) {
                if oneofs.contains(&index) {
                    continue;
                }
                oneofs.push(index);
                name = message.oneof_decl.get(index as usize)?.name();
                group = message.field.iter().filter(|other| other.oneof_index == Some(index)).map(|other| other.number() as u32).collect();
            }
            let path = if path.is_empty() { name.to_owned() } else { format!("{path}.{name}") };
            let same = |a: &Fields, b: &Fields| group.iter().all(|number| a.get(number) == b.get(number));
            if same(&base, &agent) || same(&person, &agent) {
                continue;
            }
            let conflict = !same(&base, &person);
            if conflict && group.len() == 1 && field.label() != Label::Repeated && field.r#type() == Type::Message {
                let kind = types().get(field.type_name())?;
                let number = group[0];
                if let (false, Some(base), Some(person), Some(agent)) = (atomic(kind), inner(&base, number), inner(&person, number), inner(&agent, number)) {
                    let mut bytes = Vec::new();
                    put(&mut bytes, number, 2, &self.run(kind, [base, person, agent], &path)?);
                    out.insert(number, bytes);
                    continue;
                }
            }
            if conflict && field.type_name() == ".google.protobuf.Any" && field.label() == Label::Repeated && backplane::compatible() {
                let number = group[0];
                let mut bytes = Vec::new();
                for item in self.items([&base, &person, &agent].map(|side| items_of(side, number)), &path)? {
                    put(&mut bytes, number, 2, &item.encode_to_vec());
                }
                out.insert(number, bytes);
                continue;
            }
            if !conflict || self.agent_wins {
                for number in &group {
                    match agent.get(number) {
                        Some(value) => out.insert(*number, value.clone()),
                        None => out.remove(number),
                    };
                }
            }
            self.note(conflict, path);
        }
        Some(encode(&out))
    }

    fn note(&mut self, conflict: bool, path: String) {
        let noted = if conflict { &mut self.kept_from_person } else { &mut self.from_agent };
        if !noted.contains(&path) {
            noted.push(path);
        }
    }

    fn items(&mut self, [base, person, agent]: [Items; 3], path: &str) -> Option<Vec<Any>> {
        let mut merged = Vec::new();
        for (id, mine) in &person.named {
            let Some(old) = base.get(id) else {
                merged.push(mine.clone());
                continue;
            };
            let Some(theirs) = agent.get(id) else {
                let conflict = !same_item(old, mine);
                if conflict && !self.agent_wins {
                    merged.push(mine.clone());
                }
                self.note(conflict, path.to_owned());
                continue;
            };
            if old.type_url != mine.type_url || theirs.type_url != mine.type_url {
                self.note(true, path.to_owned());
                merged.push(if self.agent_wins { theirs } else { mine }.clone());
                continue;
            }
            let message = types().get(&format!(".{}", mine.type_url.rsplit('/').next()?))?;
            let value = self.run(message, [&old.value, &mine.value, &theirs.value], path)?;
            merged.push(Any { type_url: mine.type_url.clone(), value });
        }
        for (id, theirs) in &agent.named {
            if person.get(id).is_some() {
                continue;
            }
            match base.get(id) {
                None => {
                    self.note(false, path.to_owned());
                    merged.push(theirs.clone());
                }
                Some(old) if !same_item(old, theirs) => {
                    self.note(true, path.to_owned());
                    if self.agent_wins {
                        merged.push(theirs.clone());
                    }
                }
                Some(_) => {}
            }
        }
        let changed = agent.nameless != base.nameless && agent.nameless != person.nameless;
        let conflict = changed && person.nameless != base.nameless;
        if changed {
            self.note(conflict, path.to_owned());
        }
        merged.extend(if changed && (!conflict || self.agent_wins) { agent.nameless } else { person.nameless });
        Some(merged)
    }
}

pub fn three_way(base: &Any, person: &Any, agent: &Any, agent_wins: bool) -> Option<Merged> {
    if base.type_url != agent.type_url || person.type_url != agent.type_url {
        return None;
    }
    let message = types().get(&format!(".{}", agent.type_url.rsplit('/').next()?))?;
    let mut merge = Merge { from_agent: Vec::new(), kept_from_person: Vec::new(), agent_wins };
    let value = merge.run(message, [&base.value, &person.value, &agent.value], "")?;
    Some(Merged { item: Any { type_url: agent.type_url.clone(), value }, from_agent: merge.from_agent, kept_from_person: merge.kept_from_person })
}

fn part_of<M: prost::Message + Default>(item: &Any, name: &str, kind: &str) -> Option<M> {
    let message = types().get(&format!(".{}", item.type_url.rsplit('/').next()?))?;
    let field = message.field.iter().find(|field| field.name() == name && field.type_name() == kind)?;
    M::decode(inner(&fields(message, &item.value)?, field.number() as u32)?).ok()
}

pub fn item_id(item: &Any) -> Option<Kiid> {
    let message = types().get(&format!(".{}", item.type_url.rsplit('/').next()?))?;
    let field = message.field.iter().find(|field| field.name() == "id" && field.type_name() == ".kiapi.common.types.KIID")?;
    let mut input = item.value.as_slice();
    loop {
        let key = decode_varint(&mut input).ok()?;
        let value = value_of(&mut input, (key & 7) as u8)?;
        if key >> 3 == field.number() as u64 {
            return Kiid::parse(&ct::Kiid::decode(value).ok()?.value);
        }
    }
}

pub fn position(item: &Any) -> Option<V2> {
    part_of::<ct::Vector2>(item, "position", ".kiapi.common.types.Vector2").map(|at| V2::new(at.x_nm as i32, at.y_nm as i32))
}
