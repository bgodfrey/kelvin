// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) pcbnew/backplane/plan_tool.cpp: what the person's edits in the
// plan view do to the routing plan, with the constraints that tell the agent about them.

use std::collections::BTreeSet;

use crate::geom::V2;
use crate::geom::util::ki_round;

use super::{BoardPlan, Constraint, Corridor, Group, Layer, NM_PER_MM, Note, PERSON, Plane, Status};

const WIDER: f64 = 1.2;
const LEAST_WIDTH: i32 = 200_000;
const LEAST_SPLIT_WIDTH: i32 = 400_000;
const SPLIT_GAP: i32 = 500_000;
const LEAST_DRAWN_WIDTH: i32 = 800_000;
const DRAWN_WIDTH_PER_NET: i32 = 220_000;

pub type Ids = BTreeSet<String>;

#[derive(Debug, Clone, PartialEq)]
pub enum DrawnGroup {
    Known(String),
    New { name: String, nets: Vec<String> },
}

fn shift(points: &mut [V2], delta: V2) {
    for point in points {
        *point = *point + delta;
    }
}

impl BoardPlan {
    fn constrain(&mut self, kind: &str, target: &str, text: String) {
        self.constraints.retain(|c| !(c.kind == kind && c.target == target && c.author == PERSON));
        self.add_constraint(kind, target, text);
    }

    fn add_constraint(&mut self, kind: &str, target: &str, text: String) {
        let id = self.new_id("k");
        self.constraints.push(Constraint { id, kind: kind.to_owned(), target: target.to_owned(), reference: String::new(), author: PERSON.to_owned(), text });
    }

    fn corridor_mut(&mut self, id: &str) -> Option<&mut Corridor> {
        self.corridors.iter_mut().find(|corridor| corridor.id == id)
    }

    fn plane_mut(&mut self, id: &str) -> Option<&mut Plane> {
        self.planes.iter_mut().find(|plane| plane.id == id)
    }

    fn mark_edited(&mut self, id: &str) {
        if let Some(corridor) = self.corridor_mut(id) {
            corridor.edited = true;
        } else if let Some(plane) = self.plane_mut(id) {
            plane.edited = true;
        }
    }

    fn plan_layer(&mut self, layer: &str, role: &str) {
        if !self.layers.iter().any(|entry| entry.layer == layer) {
            self.layers.push(Layer { layer: layer.to_owned(), role: role.to_owned(), status: Status::Proposed, note: String::new() });
        }
    }

    pub fn has_item(&self, id: &str) -> bool {
        self.corridor(id).is_some() || self.plane(id).is_some() || self.notes.iter().any(|note| note.id == id) || self.splits.iter().any(|split| split.id == id)
    }

    pub fn item_layer(&self, id: &str) -> Option<&str> {
        let own = self.corridor(id).map(|corridor| &corridor.layer).or_else(|| self.plane(id).map(|plane| &plane.layer));
        let split = self.splits.iter().find(|split| split.id == id).map(|split| &split.layer);
        let note = self.notes.iter().find(|note| note.id == id && note.layer != "*").map(|note| &note.layer);
        own.or(split).or(note).map(String::as_str)
    }

    pub fn accept(&mut self, ids: &Ids) {
        for id in ids {
            let status = self.corridor(id).map(|corridor| corridor.status).or_else(|| self.plane(id).map(|plane| plane.status));
            if matches!(status, Some(Status::Proposed | Status::Rejected)) {
                self.set_item_status(id, Status::Approved);
            }
        }
    }

    pub fn reject(&mut self, ids: &Ids) {
        for id in ids {
            self.set_item_status(id, Status::Rejected);
            self.constrain("rejected", id, format!("the person rejected {id}: propose something else"));
        }
    }

    pub fn toggle_lock(&mut self, ids: &Ids) {
        for id in ids {
            let locked = match self.corridors.iter_mut().find(|corridor| corridor.id == *id) {
                Some(corridor) => &mut corridor.locked,
                None => match self.plane_mut(id) {
                    Some(plane) => &mut plane.locked,
                    None => continue,
                },
            };
            *locked = !*locked;
            if *locked {
                self.constrain("keep", id, format!("the person locked {id}: do not change it"));
            } else {
                self.constraints.retain(|c| !(c.kind == "keep" && c.target == *id));
            }
        }
    }

    pub fn reorder(&mut self, ids: &Ids, later: bool) {
        let mut ranked: Vec<usize> = (0..self.corridors.len()).collect();
        ranked.sort_by_key(|index| self.corridors[*index].order);
        let chosen = |index: usize| ids.contains(&self.corridors[index].id);
        if later {
            for at in (1..ranked.len()).rev() {
                if chosen(ranked[at - 1]) && !chosen(ranked[at]) {
                    ranked.swap(at - 1, at);
                }
            }
        } else {
            for at in 1..ranked.len() {
                if chosen(ranked[at]) && !chosen(ranked[at - 1]) {
                    ranked.swap(at - 1, at);
                }
            }
        }
        for (rank, index) in ranked.into_iter().enumerate() {
            self.corridors[index].order = rank as i32 + 1;
        }
        for id in ids {
            if let Some(order) = self.corridor(id).map(|corridor| corridor.order) {
                self.constrain("order", id, format!("the person wants {id} routed as number {order}"));
            }
        }
    }

    pub fn scale_width(&mut self, ids: &Ids, wider: bool) {
        let factor = if wider { WIDER } else { 1.0 / WIDER };
        for id in ids {
            if let Some(corridor) = self.corridor_mut(id) {
                corridor.width = ki_round(f64::from(corridor.width) * factor).max(LEAST_WIDTH);
                corridor.edited = true;
                let width = f64::from(corridor.width) / NM_PER_MM;
                self.constrain("width", id, format!("the person set {id} to {width:.2} mm wide"));
            }
        }
    }

    pub fn move_to_layer(&mut self, ids: &Ids, layer: &str) {
        for id in ids {
            if let Some(corridor) = self.corridor_mut(id) {
                corridor.layer = layer.to_owned();
            } else if let Some(plane) = self.plane_mut(id) {
                plane.layer = layer.to_owned();
            }
            self.mark_edited(id);
            self.constrain("layer", id, format!("the person moved {id} to {layer}"));
        }
        self.plan_layer(layer, "signal");
    }

    pub fn merge_groups(&mut self, ids: &Ids) {
        let mut into = String::new();
        for id in ids {
            let Some(old) = self.corridor(id).map(|corridor| corridor.group.clone()) else { continue };
            if into.is_empty() {
                into = old;
                continue;
            }
            if old == into {
                continue;
            }
            if let Some(from) = self.group(&old).cloned()
                && let Some(to) = self.groups.iter_mut().find(|group| group.id == into)
            {
                for net in from.nets {
                    if !to.nets.contains(&net) {
                        to.nets.push(net);
                    }
                }
                to.diff_pairs.extend(from.diff_pairs);
            }
            for corridor in self.corridors.iter_mut().filter(|corridor| corridor.group == old) {
                corridor.group.clone_from(&into);
            }
            self.groups.retain(|group| group.id != old);
        }
        if !into.is_empty() {
            self.constrain("group", &into, format!("the person merged groups into {into}: route them as one bus"));
        }
    }

    pub fn split_group(&mut self, id: &str, moving: &Ids) -> Option<String> {
        let source = self.corridors.iter().position(|corridor| corridor.id == id)?;
        let from = self.groups.iter().position(|group| group.id == self.corridors[source].group)?;
        let split = Group {
            id: self.new_id("g"),
            name: format!("{} (split)", self.groups[from].name),
            nets: moving.iter().cloned().collect(),
            color: String::new(),
            ..self.groups[from].clone()
        };
        let (group, old) = (split.id.clone(), self.groups[from].id.clone());
        self.groups[from].nets.retain(|net| !moving.contains(net));
        let all = moving.len() + self.groups[from].nets.len();
        self.groups.push(split);

        let mut copy = Corridor { id: self.new_id("c"), group: group.clone(), order: self.corridors.len() as i32 + 1, edited: true, author: PERSON.to_owned(), ..self.corridors[source].clone() };
        let width = self.corridors[source].width;
        copy.width = ((i64::from(width) * moving.len() as i64 / all as i64) as i32).max(LEAST_SPLIT_WIDTH);
        let kept = (width - copy.width).max(LEAST_SPLIT_WIDTH);
        (self.corridors[source].width, self.corridors[source].edited) = (kept, true);
        shift(&mut copy.path, V2::new(0, kept / 2 + copy.width / 2 + SPLIT_GAP));
        let made = copy.id.clone();
        self.corridors.push(copy);
        self.constrain("group", &group, format!("the person split {} nets out of {old} into {group}", moving.len()));
        Some(made)
    }

    pub fn add_note(&mut self, at: V2, layer: &str, target: &str, text: &str) {
        let id = self.new_id("n");
        self.notes.push(Note { id, at, layer: layer.to_owned(), text: text.to_owned(), author: PERSON.to_owned(), target: target.to_owned() });
        self.add_constraint("free", target, text.to_owned());
    }

    pub fn delete_items(&mut self, ids: &Ids) {
        for id in ids.iter().filter(|id| id.starts_with("c-") || id.starts_with("p-")) {
            self.constrain("removed", id, format!("the person deleted {id}: do not propose it again"));
        }
        self.corridors.retain(|item| !ids.contains(&item.id));
        self.planes.retain(|item| !ids.contains(&item.id));
        self.notes.retain(|item| !ids.contains(&item.id));
        self.splits.retain(|item| !ids.contains(&item.id));
    }

    pub fn shift_items(&mut self, ids: &Ids, delta: V2) {
        for id in ids {
            if let Some(corridor) = self.corridor_mut(id) {
                shift(&mut corridor.path, delta);
                shift(&mut corridor.vias, delta);
            } else if let Some(plane) = self.plane_mut(id) {
                for ring in &mut plane.outline {
                    shift(ring, delta);
                }
            }
            for note in self.notes.iter_mut().filter(|note| note.id == *id) {
                note.at = note.at + delta;
            }
        }
    }

    pub fn shift_corner(&mut self, id: &str, corner: usize, delta: V2) {
        let points = match self.corridors.iter_mut().find(|corridor| corridor.id == id) {
            Some(corridor) => Some(&mut corridor.path),
            None => self.plane_mut(id).and_then(|plane| plane.outline.first_mut()),
        };
        if let Some(point) = points.and_then(|points| points.get_mut(corner)) {
            *point = *point + delta;
        }
    }

    pub fn move_items(&mut self, ids: &Ids, delta: V2) {
        self.shift_items(ids, delta);
        let mm = |nm: i32| f64::from(nm) / NM_PER_MM;
        for id in ids {
            self.mark_edited(id);
            self.constrain("path", id, format!("the person moved {id} by ({:.2}, {:.2}) mm: keep it there", mm(delta.x), mm(delta.y)));
        }
    }

    pub fn move_corner(&mut self, id: &str, corner: usize, delta: V2) {
        self.shift_corner(id, corner, delta);
        self.mark_edited(id);
        self.constrain("path", id, format!("the person reshaped {id}: keep its shape"));
    }

    pub fn add_corner(&mut self, id: &str, before: usize, at: V2) {
        if let Some(corridor) = self.corridor_mut(id) {
            corridor.path.insert(before, at);
            corridor.edited = true;
            self.constrain("path", id, format!("the person reshaped {id}: keep its path"));
        }
    }

    pub fn draw_corridor(&mut self, path: Vec<V2>, layer: &str, group: DrawnGroup) -> Option<String> {
        let group = match group {
            DrawnGroup::Known(id) => id,
            DrawnGroup::New { name, nets } => {
                let id = self.new_id("g");
                let new = Group {
                    id: id.clone(),
                    name,
                    color: String::new(),
                    nets,
                    diff_pairs: Vec::new(),
                    netclass: String::new(),
                    max_skew: 0.0,
                    max_length: 0.0,
                    status: Status::Proposed,
                    locked: false,
                };
                self.groups.push(new);
                id
            }
        };
        let nets = self.group(&group)?.nets.len() as i32;
        let id = self.new_id("c");
        self.corridors.push(Corridor {
            id: id.clone(),
            group: group.clone(),
            layer: layer.to_owned(),
            order: self.corridors.len() as i32 + 1,
            path,
            width: (nets * DRAWN_WIDTH_PER_NET).max(LEAST_DRAWN_WIDTH),
            from: Vec::new(),
            to: Vec::new(),
            vias: Vec::new(),
            escapes: Vec::new(),
            status: Status::Proposed,
            locked: false,
            author: PERSON.to_owned(),
            notes: Vec::new(),
            routed: 0,
            total: 0,
            failed: 0,
            edited: true,
        });
        self.plan_layer(layer, "signal");
        self.constrain("path", &id, format!("the person drew {id} for {group} on {layer}: route it this way"));
        Some(id)
    }

    pub fn draw_plane(&mut self, outline: Vec<V2>, layer: &str, net: &str) -> String {
        let id = self.new_id("p");
        self.planes.push(Plane {
            id: id.clone(),
            net: net.to_owned(),
            layer: layer.to_owned(),
            color: String::new(),
            outline: vec![outline],
            priority: self.planes.len() as i32 + 1,
            reference: String::new(),
            status: Status::Proposed,
            locked: false,
            edited: true,
            author: PERSON.to_owned(),
        });
        match self.layers.iter_mut().find(|entry| entry.layer == layer) {
            Some(entry) => "power".clone_into(&mut entry.role),
            None => self.plan_layer(layer, "power"),
        }
        self.constrain("path", &id, format!("the person drew the {net} plane region {id} on {layer}"));
        id
    }

    pub fn reject_layer(&mut self, layer: &str) {
        self.set_layer_status(layer, Status::Rejected);
        self.constrain("rejected", layer, format!("the person rejected the plan for {layer}: re-plan it"));
    }

    pub fn back_to_planning(&mut self) {
        for corridor in self.corridors.iter_mut().filter(|item| matches!(item.status, Status::Routing | Status::Approved)) {
            corridor.status = Status::Proposed;
        }
        for plane in self.planes.iter_mut().filter(|item| item.status == Status::Approved) {
            plane.status = Status::Proposed;
        }
        for layer in self.layers.iter_mut().filter(|item| item.status == Status::Approved) {
            layer.status = Status::Proposed;
        }
        self.constrain("replan", "", "the person asked for a new plan: keep every person edit, lock and note".to_owned());
    }
}
