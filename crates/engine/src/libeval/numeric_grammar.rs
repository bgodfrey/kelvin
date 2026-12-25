// Port of KiCad 10.0.8 common/libeval/grammar.lemon, with the parser tables that thirdparty/lemon/lemon.c generates from it.

use super::{NumericEvaluator, Tok};
use crate::lemon::{Grammar, Tables};

#[derive(Default)]
pub struct Minor {
    text: String,
    d_value: f64,
    valid: bool,
}

pub(super) fn major(tok: &Tok) -> u8 {
    match tok {
        Tok::Var(_) => 1,
        Tok::Assign => 2,
        Tok::Semcol => 3,
        Tok::Plus => 4,
        Tok::Minus => 5,
        Tok::Unit(_) => 6,
        Tok::Divide => 7,
        Tok::Mult => 8,
        Tok::Ends => 9,
        Tok::Value(_) => 10,
        Tok::ParenL => 11,
        Tok::ParenR => 12,
    }
}

pub(super) fn minor(tok: Tok) -> Minor {
    match tok {
        Tok::Var(text) => Minor { text, ..Minor::default() },
        Tok::Value(d_value) | Tok::Unit(d_value) => Minor { d_value, ..Minor::default() },
        _ => Minor::default(),
    }
}

fn expr(d_value: f64, valid: bool) -> Minor {
    Minor { d_value, valid, ..Minor::default() }
}

impl Grammar for NumericEvaluator {
    type Minor = Minor;

    const TABLES: Tables = Tables {
        action: &[61, 17, 63, 10, 4, 5, 11, 12, 13, 44, 30, 2, 14, 29, 9, 8, 31, 6, 7, 28, 17, 59, 17, 4, 5, 4, 5, 58, 44, 30, 2, 30, 2, 9, 8, 31, 6, 7, 31, 6, 7, 40, 9, 8, 31, 6, 7, 46, 1, 1, 10, 15, 16, 3],
        lookahead: &[0, 1, 15, 16, 4, 5, 16, 16, 16, 9, 10, 11, 16, 3, 4, 5, 6, 7, 8, 9, 1, 16, 1, 4, 5, 4, 5, 16, 9, 10, 11, 10, 11, 4, 5, 6, 7, 8, 6, 7, 8, 12, 4, 5, 6, 7, 8, 13, 14, 15, 16, 16, 16, 2, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17],
        shift_ofst: &[19, 0, 21, 21, 21, 21, 21, 21, 21, 21, 10, 29, 38, 32, 32, 32, 32, 51],
        reduce_ofst: &[34, -13, -10, -9, -8, -4, 5, 11, 35, 36],
        default: &[45, 45, 45, 45, 45, 45, 45, 45, 45, 45, 45, 45, 55, 53, 52, 57, 56, 54],
        rule_lhs: &[15, 15, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 13, 14, 14, 15],
        rule_nrhs: &[-2, -2, -1, -2, -2, -2, -1, -3, -3, -3, -3, -3, -3, -1, -1, -2, -1],
        max_shift: 17,
        min_shiftreduce: 28,
        max_shiftreduce: 44,
        accept_action: 46,
        min_reduce: 48,
    };

    fn reduce(&mut self, rule: usize, rhs: &mut [Minor]) -> Minor {
        match (rule, &*rhs) {
            (0, [value, ..]) => {
                self.set_result(if value.valid { value.d_value } else { f64::NAN });
                Minor::default()
            }
            (1, _) => {
                self.set_result(f64::NAN);
                Minor::default()
            }
            (2, [value, ..]) => expr(value.d_value, true),
            (3, [value, unit, ..]) => expr(value.d_value * unit.d_value, value.valid),
            (4, [_, value, ..]) => expr(-value.d_value, value.valid),
            (5 | 12, [_, value, ..]) => expr(value.d_value, value.valid),
            (6, [name, ..]) => expr(self.get_var(&name.text), true),
            (7, [name, _, value]) => {
                self.set_var(&name.text, value.d_value);
                expr(value.d_value, false)
            }
            (8, [left, _, right]) => expr(left.d_value + right.d_value, right.valid),
            (9, [left, _, right]) => expr(left.d_value - right.d_value, right.valid),
            (10, [left, _, right]) => expr(left.d_value * right.d_value, right.valid),
            (11, [left, _, right]) => {
                if right.d_value != 0.0 {
                    expr(left.d_value / right.d_value, right.valid)
                } else {
                    self.parse_error = true;
                    expr(0.0, right.valid)
                }
            }
            _ => Minor::default(),
        }
    }

    fn syntax_error(&mut self) {
        self.parse_error = true;
    }

    fn accept(&mut self) {
        self.parse_finished = true;
    }
}
