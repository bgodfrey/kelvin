// Port of KiCad 10.0.8 qa/tests/libs/kimath/test_kimath.cpp.

use crate::geom::mmh3_hash::Mmh3Hash;
use crate::geom::trigo::{intercepts_negative_x, intercepts_positive_x};

#[test]
fn kimath_intercepts_cases() {
    let cases: &[(&str, fn())] = &[
        ("test_intercepts_positive_x", || {
    assert!(!intercepts_positive_x(10.0, 20.0));
    assert!(!intercepts_positive_x(10.0, 120.0));
    assert!(!intercepts_positive_x(10.0, 220.0));
    assert!(!intercepts_positive_x(10.0, 320.0));
    assert!(intercepts_positive_x(20.0, 10.0));
    assert!(intercepts_positive_x(345.0, 15.0));
}),
        ("test_intercepts_negative_x", || {
    assert!(!intercepts_negative_x(10.0, 20.0));
    assert!(!intercepts_negative_x(10.0, 120.0));
    assert!(intercepts_negative_x(10.0, 220.0));
    assert!(intercepts_negative_x(10.0, 320.0));
    assert!(intercepts_negative_x(20.0, 10.0));
    assert!(!intercepts_negative_x(345.0, 15.0));
    assert!(intercepts_negative_x(145.0, 225.0));
}),
    ];
    crate::test_ref::run_cases(cases);
}

fn fmix64(mut k: u64) -> u64 {
    k ^= k >> 33;
    k = k.wrapping_mul(0xff51afd7ed558ccd);
    k ^= k >> 33;
    k = k.wrapping_mul(0xc4ceb9fe1a85ec53);
    k ^= k >> 33;
    k
}

fn murmur_hash3_x64_128(data: &[u8], seed: u32) -> [u64; 2] {
    let c1: u64 = 0x87c37b91114253d5;
    let c2: u64 = 0x4cf5ad432745937f;
    let mut h1 = seed as u64;
    let mut h2 = seed as u64;
    let nblocks = data.len() / 16;
    let word = |bytes: &[u8]| u64::from_le_bytes(bytes.try_into().unwrap());
    for i in 0..nblocks {
        let mut k1 = word(&data[i * 16..i * 16 + 8]);
        let mut k2 = word(&data[i * 16 + 8..i * 16 + 16]);
        k1 = k1.wrapping_mul(c1).rotate_left(31).wrapping_mul(c2);
        h1 ^= k1;
        h1 = h1.rotate_left(27).wrapping_add(h2).wrapping_mul(5).wrapping_add(0x52dce729);
        k2 = k2.wrapping_mul(c2).rotate_left(33).wrapping_mul(c1);
        h2 ^= k2;
        h2 = h2.rotate_left(31).wrapping_add(h1).wrapping_mul(5).wrapping_add(0x38495ab5);
    }
    let tail = &data[nblocks * 16..];
    let mut k1: u64 = 0;
    let mut k2: u64 = 0;
    for (i, &byte) in tail.iter().enumerate() {
        if i < 8 {
            k1 ^= (byte as u64) << (8 * i);
        } else {
            k2 ^= (byte as u64) << (8 * (i - 8));
        }
    }
    if tail.len() > 8 {
        h2 ^= k2.wrapping_mul(c2).rotate_left(33).wrapping_mul(c1);
    }
    if !tail.is_empty() {
        h1 ^= k1.wrapping_mul(c1).rotate_left(31).wrapping_mul(c2);
    }
    h1 ^= data.len() as u64;
    h2 ^= data.len() as u64;
    h1 = h1.wrapping_add(h2);
    h2 = h2.wrapping_add(h1);
    h1 = fmix64(h1);
    h2 = fmix64(h2);
    h1 = h1.wrapping_add(h2);
    h2 = h2.wrapping_add(h1);
    [h1, h2]
}

#[test]
fn test_mmh3_hash() {
    let mut state: u64 = 0x4d4d4833;
    let mut rand = || {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (state >> 33) as u32
    };
    let mut seed = 0;
    for _ in 0..10 {
        let vec: Vec<i32> = (0..rand() % 128).map(|_| rand() as i32).collect();
        let mut mmh3 = Mmh3Hash::new(seed);
        for &val in &vec {
            mmh3.add(val);
        }
        let bytes: Vec<u8> = vec.iter().flat_map(|v| v.to_le_bytes()).collect();
        assert_eq!(mmh3.digest().value64, murmur_hash3_x64_128(&bytes, seed), "seed {seed}, {} values", vec.len());
        seed = rand();
    }
}
