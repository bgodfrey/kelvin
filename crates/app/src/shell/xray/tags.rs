pub(super) type Area = [f32; 4];

pub(super) fn meets(a: Area, b: Area) -> bool {
    a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
}

pub(super) struct Want {
    pub at: [f32; 2],
    pub size: [f32; 2],
    pub below: bool,
}

pub(super) fn place(wants: &[Want], mark: f32, gap: f32, [room_x, room_y]: [f32; 2]) -> Vec<Area> {
    let half = mark / 2.0;
    let mut taken: Vec<Area> = wants.iter().map(|want| [want.at[0] - half, want.at[1] - half, want.at[0] + half, want.at[1] + half]).collect();
    wants
        .iter()
        .map(|want| {
            let ([x, y], [w, h]) = (want.at, want.size);
            let at = |left: f32, top: f32| {
                let left = left.clamp(0.0, (room_x - w).max(0.0));
                let top = top.clamp(0.0, (room_y - h).max(0.0));
                [left, top, left + w, top + h]
            };
            let (below, above) = (y + half + gap, y - half - gap - h);
            let (first, second) = if want.below { (below, above) } else { (above, below) };
            let mut choices = vec![at(x - w / 2.0, first), at(x - w / 2.0, second), at(x + half + gap, y - h / 2.0), at(x - half - gap - w, y - h / 2.0)];
            for step in 1..6 {
                let by = (h + gap) * step as f32;
                choices.extend([at(x - w / 2.0, below + by), at(x - w / 2.0, above - by), at(x + half + gap, y - h / 2.0 + by), at(x - half - gap - w, y - h / 2.0 - by)]);
            }
            let free = choices.iter().copied().find(|&area| !taken.iter().any(|&other| meets(area, other))).unwrap_or(choices[0]);
            taken.push(free);
            free
        })
        .collect()
}
