// Port of KiCad 10.0.8 libs/kimath/include/mmh3_hash.h and hash_128.h.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Hash128 {
    pub value64: [u64; 2],
}

impl Hash128 {
    pub fn to_string_hex(&self) -> String {
        format!("{:016X}{:016X}", self.value64[0], self.value64[1])
    }
}

const C1: u64 = 0x87c37b91114253d5;
const C2: u64 = 0x4cf5ad432745937f;

pub struct Mmh3Hash {
    h1: u64,
    h2: u64,
    blocks: [u32; 4],
    len: u32,
}

impl Mmh3Hash {
    pub fn new(seed: u32) -> Mmh3Hash {
        Mmh3Hash { h1: u64::from(seed), h2: u64::from(seed), blocks: [0; 4], len: 0 }
    }

    pub fn add(&mut self, input: i32) {
        self.blocks[((self.len % 16) / 4) as usize] = input as u32;
        self.len = self.len.wrapping_add(4);
        if self.len % 16 == 0 {
            self.hash_block();
        }
    }

    pub fn add_data(&mut self, data: &[u8]) {
        let mut chunks = data.chunks_exact(16);
        for chunk in &mut chunks {
            for (block, word) in self.blocks.iter_mut().zip(chunk.chunks_exact(4)) {
                *block = u32::from_le_bytes([word[0], word[1], word[2], word[3]]);
            }
            self.hash_block();
            self.len = self.len.wrapping_add(16);
        }
        let rest = chunks.remainder();
        if !rest.is_empty() {
            let mut bytes = [0u8; 16];
            for (i, block) in self.blocks.iter().enumerate() {
                bytes[4 * i..4 * i + 4].copy_from_slice(&block.to_le_bytes());
            }
            let padding = 4 - (rest.len() + 4) % 4;
            bytes[..rest.len()].copy_from_slice(rest);
            bytes[rest.len()..rest.len() + padding].fill(0);
            for (block, word) in self.blocks.iter_mut().zip(bytes.chunks_exact(4)) {
                *block = u32::from_le_bytes([word[0], word[1], word[2], word[3]]);
            }
            self.len = self.len.wrapping_add((rest.len() + padding) as u32);
        }
    }

    // Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) libs/kimath/include/mmh3_hash.h (addData).
    pub fn add_data_exact(&mut self, data: &[u8]) {
        let whole = data.len() - data.len() % 16;
        self.add_data(&data[..whole]);
        let rest = &data[whole..];
        if !rest.is_empty() {
            let mut bytes = [0u8; 16];
            bytes[..rest.len()].copy_from_slice(rest);
            for (block, word) in self.blocks.iter_mut().zip(bytes.chunks_exact(4)) {
                *block = u32::from_le_bytes([word[0], word[1], word[2], word[3]]);
            }
            self.len = self.len.wrapping_add(rest.len() as u32);
        }
    }

    pub fn digest(&mut self) -> Hash128 {
        self.hash_tail();
        self.hash_final()
    }

    fn block64(&self, i: usize) -> u64 {
        u64::from(self.blocks[2 * i]) | u64::from(self.blocks[2 * i + 1]) << 32
    }

    fn hash_block(&mut self) {
        let k1 = self.block64(0).wrapping_mul(C1).rotate_left(31).wrapping_mul(C2);
        self.h1 ^= k1;
        self.h1 = self.h1.rotate_left(27).wrapping_add(self.h2).wrapping_mul(5).wrapping_add(0x52dce729);
        let k2 = self.block64(1).wrapping_mul(C2).rotate_left(33).wrapping_mul(C1);
        self.h2 ^= k2;
        self.h2 = self.h2.rotate_left(31).wrapping_add(self.h1).wrapping_mul(5).wrapping_add(0x38495ab5);
    }

    fn hash_tail(&mut self) {
        let mut tail = [0u8; 16];
        for (i, b) in self.blocks.iter().enumerate() {
            tail[4 * i..4 * i + 4].copy_from_slice(&b.to_le_bytes());
        }
        let rem = (self.len & 15) as usize;
        if rem > 8 {
            let mut k2: u64 = 0;
            for (i, &byte) in tail.iter().enumerate().take(rem).skip(8) {
                k2 ^= u64::from(byte) << ((i - 8) * 8);
            }
            self.h2 ^= k2.wrapping_mul(C2).rotate_left(33).wrapping_mul(C1);
        }
        if rem > 0 {
            let mut k1: u64 = 0;
            for (i, &byte) in tail.iter().enumerate().take(rem.min(8)) {
                k1 ^= u64::from(byte) << (i * 8);
            }
            self.h1 ^= k1.wrapping_mul(C1).rotate_left(31).wrapping_mul(C2);
        }
    }

    fn fmix64(mut k: u64) -> u64 {
        k ^= k >> 33;
        k = k.wrapping_mul(0xff51afd7ed558ccd);
        k ^= k >> 33;
        k = k.wrapping_mul(0xc4ceb9fe1a85ec53);
        k ^= k >> 33;
        k
    }

    fn hash_final(&mut self) -> Hash128 {
        self.h1 ^= u64::from(self.len);
        self.h2 ^= u64::from(self.len);
        self.h1 = self.h1.wrapping_add(self.h2);
        self.h2 = self.h2.wrapping_add(self.h1);
        self.h1 = Mmh3Hash::fmix64(self.h1);
        self.h2 = Mmh3Hash::fmix64(self.h2);
        self.h1 = self.h1.wrapping_add(self.h2);
        self.h2 = self.h2.wrapping_add(self.h1);
        Hash128 { value64: [self.h1, self.h2] }
    }
}
