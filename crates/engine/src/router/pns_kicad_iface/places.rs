use std::collections::BTreeSet;

use crate::libeval::drc_rule::DrcRuleCondition;
use crate::libeval::units::{is_same_as_nocase, wild_compare_string};
use crate::pcb::drc::item_props::{clearance_overrides, has_drilled_hole, pad_of};
use crate::pcb::expr::functions::{collides_with_courtyard, in_pair_named, sniff_kiid, test_footprint_selector};
use crate::pcb::expr::item::ItemId;
use crate::pcb::expr::{ExprBoard, PcbExpr};
use crate::pcb::layer::{B_CU, F_CU};
use crate::pcb::padstack::PadstackMode;
use crate::properties::ItemRef;

pub(super) struct Places {
    areas: Vec<ItemId>,
    footprints: BTreeSet<usize>,
    words: BTreeSet<String>,
}

#[derive(PartialEq, Eq, Hash)]
pub(super) struct NetMarks {
    class: String,
    named: Vec<[bool; 2]>,
    unset: bool,
}

const PAD: u32 = u32::MAX;
const TRACK: u32 = PAD - 1;

fn quoted(expression: &str) -> impl Iterator<Item = &str> {
    expression.split(['\'', '"']).skip(1).step_by(2)
}

fn unquoted(expression: &str) -> impl Iterator<Item = &str> {
    expression.split(['\'', '"']).step_by(2)
}

fn quotes_a_quote(expression: &str) -> bool {
    let mut open = None;
    expression.chars().filter(|sign| ['\'', '"'].contains(sign)).any(|sign| match open {
        Some(started) if started != sign => true,
        Some(_) => {
            open = None;
            false
        }
        None => {
            open = Some(sign);
            false
        }
    })
}

fn last_word(text: &str) -> &str {
    text.rsplit(|sign: char| !(sign.is_alphanumeric() || "._".contains(sign))).next().unwrap_or_default()
}

fn first_word(text: &str) -> &str {
    text.split(|sign: char| !(sign.is_alphanumeric() || "._".contains(sign))).next().unwrap_or_default()
}

fn reads_only_quoted_names(expression: &str) -> bool {
    let parts: Vec<&str> = unquoted(expression).collect();
    let alike = |a: &str, b: &str| a.split_once('.').zip(b.split_once('.')).is_some_and(|((_, a), (_, b))| a == b && ["Net", "NetName", "NetClass"].contains(&a));
    parts.iter().enumerate().all(|(index, part)| {
        let compares = part.match_indices("==").chain(part.match_indices("!=")).all(|(at, _)| {
            let (before, after) = (part[..at].trim_end(), part[at + 2..].trim_start());
            before.is_empty() && index > 0 || after.is_empty() && index + 1 < parts.len() || alike(last_word(before), first_word(after))
        });
        let calls = part.match_indices('(').filter(|&(at, _)| !last_word(&part[..at]).is_empty()).all(|(at, _)| {
            let argument = part[at + 1..].trim_start();
            argument.starts_with(')') || argument.is_empty() && index + 1 < parts.len()
        });
        compares && calls
    })
}

impl Places {
    pub(super) fn cover(condition: &DrcRuleCondition<PcbExpr>) -> bool {
        let names_an_item = |text: &str| text == "A" || text == "B" || sniff_kiid(text);
        let counts = |code: &str| code.contains(|sign: char| sign.is_ascii_digit() || "<>+*/".contains(sign));
        let expression = condition.expression();
        condition.reads_only_places() && !quotes_a_quote(expression) && !quoted(expression).any(names_an_item) && !unquoted(expression).any(counts) && reads_only_quoted_names(expression)
    }

    pub(super) fn of<'c>(board: &ExprBoard, conditions: impl Iterator<Item = &'c DrcRuleCondition<PcbExpr>>) -> Places {
        let words: BTreeSet<String> = conditions.flat_map(|condition| quoted(condition.expression())).map(str::to_string).collect();
        let named: BTreeSet<ItemId> = words.iter().flat_map(|word| board.zones_named(word)).collect();
        let areas = board.zones_named("*").into_iter().filter(|area| named.contains(area)).collect();
        let footprints = (0..board.board.footprints.len()).filter(|&footprint| words.iter().any(|word| test_footprint_selector(board, footprint, word))).collect();
        Places { areas, footprints, words }
    }

    pub(super) fn net_marks(&self, board: &ExprBoard, net: i32) -> NetMarks {
        let known = usize::try_from(net).ok();
        let class = known.and_then(|net| board.net_classes.get(net)).map_or_else(String::new, |class| class.shared_name().into_owned());
        let name = known.and_then(|net| board.board.nets.get(net)).map_or("", String::as_str);
        let has_net = |wanted: &str| board.board.nets.iter().any(|known| known == wanted);
        let named = self.words.iter().map(|word| [is_same_as_nocase(name, word) || wild_compare_string(word, name, false), in_pair_named(has_net, name, word)]).collect();
        NetMarks { class, named, unset: net < 0 }
    }

    pub(super) fn plain_pad(&self, board: &ExprBoard, item: ItemId) -> Option<Vec<u32>> {
        let (footprint, pad) = pad_of(board.board, item)?;
        let tied = footprint.is_net_tie() || !footprint.net_tie_pad_groups.is_empty();
        let same_on_all_layers = pad.padstack.mode == PadstackMode::Normal && !pad.padstack.remove_unconnected();
        if tied || !same_on_all_layers || clearance_overrides(board.board, item).is_some() {
            return None;
        }
        let slot = pad.padstack.drill.size.x != pad.padstack.drill.size.y;
        let mut marks = vec![PAD, pad.attribute as u32, u32::from(slot), item.layer(board.board).0 as u32, footprint.layer.0 as u32, u32::from(has_drilled_hole(board.board, item))];
        marks.append(&mut self.around(board, item));
        Some(marks)
    }

    pub(super) fn plain_track(&self, board: &ExprBoard, item: ItemId) -> Option<Vec<u32>> {
        let ItemRef::Via(via) = item.view(board.board) else {
            return Some([TRACK, item.layer(board.board).0 as u32].into_iter().chain(self.around(board, item)).collect());
        };
        let same_on_all_layers = via.padstack.mode == PadstackMode::Normal && !via.padstack.remove_unconnected();
        let ends = [via.padstack.drill.start, via.padstack.drill.end].map(|layer| layer.0 as u32);
        same_on_all_layers.then(|| [TRACK, ends[0], ends[1]].into_iter().chain(self.around(board, item)).collect())
    }

    pub(super) fn around(&self, board: &ExprBoard, item: ItemId) -> Vec<u32> {
        let bounds = board.bounding_box(item);
        let layer = item.layer(board.board);
        let mut around = Vec::new();
        board.query_courtyard_index(&bounds, |footprint| {
            for (side, bit) in [(F_CU, 0), (B_CU, 1)] {
                if self.footprints.contains(&footprint) && collides_with_courtyard(board, item, None, layer, footprint, side) {
                    around.push(2 * footprint as u32 + bit);
                }
            }
            true
        });
        around.sort_unstable();
        let shape = board.effective_shape(item, layer);
        let first_area = 2 * board.board.footprints.len() as u32;
        for (index, &area) in self.areas.iter().enumerate() {
            if board.bounding_box(area).intersects(&bounds) && board.deflated_zone_outline(area).collide_shape(shape.as_ref(), 0, None, None) {
                around.push(first_area + index as u32);
            }
        }
        around
    }
}
