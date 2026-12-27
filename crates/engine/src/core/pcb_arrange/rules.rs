use std::collections::HashMap;

use serde::Deserialize;
use serde_json::Value;

use crate::pcb::board::Board;

use super::super::CommandError;
use super::model::{Block, Rect};

const TOGETHER: f64 = 2.0;
const MOST_WEIGHT: f64 = 20.0;

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct Asked {
    areas: Vec<Area>,
    together: Vec<Vec<String>>,
    nets: HashMap<String, f64>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Area {
    refs: Vec<String>,
    r#box: [f64; 4],
}

#[derive(Debug, Default)]
pub(super) struct Rules {
    areas: Vec<(usize, Rect)>,
    together: Vec<Vec<usize>>,
    nets: Vec<(i32, f64)>,
}

fn wrong(reason: String) -> CommandError {
    CommandError::argument("rules", reason)
}

impl Rules {
    pub fn read(board: &Board, codes: &HashMap<i32, usize>, value: Option<&Value>) -> Result<Rules, CommandError> {
        let Some(value) = value else { return Ok(Rules::default()) };
        let asked: Asked = serde_json::from_value(value.clone()).map_err(|error| wrong(format!("{error}; expected {{\"areas\":[{{\"refs\":[\"U1\"],\"box\":[x1,y1,x2,y2]}}],\"together\":[[\"U1\",\"L1\"]],\"nets\":{{\"CLK\":3}}}}, lengths in mm")))?;
        let find = |name: &String| board.footprints.iter().position(|footprint| footprint.reference() == name.as_str()).ok_or_else(|| wrong(format!("the board has no footprint {name}")));
        let mut rules = Rules::default();
        for Area { refs, r#box: [x1, y1, x2, y2] } in &asked.areas {
            let area = Rect { x1: x1.min(*x2), y1: y1.min(*y2), x2: x1.max(*x2), y2: y1.max(*y2) };
            for name in refs {
                let index = find(name)?;
                if rules.areas.iter().any(|(other, _)| *other == index) {
                    return Err(wrong(format!("{name} is in two areas")));
                }
                rules.areas.push((index, area));
            }
        }
        for group in &asked.together {
            rules.together.push(group.iter().map(find).collect::<Result<_, _>>()?);
        }
        for (name, weight) in &asked.nets {
            if !(0.0..=MOST_WEIGHT).contains(weight) {
                return Err(wrong(format!("the weight of {name} is {weight}; expected 0 to {MOST_WEIGHT}, where 1 is usual")));
            }
            let code = codes.keys().find(|code| board.net_name(**code) == name).ok_or_else(|| wrong(format!("no net {name} joins two pads")))?;
            rules.nets.push((*code, *weight));
        }
        Ok(rules)
    }

    pub fn apply(&self, codes: &HashMap<i32, usize>, blocks: &mut [Block], weights: &mut Vec<f64>) {
        for (net, weight) in &self.nets {
            weights[codes[net]] = *weight;
        }
        for (index, area) in &self.areas {
            blocks[*index].area = Some(*area);
        }
        for group in &self.together {
            for &index in group {
                let body = blocks[index].body;
                blocks[index].pads.push((weights.len(), [(body.x1 + body.x2) / 2.0, (body.y1 + body.y2) / 2.0]));
            }
            weights.push(TOGETHER);
        }
    }
}
