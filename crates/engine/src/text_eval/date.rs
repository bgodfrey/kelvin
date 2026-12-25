// Port of KiCad 10.0.8 common/text_eval/text_eval_parser.cpp (DATE_UTILS, ESERIES_UTILS).

const EPOCH_YEAR: i32 = 1970;
const DAYS_IN_MONTH: [i32; 12] = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
const MONTH_NAMES: [&str; 12] =
    ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const MONTH_ABBREV: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const WEEKDAY_NAMES: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];

fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn days_in_year(year: i32) -> i32 {
    if is_leap_year(year) { 366 } else { 365 }
}

fn days_in_month_for_year(month: i32, year: i32) -> i32 {
    if month == 2 && is_leap_year(year) {
        return 29;
    }
    DAYS_IN_MONTH[(month - 1) as usize]
}

pub fn days_to_ymd(days_since_epoch: i32) -> (i32, i32, i32) {
    let mut year = EPOCH_YEAR;
    let mut remaining = days_since_epoch;
    if remaining >= 0 {
        while remaining >= days_in_year(year) {
            remaining -= days_in_year(year);
            year += 1;
        }
    } else {
        while remaining < 0 {
            year -= 1;
            remaining += days_in_year(year);
        }
    }
    let mut month = 1;
    while month <= 12 && remaining >= days_in_month_for_year(month, year) {
        remaining -= days_in_month_for_year(month, year);
        month += 1;
    }
    (year, month, remaining + 1)
}

pub fn ymd_to_days(year: i32, month: i32, day: i32) -> i32 {
    let mut total = 0;
    if year >= EPOCH_YEAR {
        for y in EPOCH_YEAR..year {
            total += days_in_year(y);
        }
    } else {
        for y in year..EPOCH_YEAR {
            total -= days_in_year(y);
        }
    }
    for m in 1..month {
        total += days_in_month_for_year(m, year);
    }
    total + day - 1
}

fn stoi(text: &str) -> Option<i32> {
    let text = text.trim_start_matches([' ', '\t', '\n', '\r', '\x0b', '\x0c']);
    let (sign, digits) = match text.as_bytes().first() {
        Some(b'-') => (-1i64, &text[1..]),
        Some(b'+') => (1, &text[1..]),
        _ => (1, text),
    };
    let end = digits.bytes().position(|b| !b.is_ascii_digit()).unwrap_or(digits.len());
    if end == 0 {
        return None;
    }
    let value: i64 = digits[..end].parse().ok()?;
    i32::try_from(sign * value).ok()
}

pub fn parse_date(text: &str) -> Option<i32> {
    let has = |marker: &str| text.contains(marker);
    let mut parts: Vec<i32> = Vec::new();
    let mut separator = None;
    let mut is_cjk = false;

    if (has("年") || has("년")) && (has("月") || has("월")) && (has("日") || has("일")) {
        is_cjk = true;
        let year_pos = text.find(if has("年") { "年" } else { "년" })?;
        let month_pos = text.find(if has("月") { "月" } else { "월" })?;
        let day_pos = text.find(if has("日") { "日" } else { "일" })?;
        let piece = |start: usize, end: usize| -> Option<i32> { stoi(if end < start { text.get(start..)? } else { text.get(start..end)? }) };
        parts = vec![piece(0, year_pos)?, piece(year_pos + 3, month_pos)?, piece(month_pos + 3, day_pos)?];
    } else if text.contains('-') {
        separator = Some('-');
    } else if text.contains('/') {
        separator = Some('/');
    } else if text.contains('.') {
        separator = Some('.');
    }

    if let Some(separator) = separator {
        let mut pieces: Vec<&str> = text.split(separator).collect();
        if pieces.last() == Some(&"") {
            pieces.pop();
        }
        for piece in pieces {
            parts.push(stoi(piece)?);
        }
    } else if !is_cjk && text.len() == 8 {
        let number = stoi(text)?;
        return Some(ymd_to_days(number / 10000, (number / 100) % 100, number % 100));
    } else if !is_cjk {
        return None;
    }

    let (year, month, day) = match *parts.as_slice() {
        [year] => (year, 1, 1),
        [year, month] => (year, month, 1),
        [month, day, year] if !is_cjk && separator == Some('/') && month <= 12 && day <= 31 => (year, month, day),
        [day, month, year] if !is_cjk && separator == Some('/') && month <= 12 => (year, month, day),
        [year, month, day] => (year, month, day),
        _ => return None,
    };
    if !(1..=12).contains(&month) || day < 1 || day > days_in_month_for_year(month, year) {
        return None;
    }
    Some(ymd_to_days(year, month, day))
}

pub fn format_date(days_since_epoch: i32, format: &str) -> String {
    let (year, month, day) = days_to_ymd(days_since_epoch);
    match format {
        "US" | "us" => format!("{month:02}/{day:02}/{year:04}"),
        "EU" | "european" => format!("{day:02}/{month:02}/{year:04}"),
        "long" => format!("{} {day}, {year}", MONTH_NAMES[(month - 1) as usize]),
        "short" => format!("{} {day}, {year}", MONTH_ABBREV[(month - 1) as usize]),
        "Chinese" | "chinese" | "CN" | "cn" | "中文" | "Japanese" | "japanese" | "JP" | "jp" | "日本語" => {
            format!("{year}年{month:02}月{day:02}日")
        }
        "Korean" | "korean" | "KR" | "kr" | "한국어" => format!("{year}년 {month:02}월 {day:02}일"),
        _ => format!("{year:04}-{month:02}-{day:02}"),
    }
}

pub fn weekday_name(days_since_epoch: i32) -> String {
    let mut weekday = (days_since_epoch + 3) % 7;
    if weekday < 0 {
        weekday += 7;
    }
    WEEKDAY_NAMES[weekday as usize].to_string()
}

fn unix_now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_secs() as i64)
}

pub fn current_days() -> i32 {
    (unix_now() / (24 * 3600)) as i32
}

pub fn current_timestamp() -> f64 {
    unix_now() as f64
}

pub fn format_time(seconds_since_epoch: f64, format: &str) -> String {
    let seconds = (seconds_since_epoch as i64).rem_euclid(86_400);
    let (hour, min, sec) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    match format {
        "12h" => {
            let ampm = if hour >= 12 { "PM" } else { "AM" };
            let hour12 = if hour % 12 == 0 { 12 } else { hour % 12 };
            format!("{hour12}:{min:02}:{sec:02} {ampm}")
        }
        "HH_MM_SS" | "filename" => format!("{hour:02}h{min:02}m{sec:02}s"),
        "short" => format!("{hour:02}:{min:02}"),
        _ => format!("{hour:02}:{min:02}:{sec:02}"),
    }
}

const E24: [u16; 24] = [100, 110, 120, 130, 150, 160, 180, 200, 220, 240, 270, 300, 330, 360, 390, 430, 470, 510, 560, 620, 680, 750, 820, 910];

const E192: [u16; 192] = [
    100, 101, 102, 104, 105, 106, 107, 109, 110, 111, 113, 114, 115, 117, 118, 120, 121, 123, 124, 126, 127, 129, 130, 132, 133, 135,
    137, 138, 140, 142, 143, 145, 147, 149, 150, 152, 154, 156, 158, 160, 162, 164, 165, 167, 169, 172, 174, 176, 178, 180, 182, 184,
    187, 189, 191, 193, 196, 198, 200, 203, 205, 208, 210, 213, 215, 218, 221, 223, 226, 229, 232, 234, 237, 240, 243, 246, 249, 252,
    255, 258, 261, 264, 267, 271, 274, 277, 280, 284, 287, 291, 294, 298, 301, 305, 309, 312, 316, 320, 324, 328, 332, 336, 340, 344,
    348, 352, 357, 361, 365, 370, 374, 379, 383, 388, 392, 397, 402, 407, 412, 417, 422, 427, 432, 437, 442, 448, 453, 459, 464, 470,
    475, 481, 487, 493, 499, 505, 511, 517, 523, 530, 536, 542, 549, 556, 562, 569, 576, 583, 590, 597, 604, 612, 619, 626, 634, 642,
    649, 657, 665, 673, 681, 690, 698, 706, 715, 723, 732, 741, 750, 759, 768, 777, 787, 796, 806, 816, 825, 835, 845, 856, 866, 876,
    887, 898, 909, 920, 931, 942, 953, 965, 976, 988,
];

fn parse_series(series: &str) -> Option<usize> {
    Some(match series {
        "E3" | "e3" => 3,
        "E6" | "e6" => 6,
        "E12" | "e12" => 12,
        "E24" | "e24" => 24,
        "E48" | "e48" => 48,
        "E96" | "e96" => 96,
        "E192" | "e192" => 192,
        _ => return None,
    })
}

fn series_value(series: usize, index: usize) -> u16 {
    if series <= 24 { E24[index * (24 / series)] } else { E192[index * (192 / series)] }
}

fn normalize(value: f64) -> (i32, f64) {
    let decade = value.log10().floor() as i32;
    (decade, value / 10f64.powf(f64::from(decade)) * 100.0)
}

fn scale(value: u16, decade: i32) -> f64 {
    (f64::from(value) / 100.0) * 10f64.powf(f64::from(decade))
}

pub fn find_nearest(value: f64, series: &str) -> Option<f64> {
    let series = parse_series(series)?;
    if value <= 0.0 {
        return None;
    }
    let (decade, normalized) = normalize(value);
    let mut min_diff = f64::MAX;
    let mut nearest = 100;
    for i in 0..series {
        let candidate = series_value(series, i);
        let diff = (normalized - f64::from(candidate)).abs();
        if diff < min_diff {
            min_diff = diff;
            nearest = candidate;
        }
    }
    Some(scale(nearest, decade))
}

pub fn find_up(value: f64, series: &str) -> Option<f64> {
    let series = parse_series(series)?;
    if value <= 0.0 {
        return None;
    }
    let (decade, normalized) = normalize(value);
    for i in 0..series {
        let candidate = series_value(series, i);
        if f64::from(candidate) > normalized {
            return Some(scale(candidate, decade));
        }
    }
    Some(scale(series_value(series, 0), decade + 1))
}

pub fn find_down(value: f64, series: &str) -> Option<f64> {
    let series = parse_series(series)?;
    if value <= 0.0 {
        return None;
    }
    let (decade, normalized) = normalize(value);
    for i in (0..series).rev() {
        let candidate = series_value(series, i);
        if f64::from(candidate) < normalized {
            return Some(scale(candidate, decade));
        }
    }
    Some(scale(series_value(series, series - 1), decade - 1))
}
