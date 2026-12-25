// Port of KiCad 10.0.8 libs/kimath/include/math/util.h.

pub fn llround(v: f64) -> i64 {
    let r = v.round();
    if r.is_nan() || r >= 9_223_372_036_854_775_808.0 || r < -9_223_372_036_854_775_808.0 {
        return i64::MIN;
    }
    r as i64
}

pub fn ki_round(v: f64) -> i32 {
    llround(v).clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

pub fn ki_round_l(v: f64) -> i64 {
    llround(v)
}

pub fn ki_checked_cast(v: i64) -> i32 {
    v.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

pub fn rescale(numerator: i32, value: i32, denominator: i32) -> i32 {
    let numerator = i64::from(numerator) * i64::from(value);
    let denominator = i64::from(denominator);
    let r = if (numerator < 0) ^ (denominator < 0) {
        (numerator - denominator / 2) / denominator
    } else {
        (numerator + denominator / 2) / denominator
    };
    r as i32
}

pub fn rescale_l(numerator: i64, value: i64, denominator: i64) -> i64 {
    let numerator = i128::from(numerator) * i128::from(value);
    let denominator = i128::from(denominator);
    let r = if (numerator < 0) ^ (denominator < 0) {
        (numerator - denominator / 2) / denominator
    } else {
        (numerator + denominator / 2) / denominator
    };
    r as i64
}

pub fn sign<T: PartialOrd + Default>(val: T) -> i32 {
    i32::from(T::default() < val) - i32::from(val < T::default())
}

pub fn equals_eps(first: f64, second: f64, epsilon: f64) -> bool {
    let diff = (first - second).abs();
    if diff < epsilon {
        return true;
    }
    let first = first.abs();
    let second = second.abs();
    let largest = if first > second { first } else { second };
    diff <= largest * epsilon
}

pub fn equals(first: f64, second: f64) -> bool {
    equals_eps(first, second, f64::EPSILON)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_rescale_int64() {
        const M: i64 = i64::MAX;
        let cases: &[(i64, i64, i64, i64)] = &[
            (10, 10, 1, 100),
            (10, 10, -1, -100),
            (10, -10, 1, -100),
            (10, -10, -1, 100),
            (1, 9, 1, 9),
            (1, 9, -1, -9),
            (1, -9, 1, -9),
            (1, -9, -1, 9),
            (10, 10, 2, 50),
            (10, 10, -2, -50),
            (10, -10, 2, -50),
            (10, -10, -2, 50),
            (1, 9, 2, 5),
            (1, 9, -2, -5),
            (1, -9, 2, -5),
            (1, -9, -2, 5),
            (1, 17, 4, 4),
            (1, 17, -4, -4),
            (1, -17, 4, -4),
            (1, -17, -4, 4),
            (1, 19, 4, 5),
            (1, 19, -4, -5),
            (1, -19, 4, -5),
            (1, -19, -4, 5),
            (1, 0, 4, 0),
            (1, 0, -4, 0),
            (-1, 0, 4, 0),
            (-1, 0, -4, 0),
            (3037000499, 3037000499, 1, 9223372030926249001),
            (3037000499, 3037000499, -1, -9223372030926249001),
            (3037000499, -3037000499, 1, -9223372030926249001),
            (3037000499, -3037000499, -1, 9223372030926249001),
            (9603838834, 9603838834, 10, 9223372034944647956),
            (9603838834, 9603838834, -10, -9223372034944647956),
            (9603838834, -9603838834, 10, -9223372034944647956),
            (9603838834, -9603838834, -10, 9223372034944647956),
            (M, 10, 10, M),
            (M, 10, -10, -M),
            (M, -10, 10, -M),
            (M, -10, -10, M),
            (M, 10, M, 10),
            (M, 10, -M, -10),
            (M, -10, M, -10),
            (M, -10, -M, 10),
            (M, M, M, M),
            (M, M, -M, -M),
            (M, -M, M, -M),
            (M, -M, -M, M),
        ];
        for &(n, v, d, r) in cases {
            assert_eq!(rescale_l(n, v, d), r, "rescale({n}, {v}, {d})");
        }
    }
}
