// Port of KiCad 10.0.8 pcbnew/drc/drc_engine.cpp (MatchDpSuffix).

pub fn match_dp_suffix(net_name: &str) -> (i32, String, String) {
    let chars: Vec<char> = net_name.chars().collect();
    let mut polarity = 0;
    let mut count = 0;
    let mut complement = "";
    for &ch in chars.iter().rev() {
        count += 1;
        match ch {
            '0'..='9' | '_' => continue,
            '+' => (complement, polarity) = ("-", 1),
            '-' => (complement, polarity) = ("+", -1),
            'N' => (complement, polarity) = ("P", -1),
            'P' => (complement, polarity) = ("N", 1),
            _ => break,
        }
        break;
    }
    if polarity == 0 {
        return (0, String::new(), String::new());
    }
    let base: String = chars[..chars.len() - count].iter().collect();
    let tail: String = chars[chars.len() - (count - 1)..].iter().collect();
    (polarity, format!("{base}{complement}{tail}"), base)
}
