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
