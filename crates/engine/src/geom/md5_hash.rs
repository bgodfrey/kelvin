// Port of KiCad 10.0.8 libs/kimath/src/md5_hash.cpp and libs/kimath/include/md5_hash.h.

const SHIFTS: [[u32; 4]; 4] = [[7, 12, 17, 22], [5, 9, 14, 20], [4, 11, 16, 23], [6, 10, 15, 21]];

#[derive(Clone, Debug)]
pub struct Md5Hash {
    valid: bool,
    state: [u32; 4],
    block: Vec<u8>,
    length: u64,
    hash: [u8; 16],
}

impl Default for Md5Hash {
    fn default() -> Md5Hash {
        Md5Hash { valid: false, state: [0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476], block: Vec::with_capacity(64), length: 0, hash: [0; 16] }
    }
}

impl PartialEq for Md5Hash {
    fn eq(&self, other: &Md5Hash) -> bool {
        self.hash == other.hash
    }
}

fn constant(i: usize) -> u32 {
    ((i as f64 + 1.0).sin().abs() * 4294967296.0) as u32
}

fn transform(state: &mut [u32; 4], data: &[u8]) {
    let m: Vec<u32> = data.chunks_exact(4).map(|word| u32::from_le_bytes([word[0], word[1], word[2], word[3]])).collect();
    let [mut a, mut b, mut c, mut d] = *state;
    for i in 0..64 {
        let (f, g) = match i / 16 {
            0 => ((b & c) | (!b & d), i),
            1 => ((d & b) | (!d & c), (5 * i + 1) % 16),
            2 => (b ^ c ^ d, (3 * i + 5) % 16),
            _ => (c ^ (b | !d), (7 * i) % 16),
        };
        let sum = a.wrapping_add(f).wrapping_add(m[g]).wrapping_add(constant(i));
        a = d;
        d = c;
        c = b;
        b = b.wrapping_add(sum.rotate_left(SHIFTS[i / 16][i % 4]));
    }
    for (slot, value) in state.iter_mut().zip([a, b, c, d]) {
        *slot = slot.wrapping_add(value);
    }
}

impl Md5Hash {
    pub fn new() -> Md5Hash {
        Md5Hash::default()
    }

    pub fn init(&mut self) {
        *self = Md5Hash::default();
    }

    pub fn hash(&mut self, data: &[u8]) {
        for &byte in data {
            self.block.push(byte);
            if self.block.len() == 64 {
                transform(&mut self.state, &self.block);
                self.block.clear();
            }
        }
        self.length += data.len() as u64;
    }

    pub fn hash_int(&mut self, value: i32) {
        self.hash(&value.to_ne_bytes());
    }

    pub fn finalize(&mut self) {
        let bits = self.length.wrapping_mul(8);
        self.block.push(0x80);
        while self.block.len() % 64 != 56 {
            self.block.push(0);
            if self.block.len() == 64 {
                transform(&mut self.state, &self.block);
                self.block.clear();
            }
        }
        self.block.extend_from_slice(&bits.to_le_bytes());
        transform(&mut self.state, &self.block);
        self.block.clear();
        for (bytes, word) in self.hash.chunks_exact_mut(4).zip(self.state) {
            bytes.copy_from_slice(&word.to_le_bytes());
        }
        self.valid = true;
    }

    pub fn valid(&self) -> bool {
        self.valid
    }

    pub fn set_valid(&mut self, valid: bool) {
        self.valid = valid;
    }

    pub fn format(&self, compact_form: bool) -> String {
        self.hash.iter().map(|byte| if compact_form { format!("{byte:02X}") } else { format!("{byte:02X} ") }).collect()
    }
}
