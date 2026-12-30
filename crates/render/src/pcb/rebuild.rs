
use rayon::prelude::*;
use rustc_hash::{FxHashMap, FxHashSet};

use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::footprint::Footprint;

use super::*;

const LOD_SLACK: f64 = 1e-6;

#[derive(Clone)]
pub(super) struct Built {
    view: ViewOptions,
    pub(super) pixels_per_nm: f64,
    uuids: Vec<Kiid>,
}

impl Built {
    pub(super) fn of(board: &Board, view: &ViewOptions, pixels_per_nm: f64) -> Built {
        Built { view: view.clone(), pixels_per_nm, uuids: top_uuids(board) }
    }
}

fn same_painting(a: &ViewOptions, b: &ViewOptions) -> bool {
    (&a.display, &a.visibility, a.active_layer, a.high_contrast, a.flipped) == (&b.display, &b.visibility, b.active_layer, b.high_contrast, b.flipped)
        && (&a.net_color_index, &a.selected_footprints, &a.forced_transparency, &a.footprint_tints) == (&b.net_color_index, &b.selected_footprints, &b.forced_transparency, &b.footprint_tints)
}

fn ordered_items(painted: &FxHashSet<ItemId>, again: &FxHashMap<ItemId, ItemId>) -> Vec<ItemId> {
    let mut items: Vec<ItemId> = painted.iter().copied().chain(again.keys().copied().filter(|item| !painted.contains(item))).collect();
    items.sort_unstable_by_key(|&item| match item {
        ItemId::Track(i) => (0, 0, 0, i),
        ItemId::Drawing(i) => (1, 0, 0, i),
        ItemId::Zone(i) => (2, 0, 0, i),
        ItemId::Point(i) => (3, 0, 0, i),
        ItemId::Footprint(f) => (4, f, 0, 0),
        ItemId::FpPad(f, i) => (4, f, 1, i),
        ItemId::FpDrawing(f, i) => (4, f, 2, i),
        ItemId::FpField(f, i) => (4, f, 3, i),
        ItemId::FpZone(f, i) => (4, f, 4, i),
        ItemId::FpPoint(f, i) => (4, f, 5, i),
        ItemId::BoardOutline => (5, 0, 0, 0),
    });
    items
}

fn top_uuid_iter(board: &Board) -> impl Iterator<Item = Kiid> + '_ {
    let tracks = board.tracks.iter().map(kelvin_engine::pcb::track::BoardTrack::uuid);
    let drawings = board.drawings.iter().map(kelvin_engine::pcb::item::Drawing::uuid);
    let zones = board.zones.iter().map(|z| z.uuid);
    let points = board.points.iter().map(|p| p.uuid);
    tracks.chain(drawings).chain(zones).chain(points).chain(board.footprints.iter().map(|f| f.uuid))
}

fn top_uuids(board: &Board) -> Vec<Kiid> {
    top_uuid_iter(board).collect()
}

pub fn footprint_items(board: &Board, f: usize) -> impl Iterator<Item = ItemId> {
    let fp = &board.footprints[f];
    let pads = (0..fp.pads.len()).map(move |i| ItemId::FpPad(f, i));
    let drawings = (0..fp.drawings.len()).map(move |i| ItemId::FpDrawing(f, i));
    let fields = (0..fp.fields.len()).map(move |i| ItemId::FpField(f, i));
    let zones = (0..fp.zones.len()).map(move |i| ItemId::FpZone(f, i));
    let points = (0..fp.points.len()).map(move |i| ItemId::FpPoint(f, i));
    std::iter::once(ItemId::Footprint(f)).chain(pads).chain(drawings).chain(fields).chain(zones).chain(points)
}

fn part_uuids(fp: &Footprint) -> impl Iterator<Item = Kiid> + '_ {
    std::iter::once(fp.uuid).chain(fp.pads.iter().map(|p| p.uuid)).chain(fp.drawings.iter().map(kelvin_engine::pcb::item::Drawing::uuid)).chain(fp.zones.iter().map(|z| z.uuid)).chain(fp.points.iter().map(|p| p.uuid))
}

fn part_counts(fp: &Footprint) -> [usize; 5] {
    [fp.pads.len(), fp.drawings.len(), fp.fields.len(), fp.zones.len(), fp.points.len()]
}

#[derive(Default)]
struct Remap {
    tops: [Vec<Option<usize>>; 5],
    shifted: bool,
}

impl Remap {
    fn of(&self, item: ItemId) -> Option<ItemId> {
        let [tracks, drawings, zones, points, footprints] = &self.tops;
        let at = |list: &Vec<Option<usize>>, i: usize| list.get(i).copied().flatten();
        Some(match item {
            ItemId::Track(i) => ItemId::Track(at(tracks, i)?),
            ItemId::Drawing(i) => ItemId::Drawing(at(drawings, i)?),
            ItemId::Zone(i) => ItemId::Zone(at(zones, i)?),
            ItemId::Point(i) => ItemId::Point(at(points, i)?),
            ItemId::Footprint(f) => ItemId::Footprint(at(footprints, f)?),
            ItemId::FpPad(f, i) => ItemId::FpPad(at(footprints, f)?, i),
            ItemId::FpDrawing(f, i) => ItemId::FpDrawing(at(footprints, f)?, i),
            ItemId::FpField(f, i) => ItemId::FpField(at(footprints, f)?, i),
            ItemId::FpZone(f, i) => ItemId::FpZone(at(footprints, f)?, i),
            ItemId::FpPoint(f, i) => ItemId::FpPoint(at(footprints, f)?, i),
            ItemId::BoardOutline => ItemId::BoardOutline,
        })
    }
}

struct Plan {
    remap: Remap,
    released: FxHashSet<ItemId>,
    painted: FxHashSet<ItemId>,
    again: FxHashMap<ItemId, ItemId>,
}

struct Pairing<'a> {
    wanted: &'a FxHashSet<Kiid>,
    found: FxHashSet<Kiid>,
    plan: Plan,
}

impl Pairing<'_> {
    fn note(&mut self, uuid: Kiid) -> bool {
        let wanted = self.wanted.contains(&uuid);
        if wanted {
            self.found.insert(uuid);
        }
        wanted
    }

    fn pair_in_place(&mut self, kind: usize, len: usize, new: &dyn Fn(usize) -> Kiid, item: fn(usize) -> ItemId) -> Option<()> {
        let mut map: Vec<Option<usize>> = (0..len).map(Some).collect();
        let mut hits: FxHashSet<Kiid> = FxHashSet::default();
        for (j, kept) in map.iter_mut().enumerate() {
            let uuid = new(j);
            if self.note(uuid) {
                if !hits.insert(uuid) {
                    return None;
                }
                self.plan.again.insert(item(j), item(j));
                *kept = None;
            }
        }
        self.plan.remap.tops[kind] = map;
        Some(())
    }

    fn pair(&mut self, kind: usize, old: &[Kiid], new: &[Kiid], item: fn(usize) -> ItemId) -> Option<()> {
        let at: FxHashMap<Kiid, usize> = old.iter().enumerate().map(|(i, &uuid)| (uuid, i)).collect();
        let fresh: FxHashSet<Kiid> = new.iter().copied().collect();
        if at.len() != old.len() || fresh.len() != new.len() {
            return None;
        }
        let mut map = vec![None; old.len()];
        for (j, uuid) in new.iter().enumerate() {
            let wanted = self.note(*uuid);
            match at.get(uuid) {
                Some(&i) if !wanted => {
                    map[i] = Some(j);
                    self.plan.remap.shifted |= i != j;
                }
                Some(&i) => {
                    self.plan.again.insert(item(i), item(j));
                }
                None => {
                    self.plan.painted.insert(item(j));
                }
            }
        }
        for (i, uuid) in old.iter().enumerate() {
            if !fresh.contains(uuid) {
                self.note(*uuid);
                self.plan.released.insert(item(i));
            }
        }
        self.plan.remap.shifted |= old.len() != new.len();
        self.plan.remap.tops[kind] = map;
        Some(())
    }

    fn pair_footprints(&mut self, old: &Board, new: &Board) -> Option<()> {
        let at: FxHashMap<Kiid, usize> = old.footprints.iter().enumerate().map(|(i, fp)| (fp.uuid, i)).collect();
        let fresh: FxHashSet<Kiid> = new.footprints.iter().map(|fp| fp.uuid).collect();
        if at.len() != old.footprints.len() || fresh.len() != new.footprints.len() {
            return None;
        }
        let mut map = vec![None; old.footprints.len()];
        for (g, fp) in new.footprints.iter().enumerate() {
            let touched_new = part_uuids(fp).fold(false, |touched, uuid| self.note(uuid) | touched);
            match at.get(&fp.uuid) {
                Some(&f) => {
                    let touched_old = part_uuids(&old.footprints[f]).fold(false, |touched, uuid| self.note(uuid) | touched);
                    if part_counts(&old.footprints[f]) != part_counts(fp) {
                        self.plan.released.extend(footprint_items(old, f));
                        self.plan.painted.extend(footprint_items(new, g));
                    } else if touched_new || touched_old {
                        self.plan.again.extend(footprint_items(old, f).zip(footprint_items(new, g)));
                    } else {
                        map[f] = Some(g);
                        self.plan.remap.shifted |= f != g;
                    }
                }
                None => self.plan.painted.extend(footprint_items(new, g)),
            }
        }
        for (f, fp) in old.footprints.iter().enumerate() {
            if !fresh.contains(&fp.uuid) {
                part_uuids(fp).for_each(|uuid| {
                    self.note(uuid);
                });
                self.plan.released.extend(footprint_items(old, f));
            }
        }
        self.plan.remap.shifted |= old.footprints.len() != new.footprints.len();
        self.plan.remap.tops[4] = map;
        Some(())
    }
}

impl BoardScene {
    pub fn caught_up(&mut self, board: &Board, inputs: &Inputs, view: &ViewOptions, pixels_per_nm: f64, changed: &[Kiid]) -> bool {
        if !same_painting(&self.built.view, view) || self.built.pixels_per_nm != pixels_per_nm {
            return false;
        }
        self.view = view.clone();
        self.settings = BoardScene::settings_for(&self.view);
        self.scene.faint_alpha = self.settings.faint_text_alpha as f32;
        let wanted: FxHashSet<Kiid> = changed.iter().copied().collect();
        let mut items: Vec<ItemId> = self.repainted.drain().collect();
        items.push(ItemId::BoardOutline);
        items.extend(board.zones.iter().enumerate().filter(|(_, zone)| wanted.contains(&zone.uuid)).map(|(i, _)| ItemId::Zone(i)));
        for (f, fp) in board.footprints.iter().enumerate() {
            let whole = wanted.contains(&fp.uuid);
            items.extend(fp.zones.iter().enumerate().filter(|(_, zone)| whole || wanted.contains(&zone.uuid)).map(|(i, _)| ItemId::FpZone(f, i)));
        }
        items.sort_unstable();
        items.dedup();
        items.retain(|item| self.items.contains_key(&Owner::of(*item)));
        self.update_items(board, inputs, &items);
        self.repainted.clear();
        self.refresh_bounds();
        self.board_page = BoardPage::of(board, self.view.drawing_sheet.clone(), &self.view.file_name);
        self.built.view = self.view.clone();
        self.restyle();
        self.catch_ups += 1;
        true
    }

    pub fn catch_ups(&self) -> u32 {
        self.catch_ups
    }

    fn refresh_bounds(&mut self) {
        self.bounds = self.items.par_iter().filter_map(|(_, e)| e.bounds).reduce_with(|a, b| join_bounds(Some(a), b));
    }

    pub fn patched(mut self, old_board: &Board, board: &Board, inputs: &Inputs, view: ViewOptions, pixels_per_nm: f64, changed: &[Kiid]) -> Result<BoardScene, BoardScene> {
        let net_labels = paint::track::net_label_tracks(board);
        let present: FxHashSet<Kiid> = board.tracks.iter().map(kelvin_engine::pcb::track::BoardTrack::uuid).collect();
        let mut changed = changed.to_vec();
        changed.extend(self.net_labels.symmetric_difference(&net_labels).copied().filter(|id| present.contains(id)));
        let Some(plan) = self.plan(old_board, board, &view, pixels_per_nm, &changed) else { return Err(self) };
        self.net_labels = Arc::new(net_labels);
        self.scene.clear_emphasis();
        let old_items = std::mem::take(&mut self.items);
        for item in &plan.released {
            self.drop_shapes(old_items.get(&Owner::of(*item)).map_or(&[][..], |e| &e.handles));
        }
        let remap = &plan.remap;
        let kept = |item: &ItemId| !plan.released.contains(item) && !plan.again.contains_key(item);
        self.items = Arc::new(old_items.par_iter().filter(|(item, _)| kept(&item.id())).map(|(item, e)| (Owner::of(remap.of(item.id()).expect("a kept item has a place on the new board")), e.clone())).collect());
        if remap.shifted {
            Arc::make_mut(&mut self.owners).par_iter_mut().for_each(|owner| *owner = owner.item().and_then(|item| remap.of(item)).map_or(Owner::NONE, Owner::of));
        }
        self.view = view;
        self.settings = BoardScene::settings_for(&self.view);
        self.pixels_per_nm = pixels_per_nm;
        self.scene.lod_scale = view_scale(pixels_per_nm) as f32;
        self.scene.faint_alpha = self.settings.faint_text_alpha as f32;
        let again: FxHashMap<ItemId, ItemId> = plan.again.iter().map(|(&old, &new)| (new, old)).collect();
        let order: Vec<ItemId> = ordered_items(&plan.painted, &again);
        let painted: Vec<Painted> = order.par_iter().map(|&item| self.painted(board, inputs, item)).collect();
        let mut placed = Vec::new();
        for (item, painted) in order.into_iter().zip(painted) {
            match again.get(&item).map(|old| &old_items[&Owner::of(*old)]) {
                Some(entry) if self.fits(entry, &painted) => self.rewrite(item, entry, painted),
                Some(entry) => {
                    self.drop_shapes(&entry.handles);
                    placed.push((item, painted));
                }
                None => placed.push((item, painted)),
            }
        }
        for (item, painted) in placed {
            self.commit(item, painted);
        }
        std::thread::spawn(move || drop(old_items));
        self.bounds = self.items.par_iter().filter_map(|(_, e)| e.bounds).reduce_with(|a, b| join_bounds(Some(a), b));
        self.board_page = BoardPage::of(board, self.view.drawing_sheet.clone(), &self.view.file_name);
        let kept = std::mem::take(&mut self.built.uuids);
        let uuids = if top_uuid_iter(board).eq(kept.iter().copied()) { kept } else { top_uuids(board) };
        self.built = Built { view: self.view.clone(), pixels_per_nm, uuids };
        self.repainted.clear();
        self.restyle();
        Ok(self)
    }

    fn drop_shapes(&mut self, handles: &[Handle]) {
        let owners = Arc::make_mut(&mut self.owners);
        for &h in handles {
            self.scene.remove(h);
            owners[h.index()] = Owner::NONE;
        }
    }

    pub(super) fn fits(&self, entry: &Entry, painted: &Painted) -> bool {
        let mut last: Option<((i32, Paint), Option<LayerId>)> = None;
        entry.handles.len() == painted.prims.len()
            && entry.handles.iter().zip(&painted.prims).enumerate().all(|(k, (&h, prim))| {
                let (layer, prims, tris) = self.scene.shape_of(h);
                let (new_prims, new_tris) = painted.encoded.part(k);
                let key = (prim.layer, Paint { net_color: u16::from(prim.paint.net_color != 0), ..prim.paint });
                let known = match last {
                    Some((seen, id)) if seen == key => id,
                    _ => {
                        let id = self.layers.get(&key).copied();
                        last = Some((key, id));
                        id
                    }
                };
                known == Some(layer) && (prims, tris) == (new_prims.len(), new_tris.len())
            })
    }

    pub(super) fn rewrite(&mut self, item: ItemId, entry: &Entry, painted: Painted) {
        let mut images = painted.images.iter().peekable();
        for (k, (&h, prim)) in entry.handles.iter().zip(&painted.prims).enumerate() {
            let image = images.next_if(|(at, _)| *at == k).map(|(_, shape)| shape);
            self.scene.rewrite_encoded(h, image, &painted.encoded, k, prim.lod, prim.fade, u32::from(prim.paint.net_color));
        }
        if entry.handles.iter().any(|&h| self.item_of(h) != Some(item)) {
            let owners = Arc::make_mut(&mut self.owners);
            entry.handles.iter().for_each(|h| owners[h.index()] = Owner::of(item));
        }
        let (_, deps, bounds) = painted.items[0];
        let (layers, anys) = (painted.reads[0], painted.anys[0]);
        if !self.items.get(&Owner::of(item)).is_some_and(|known| known.handles == entry.handles && known.deps == deps && known.bounds == bounds && known.layers == layers && known.anys == anys) {
            Arc::make_mut(&mut self.items).insert(Owner::of(item), Entry { handles: entry.handles.clone(), deps, layers, anys, bounds });
        }
    }

    fn plan(&self, old: &Board, board: &Board, view: &ViewOptions, pixels_per_nm: f64, changed: &[Kiid]) -> Option<Plan> {
        let built = &self.built;
        if !same_painting(&built.view, view) || !built.uuids.iter().copied().eq(top_uuid_iter(old)) {
            return None;
        }
        let wanted: FxHashSet<Kiid> = changed.iter().copied().collect();
        let plan = Plan { remap: Remap::default(), released: FxHashSet::default(), painted: FxHashSet::default(), again: FxHashMap::default() };
        let mut pairing = Pairing { wanted: &wanted, found: FxHashSet::default(), plan };
        let tracks = |b: &Board| b.tracks.iter().map(kelvin_engine::pcb::track::BoardTrack::uuid).collect::<Vec<Kiid>>();
        let drawings = |b: &Board| b.drawings.iter().map(kelvin_engine::pcb::item::Drawing::uuid).collect::<Vec<Kiid>>();
        let zones = |b: &Board| b.zones.iter().map(|z| z.uuid).collect::<Vec<Kiid>>();
        let points = |b: &Board| b.points.iter().map(|p| p.uuid).collect::<Vec<Kiid>>();
        if old.tracks.len() == board.tracks.len() && old.tracks.iter().zip(&board.tracks).all(|(a, b)| a.uuid() == b.uuid()) {
            pairing.pair_in_place(0, board.tracks.len(), &|j| board.tracks[j].uuid(), ItemId::Track).or_else(|| pairing.pair(0, &tracks(old), &tracks(board), ItemId::Track))?;
        } else {
            pairing.pair(0, &tracks(old), &tracks(board), ItemId::Track)?;
        }
        if old.drawings.len() == board.drawings.len() && old.drawings.iter().zip(&board.drawings).all(|(a, b)| a.uuid() == b.uuid()) {
            pairing.pair_in_place(1, board.drawings.len(), &|j| board.drawings[j].uuid(), ItemId::Drawing).or_else(|| pairing.pair(1, &drawings(old), &drawings(board), ItemId::Drawing))?;
        } else {
            pairing.pair(1, &drawings(old), &drawings(board), ItemId::Drawing)?;
        }
        if old.zones.len() == board.zones.len() && old.zones.iter().zip(&board.zones).all(|(a, b)| a.uuid == b.uuid) {
            pairing.pair_in_place(2, board.zones.len(), &|j| board.zones[j].uuid, ItemId::Zone).or_else(|| pairing.pair(2, &zones(old), &zones(board), ItemId::Zone))?;
        } else {
            pairing.pair(2, &zones(old), &zones(board), ItemId::Zone)?;
        }
        pairing.pair(3, &points(old), &points(board), ItemId::Point)?;
        pairing.pair_footprints(old, board)?;
        if pairing.found.len() != wanted.len() {
            return None;
        }
        let mut plan = pairing.plan;
        let mut repaint: Vec<ItemId> = self.repainted.iter().copied().collect();
        repaint.push(ItemId::BoardOutline);
        if built.pixels_per_nm != pixels_per_nm {
            let (a, b) = (view_scale(built.pixels_per_nm), view_scale(pixels_per_nm));
            let (lo, hi) = (a.min(b) * (1.0 - LOD_SLACK), a.max(b) * (1.0 + LOD_SLACK));
            let crossing = |entry: &Entry| entry.deps & deps::ZOOM != 0 || entry.handles.iter().any(|&h| (lo..=hi).contains(&f64::from(self.scene.lod_of(h))));
            repaint.extend(self.items.par_iter().filter(|(_, entry)| crossing(entry)).map(|(item, _)| item.id()).collect::<Vec<ItemId>>());
        }
        for item in repaint {
            if plan.released.contains(&item) || plan.again.contains_key(&item) || !self.items.contains_key(&Owner::of(item)) {
                continue;
            }
            if let Some(new) = plan.remap.of(item) {
                plan.again.insert(item, new);
            }
        }
        Some(plan)
    }
}

#[cfg(test)]
mod tests {
    use kelvin_engine::core::pcb_item::{move_item, BoardItem};

    use super::*;

    fn moved(board: &Board, f: usize, delta: V2) -> Board {
        let mut edited = board.clone();
        let mut item = BoardItem::Footprint((*edited.footprints[f]).clone());
        move_item(&mut item, delta);
        let BoardItem::Footprint(footprint) = item else { unreachable!("a footprint stays a footprint") };
        edited.footprints[f] = footprint.into();
        let mut track = BoardItem::Track(edited.tracks[0].clone());
        move_item(&mut track, delta);
        let BoardItem::Track(track) = track else { unreachable!("a track stays a track") };
        edited.tracks[0] = track;
        edited
    }

    fn patch(old: &Board, board: &Board, view: &ViewOptions, built: f64, zoom: f64, changed: &[Kiid]) -> BoardScene {
        let plain = Inputs::default();
        let scene = BoardScene::build(old, &plain, view.clone(), built);
        scene.patched(old, board, &plain, view.clone(), zoom, changed).unwrap_or_else(|_| panic!("the edit is patched"))
    }

    #[test]
    #[ignore = "release: Patched scene after move/delete/undo/re-move equals whole build at five zooms; many whole builds"]
    fn a_scene_patched_after_an_edit_draws_the_content_of_a_whole_build() {
        let board = kelvin_engine::pcb::parse_board(include_str!("../color_preview_board.kicad_pcb")).expect("the preview board parses");
        let plain = Inputs::default();
        let zoom = 2e-5;
        let f = board.footprints.iter().position(|fp| fp.reference() == "R74").expect("R74 is on the board");
        let edited = moved(&board, f, V2::new(1_270_000, -635_000));
        let (fp, track) = (edited.footprints[f].uuid, edited.tracks[0].uuid());
        let pad = edited.footprints[f].pads[0].uuid;
        let mut deleted = board.clone();
        deleted.footprints.remove(f);
        deleted.tracks.remove(0);
        let removed = [board.footprints[f].uuid, board.tracks[0].uuid()];
        for flipped in [false, true] {
            let view = ViewOptions { flipped, ..ViewOptions::default() };
            let whole = |b: &Board, z: f64| BoardScene::build(b, &plain, view.clone(), z).drawn_digest();
            assert_ne!(whole(&board, zoom), whole(&edited, zoom), "the edit changes the scene, flipped {flipped}");
            assert_eq!(patch(&board, &edited, &view, zoom, zoom, &[fp, track]).drawn_digest(), whole(&edited, zoom), "footprint and track, flipped {flipped}");
            assert_eq!(patch(&board, &edited, &view, zoom, zoom, &[pad, track]).drawn_digest(), whole(&edited, zoom), "named by its pad, flipped {flipped}");
            for other in [zoom / 1000.0, zoom / 50.0, zoom / 4.0, zoom * 6.0, zoom * 200.0] {
                assert_eq!(patch(&board, &edited, &view, zoom, other, &[fp, track]).drawn_digest(), whole(&edited, other), "built at {zoom}, patched at {other}, flipped {flipped}");
            }
            let gone = patch(&board, &deleted, &view, zoom, zoom, &removed);
            assert_eq!(gone.drawn_digest(), whole(&deleted, zoom), "a footprint and a track deleted, flipped {flipped}");
            let back = gone.patched(&deleted, &board, &plain, view.clone(), zoom, &removed).unwrap_or_else(|_| panic!("the undo is patched"));
            assert_eq!(back.drawn_digest(), whole(&board, zoom), "the delete undone, flipped {flipped}");
            let again = back.patched(&board, &edited, &plain, view.clone(), zoom, &[fp, track]).unwrap_or_else(|_| panic!("a move after the undo is patched"));
            assert_eq!(again.drawn_digest(), whole(&edited, zoom), "a move after the undo, flipped {flipped}");
            let styled = ViewOptions { palette: Palette::KiCadClassic, opacity: Opacities { zone: 0.3, ..Opacities::default() }, ..view.clone() };
            let old = BoardScene::build(&board, &plain, styled, zoom);
            assert_eq!(old.patched(&board, &edited, &plain, view.clone(), zoom, &[fp, track]).unwrap_or_else(|_| panic!("colours do not change the painting")).drawn_digest(), whole(&edited, zoom), "built with other colours, flipped {flipped}");
            let mut old = BoardScene::build(&board, &plain, view.clone(), zoom);
            old.set_selected_footprints(&board, &plain, [board.footprints[f].uuid].into_iter().collect());
            assert_eq!(old.patched(&board, &edited, &plain, view.clone(), zoom, &[fp, track]).unwrap_or_else(|_| panic!("a selection painted after the build")).drawn_digest(), whole(&edited, zoom), "with a selection painted after the build, flipped {flipped}");
            let old = BoardScene::build(&board, &plain, view.clone(), zoom);
            assert!(old.patched(&board, &edited, &plain, view.clone(), zoom, &[Kiid::default()]).is_err(), "an unknown id falls back to a whole build");
            let stale = patch(&board, &edited, &view, zoom, zoom, &[fp]).drawn_digest();
            assert_ne!(stale, whole(&edited, zoom), "a change left out of the list stays stale: the list decides");
        }
    }

    #[test]
    #[ignore = "release: View/visibility/active-layer changed in place equals whole build over six view steps x flips"]
    fn a_view_changed_in_place_draws_the_content_of_a_whole_build() {
        use kelvin_engine::pcb::layer::PcbLayerId;
        use kelvin_engine::settings::layer_ids::{B_CU, F_CU, F_SILKS, LAYER_FOOTPRINTS_FR, LAYER_ZONES};
        let board = kelvin_engine::pcb::parse_board(include_str!("../color_preview_board.kicad_pcb")).expect("the preview board parses");
        let plain = Inputs::default();
        let zoom = 2e-5;
        let content = |scene: &BoardScene| {
            let digest = scene.drawn_digest();
            [digest[0], digest[1], digest[2], digest[3], digest[5]]
        };
        for flipped in [false, true] {
            let start = ViewOptions { flipped, ..ViewOptions::default() };
            let mut layers = Visibility::all();
            layers.layers.reset(PcbLayerId(F_CU)).reset(PcbLayerId(F_SILKS));
            let mut elements = Visibility::all();
            elements.hidden_elements.extend([LAYER_ZONES, LAYER_FOOTPRINTS_FR]);
            let steps = [
                ("dimmed", ViewOptions { high_contrast: HighContrastMode::Dimmed, ..start.clone() }),
                ("hidden on the back", ViewOptions { high_contrast: HighContrastMode::Hidden, active_layer: B_CU, ..start.clone() }),
                ("layers hidden", ViewOptions { visibility: layers, high_contrast: HighContrastMode::Hidden, active_layer: B_CU, ..start.clone() }),
                ("elements hidden", ViewOptions { visibility: elements.clone(), ..start.clone() }),
                ("elements hidden, dimmed", ViewOptions { visibility: elements, high_contrast: HighContrastMode::Dimmed, ..start.clone() }),
                ("back to the start", start.clone()),
            ];
            let mut scene = BoardScene::build(&board, &plain, start.clone(), zoom);
            for (name, view) in steps {
                scene.set_visibility(&board, &plain, view.visibility.clone());
                scene.set_active_layer(&board, &plain, view.active_layer, view.high_contrast);
                assert_eq!(content(&scene), content(&BoardScene::build(&board, &plain, view, zoom)), "{name}, flipped {flipped}");
            }
        }
    }

}
