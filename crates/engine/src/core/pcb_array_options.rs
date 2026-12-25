// Port of KiCad 10.0.8 common/array_options.cpp (the grid and circular transforms).

use crate::geom::{COORD_LIMIT, V2};
use crate::pcb::trigo::{EdaAngle, rotate_point_about};

use super::CommandError;

pub(super) enum ArrayOptions {
    Grid {
        nx: i32,
        ny: i32,
        horizontal_then_vertical: bool,
        reverse_numbering_alternate: bool,
        delta: V2,
        offset: V2,
        stagger: i32,
        stagger_rows: bool,
        centred: bool,
    },
    Circular {
        n_pts: i32,
        angle: f64,
        angle_offset: f64,
        clockwise: bool,
        centre: V2,
        rotate_items: bool,
    },
}

impl ArrayOptions {
    pub(super) fn array_size(&self) -> i32 {
        match self {
            ArrayOptions::Grid { nx, ny, .. } => nx * ny,
            ArrayOptions::Circular { n_pts, .. } => *n_pts,
        }
    }

    pub(super) fn rotates(&self) -> bool {
        matches!(self, ArrayOptions::Circular { rotate_items: true, .. })
    }

    pub(super) fn transform(&self, n: i32, pos: V2) -> Result<(V2, EdaAngle), CommandError> {
        match *self {
            ArrayOptions::Grid { nx, ny, delta, offset, centred, .. } => {
                let point = self.item_pos_relative_to_item0(n)?;
                if centred {
                    let extent_x = i64::from(nx - 1) * i64::from(delta.x) + i64::from(ny - 1) * i64::from(offset.x);
                    let extent_y = i64::from(ny - 1) * i64::from(delta.y) + i64::from(nx - 1) * i64::from(offset.y);
                    let half_x = crate::geom::util::ki_round(extent_x as f64 / 2.0);
                    let half_y = crate::geom::util::ki_round(extent_y as f64 / 2.0);
                    return offset_v2(i64::from(point.x) - i64::from(half_x), i64::from(point.y) - i64::from(half_y)).map(|at| (at, EdaAngle(0.0)));
                }
                Ok((point, EdaAngle(0.0)))
            }
            ArrayOptions::Circular { n_pts, angle, angle_offset, clockwise, centre, rotate_items, .. } => {
                let mut step = if angle == 0.0 { 360.0 * f64::from(n) / f64::from(n_pts) } else { angle * f64::from(n) };
                step += angle_offset;
                if clockwise {
                    step = -step;
                }
                let new_pos = rotate_point_about(pos, centre, EdaAngle(step));
                let moved = offset_v2(i64::from(new_pos.x) - i64::from(pos.x), i64::from(new_pos.y) - i64::from(pos.y))?;
                Ok((moved, EdaAngle(if rotate_items { step } else { 0.0 })))
            }
        }
    }

    fn grid_coords(&self, n: i32) -> (i32, i32) {
        let ArrayOptions::Grid { nx, ny, horizontal_then_vertical, reverse_numbering_alternate, .. } = *self else {
            unreachable!("grid coordinates belong to a grid")
        };
        let axis_size = if horizontal_then_vertical { nx } else { ny };
        let (mut x, y) = (n % axis_size, n / axis_size);
        if reverse_numbering_alternate && y % 2 != 0 {
            x = axis_size - x - 1;
        }
        (x, y)
    }

    fn item_pos_relative_to_item0(&self, n: i32) -> Result<V2, CommandError> {
        let ArrayOptions::Grid { horizontal_then_vertical, delta, offset, stagger, stagger_rows, .. } = *self else {
            unreachable!("grid positions belong to a grid")
        };
        let (mut x, mut y) = self.grid_coords(n);
        if !horizontal_then_vertical {
            std::mem::swap(&mut x, &mut y);
        }
        let mut point = (i64::from(x) * i64::from(delta.x) + i64::from(y) * i64::from(offset.x), i64::from(y) * i64::from(delta.y) + i64::from(x) * i64::from(offset.y));
        if stagger.abs() > 1 {
            let period = stagger.abs();
            let stagger_idx = (if stagger_rows { y } else { x }) % period;
            let stagger_delta = if stagger_rows { V2::new(delta.x, offset.y) } else { V2::new(offset.x, delta.y) };
            let factor = f64::from(stagger_idx).copysign(f64::from(stagger)) / f64::from(period);
            point.0 += (f64::from(stagger_delta.x) * factor) as i64;
            point.1 += (f64::from(stagger_delta.y) * factor) as i64;
        }
        offset_v2(point.0, point.1)
    }
}

fn offset_v2(x: i64, y: i64) -> Result<V2, CommandError> {
    if x.abs() > 2 * i64::from(COORD_LIMIT) {
        return Err(CommandError::argument("dx", "the array step is too large".to_string()));
    }
    if y.abs() > 2 * i64::from(COORD_LIMIT) {
        return Err(CommandError::argument("dy", "the array step is too large".to_string()));
    }
    Ok(V2::new(x as i32, y as i32))
}
