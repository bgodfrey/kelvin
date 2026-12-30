use super::{BEYOND, FRAC_PI_4, FieldProbe, ItemRef, LONGER, OPEN, Ray, RouterTool, SHUT, Stub, Style, Surveyor, V2, Walls, net_handle};

fn angle(delta: V2) -> f64 {
    libm::atan2(f64::from(delta.y), f64::from(delta.x))
}

impl Surveyor<'_> {
    pub(super) fn through_spares(&self, tool: &mut RouterTool, ray: &Ray, style: &Style, walls: &Walls, stubs: &mut Vec<Stub>) {
        let ItemRef::Pad { footprint, .. } = ray.item else { return };
        let group = &self.board.footprints[footprint as usize].pads;
        let Some(pitch) = group.iter().map(|p| (p.pos - ray.from).euclidean_norm()).filter(|&d| d > 0).min() else { return };
        if pitch > BEYOND / 2 {
            return;
        }
        let lattice = self.lattice;
        let layer = lattice.layers[ray.layer];
        let net = u16::try_from(ray.net).unwrap_or(SHUT);
        let width = style.neck[ray.layer];
        let thin = width < style.width[ray.layer];
        let probe = FieldProbe::Track { layer, width };
        let adjacent = |a: V2, b: V2| a != b && (a - b).euclidean_norm() <= 3 * pitch / 2;
        let spares = self.spares[footprint as usize].iter().copied().filter(|pad| pad.is_on_layer(layer) && pad.pos != ray.from);
        let nearby = spares.clone().filter(|pad| adjacent(ray.from, pad.pos));
        for first in std::iter::once(None).chain(nearby.map(Some)) {
            let pivot = first.map_or(ray.from, |pad| pad.pos);
            let launch = angle(pivot - ray.from);
            let start = Ray { toward: (libm::cos(launch), libm::sin(launch)), ..*ray };
            for last in spares.clone().filter(|pad| adjacent(pivot, pad.pos)) {
                let ahead = angle(last.pos - pivot);
                let leg = Ray { from: pivot, toward: (libm::cos(ahead), libm::sin(ahead)), ..*ray };
                let mut candidates = Vec::new();
                for turn in [0, 1, -1, 2, -2, 3, -3] {
                    let (sin, cos) = libm::sincos(ahead + f64::from(turn) * FRAC_PI_4);
                    let exit = Ray { from: last.pos, toward: (cos, sin), ..*ray };
                    let before = candidates.len();
                    for step in 1..=2 * pitch / lattice.pitch {
                        let along = f64::from(step * lattice.pitch);
                        let node = exit.beside(lattice, exit.at(along))[0];
                        if ![OPEN, net].contains(&walls.narrowest()[node as usize]) {
                            continue;
                        }
                        let mut stub = exit.stub(lattice, along, thin, node);
                        stub.prepend(lattice, &leg);
                        if first.is_some() {
                            stub.prepend(lattice, &start);
                        }
                        candidates.push(stub);
                        if candidates.len() - before == LONGER {
                            break;
                        }
                    }
                }
                if candidates.is_empty() {
                    continue;
                }
                tool.visit_obstacle_items(net_handle(ray.net), None, None, None, probe, last.pos, 3 * pitch + 2 * lattice.pitch, &mut |shape, reach, _, id| {
                    if id != Some(last.uuid) && first.is_none_or(|pad| id != Some(pad.uuid)) {
                        candidates.retain(|stub| stub.clears(shape, reach));
                    }
                });
                stubs.extend(candidates);
            }
        }
    }
}
