use super::{BoardLink, Pose};
use crate::geom::V2;

impl Pose {
    pub fn rounded(self) -> Self {
        let tidy = |value: f64| (value * 1e6).round() / 1e6 + 0.;
        Self { at: self.at.map(tidy), turn: self.turn.map(tidy) }
    }

    pub fn place(&self, point: [f64; 3]) -> [f64; 3] {
        let turned = self.turn_only(point);
        std::array::from_fn(|axis| turned[axis] + self.at[axis])
    }

    pub fn turn_only(&self, [mut x, mut y, mut z]: [f64; 3]) -> [f64; 3] {
        let [(sx, cx), (sy, cy), (sz, cz)] = self.turn.map(|degrees| degrees.to_radians().sin_cos());
        (y, z) = (y * cx - z * sx, y * sx + z * cx);
        (x, z) = (x * cy + z * sy, z * cy - x * sy);
        (x, y) = (x * cz - y * sz, x * sz + y * cz);
        [x, y, z]
    }
}

impl BoardLink {
    pub fn local(&self, point: V2, above_top: f64) -> [f64; 3] {
        [f64::from(point.x) / 1e6 - self.origin[0], self.origin[1] - f64::from(point.y) / 1e6, above_top]
    }

    pub fn world(&self, point: V2, above_top: f64) -> [f64; 3] {
        self.pose.place(self.local(point, above_top))
    }

    pub fn case_pose(&self, thickness: f64) -> Pose {
        Pose { at: self.pose.place([-self.origin[0], self.origin[1], -thickness / 2.]), turn: self.pose.turn }.rounded()
    }
}

impl super::Assembly {
    pub fn place_board(&mut self, index: usize, pose: Pose) {
        let pose = pose.rounded();
        let board = &mut self.boards[index];
        let old = std::mem::replace(&mut board.pose, pose);
        let [x, y, z] = [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];
        let axes = [x, y, z].map(|v| old.turn_only(v));
        let rotate = |v: [f64; 3]| pose.turn_only(axes.map(|a| a[0] * v[0] + a[1] * v[1] + a[2] * v[2]));
        for thing in &mut self.things {
            if thing.role == super::Role::Case {
                continue;
            }
            for (hole, part) in thing.holes.iter().zip(&mut thing.places) {
                if hole.board != board.id {
                    continue;
                }
                if old.turn == pose.turn {
                    part.at = std::array::from_fn(|i| part.at[i] + pose.at[i] - old.at[i]);
                    *part = part.rounded();
                    continue;
                }
                let offset = rotate(std::array::from_fn(|i| part.at[i] - old.at[i]));
                part.at = std::array::from_fn(|i| pose.at[i] + offset[i]);
                let [u, v, w] = [x, y, z].map(|axis| rotate(part.turn_only(axis)));
                let cos = u[0].hypot(u[1]);
                let (rx, rz) = if cos < 1e-10 { (0., (-v[0]).atan2(v[1])) } else { (v[2].atan2(w[2]), u[1].atan2(u[0])) };
                part.turn = [rx, (-u[2]).atan2(cos), rz].map(f64::to_degrees);
                *part = part.rounded();
            }
        }
    }
}
