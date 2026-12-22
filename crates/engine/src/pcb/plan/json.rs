// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) pcbnew/backplane/board_plan.cpp (BOARD_PLAN::ToJson and FromJson).

use serde_json::{Value, json};

use crate::geom::V2;
use crate::geom::util::ki_round;

use super::{BoardPlan, Constraint, Corridor, Escape, FORMAT, Group, History, Layer, NM_PER_MM, Note, Plane, Split, Status};

type Read<T> = Result<T, String>;

pub(super) fn point(at: V2) -> Value {
    json!([f64::from(at.x) / NM_PER_MM, f64::from(at.y) / NM_PER_MM])
}

fn points(path: &[V2]) -> Value {
    path.iter().map(|&at| point(at)).collect()
}

fn read_point(value: &Value) -> Read<V2> {
    match value.as_array().map(Vec::as_slice) {
        Some([x, y]) => Ok(V2::new(ki_round(number(x)? * NM_PER_MM), ki_round(number(y)? * NM_PER_MM))),
        _ => Err("a point is [x, y] in millimetres".to_owned()),
    }
}

fn read_points(value: &Value) -> Read<Vec<V2>> {
    list(value)?.iter().map(read_point).collect()
}

fn wrong(wanted: &str, value: &Value) -> String {
    let found = match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    };
    format!("type must be {wanted}, but is {found}")
}

fn number(value: &Value) -> Read<f64> {
    value.as_f64().ok_or_else(|| wrong("number", value))
}

fn list(value: &Value) -> Read<&[Value]> {
    match value {
        Value::Null => Ok(&[]),
        Value::Array(items) => Ok(items),
        _ => Err(wrong("array", value)),
    }
}

struct Entry<'a>(&'a Value);

impl<'a> Entry<'a> {
    fn get(&self, key: &str) -> Option<&'a Value> {
        self.0.get(key).filter(|value| !value.is_null())
    }

    fn at(&self, key: &str) -> Read<&'a Value> {
        self.0.get(key).ok_or_else(|| format!("key '{key}' not found"))
    }

    fn entries(&self, key: &str) -> Read<impl Iterator<Item = Entry<'a>>> {
        let items = self.get(key).map_or(Ok(&[][..]), list)?;
        if let Some(stray) = items.iter().find(|item| !item.is_object()) {
            return Err(format!("{key}: {}", wrong("object", stray)));
        }
        Ok(items.iter().map(Entry))
    }

    fn text(&self, key: &str, default: &str) -> Read<String> {
        self.get(key).map_or_else(|| Ok(default.to_owned()), read_text)
    }

    fn id(&self, key: &str) -> Read<String> {
        read_text(self.at(key)?)
    }

    fn texts(&self, key: &str) -> Read<Vec<String>> {
        self.get(key).map_or(Ok(&[][..]), list)?.iter().map(read_text).collect()
    }

    fn real(&self, key: &str, default: f64) -> Read<f64> {
        self.get(key).map_or(Ok(default), number)
    }

    fn int(&self, key: &str, default: i32) -> Read<i32> {
        Ok(self.real(key, f64::from(default))? as i32)
    }

    fn revision(&self) -> Read<u64> {
        self.get("revision").map_or(Ok(0), |value| value.as_u64().map_or_else(|| number(value).map(|number| number as u64), Ok))
    }

    fn flag(&self, key: &str) -> Read<bool> {
        self.get(key).map_or(Ok(false), |value| value.as_bool().ok_or_else(|| wrong("boolean", value)))
    }

    fn status(&self) -> Read<Status> {
        Status::from_name(&self.text("status", "")?)
    }

    fn length(&self, key: &str, default_mm: f64) -> Read<i32> {
        Ok(ki_round(self.real(key, default_mm)? * NM_PER_MM))
    }
}

fn read_text(value: &Value) -> Read<String> {
    value.as_str().map(str::to_owned).ok_or_else(|| wrong("string", value))
}

fn read_group(entry: &Entry) -> Read<Group> {
    let id = entry.id("id")?;
    let pair = |value: &Value| {
        let end = |index: usize| value.get(index).ok_or_else(|| "a differential pair is [positive, negative]".to_owned()).and_then(read_text);
        Ok((end(0)?, end(1)?))
    };
    Ok(Group {
        name: entry.text("name", &id)?,
        color: entry.text("color", "")?,
        nets: entry.texts("nets")?,
        diff_pairs: entry.get("diff_pairs").map_or(Ok(&[][..]), list)?.iter().map(pair).collect::<Read<_>>()?,
        netclass: entry.text("netclass", "")?,
        max_skew: entry.real("max_skew", 0.0)?,
        max_length: entry.real("max_length", 0.0)?,
        status: entry.status()?,
        locked: entry.flag("locked")?,
        id,
    })
}

fn read_corridor(entry: &Entry) -> Read<Corridor> {
    let id = entry.id("id")?;
    let path = read_points(entry.at("path")?)?;
    if path.len() < 2 {
        return Err(format!("corridor {id} needs at least two points"));
    }
    let escapes = entry.entries("escapes")?.map(|escape| Ok(Escape { at: read_point(escape.at("at")?)?, reference: escape.text("ref", "")? }));
    let progress = entry.get("progress").filter(|value| value.is_object()).map(Entry);
    let done = |key: &str| progress.as_ref().map_or(Ok(0), |progress| progress.int(key, 0));
    Ok(Corridor {
        id,
        group: entry.text("group", "")?,
        layer: entry.id("layer")?,
        order: entry.int("order", 0)?,
        path,
        width: entry.length("width", 1.0)?,
        from: entry.texts("from")?,
        to: entry.texts("to")?,
        vias: entry.get("vias").map_or(Ok(Vec::new()), read_points)?,
        escapes: escapes.collect::<Read<_>>()?,
        status: entry.status()?,
        locked: entry.flag("locked")?,
        author: entry.text("author", "")?,
        notes: entry.texts("notes")?,
        routed: done("routed")?,
        total: done("total")?,
        failed: done("failed")?,
        edited: entry.flag("edited")?,
    })
}

fn read_plane(entry: &Entry) -> Read<Plane> {
    let id = entry.id("id")?;
    let outline: Vec<Vec<V2>> = list(entry.at("outline")?)?.iter().map(read_points).collect::<Read<_>>()?;
    if outline.first().is_none_or(|ring| ring.len() < 3) {
        return Err(format!("plane {id} needs an outline of 3+ points"));
    }
    Ok(Plane {
        id,
        net: entry.text("net", "")?,
        layer: entry.id("layer")?,
        color: entry.text("color", "")?,
        outline,
        priority: entry.int("priority", 0)?,
        reference: entry.text("reference", "")?,
        status: entry.status()?,
        locked: entry.flag("locked")?,
        edited: entry.flag("edited")?,
        author: entry.text("author", "")?,
    })
}

impl BoardPlan {
    pub fn to_json(&self) -> Value {
        let groups: Vec<Value> = (self.groups.iter())
            .map(|g| {
                json!({ "id": g.id, "name": g.name, "color": g.color, "nets": g.nets, "diff_pairs": g.diff_pairs, "netclass": g.netclass,
                        "max_skew": g.max_skew, "max_length": g.max_length, "status": g.status.name(), "locked": g.locked })
            })
            .collect();
        let corridor = |c: &Corridor| {
            let escapes: Vec<Value> = c.escapes.iter().map(|escape| json!({ "at": point(escape.at), "ref": escape.reference })).collect();
            let mut entry = json!({ "id": c.id, "group": c.group, "layer": c.layer, "order": c.order, "path": points(&c.path),
                                    "width": f64::from(c.width) / NM_PER_MM, "from": c.from, "to": c.to, "vias": points(&c.vias), "escapes": escapes,
                                    "status": c.status.name(), "locked": c.locked, "author": c.author, "notes": c.notes });
            if c.total != 0 || c.routed != 0 || c.failed != 0 {
                entry["progress"] = json!({ "routed": c.routed, "total": c.total, "failed": c.failed });
            }
            if c.edited {
                entry["edited"] = json!(true);
            }
            entry
        };
        let plane = |p: &Plane| {
            let outline: Vec<Value> = p.outline.iter().map(|ring| points(ring)).collect();
            json!({ "id": p.id, "net": p.net, "layer": p.layer, "color": p.color, "outline": outline, "priority": p.priority, "reference": p.reference,
                    "status": p.status.name(), "locked": p.locked, "edited": p.edited, "author": p.author })
        };
        json!({
            "format": self.format,
            "revision": self.revision,
            "board": self.board,
            "layers": self.layers.iter().map(|l| json!({ "layer": l.layer, "role": l.role, "status": l.status.name(), "note": l.note })).collect::<Vec<_>>(),
            "groups": groups,
            "corridors": self.corridors.iter().map(corridor).collect::<Vec<_>>(),
            "planes": self.planes.iter().map(plane).collect::<Vec<_>>(),
            "splits": self.splits.iter().map(|s| json!({ "id": s.id, "layer": s.layer, "path": points(&s.path), "gap": f64::from(s.gap) / NM_PER_MM })).collect::<Vec<_>>(),
            "notes": self.notes.iter().map(|n| json!({ "id": n.id, "at": point(n.at), "layer": n.layer, "text": n.text, "author": n.author, "target": n.target })).collect::<Vec<_>>(),
            "constraints": self.constraints.iter().map(|k| json!({ "id": k.id, "kind": k.kind, "target": k.target, "ref": k.reference, "author": k.author, "text": k.text })).collect::<Vec<_>>(),
            "history": self.history.iter().map(|h| json!({ "revision": h.revision, "actor": h.actor, "op": h.op, "items": h.items, "at": h.at })).collect::<Vec<_>>(),
        })
    }

    pub fn from_json(value: &Value) -> Result<BoardPlan, String> {
        if !value.is_object() {
            return Err("a plan is a JSON object".to_owned());
        }
        let entry = Entry(value);
        let format = entry.real("format", FORMAT as f64)? as i64;
        if format > FORMAT {
            return Err(format!("plan format {format} is newer than this KiCad ({FORMAT})"));
        }
        let layer = |l: Entry| Ok(Layer { layer: l.id("layer")?, role: l.text("role", "signal")?, status: l.status()?, note: l.text("note", "")? });
        let split = |s: Entry| Ok(Split { id: s.id("id")?, layer: s.id("layer")?, path: read_points(s.at("path")?)?, gap: s.length("gap", 0.3)? });
        let note = |n: Entry| {
            Ok(Note { id: n.id("id")?, at: read_point(n.at("at")?)?, layer: n.text("layer", "*")?, text: n.text("text", "")?, author: n.text("author", "")?, target: n.text("target", "")? })
        };
        let constraint = |k: Entry| {
            let [target, reference, author, text] = ["target", "ref", "author", "text"].map(|key| k.text(key, ""));
            Ok(Constraint { id: k.id("id")?, kind: k.text("kind", "free")?, target: target?, reference: reference?, author: author?, text: text? })
        };
        let history = |h: Entry| Ok(History { revision: h.revision()?, actor: h.text("actor", "")?, op: h.text("op", "")?, items: h.texts("items")?, at: h.text("at", "")? });
        Ok(BoardPlan {
            format,
            revision: entry.revision()?,
            board: entry.text("board", "")?,
            layers: entry.entries("layers")?.map(layer).collect::<Read<_>>()?,
            groups: entry.entries("groups")?.map(|entry| read_group(&entry)).collect::<Read<_>>()?,
            corridors: entry.entries("corridors")?.map(|entry| read_corridor(&entry)).collect::<Read<_>>()?,
            planes: entry.entries("planes")?.map(|entry| read_plane(&entry)).collect::<Read<_>>()?,
            splits: entry.entries("splits")?.map(split).collect::<Read<_>>()?,
            notes: entry.entries("notes")?.map(note).collect::<Read<_>>()?,
            constraints: entry.entries("constraints")?.map(constraint).collect::<Read<_>>()?,
            history: entry.entries("history")?.map(history).collect::<Read<_>>()?,
            load_error: String::new(),
        })
    }
}
