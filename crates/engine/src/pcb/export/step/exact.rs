// Port of KiCad 10.0.8 pcbnew/exporters/step/step_pcb_model.cpp (fileType, getModelLabel for FMT_STEP and FMT_STEPZ, transferModel).

use std::collections::{BTreeSet, HashMap};
use std::path::Path;

use crate::pcb::model3d::step::read_step_text;

const MANAGEMENT_ENTITIES: &[&str] = &[
    "APPLICATION_PROTOCOL_DEFINITION",
    "APPLIED_APPROVAL_ASSIGNMENT",
    "APPLIED_DATE_AND_TIME_ASSIGNMENT",
    "APPLIED_ORGANIZATION_ASSIGNMENT",
    "APPLIED_PERSON_AND_ORGANIZATION_ASSIGNMENT",
    "APPLIED_SECURITY_CLASSIFICATION_ASSIGNMENT",
    "CC_DESIGN_APPROVAL",
    "CC_DESIGN_CERTIFICATION",
    "CC_DESIGN_CONTRACT",
    "CC_DESIGN_DATE_AND_TIME_ASSIGNMENT",
    "CC_DESIGN_PERSON_AND_ORGANIZATION_ASSIGNMENT",
    "CC_DESIGN_SECURITY_CLASSIFICATION",
    "CC_DESIGN_SPECIFICATION_REFERENCE",
    "PRODUCT_CATEGORY_RELATIONSHIP",
    "PRODUCT_RELATED_PRODUCT_CATEGORY",
];

const PRODUCT_DEFINITIONS: &[&str] = &["PRODUCT_DEFINITION", "PRODUCT_DEFINITION_WITH_ASSOCIATED_DOCUMENTS"];

pub struct ExactModel {
    entities: Vec<(u64, String)>,
    roots: Vec<(u64, u64)>,
}

pub struct Root {
    pub definition: usize,
    pub representation: usize,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ExactError {
    Unreadable,
    NotStep,
    NotMillimetre,
    Broken,
}

fn has_step_header(text: &str) -> bool {
    for line in text.lines().take(3) {
        if line.starts_with("ISO-10303-21;") || line.contains("urn:oid:1.0.10303.") {
            return true;
        }
        if !line.starts_with("/*") {
            return false;
        }
    }
    false
}

pub fn read_exact(path: &Path) -> Result<ExactModel, ExactError> {
    let text = read_step_text(path).map_err(|_| ExactError::Unreadable)?;
    if !has_step_header(&text) {
        return Err(ExactError::NotStep);
    }
    parse(&text)
}

fn statements(text: &str) -> Vec<String> {
    let mut statements = Vec::new();
    let mut current = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\'' => {
                current.push(c);
                while let Some(inner) = chars.next() {
                    if matches!(inner, '\r' | '\n') {
                        continue;
                    }
                    current.push(inner);
                    if inner == '\'' {
                        if chars.peek() == Some(&'\'') {
                            current.push(chars.next().expect("peeked"));
                        } else {
                            break;
                        }
                    }
                }
            }
            '/' if chars.peek() == Some(&'*') => {
                chars.next();
                let mut previous = ' ';
                for inner in chars.by_ref() {
                    if previous == '*' && inner == '/' {
                        break;
                    }
                    previous = inner;
                }
            }
            ';' => statements.push(std::mem::take(&mut current).trim().to_string()),
            '\r' | '\n' => current.push(' '),
            _ => current.push(c),
        }
    }
    statements
}

fn skip_string(bytes: &[u8], mut at: usize) -> usize {
    at += 1;
    while at < bytes.len() {
        if bytes[at] == b'\'' {
            if bytes.get(at + 1) == Some(&b'\'') {
                at += 2;
                continue;
            }
            return at + 1;
        }
        at += 1;
    }
    at
}

fn references(body: &str) -> Vec<u64> {
    let bytes = body.as_bytes();
    let mut found = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            b'\'' => at = skip_string(bytes, at),
            b'#' => {
                let digits = bytes[at + 1..].iter().take_while(|byte| byte.is_ascii_digit()).count();
                if let Ok(id) = body[at + 1..at + 1 + digits].parse() {
                    found.push(id);
                }
                at += 1 + digits;
            }
            _ => at += 1,
        }
    }
    found
}

fn renumber(body: &str, ids: &HashMap<u64, usize>) -> String {
    let bytes = body.as_bytes();
    let mut out = String::with_capacity(body.len());
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            b'\'' => {
                let end = skip_string(bytes, at);
                out.push_str(&body[at..end]);
                at = end;
            }
            b'#' => {
                let digits = bytes[at + 1..].iter().take_while(|byte| byte.is_ascii_digit()).count();
                match body[at + 1..at + 1 + digits].parse::<u64>().ok().and_then(|id| ids.get(&id)) {
                    Some(id) => out.push_str(&format!("#{id}")),
                    None => out.push_str(&body[at..at + 1 + digits]),
                }
                at += 1 + digits;
            }
            _ => {
                let next = body[at..].find(['\'', '#']).map_or(body.len(), |offset| at + offset);
                out.push_str(&body[at..next]);
                at = next;
            }
        }
    }
    out
}

fn type_names(body: &str) -> Vec<&str> {
    let Some(inner) = body.strip_prefix('(') else {
        return vec![body.split('(').next().unwrap_or("").trim()];
    };
    let bytes = inner.as_bytes();
    let mut names = Vec::new();
    let (mut depth, mut at, mut start) = (0usize, 0usize, 0usize);
    while at < bytes.len() {
        match bytes[at] {
            b'\'' => {
                at = skip_string(bytes, at);
                continue;
            }
            b'(' => {
                if depth == 0 {
                    names.push(inner[start..at].trim());
                }
                depth += 1;
            }
            b')' if depth == 0 => break,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    start = at + 1;
                }
            }
            _ => {}
        }
        at += 1;
    }
    names
}

fn parameters(body: &str) -> Vec<&str> {
    let Some(open) = body.find('(') else { return Vec::new() };
    let bytes = body.as_bytes();
    let mut parameters = Vec::new();
    let (mut depth, mut at, mut start) = (0usize, open + 1, open + 1);
    while at < bytes.len() {
        match bytes[at] {
            b'\'' => {
                at = skip_string(bytes, at);
                continue;
            }
            b'(' => depth += 1,
            b')' if depth == 0 => {
                parameters.push(body[start..at].trim());
                break;
            }
            b')' => depth -= 1,
            b',' if depth == 0 => {
                parameters.push(body[start..at].trim());
                start = at + 1;
            }
            _ => {}
        }
        at += 1;
    }
    parameters
}

fn reference(parameter: Option<&&str>) -> Option<u64> {
    parameter?.strip_prefix('#')?.parse().ok()
}

fn parse(text: &str) -> Result<ExactModel, ExactError> {
    let mut entities: Vec<(u64, String)> = Vec::new();
    let mut in_data = false;
    for statement in statements(text) {
        if statement == "DATA" || statement.starts_with("DATA(") || statement.starts_with("DATA (") {
            in_data = true;
            continue;
        }
        if statement == "ENDSEC" {
            in_data = false;
            continue;
        }
        if !in_data {
            continue;
        }
        let (id, body) = statement.strip_prefix('#').and_then(|rest| rest.split_once('=')).ok_or(ExactError::Broken)?;
        let id = id.trim().parse().map_err(|_| ExactError::Broken)?;
        entities.push((id, body.trim().to_string()));
    }
    let index: HashMap<u64, usize> = entities.iter().enumerate().map(|(position, (id, _))| (*id, position)).collect();
    let names: Vec<Vec<&str>> = entities.iter().map(|(_, body)| type_names(body)).collect();
    let named = |position: usize, wanted: &[&str]| names[position].iter().any(|name| wanted.contains(name));
    for (position, (_, body)) in entities.iter().enumerate() {
        if named(position, &["LENGTH_UNIT"]) && !body.split_whitespace().collect::<String>().contains("SI_UNIT(.MILLI.,.METRE.)") {
            return Err(ExactError::NotMillimetre);
        }
    }
    let mut children = BTreeSet::new();
    let mut shapes: HashMap<u64, u64> = HashMap::new();
    let mut representations: HashMap<u64, u64> = HashMap::new();
    for (position, (id, body)) in entities.iter().enumerate() {
        let fields = parameters(body);
        if named(position, &["NEXT_ASSEMBLY_USAGE_OCCURRENCE"]) {
            children.extend(reference(fields.get(4)));
        } else if named(position, &["PRODUCT_DEFINITION_SHAPE"]) {
            shapes.extend(reference(fields.get(2)).map(|definition| (definition, *id)));
        } else if named(position, &["SHAPE_DEFINITION_REPRESENTATION"]) {
            if let (Some(shape), Some(representation)) = (reference(fields.first()), reference(fields.get(1))) {
                representations.entry(shape).or_insert(representation);
            }
        }
    }
    let roots: Vec<(u64, u64)> = entities
        .iter()
        .enumerate()
        .filter(|(position, (id, _))| named(*position, PRODUCT_DEFINITIONS) && !children.contains(id))
        .filter_map(|(_, (id, _))| Some((*id, *representations.get(shapes.get(id)?)?)))
        .collect();
    if roots.is_empty() {
        return Err(ExactError::Broken);
    }
    let mut kept = vec![false; entities.len()];
    let mut pending: Vec<usize> = (0..entities.len()).filter(|position| !named(*position, MANAGEMENT_ENTITIES)).collect();
    while let Some(position) = pending.pop() {
        if std::mem::replace(&mut kept[position], true) {
            continue;
        }
        for id in references(&entities[position].1) {
            pending.push(*index.get(&id).ok_or(ExactError::Broken)?);
        }
    }
    let entities = entities.into_iter().zip(kept).filter_map(|(entity, kept)| kept.then_some(entity)).collect();
    Ok(ExactModel { entities, roots })
}

impl ExactModel {
    pub fn copy_into(&self, first: usize, text: &mut String) -> (usize, Vec<Root>) {
        let ids: HashMap<u64, usize> = self.entities.iter().enumerate().map(|(position, (id, _))| (*id, first + position)).collect();
        for (id, body) in &self.entities {
            text.push_str(&format!("#{}={};\n", ids[id], renumber(body, &ids)));
        }
        let roots = self.roots.iter().map(|(definition, representation)| Root { definition: ids[definition], representation: ids[representation] }).collect();
        (self.entities.len(), roots)
    }
}
