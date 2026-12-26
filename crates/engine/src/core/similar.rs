use serde_json::{Value, json};

use crate::core::ReadScope;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::item::Drawing;
use crate::pcb::layer::F_CU;
use crate::pcb::track::{BoardTrack, ViaType};
use crate::sch::field::FieldId;
use crate::sch::label::LabelKind;
use crate::sch::screen::{SchItem, Screen};

use super::args::{ArgDef, ArgKind, Args};
use super::design::{Design, DocId};
use super::queries::QueryDef;
use super::{CommandError, Engine};

pub(super) const SELECT_SIMILAR: QueryDef = QueryDef {
    name: "select.similar",
    effects: &[],
    scope: ReadScope::Any,
    title: "Find similar items",
    description: "Returns every item like one item of the board or of a schematic, so that they can be edited together. \
                  Items are alike when they are of the same kind and agree with the given item on every condition named in \
                  match. Conditions by kind: footprint: value, footprint, side; track or arc: width, layer, net, net_class; \
                  via: size (diameter and drill), layers, net, net_class; pad: size, net, net_class; symbol: value, \
                  footprint, symbol (library symbol); board text: text_size, layer; schematic text: text_size; label: text, \
                  text_size. An empty match returns every item of the kind. conditions lists the conditions of the kind \
                  with the item's own values (lengths in nanometres) and whether each was used. ids are in the document of \
                  the item and include it; other_sheets are the alike items on the other sheets of the schematic.",
    args: &[
        ArgDef::new("id", ArgKind::Id, "A footprint, track, arc, via, pad, board text, symbol, schematic text, or label.").required(),
        ArgDef::new("match", ArgKind::Texts, "The conditions that must all hold. Omit for the usual ones: value and footprint, width and layer, size, or text_size."),
        ArgDef::new("in", ArgKind::Text, "Where the item is, for a project whose footprint and symbol share an id. Omit for the board first.").values(&["board", "schematic"]),
    ],
    run: select_similar,
};

struct Trait {
    name: &'static str,
    value: Value,
    usual: bool,
}

struct Shape {
    kind: &'static str,
    traits: Vec<Trait>,
}

fn usual(name: &'static str, value: impl Into<Value>) -> Trait {
    Trait { name, value: value.into(), usual: true }
}

fn other(name: &'static str, value: impl Into<Value>) -> Trait {
    Trait { name, value: value.into(), usual: false }
}

fn shape(kind: &'static str, traits: Vec<Trait>) -> Shape {
    Shape { kind, traits }
}

fn class_names(design: &Design, board: &Board) -> Vec<String> {
    let classes = design.net_settings.as_ref().map(crate::properties::net_classes);
    board.nets.iter().map(|net| classes.as_ref().map_or_else(|| "Default".to_owned(), |classes| classes.effective_name(net))).collect()
}

fn net_traits(board: &Board, classes: &[String], net: i32) -> [Trait; 2] {
    let class = usize::try_from(net).ok().and_then(|net| classes.get(net)).map_or("Default", String::as_str);
    [other("net", board.net_name(net)), other("net_class", class)]
}

fn board_shapes(design: &Design, board: &Board) -> Vec<(Kiid, Shape)> {
    let classes = class_names(design, board);
    let footprints = board.footprints.iter().map(|footprint| {
        let side = if footprint.layer == F_CU { "front" } else { "back" };
        (footprint.uuid, shape("footprint", vec![usual("value", footprint.value()), usual("footprint", footprint.fpid.format()), other("side", side)]))
    });
    let pads = board.footprints.iter().flat_map(|footprint| &footprint.pads).map(|pad| {
        let size = pad.size(F_CU);
        let mut traits = vec![usual("size", json!([size.x, size.y]))];
        traits.extend(net_traits(board, &classes, pad.net));
        (pad.uuid, shape("pad", traits))
    });
    let tracks = board.tracks.iter().map(|item| match item {
        BoardTrack::Track(track) => {
            let mut traits = vec![usual("width", track.width), usual("layer", board.layer_name(track.layer))];
            traits.extend(net_traits(board, &classes, track.net));
            (track.uuid, shape("track", traits))
        }
        BoardTrack::Via(via) => {
            let diameter = via.padstack.copper_layer(F_CU).shape.size.x;
            let (top, bottom) = via.layer_pair();
            let layers = if via.via_type == ViaType::Through { "through".to_owned() } else { format!("{} to {}", board.layer_name(top), board.layer_name(bottom)) };
            let mut traits = vec![usual("size", json!([diameter, via.padstack.drill.size.x])), other("layers", layers)];
            traits.extend(net_traits(board, &classes, via.net));
            (via.uuid, shape("via", traits))
        }
    });
    let texts = board.drawings.iter().filter_map(|drawing| match drawing {
        Drawing::Text(text) => {
            let size = text.base.size;
            Some((text.uuid, shape("text", vec![usual("text_size", json!([size.x, size.y])), other("layer", board.layer_name(text.layer))])))
        }
        _ => None,
    });
    footprints.chain(pads).chain(tracks).chain(texts).collect()
}

fn screen_shapes(screen: &Screen) -> Vec<(Kiid, Shape)> {
    let size = |x: i32| i64::from(x) * 100;
    screen
        .items
        .iter()
        .filter_map(|item| match item {
            SchItem::Symbol(symbol) => {
                let field = |id| symbol.fields.iter().find(|field| field.id == id).map_or("", |field| field.text.text.as_str());
                let traits = vec![usual("value", field(FieldId::Value)), usual("footprint", field(FieldId::Footprint)), other("symbol", symbol.lib_id.format())];
                Some((symbol.uuid, shape("symbol", traits)))
            }
            SchItem::Text(text) => Some((text.uuid, shape("text", vec![usual("text_size", json!([size(text.text.size.x), size(text.text.size.y)]))]))),
            SchItem::Label(label) => {
                let traits = vec![other("text", label.text.text.as_str()), usual("text_size", json!([size(label.text.size.x), size(label.text.size.y)]))];
                let kind = match label.kind {
                    LabelKind::Local => "label",
                    LabelKind::Global => "global_label",
                    LabelKind::Hierarchical => "hierarchical_label",
                    LabelKind::Directive => "directive_label",
                };
                Some((label.uuid, shape(kind, traits)))
            }
            _ => None,
        })
        .collect()
}

fn shapes(design: &Design, doc: DocId) -> Vec<(Kiid, Shape)> {
    match doc {
        DocId::Board => board_shapes(design, design.pcb()),
        DocId::Screen(_) => screen_shapes(design.screen(doc)),
        DocId::DrawingSheet | DocId::Footprint(_) | DocId::SymbolLib(_) => Vec::new(),
    }
}

fn select_similar(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let design = engine.design();
    let id = args.id("id");
    let mut found = None;
    let place = args.opt_text("in");
    let mut documents = design.documents();
    documents.sort_by_key(|doc| !matches!(doc, DocId::Board));
    documents.retain(|doc| place.is_none_or(|place| matches!(doc, DocId::Board) == (place == "board")));
    for doc in documents {
        let items = shapes(design, doc);
        if let Some(at) = items.iter().position(|(item, _)| *item == id) {
            found = Some((doc, items, at));
            break;
        }
    }
    let Some((doc, items, at)) = found else {
        return Err(CommandError::argument("id", format!("{id} is not a footprint, track, via, pad, text, symbol, or label")));
    };
    let like = &items[at].1;
    let wanted: Vec<&str> = match args.opt_texts("match") {
        Some(names) => {
            let offered: Vec<&str> = like.traits.iter().map(|t| t.name).collect();
            if let Some(unknown) = names.iter().find(|name| !offered.contains(&name.as_str())) {
                return Err(CommandError::argument("match", format!("{unknown:?} is not a condition of a {}; use {}", like.kind, offered.join(", "))));
            }
            names.iter().map(String::as_str).collect()
        }
        None => like.traits.iter().filter(|t| t.usual).map(|t| t.name).collect(),
    };
    let alike = |candidate: &Shape| {
        candidate.kind == like.kind
            && like.traits.iter().filter(|t| wanted.contains(&t.name)).all(|t| candidate.traits.iter().any(|c| c.name == t.name && c.value == t.value))
    };
    let matching = |items: &[(Kiid, Shape)]| items.iter().filter(|(_, candidate)| alike(candidate)).map(|(id, _)| id.to_string()).collect::<Vec<_>>();
    let other_sheets: Vec<String> = match doc {
        DocId::Screen(_) => design.documents().into_iter().filter(|other| *other != doc && matches!(other, DocId::Screen(_))).flat_map(|other| matching(&shapes(design, other))).collect(),
        _ => Vec::new(),
    };
    let conditions: Vec<Value> = like.traits.iter().map(|t| json!({ "name": t.name, "value": t.value, "used": wanted.contains(&t.name) })).collect();
    Ok(json!({ "kind": like.kind, "conditions": conditions, "ids": matching(&items), "other_sheets": other_sheets }))
}
