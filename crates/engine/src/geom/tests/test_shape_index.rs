use crate::geom::V2;
use crate::geom::box2::Box2I;
use crate::geom::shape::ShapeRef;
use crate::geom::shape_index::ShapeIndex;
use crate::geom::shape_rect::ShapeRect;

fn lcg(state: &mut u64) -> i32 {
    *state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    ((*state >> 33) % 100_000) as i32
}

fn overlaps(a: &Box2I, b: &Box2I) -> bool {
    a.x() <= b.right() && b.x() <= a.right() && a.y() <= b.bottom() && b.y() <= a.bottom()
}

#[test]
fn remove_keeps_every_other_entry_searchable() {
    let mut state = 7u64;
    let mut boxes = Vec::new();
    let mut index = ShapeIndex::<usize>::default();
    for i in 0..300 {
        let pos = V2::new(lcg(&mut state), lcg(&mut state));
        let size = V2::new(lcg(&mut state) / 20 + 1, lcg(&mut state) / 20 + 1);
        let bbox = Box2I::from_size(pos, size);
        index.add(i, &bbox);
        boxes.push(bbox);
    }
    for i in (0..300).filter(|i| i % 3 != 1) {
        index.remove(i, &boxes[i]);
    }
    let mut probe_state = 99u64;
    for _ in 0..200 {
        let pos = V2::new(lcg(&mut probe_state), lcg(&mut probe_state));
        let probe = ShapeRect::from_pos_size(pos, 3000, 3000);
        let probe_box = ShapeRef::Rect(&probe).bbox(0).inflated_by(10);
        let mut found = Vec::new();
        let count = index.query(&ShapeRef::Rect(&probe), 10, |i, _| {
            found.push(i);
            true
        });
        found.sort();
        let expected: Vec<usize> =
            (0..300).filter(|i| i % 3 == 1 && overlaps(&boxes[*i], &probe_box)).collect();
        assert_eq!(found, expected);
        assert_eq!(count as usize, expected.len());
    }
    for i in (0..300).filter(|i| i % 3 == 1) {
        index.remove(i, &boxes[i]);
    }
    let all = ShapeRect::from_pos_size(V2::new(-1, -1), 200_000, 200_000);
    assert_eq!(index.query(&ShapeRef::Rect(&all), 0, |_, _| true), 0);
}
