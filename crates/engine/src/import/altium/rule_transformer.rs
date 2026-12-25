// Port of KiCad 10.0.8 pcbnew/pcb_io/altium/altium_rule_transformer.cpp.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AltiumRuleTokenKind {
    Unknown,
    Ident,
    ConstInt,
    ConstString,
    ConstTrue,
    ConstFalse,
    LPar,
    RPar,
    Add,
    Sub,
    Mul,
    Div,
    IntegralDiv,
    Mod,
    And,
    LowAnd,
    Or,
    LowOr,
    Xor,
    Not,
    Less,
    LessEqual,
    GreaterEqual,
    Greater,
    NotEqual,
    Equal,
    Between,
    Like,
    EndOfExpr,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AltiumRuleToken {
    pub kind: AltiumRuleTokenKind,
    pub pos: usize,
    pub i_value: i32,
    pub s_value: String,
}

impl AltiumRuleToken {
    fn new(kind: AltiumRuleTokenKind, pos: usize) -> AltiumRuleToken {
        AltiumRuleToken { kind, pos, i_value: 0, s_value: String::new() }
    }
}

pub struct AltiumRuleTokenizer {
    pos: usize,
    expr: Vec<char>,
    current_token: AltiumRuleToken,
    next_token: AltiumRuleToken,
}

impl AltiumRuleTokenizer {
    pub fn new(expr: &str) -> AltiumRuleTokenizer {
        let unknown = AltiumRuleToken::new(AltiumRuleTokenKind::Unknown, 0);
        let mut tokenizer =
            AltiumRuleTokenizer { pos: 0, expr: expr.chars().collect(), current_token: unknown.clone(), next_token: unknown };
        tokenizer.next();
        tokenizer
    }

    pub fn next(&mut self) -> &AltiumRuleToken {
        let scanned = self.scan();
        self.current_token = std::mem::replace(&mut self.next_token, scanned);
        &self.current_token
    }

    pub fn peek(&self) -> &AltiumRuleToken {
        &self.next_token
    }

    fn at_end(&self) -> bool {
        self.pos == self.expr.len()
    }

    fn cur_char(&self) -> char {
        self.expr[self.pos]
    }

    fn next_char(&mut self) -> char {
        if !self.at_end() {
            self.pos += 1;
            if !self.at_end() {
                return self.expr[self.pos];
            }
        }
        '\0'
    }

    fn scan(&mut self) -> AltiumRuleToken {
        use AltiumRuleTokenKind::*;
        while !self.at_end() && self.cur_char().is_whitespace() {
            self.next_char();
        }
        if self.at_end() {
            return AltiumRuleToken::new(EndOfExpr, self.pos);
        }
        let start_pos = self.pos;
        let cur_ch = self.cur_char();
        let mut next_ch = self.next_char();
        let kind = match cur_ch {
            '(' => LPar,
            ')' => RPar,
            '*' => Mul,
            '/' => Div,
            '=' => Equal,
            '<' | '>' | '&' | '|' => {
                let kind = match (cur_ch, next_ch) {
                    ('<', '=') => LessEqual,
                    ('<', '>') => NotEqual,
                    ('<', _) => return AltiumRuleToken::new(Less, start_pos),
                    ('>', '=') => GreaterEqual,
                    ('>', _) => return AltiumRuleToken::new(Greater, start_pos),
                    ('&', '&') => LowAnd,
                    ('|', '|') => LowOr,
                    _ => return self.identifier(start_pos, cur_ch, next_ch),
                };
                self.next_char();
                kind
            }
            '\'' => {
                let mut const_string = String::new();
                while !self.at_end() && next_ch != '\'' {
                    const_string.push(next_ch);
                    next_ch = self.next_char();
                }
                if !self.at_end() {
                    self.next_char();
                }
                return AltiumRuleToken { s_value: const_string, ..AltiumRuleToken::new(ConstString, start_pos) };
            }
            '+' if !next_ch.is_ascii_digit() => Add,
            '-' if !next_ch.is_ascii_digit() => Sub,
            '+' | '-' | '0'..='9' => {
                let mut digit_string = String::from(cur_ch);
                while next_ch.is_ascii_digit() {
                    digit_string.push(next_ch);
                    next_ch = self.next_char();
                }
                let value = digit_string.parse().unwrap_or(if cur_ch == '-' { i32::MIN } else { i32::MAX });
                return AltiumRuleToken { i_value: value, ..AltiumRuleToken::new(ConstInt, start_pos) };
            }
            _ => return self.identifier(start_pos, cur_ch, next_ch),
        };
        AltiumRuleToken::new(kind, start_pos)
    }

    fn identifier(&mut self, start_pos: usize, cur_ch: char, mut next_ch: char) -> AltiumRuleToken {
        use AltiumRuleTokenKind::*;
        let mut ident_string = String::from(cur_ch);
        while next_ch.is_alphanumeric() {
            ident_string.push(next_ch);
            next_ch = self.next_char();
        }
        let keywords = [
            ("True", ConstTrue),
            ("False", ConstFalse),
            ("Div", IntegralDiv),
            ("Mod", Mod),
            ("And", And),
            ("Or", Or),
            ("Xor", Xor),
            ("Not", Not),
            ("Between", Between),
            ("Like", Like),
        ];
        match keywords.iter().find(|(word, _)| word.eq_ignore_ascii_case(&ident_string)) {
            Some((_, kind)) => AltiumRuleToken::new(*kind, start_pos),
            None => AltiumRuleToken { s_value: ident_string, ..AltiumRuleToken::new(Ident, start_pos) },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::AltiumRuleTokenKind::*;
    use super::*;

    fn token(kind: AltiumRuleTokenKind, pos: usize) -> AltiumRuleToken {
        AltiumRuleToken::new(kind, pos)
    }

    fn ident(pos: usize, s_value: &str) -> AltiumRuleToken {
        AltiumRuleToken { s_value: s_value.to_string(), ..token(Ident, pos) }
    }

        #[test]
    fn altium_tokenizer_edge_cases() {
        let cases: &[(&str, fn())] = &[
            ("altium_rule_tokenizer_empty_input", || {
        let mut tokenizer = AltiumRuleTokenizer::new("");
        assert_eq!(tokenizer.peek(), &token(EndOfExpr, 0));
        assert_eq!(tokenizer.next(), &token(EndOfExpr, 0));
        assert_eq!(tokenizer.peek(), &token(EndOfExpr, 0));
    }),
            ("altium_rule_tokenizer_only_spaces", || {
        let mut tokenizer = AltiumRuleTokenizer::new("   ");
        assert_eq!(tokenizer.peek(), &token(EndOfExpr, 3));
        assert_eq!(tokenizer.next(), &token(EndOfExpr, 3));
        assert_eq!(tokenizer.peek(), &token(EndOfExpr, 3));
    }),
            ("altium_rule_tokenizer_single_char_identifier", || {
        let mut tokenizer = AltiumRuleTokenizer::new("a");
        assert_eq!(tokenizer.next(), &ident(0, "a"));
        assert_eq!(tokenizer.peek(), &token(EndOfExpr, 1));
        assert_eq!(tokenizer.next(), &token(EndOfExpr, 1));
    }),
        ];
        crate::test_ref::run_cases(cases);
    }

    
    #[test]
    fn altium_rule_tokenizer_parameterized_test() {
        let int = |pos, i_value| AltiumRuleToken { i_value, ..token(ConstInt, pos) };
        let string = |pos, s_value: &str| AltiumRuleToken { s_value: s_value.to_string(), ..token(ConstString, pos) };
        let mut cases: Vec<(&str, Vec<AltiumRuleToken>)> = vec![
            ("", vec![token(EndOfExpr, 0), token(EndOfExpr, 0)]),
            ("All", vec![ident(0, "All"), token(EndOfExpr, 3)]),
            ("1234", vec![int(0, 1234), token(EndOfExpr, 4)]),
            ("+1234", vec![int(0, 1234), token(EndOfExpr, 5)]),
            ("-1234", vec![int(0, -1234), token(EndOfExpr, 5)]),
            ("'1234'", vec![string(0, "1234"), token(EndOfExpr, 6)]),
            ("ab cd ef", vec![ident(0, "ab"), ident(3, "cd"), ident(6, "ef"), token(EndOfExpr, 8)]),
            (
                "InComponent('LEDS1') or InComponent('LEDS2')",
                vec![
                    ident(0, "InComponent"),
                    token(LPar, 11),
                    string(12, "LEDS1"),
                    token(RPar, 19),
                    token(Or, 21),
                    ident(24, "InComponent"),
                    token(LPar, 35),
                    string(36, "LEDS2"),
                    token(RPar, 43),
                    token(EndOfExpr, 44),
                ],
            ),
        ];
        let single = [
            ("True", ConstTrue),
            ("true", ConstTrue),
            ("False", ConstFalse),
            ("false", ConstFalse),
            ("+", Add),
            ("-", Sub),
            ("*", Mul),
            ("/", Div),
            ("Div", IntegralDiv),
            ("div", IntegralDiv),
            ("Mod", Mod),
            ("mod", Mod),
            ("And", And),
            ("and", And),
            ("&&", LowAnd),
            ("Or", Or),
            ("or", Or),
            ("||", LowOr),
            ("Xor", Xor),
            ("xor", Xor),
            ("Not", Not),
            ("not", Not),
            ("<", Less),
            ("<=", LessEqual),
            (">", Greater),
            (">=", GreaterEqual),
            ("<>", NotEqual),
            ("=", Equal),
            ("Between", Between),
            ("between", Between),
            ("Like", Like),
            ("like", Like),
        ];
        cases.extend(single.into_iter().map(|(input, kind)| (input, vec![token(kind, 0), token(EndOfExpr, input.len())])));
        for (input, expected) in cases {
            let mut tokenizer = AltiumRuleTokenizer::new(input);
            for want in expected {
                assert_eq!(tokenizer.next(), &want, "'{input}'");
            }
        }
    }
}
