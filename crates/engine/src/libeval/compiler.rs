// Port of KiCad 10.0.8 common/libeval_compiler/libeval_compiler.cpp (lexer, tree, Compile).

use super::units::{NoUnits, UnitResolver};
use super::vm::{EnvFamily, ErrorCallback, Uop};
use crate::lemon::Parser;

pub const TR_UNDEFINED: i32 = 0;
pub const TR_NUMBER: i32 = 1;
pub const TR_IDENTIFIER: i32 = 2;
pub const TR_ASSIGN: i32 = 3;
pub const TR_STRUCT_REF: i32 = 4;
pub const TR_STRING: i32 = 5;
pub const TR_UNIT: i32 = 6;
pub const TR_ARG_LIST: i32 = 7;
pub const TR_NULL: i32 = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompilationStage {
    Parse,
    Codegen,
    Runtime,
}

#[derive(Debug, Clone)]
pub struct ErrorStatus {
    pub pending_error: bool,
    pub stage: CompilationStage,
    pub message: String,
    pub src_pos: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tok {
    Ends,
    Value,
    Unit,
    Str,
    Identifier,
    Plus,
    Minus,
    Mult,
    Divide,
    LessThan,
    GreaterThan,
    LessEqual,
    GreaterEqual,
    Equal,
    NotEqual,
    BoolAnd,
    BoolOr,
    BoolNot,
    ParenL,
    ParenR,
    Semcol,
    StructRef,
    Comma,
}

#[derive(Debug, Clone)]
pub struct Token {
    tok: Tok,
    text: Option<String>,
    idx: i32,
}

pub struct TreeNode<F: EnvFamily> {
    pub text: Option<String>,
    pub num: f64,
    pub idx: i32,
    pub op: i32,
    pub leaf: [Option<usize>; 2],
    pub uop: Option<Uop<F>>,
    pub is_terminal: bool,
    pub is_visited: bool,
    pub src_pos: i32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LexerState {
    Default,
    Str,
}

pub struct Compiler<F: EnvFamily> {
    pub(super) unit_resolver: Box<dyn UnitResolver>,
    chars: Vec<char>,
    pos: usize,
    source_pos: i32,
    lexer_state: LexerState,
    parser: Option<Parser<grammar::Minor>>,
    parse_finished: bool,
    pub(super) error_status: ErrorStatus,
    error_callback: Option<ErrorCallback>,
    pub(super) nodes: Vec<TreeNode<F>>,
    pub(super) tree: Option<usize>,
}

fn c_isalnum(c: char) -> bool {
    c.is_ascii_alphanumeric()
}

impl<F: EnvFamily> Compiler<F> {
    pub fn new(unit_resolver: Box<dyn UnitResolver>) -> Compiler<F> {
        Compiler {
            unit_resolver,
            chars: Vec::new(),
            pos: 0,
            source_pos: 0,
            lexer_state: LexerState::Default,
            parser: Some(Parser::default()),
            parse_finished: false,
            error_status: ErrorStatus { pending_error: false, stage: CompilationStage::Parse, message: String::new(), src_pos: 0 },
            error_callback: None,
            nodes: Vec::new(),
            tree: None,
        }
    }

    pub fn without_units() -> Compiler<F> {
        Compiler::new(Box::new(NoUnits))
    }

    pub fn set_error_callback(&mut self, callback: ErrorCallback) {
        self.error_callback = Some(callback);
    }

    pub fn error(&self) -> &ErrorStatus {
        &self.error_status
    }

    pub fn source_pos(&self) -> i32 {
        self.source_pos
    }

    pub(super) fn report_error(&mut self, stage: CompilationStage, message: &str, pos: Option<i32>) {
        let pos = pos.unwrap_or(self.source_pos);
        self.error_status = ErrorStatus { pending_error: true, stage, message: message.to_string(), src_pos: pos };
        if let Some(callback) = self.error_callback.as_mut() {
            callback(message, pos);
        }
    }

    fn get_char(&self) -> char {
        self.chars.get(self.pos).copied().unwrap_or('\0')
    }

    fn done(&self) -> bool {
        self.pos >= self.chars.len()
    }

    fn match_ahead(&self, text: &str, stop: impl Fn(char) -> bool) -> bool {
        let wanted: Vec<char> = text.chars().collect();
        let remaining = self.chars.len() as i64 - self.pos as i64;
        if remaining < wanted.len() as i64 {
            return false;
        }
        if self.chars[self.pos..self.pos + wanted.len()] == wanted[..] {
            return remaining == wanted.len() as i64 || stop(self.chars[self.pos + wanted.len()]);
        }
        false
    }

    fn get_string(&mut self) -> String {
        let mut out = String::new();
        while self.pos < self.chars.len() && self.chars[self.pos] != '\'' {
            if self.chars[self.pos] == '\\' && self.pos + 1 < self.chars.len() && self.chars[self.pos + 1] == '\'' {
                self.pos += 1;
            }
            out.push(self.chars[self.pos]);
            self.pos += 1;
        }
        self.pos += 1;
        out
    }

    fn resolve_units(&mut self) -> i32 {
        let units: Vec<&'static str> = self.unit_resolver.supported_units().to_vec();
        for (unit_id, name) in units.iter().enumerate() {
            if self.match_ahead(name, |c| !c_isalnum(c)) {
                self.pos += name.chars().count();
                return unit_id as i32;
            }
        }
        -1
    }

    fn lex_default(&mut self) -> Option<Token> {
        let mut retval = Token { tok: Tok::Ends, text: None, idx: -1 };

        if self.done() {
            return Some(retval);
        }

        while self.get_char() == ' ' {
            self.pos += 1;
        }
        let ch = self.get_char();

        if ch == '\0' {
        } else if ch.is_ascii_digit() {
            let mut current = String::new();
            let mut have_separator = false;
            let mut c = self.get_char();
            loop {
                let is_separator = c == '.' || c == ',';
                if is_separator && have_separator {
                    break;
                }
                current.push(if is_separator { '.' } else { c });
                if is_separator {
                    have_separator = true;
                }
                self.pos += 1;
                c = self.get_char();
                if !(c.is_ascii_digit() || c == '.' || c == ',') {
                    break;
                }
            }
            retval.tok = Tok::Value;
            retval.text = Some(current);
        } else if let unit @ 0.. = self.resolve_units() {
            retval.tok = Tok::Unit;
            retval.idx = unit;
        } else if ch == '\'' {
            self.lexer_state = LexerState::Str;
            self.pos += 1;
            return None;
        } else if ch.is_ascii_alphabetic() || ch == '_' {
            let name: String = self.chars[self.pos..].iter().take_while(|&&c| c_isalnum(c) || c == '_').collect();
            self.pos += name.chars().count();
            retval.tok = Tok::Identifier;
            retval.text = Some(name);
        } else if self.match_ahead("==", |c| c != '=') {
            retval.tok = Tok::Equal;
            self.pos += 2;
        } else if self.match_ahead("!=", |c| c != '=') {
            retval.tok = Tok::NotEqual;
            self.pos += 2;
        } else if self.match_ahead("<=", |c| c != '=') {
            retval.tok = Tok::LessEqual;
            self.pos += 2;
        } else if self.match_ahead(">=", |c| c != '=') {
            retval.tok = Tok::GreaterEqual;
            self.pos += 2;
        } else if self.match_ahead("&&", |c| c != '&') {
            retval.tok = Tok::BoolAnd;
            self.pos += 2;
        } else if self.match_ahead("||", |c| c != '|') {
            retval.tok = Tok::BoolOr;
            self.pos += 2;
        } else {
            match ch {
                '+' => retval.tok = Tok::Plus,
                '!' => retval.tok = Tok::BoolNot,
                '-' => retval.tok = Tok::Minus,
                '*' => retval.tok = Tok::Mult,
                '/' => retval.tok = Tok::Divide,
                '<' => retval.tok = Tok::LessThan,
                '>' => retval.tok = Tok::GreaterThan,
                '(' => retval.tok = Tok::ParenL,
                ')' => retval.tok = Tok::ParenR,
                ';' => retval.tok = Tok::Semcol,
                '.' => retval.tok = Tok::StructRef,
                ',' => retval.tok = Tok::Comma,
                _ => {
                    if self.match_ahead("${", |c| c != '{') {
                        self.report_error(CompilationStage::Parse, "Unresolved text variable reference", Some(self.source_pos + 2));
                    } else {
                        let shown = char::from_u32(ch as u32 & 0xff).unwrap_or('?');
                        self.report_error(CompilationStage::Parse, &format!("Unrecognized character '{shown}'"), None);
                    }
                }
            }
            self.pos += 1;
        }

        Some(retval)
    }

    fn get_token(&mut self) -> Token {
        loop {
            match self.lexer_state {
                LexerState::Default => {
                    if let Some(token) = self.lex_default() {
                        return token;
                    }
                }
                LexerState::Str => {
                    let text = self.get_string();
                    self.lexer_state = LexerState::Default;
                    return Token { tok: Tok::Str, text: Some(text), idx: -1 };
                }
            }
        }
    }

    pub fn called_functions(&mut self, source: &str) -> Vec<String> {
        self.new_string(source);
        let mut called = Vec::new();
        let mut previous = None;
        loop {
            let token = self.get_token();
            match token.tok {
                Tok::Ends => break,
                Tok::ParenL => called.extend(previous.take()),
                Tok::Identifier => previous = token.text,
                _ => previous = None,
            }
        }
        called
    }

    pub(super) fn new_node(&mut self, op: i32, text: Option<String>, num: f64, idx: i32) -> usize {
        self.nodes.push(TreeNode {
            text,
            num,
            idx,
            op,
            leaf: [None, None],
            uop: None,
            is_terminal: false,
            is_visited: false,
            src_pos: self.source_pos,
        });
        self.nodes.len() - 1
    }

    fn new_op(&mut self, op: i32, left: Option<usize>, right: Option<usize>) -> usize {
        let node = self.new_node(op, None, 0.0, 0);
        self.nodes[node].leaf = [left, right];
        node
    }

    fn copy_node(&mut self, source: usize) -> usize {
        let (op, text, num, idx, leaf) = {
            let n = &self.nodes[source];
            (n.op, n.text.clone(), n.num, n.idx, n.leaf)
        };
        let node = self.new_node(op, text, num, idx);
        self.nodes[node].leaf = leaf;
        node
    }

    fn new_string(&mut self, source: &str) {
        self.nodes.clear();
        self.tree = None;
        self.lexer_state = LexerState::Default;
        self.chars = source.chars().collect();
        self.pos = 0;
    }

    fn parse(&mut self, major: u8, minor: grammar::Minor) {
        let mut parser = self.parser.take().expect("the parser is not in use");
        parser.parse(self, major, minor);
        self.parser = Some(parser);
    }

    pub fn compile(&mut self, source: &str, code: &mut super::vm::Ucode<F>, preflight: &mut super::vm::Context<'_, F>) -> bool {
        self.new_string(source);
        self.tree = None;
        self.parse_finished = false;

        if source.is_empty() {
            self.parse_finished = true;
            return self.generate_ucode(code, preflight);
        }

        loop {
            self.source_pos = self.pos as i32;
            let token = self.get_token();
            let ends = token.tok == Tok::Ends;
            self.parse(grammar::major(token.tok), grammar::Minor::Token(token.clone()));

            if self.error_status.pending_error {
                return false;
            }

            if self.parse_finished || ends {
                self.parse(0, grammar::Minor::Token(token));
                break;
            }
        }

        self.generate_ucode(code, preflight)
    }
}

#[path = "grammar.rs"]
mod grammar;
