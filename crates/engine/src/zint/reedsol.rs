// Port of zint 2.15.0.9 backend/reedsol.c (rs_init_gf, rs_init_code, rs_encode for symbols of up to 8 bits). The log and antilog tables of
// reedsol_logs.h are computed with the algorithm of rs_uint_init_gf.

pub struct Rs {
    logt: [u8; 256],
    alog: [u8; 510],
    rspoly: Vec<u8>,
}

impl Rs {
    pub fn new(prime_poly: u32, nsym: usize, index: usize) -> Rs {
        let mut logt = [0u8; 256];
        let mut alog = [0u8; 510];
        let mut p = 1u32;
        for v in 0..255u8 {
            alog[usize::from(v)] = p as u8;
            alog[255 + usize::from(v)] = p as u8;
            logt[p as usize] = v;
            p <<= 1;
            if p & 256 != 0 {
                p ^= prime_poly;
            }
        }
        let mut rs = Rs { logt, alog, rspoly: vec![1] };
        for root in index..index + nsym {
            let shifted = std::iter::once(0).chain(rs.rspoly.iter().copied());
            let scaled = rs.rspoly.iter().map(|&factor| rs.scale(factor, root)).chain([0]);
            rs.rspoly = shifted.zip(scaled).map(|(a, b)| a ^ b).collect();
        }
        rs
    }

    fn scale(&self, factor: u8, log: usize) -> u8 {
        if factor == 0 { 0 } else { self.alog[usize::from(self.logt[usize::from(factor)]) + log] }
    }

    pub fn encode(&self, data: &[u8]) -> Vec<u8> {
        let mut res = vec![0u8; self.rspoly.len() - 1];
        for &byte in data {
            res.rotate_right(1);
            let m = std::mem::take(&mut res[0]) ^ byte;
            if m != 0 {
                let log_m = usize::from(self.logt[usize::from(m)]);
                for (r, &factor) in res.iter_mut().zip(&self.rspoly) {
                    *r ^= self.scale(factor, log_m);
                }
            }
        }
        res.reverse();
        res
    }
}
