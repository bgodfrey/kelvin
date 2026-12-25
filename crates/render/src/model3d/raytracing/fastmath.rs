// Port of KiCad 10.0.8 3d-viewer/3d_fastmath.h (NextFloatUp and NextFloatDown) and 3d-viewer/3d_fastmath.cpp (Fast_RandFloat
// and Fast_rand; the seeds are fields of the generator, not process globals).

pub fn next_float_up(v: f32) -> f32 {
    if v.is_infinite() && v > 0.0 {
        return v;
    }
    let v = if v == 0.0 { 0.0 } else { v };
    let bits = v.to_bits();
    f32::from_bits(if v >= 0.0 { bits.wrapping_add(1) } else { bits.wrapping_sub(1) })
}

pub fn next_float_down(v: f32) -> f32 {
    if v.is_infinite() && v < 0.0 {
        return v;
    }
    let v = if v == 0.0 { -0.0 } else { v };
    let bits = v.to_bits();
    f32::from_bits(if v > 0.0 { bits.wrapping_sub(1) } else { bits.wrapping_add(1) })
}

#[derive(Debug, Clone)]
pub struct FastRand {
    float_seed: i32,
    next_rand_seed: u32,
}

impl FastRand {
    pub fn new(seed: u32) -> FastRand {
        FastRand { float_seed: (seed as i32) | 1, next_rand_seed: seed }
    }

    pub fn rand_float(&mut self) -> f32 {
        self.float_seed = self.float_seed.wrapping_mul(16807);
        self.float_seed as f32 * 4.656_612_9e-10
    }

    pub fn rand(&mut self) -> i32 {
        self.next_rand_seed = self.next_rand_seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
        ((self.next_rand_seed >> 16) & 0x7FFF) as i32
    }

    pub fn uniform_random_hemisphere_direction(&mut self) -> [f32; 3] {
        [self.rand_float() * 0.5, self.rand_float() * 0.5, self.rand_float() * 0.5]
    }
}
