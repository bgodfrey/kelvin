// Port of KiCad 10.0.8 eeschema/tools/sch_selection_tool.cpp and pcbnew/tools/pcb_selection_tool.cpp
// (ZoomFitCrossProbeBBox).

use kelvin_engine::geom::V2;

pub struct CrossProbe {
    text_size: f64,
    lut: &'static [(f64, f64)],
    float_margin: bool,
}

pub const SCHEMATIC: CrossProbe = CrossProbe {
    text_size: 50.0 * 254.0,
    lut: &[(1.25, 16.0), (2.5, 12.0), (5.0, 8.0), (6.0, 6.0), (10.0, 4.0), (20.0, 2.0), (40.0, 1.5), (100.0, 1.0)],
    float_margin: true,
};

pub const BOARD: CrossProbe = CrossProbe {
    text_size: 1e6,
    lut: &[(1.0, 8.0), (1.5, 5.0), (3.0, 3.0), (4.5, 2.5), (8.0, 2.0), (12.0, 1.7), (16.0, 1.5), (24.0, 1.3), (32.0, 1.0)],
    float_margin: false,
};

impl CrossProbe {
    pub fn ratio(&self, lo: V2, hi: V2, screen: [f64; 2]) -> Option<f64> {
        let width = hi.x - lo.x;
        if width == 0 {
            return None;
        }
        let grow = if self.float_margin { (width as f32 * 0.2).round() as i32 } else { (f64::from(width) * 0.2).round() as i32 };
        let [bb_x, bb_y] = [f64::from(width + 2 * grow), f64::from(hi.y - lo.y + 2 * grow)];
        let comp_ratio = bb_y / self.text_size;
        let lut = self.lut;
        let mut bent = if comp_ratio >= lut[0].0 {
            lut.windows(2)
                .find(|w| w[0].0 <= comp_ratio && w[1].0 >= comp_ratio)
                .map_or(lut[lut.len() - 1].1, |w| w[0].1 + (w[1].1 - w[0].1) * (comp_ratio - w[0].0) / (w[1].0 - w[0].0))
        } else {
            lut[0].1
        };
        let [screen_x, screen_y] = [screen[0].max(10.0), screen[1].max(10.0)];
        let mut ratio = (bb_y / screen_y).abs().max(-1.0);
        if bb_x > screen_x * ratio * bent {
            ratio = (bb_x / screen_x).abs().max((bb_y / screen_y).abs());
            bent = 1.0;
        }
        ratio *= bent;
        (!(0.5..=1.0).contains(&ratio)).then_some(ratio)
    }
}
