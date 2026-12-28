use kelvin_engine::core::{DocId, Engine};
use kelvin_engine::geom::V2;
use kelvin_engine::geom::box2::Box2I;
use kelvin_engine::pcb::item_bbox::footprint_bbox;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::ax::{MarkDraw, MarkKind, Views, show_in_window};

pub const DESCRIPTION: &str = "The person's Kelvin window, while this chat is on screen. show frames your saved copy beside the chat: focus, view (board or schematic), sheet, box, marks, as in render, or parts [\"R1\",\"U4\"] to box and label them on the board. run names one command: appearance, units, Preferences and the shortcut list open or change at once; any other becomes a button for the person, so do not wait for it. find lists commands by words. Every reply says what they look at and have selected in their project.";

pub fn schema() -> Value {
    let text = json!({ "type": "string" });
    json!({ "type": "object", "properties": { "show": { "type": "object" }, "run": text, "why": { "type": "string", "description": "why the person should press it" }, "find": text }, "additionalProperties": false })
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Spot {
    points: Vec<[i32; 2]>,
    #[serde(default)]
    area: bool,
    label: String,
    color: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shown {
    pub document: String,
    pub sheet: Option<usize>,
    frame: [i32; 4],
    spots: Vec<Spot>,
}

impl Shown {
    pub fn frame(&self) -> Box2I {
        let [left, top, right, bottom] = self.frame;
        Box2I::by_corners(V2::new(left, top), V2::new(right, bottom))
    }

    pub fn marks(&self) -> Vec<MarkDraw> {
        self.spots.iter().filter_map(|spot| {
            let points: Vec<V2> = spot.points.iter().map(|&[x, y]| V2::new(x, y)).collect();
            let kind = match points[..] {
                [at] => MarkKind::At(at),
                [a, b] if spot.area => MarkKind::Box(Box2I::by_corners(a, b)),
                [a, b] => MarkKind::Line(a, b),
                _ => return None,
            };
            Some(MarkDraw { kind, label: spot.label.clone(), color: spot.color })
        }).collect()
    }
}

fn corners(area: &Box2I) -> [i32; 4] {
    [area.left(), area.top(), area.right(), area.bottom()]
}

const PART_COLOR: &str = "orange";
const ROOM: i32 = 4_000_000;

fn name_parts(engine: &Engine, args: &mut Value) -> Result<(), String> {
    let Some(parts) = args.as_object_mut().and_then(|args| args.remove("parts")) else { return Ok(()) };
    let parts: Vec<String> = serde_json::from_value(parts).map_err(|error| format!("app: parts: {error}"))?;
    let (_, board) = engine.design().board.as_ref().ok_or("app: the design has no board")?;
    let mm = |area: &Box2I| corners(area).map(|part| f64::from(part) / 1e6);
    let mut around: Option<Box2I> = None;
    let mut marks = Vec::new();
    for name in &parts {
        let index = engine.ax().names().part(name).map_err(|error| error.to_string())?;
        let Some(area) = footprint_bbox(board, &board.footprints[index as usize], false) else { continue };
        marks.push(json!({ "box": mm(&area), "label": name, "color": PART_COLOR }));
        match &mut around {
            Some(around) => { around.merge(&area); }
            None => around = Some(area),
        }
    }
    if let Some(given) = args["marks"].as_array() {
        marks.extend(given.iter().cloned());
    }
    args["marks"] = json!(marks);
    if let Some(around) = around && ["focus", "box", "view", "sheet"].iter().all(|name| args[name].is_null()) {
        args["box"] = json!(mm(&around.inflated_by(ROOM)));
    }
    args["view"] = json!("board");
    Ok(())
}

pub fn shown(engine: &Engine, views: &mut Views, mut args: Value) -> Result<Shown, String> {
    name_parts(engine, &mut args)?;
    let (framed, _) = show_in_window(engine, views, args)?;
    let design = engine.design();
    let document = match framed.index {
        Some(index) => DocId::Screen(design.schematic().hierarchy[index].screen),
        None => DocId::Board,
    };
    let spots = framed.drawn.iter().map(|mark| {
        let (points, area) = match &mark.kind {
            MarkKind::At(at) => (vec![[at.x, at.y]], false),
            MarkKind::Line(a, b) => (vec![[a.x, a.y], [b.x, b.y]], false),
            MarkKind::Box(area) => {
                let [left, top, right, bottom] = corners(area);
                (vec![[left, top], [right, bottom]], true)
            }
        };
        Spot { points, area, label: mark.label.clone(), color: mark.color }
    }).collect();
    Ok(Shown { document: design.name(document), sheet: framed.index, frame: corners(&framed.frame), spots })
}
