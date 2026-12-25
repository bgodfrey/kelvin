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
