use std::cmp::Ordering;

use crate::jobs::bom_strings::value_string_compare;
use crate::pcb::footprint_editor::trailing_int;
use crate::pcb::sort::str_num_cmp as str_num_cmp_board;
use crate::pcb::units::format_double2str;
use crate::sch::lib_symbol::{str_num_cmp, str_num_cmp_ignore_case};

fn sign(ordering: Ordering) -> i32 {
    ordering as i32
}

#[test]
fn the_trailing_integer_is_the_run_of_digits_at_the_end() {
    for (text, number) in [("", 0), ("foo", 0), ("0", 0), ("42", 42), ("1001", 1001), ("Foo42", 42), ("12Foo42", 42), ("12Foo4.2", 2)] {
        assert_eq!(trailing_int(text), number, "{text:?}");
    }
}

#[test]
fn the_natural_order_puts_numbers_by_value_and_letters_by_case() {
    let cases = [
        ("a", "b", -1, -1),
        ("b", "a", 1, 1),
        ("a", "a", 0, 0),
        ("a", "A", 1, 0),
        ("A", "a", -1, 0),
        ("a", "", 1, 1),
        ("", "a", -1, -1),
        ("1", "", 1, 1),
        ("", "1", -1, -1),
        ("10", "2", 1, 1),
        ("2", "10", -1, -1),
        ("2", "2", 0, 0),
        ("10", "10", 0, 0),
        ("01", "1", 0, 0),
        ("01a", "1a", 0, 0),
        ("01a", "1b", -1, -1),
        ("01b", "1a", 1, 1),
        ("10 ten", "2 two", 1, 1),
        ("SYM1", "sym2", -1, -1),
        ("sym2", "SYM1", 1, 1),
        ("a10b20c30", "a10b20c31", -1, -1),
        ("a10b20c31", "a10b20c30", 1, 1),
        ("10UF", "10UF", 0, 0),
        ("10uF", "10uF", 0, 0),
        ("u10", "u10", 0, 0),
        ("U10", "U10", 0, 0),
        ("u10", "U10", 1, 0),
        ("U10", "u10", -1, 0),
        ("U10.1", "U10.10", -1, -1),
        ("U10-1", "U10-10", -1, -1),
        ("U10,1", "U10,10", -1, -1),
        ("U10.A", "U10.a", -1, 0),
        ("U10-A", "U10-a", -1, 0),
        ("U10,A", "U10,a", -1, 0),
    ];
    for (first, second, sensitive, insensitive) in cases {
        assert_eq!(sign(str_num_cmp(first, second)), sensitive, "{first} and {second}");
        assert_eq!(sign(str_num_cmp_ignore_case(first, second)), insensitive, "{first} and {second}, ignoring case");
        assert_eq!(str_num_cmp_board(first, second).signum(), sensitive, "{first} and {second}, board");
    }
}

#[test]
fn values_compare_by_their_numeric_value_with_the_unit_letter_as_decimal_point() {
    for (first, second, result) in [
        ("100", "10", 1),
        ("10K", "1K", 1),
        ("10K", "1K5", 1),
        ("10K", "10,000", 0),
        ("1K5", "1.5K", 0),
        ("1K5", "1,5K", 0),
        ("K5", "1K", -1),
        ("1K5", "K55", 1),
        ("1R5", "1.5", 0),
        ("1u5F", "1.5uF", 0),
        ("1\u{b5}5", "1u5", 0),
    ] {
        assert_eq!(value_string_compare(first, second), result, "{first} and {second}");
    }
}

#[test]
fn doubles_print_without_trailing_zeros_and_without_an_exponent() {
    for (value, text) in [(0.0, "0"), (1.0, "1"), (1.05, "1.05"), (0.00001523, "0.00001523"), (0.00000000000000001523, "0"), (623523.0, "623523")] {
        assert_eq!(format_double2str(value), text);
    }
}
