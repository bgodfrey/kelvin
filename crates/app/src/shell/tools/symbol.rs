// Port of KiCad 10.0.8 eeschema/tools/symbol_editor_*.cpp.

use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;

use super::super::symbol_editor::Part;
use super::super::{State, SYMBOL};
use super::filter::Row;
use super::grid::Anchor;
use super::select::{Area, Candidate, Modifiers, Picked};
use super::{Editor, Moving};

pub struct SymbolEditor;

fn candidate(part: &Part) -> Candidate {
    Candidate { id: part.id, label: part.label.clone(), handles: part.handles.clone() }
}

fn area_of((lo, hi): (V2, V2)) -> f64 {
    f64::from(hi.x - lo.x) * f64::from(hi.y - lo.y)
}

impl Editor for SymbolEditor {
    fn canvas(&self) -> usize {
        SYMBOL
    }

    fn nm_per_iu(&self) -> f64 {
        100.0
    }

    fn filter_rows(&self) -> &'static [Row] {
        &[]
    }

    fn point(&self, s: &State, at: V2, accuracy: f64, mods: Modifiers) -> Picked {
        let editor = &s.symbol_editor;
        let scene = &s.canvases[SYMBOL].scene;
        let mut hits: Vec<(usize, f64)> = Vec::new();
        for (handle, distance) in scene.hit_test(at, accuracy.round() as i32) {
            let Some(&index) = editor.owner.get(&handle) else { continue };
            match hits.iter_mut().find(|hit| hit.0 == index) {
                Some(hit) => hit.1 = hit.1.min(distance),
                None => hits.push((index, distance)),
            }
        }
        if mods.subtractive {
            hits.retain(|&(index, _)| s.selected.contains(&editor.parts[index].id));
        }
        let size = |index: usize| super::super::sheets::box_of(scene, &editor.parts[index].handles).map_or(f64::MAX, area_of);
        hits.sort_by(|a, b| a.1.total_cmp(&b.1).then_with(|| size(a.0).total_cmp(&size(b.0))));
        let take = if mods.skip_heuristics { hits.len() } else { hits.len().min(1) };
        let (kept, more) = hits.split_at(take);
        Picked { kept: kept.iter().map(|&(i, _)| candidate(&editor.parts[i])).collect(), more: more.iter().map(|&(i, _)| candidate(&editor.parts[i])).collect(), rejected: Vec::new() }
    }

    fn area(&self, s: &State, area: &Area) -> Vec<Kiid> {
        let scene = &s.canvases[SYMBOL].scene;
        s.symbol_editor.parts.iter().filter(|p| super::super::sheets::box_of(scene, &p.handles).is_some_and(|b| area.takes(b))).map(|p| p.id).collect()
    }

    fn anchors(&self, s: &State, lo: V2, hi: V2, keep: &dyn Fn(Kiid) -> bool) -> Vec<Anchor> {
        let inside = |a: &Anchor| a.pos.x >= lo.x && a.pos.x <= hi.x && a.pos.y >= lo.y && a.pos.y <= hi.y;
        s.symbol_editor.parts.iter().filter(|p| keep(p.id)).flat_map(|p| p.anchors.iter().copied()).filter(inside).collect()
    }

    fn grid_origin(&self, _: &State) -> V2 {
        V2::ZERO
    }

    fn mirror(&self, _: &State, p: V2) -> V2 {
        p
    }

    fn moving(&self, s: &State) -> Moving {
        let picked: Vec<&Part> = s.symbol_editor.parts.iter().filter(|p| s.selected.contains(&p.id)).collect();
        Moving { ids: picked.iter().map(|p| p.id).collect(), handles: picked.iter().flat_map(|p| p.handles.iter().copied()).collect(), locked: 0 }
    }
}

#[cfg(test)]
mod tests {
    
    

    
    
    
    
    use crate::shell::keymap::Action;
    use crate::shell::symbol_editor::tests::editor;

    #[test]
    fn a_derived_symbol_refuses_the_drawing_tools() {
        let mut s = editor();
        s.open_library_symbol("74xx:7400".into(), true);
        assert!(s.symbol_drawing_locked().is_some_and(|reason| reason.contains("74LS00")));
        s.run(Action::PlacePin);
        assert!(s.tools.active.is_none());
    }
}
