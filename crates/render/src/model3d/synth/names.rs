pub struct Name<'a> {
    pub text: &'a str,
    pub lower: String,
}

fn number_prefix(text: &str) -> Option<(f32, &str)> {
    let end = text.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(text.len());
    let value = text[..end].parse().ok()?;
    Some((value, &text[end..]))
}

fn millimetres(text: &str) -> Option<f32> {
    let (value, rest) = number_prefix(text)?;
    rest.starts_with("mm").then_some(value)
}

impl<'a> Name<'a> {
    pub fn new(text: &'a str) -> Name<'a> {
        Name { text, lower: text.to_ascii_lowercase() }
    }

    pub fn tokens(&self) -> impl Iterator<Item = &'a str> {
        self.text.split(['_', ' '])
    }

    pub fn has(&self, part: &str) -> bool {
        self.lower.contains(part)
    }

    pub fn starts(&self, part: &str) -> bool {
        self.lower.starts_with(part)
    }

    pub fn leading_millimetres(&self) -> Option<f32> {
        self.tokens().find_map(millimetres)
    }

    pub fn tall_code(&self) -> Option<f32> {
        self.tokens().find_map(|token| {
            let digits: String = token.split_once("Sx")?.1.chars().take_while(char::is_ascii_digit).collect();
            let value: f32 = digits.parse().ok()?;
            (digits.len() >= 2).then_some(value / 10.0)
        })
    }

    pub fn disc(&self) -> Option<(f32, f32)> {
        self.tokens().find_map(|token| {
            let (diameter, rest) = token.split_once('x')?;
            let (height, _) = number_prefix(rest)?;
            Some((diameter.parse().ok()?, height))
        })
    }

    pub fn labelled(&self, label: &str) -> Option<f32> {
        self.tokens().find_map(|token| millimetres(token.strip_prefix(label)?)).or_else(|| self.dashed(label))
    }

    fn dashed(&self, label: &str) -> Option<f32> {
        let label = if label == "D" { "BD" } else { label };
        self.text.split(['_', '-', ' ']).find_map(|segment| segment.strip_prefix(label).filter(|number| number.contains('.'))?.parse().ok())
    }

    pub fn chip_prefix(&self) -> Option<&str> {
        let first = self.lower.split(['_', '-', ' ']).next()?;
        let letters = first.find(|c: char| c.is_ascii_digit())?;
        let (prefix, code) = first.split_at(letters);
        (code.len() == 4 && Name::new(code).imperial_chip().is_some()).then_some(prefix)
    }

    pub fn pitch(&self) -> Option<f32> {
        self.tokens().find_map(|token| millimetres(token.strip_prefix('P').or_else(|| token.strip_prefix("Pitch"))?)).or_else(|| self.dashed("P"))
    }

    pub fn size(&self) -> Option<(f32, f32, Option<f32>)> {
        self.tokens().filter(|token| !token.starts_with("EP")).find_map(|token| {
            let body = token.strip_suffix("mm")?;
            let mut parts = body.split('x');
            let a = parts.next()?.parse().ok()?;
            let b = parts.next()?.parse().ok()?;
            let c = parts.next().and_then(|text| text.parse().ok());
            Some((a, b, c))
        })
    }

    pub fn height(&self) -> Option<f32> {
        self.size().and_then(|(_, _, height)| height).or_else(|| self.labelled("H"))
    }

    pub fn metric_chip(&self) -> Option<(f32, f32)> {
        self.tokens().find_map(|token| {
            let code = token.strip_suffix("Metric")?;
            if code.len() != 4 || !code.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            let length: f32 = code[..2].parse().ok()?;
            let width: f32 = code[2..].parse().ok()?;
            Some((length / 10.0, width / 10.0))
        })
    }

    pub fn imperial_chip(&self) -> Option<(f32, f32)> {
        const SIZES: [(&str, f32, f32); 11] = [
            ("01005", 0.4, 0.2),
            ("0201", 0.6, 0.3),
            ("0402", 1.0, 0.5),
            ("0603", 1.6, 0.8),
            ("0805", 2.0, 1.25),
            ("1206", 3.2, 1.6),
            ("1210", 3.2, 2.5),
            ("1812", 4.5, 3.2),
            ("2010", 5.0, 2.5),
            ("2512", 6.3, 3.2),
            ("2220", 5.7, 5.0),
        ];
        self.text.split(['_', '-', ' ']).find_map(|token| SIZES.iter().find(|(code, _, _)| *code == token.trim_start_matches(|c: char| c.is_ascii_alphabetic())).map(|(_, l, w)| (*l, *w)))
    }
}

pub fn resistor_code(value: &str) -> Option<String> {
    let ohms = ohms(value)?;
    if ohms == 0.0 {
        return Some("0".into());
    }
    if ohms < 10.0 {
        let whole = ohms.trunc() as u32;
        let tenth = ((ohms - ohms.trunc()) * 10.0).round() as u32;
        return Some(format!("{whole}R{tenth}"));
    }
    let mut exponent = 0u32;
    let mut mantissa = ohms;
    while mantissa >= 100.0 - 1e-6 {
        mantissa /= 10.0;
        exponent += 1;
    }
    if (mantissa - mantissa.round()).abs() > 1e-6 && ohms >= 100.0 {
        let mut mantissa = ohms;
        let mut exponent = 0u32;
        while mantissa >= 1000.0 - 1e-6 {
            mantissa /= 10.0;
            exponent += 1;
        }
        return Some(format!("{}{exponent}", mantissa.round() as u32));
    }
    if ohms < 100.0 && (ohms - ohms.round()).abs() > 1e-6 {
        let whole = ohms.trunc() as u32;
        let tenth = ((ohms - ohms.trunc()) * 10.0).round() as u32;
        return Some(format!("{whole}R{tenth}"));
    }
    Some(format!("{}{exponent}", mantissa.round() as u32))
}

pub fn ohms(value: &str) -> Option<f64> {
    let decimal;
    let value = if value.split_once(',').is_some_and(|(a, b)| a.ends_with(|c: char| c.is_ascii_digit()) && b.starts_with(|c: char| c.is_ascii_digit())) {
        decimal = value.replacen(',', ".", 1);
        &decimal
    } else {
        value
    };
    let token: &str = value.trim().split(['/', ' ', '_', ',', '(']).next()?;
    let token = token.trim_end_matches(['Ω', '%']).trim_end_matches("ohm").trim_end_matches("Ohm").trim_end_matches("OHM");
    if token.is_empty() || !token.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let end = token.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(token.len());
    let number: f64 = token[..end].parse().ok()?;
    let rest = &token[end..];
    let mut characters = rest.chars();
    let (multiplier, after) = match characters.next() {
        None => (1.0, ""),
        Some('R' | 'r' | 'E') => (1.0, characters.as_str()),
        Some('k' | 'K') => (1e3, characters.as_str()),
        Some('M') => (1e6, characters.as_str()),
        Some('G') => (1e9, characters.as_str()),
        Some('m') => (1e-3, characters.as_str()),
        Some(_) => return None,
    };
    let after = after.trim_end_matches(['R', 'Ω']);
    if after.is_empty() {
        return Some(number * multiplier).filter(|v| v.is_finite());
    }
    if after.bytes().all(|b| b.is_ascii_digit()) && !token[..end].contains('.') {
        let fraction: f64 = after.parse::<f64>().ok()? / 10f64.powi(after.len() as i32);
        return Some((number + fraction) * multiplier).filter(|v| v.is_finite());
    }
    None
}
