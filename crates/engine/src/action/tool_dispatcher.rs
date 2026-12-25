// Port of KiCad 10.0.8 common/tool/tool_dispatcher.cpp.

pub const AUTO_REPEAT_WINDOW_MS: i64 = 250;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct LastKey {
    pub key_code: i32,
    pub time_ms: i64,
}

pub fn should_drop_auto_repeat(key_code: i32, now_ms: i64, key_is_down: bool, last: &mut LastKey) -> bool {
    let same_burst = key_code == last.key_code && (now_ms - last.time_ms) < AUTO_REPEAT_WINDOW_MS;

    *last = LastKey { key_code, time_ms: now_ms };

    same_burst && !key_is_down
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: i32 = 'R' as i32;
    const F: i32 = 'F' as i32;

    #[test]
    fn key_repeat_dispatch_cases() {
        let cases: [(&str, fn()); 5] = [("leading_edge_always_runs", || {
                    let mut last = LastKey::default();
                    assert!(!should_drop_auto_repeat(R, 1000, false, &mut last));
                    assert_eq!(last, LastKey { key_code: R, time_ms: 1000 });
                                        }),
            ("held_key_repeats_run", || {
                    let mut last = LastKey::default();
                    assert!(!should_drop_auto_repeat(R, 1000, true, &mut last));
                    assert!(!should_drop_auto_repeat(R, 1030, true, &mut last));
                    assert!(!should_drop_auto_repeat(R, 1060, true, &mut last));
                                        }),
            ("stale_repeat_after_release_dropped", || {
                    let mut last = LastKey::default();
                    assert!(!should_drop_auto_repeat(R, 1000, true, &mut last));
                    assert!(should_drop_auto_repeat(R, 1030, false, &mut last));
                    assert!(should_drop_auto_repeat(R, 1060, false, &mut last));
                                        }),
            ("second_deliberate_tap_runs", || {
                    let mut last = LastKey::default();
                    assert!(!should_drop_auto_repeat(R, 1000, false, &mut last));
                    assert!(!should_drop_auto_repeat(R, 1000 + AUTO_REPEAT_WINDOW_MS + 1, false, &mut last));
                                        }),
            ("different_key_is_new_burst", || {
                    let mut last = LastKey::default();
                    assert!(!should_drop_auto_repeat(R, 1000, true, &mut last));
                    assert!(!should_drop_auto_repeat(F, 1010, false, &mut last));
                                        }),
        ];
        crate::test_ref::run_cases(&cases);
    }

}
