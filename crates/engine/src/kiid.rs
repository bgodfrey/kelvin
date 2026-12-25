// Port of KiCad 10.0.8 common/kiid.cpp.

use std::cell::Cell;
use std::fmt;
use std::hash::{BuildHasher, Hasher, RandomState};

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct Kiid(pub [u8; 16]);

thread_local! {
    static SCENE_ID: Cell<Option<u64>> = const { Cell::new(None) };
}

pub fn with_scene_ids<T>(run: impl FnOnce() -> T) -> T {
    struct Restore(Option<u64>);

    impl Drop for Restore {
        fn drop(&mut self) {
            SCENE_ID.set(self.0);
        }
    }

    let _restore = Restore(SCENE_ID.replace(Some(0)));
    run()
}

impl Kiid {
    pub const NIL: Kiid = Kiid([0; 16]);

    pub fn random() -> Kiid {
        if let Some(index) = SCENE_ID.get() {
            SCENE_ID.set(Some(index + 1));
            return Self::from_name(&format!("kelvin.scene.{index}"));
        }
        let word = || u128::from(RandomState::new().build_hasher().finish());
        Self::with_version(4, (word() << 64 | word()).to_be_bytes())
    }

    pub fn parse(text: &str) -> Option<Kiid> {
        if (1..=8).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_hexdigit()) {
            return u128::from_str_radix(text, 16).ok().map(|id| Kiid(id.to_be_bytes()));
        }
        let bytes = text.as_bytes();
        let hyphens_in_place = bytes.len() == 32 || (bytes.len() == 36 && [8, 13, 18, 23].iter().all(|&i| bytes[i] == b'-'));
        if !hyphens_in_place {
            return None;
        }
        let mut digits = 0;
        let mut id = 0u128;
        for &byte in bytes.iter().filter(|&&byte| byte != b'-') {
            id = id << 4 | u128::from(char::from(byte).to_digit(16)?);
            digits += 1;
        }
        (digits == 32).then(|| Kiid(id.to_be_bytes()))
    }

    pub fn as_legacy_timestamp(&self) -> u32 {
        let [.., a, b, c, d] = self.0;
        u32::from_be_bytes([a, b, c, d])
    }

    pub fn increment(&mut self) {
        for byte in self.0.iter_mut().rev() {
            *byte = byte.wrapping_add(1);
            if *byte != 0 {
                break;
            }
        }
    }

    pub fn combine(first: &Kiid, second: &Kiid) -> Kiid {
        Kiid((u128::from_ne_bytes(first.0) ^ u128::from_ne_bytes(second.0)).to_ne_bytes())
    }

    pub fn from_name(name: &str) -> Kiid {
        let namespace = Kiid::parse("8b8b58e2-3d21-4a24-9dcf-42e0f14001a2").expect("a valid namespace");
        let mut data = namespace.0.to_vec();
        data.extend_from_slice(name.as_bytes());
        let [bytes @ .., _, _, _, _] = sha1(&data);
        Self::with_version(5, bytes)
    }

    fn with_version(version: u8, mut bytes: [u8; 16]) -> Kiid {
        let [_, _, _, _, _, _, time_high, _, clock, ..] = &mut bytes;
        *time_high = *time_high & 0x0f | version << 4;
        *clock = *clock & 0x3f | 0x80;
        Kiid(bytes)
    }
}

pub(crate) fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x6745_2301, 0xefcd_ab89, 0x98ba_dcfe, 0x1032_5476, 0xc3d2_e1f0];
    let mut message = data.to_vec();
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&((data.len() as u64) * 8).to_be_bytes());
    for block in message.as_chunks::<64>().0 {
        let mut w = [0u32; 80];
        for (word, &bytes) in w.iter_mut().zip(block.as_chunks().0) {
            *word = u32::from_be_bytes(bytes);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, &word) in w.iter().enumerate() {
            let (f, k) = match i {
                0..20 => ((b & c) | (!b & d), 0x5a82_7999),
                20..40 => (b ^ c ^ d, 0x6ed9_eba1),
                40..60 => ((b & c) | (b & d) | (c & d), 0x8f1b_bcdc),
                _ => (b ^ c ^ d, 0xca62_c1d6),
            };
            let temp = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(word);
            (e, d, c, b, a) = (d, c, b.rotate_left(30), a, temp);
        }
        for (state, value) in h.iter_mut().zip([a, b, c, d, e]) {
            *state = state.wrapping_add(value);
        }
    }
    let mut out = [0u8; 20];
    for (chunk, state) in out.chunks_mut(4).zip(h) {
        chunk.copy_from_slice(&state.to_be_bytes());
    }
    out
}

impl fmt::Display for Kiid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let mut text = [0u8; 36];
        let mut at = 0;
        for (i, byte) in self.0.iter().enumerate() {
            if matches!(i, 4 | 6 | 8 | 10) {
                text[at] = b'-';
                at += 1;
            }
            text[at] = HEX[usize::from(byte >> 4)];
            text[at + 1] = HEX[usize::from(byte & 15)];
            at += 2;
        }
        f.write_str(std::str::from_utf8(&text).expect("hexadecimal digits and dashes are ASCII"))
    }
}

impl serde::Serialize for Kiid {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl fmt::Debug for Kiid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Kiid({self})")
    }
}
