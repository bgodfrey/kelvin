// Port of KiCad 10.0.8 qa/tests/common/text_eval/test_text_eval_parser_datetime.cpp (suite TextEvalParserDateTime).
use kelvin_engine::text_eval::ExpressionEvaluator;

fn check_cases(cases: &[(&str, &str, bool)]) {
    let mut evaluator = ExpressionEvaluator::new();
    for (expression, expected, should_error) in cases {
        let result = evaluator.evaluate(expression);
        if *should_error {
            assert!(evaluator.has_errors(), "expected an error for {expression}, got {result}");
        } else {
            assert!(!evaluator.has_errors(), "error in {expression}: {}", evaluator.error_summary());
            assert_eq!(result, *expected, "{expression}");
        }
    }
}

#[test]
fn date_formatting() {
    check_cases(&[
        ("@{dateformat(0)}", "1970-01-01", false),
        ("@{dateformat(0, \"ISO\")}", "1970-01-01", false),
        ("@{dateformat(0, \"iso\")}", "1970-01-01", false),
        ("@{dateformat(0, \"US\")}", "01/01/1970", false),
        ("@{dateformat(0, \"us\")}", "01/01/1970", false),
        ("@{dateformat(0, \"EU\")}", "01/01/1970", false),
        ("@{dateformat(0, \"european\")}", "01/01/1970", false),
        ("@{dateformat(0, \"long\")}", "January 1, 1970", false),
        ("@{dateformat(0, \"short\")}", "Jan 1, 1970", false),
        ("@{dateformat(365)}", "1971-01-01", false),
        ("@{dateformat(1000)}", "1972-09-27", false),
        ("@{weekdayname(0)}", "Thursday", false),
        ("@{weekdayname(1)}", "Friday", false),
        ("@{weekdayname(2)}", "Saturday", false),
        ("@{weekdayname(3)}", "Sunday", false),
        ("@{weekdayname(4)}", "Monday", false),
        ("@{weekdayname(5)}", "Tuesday", false),
        ("@{weekdayname(6)}", "Wednesday", false),
        ("@{weekdayname(7)}", "Thursday", false),
        ("@{dateformat(-1)}", "1969-12-31", false),
        ("@{weekdayname(-1)}", "Wednesday", false),
    ]);
}

#[test]
fn cjk_date_parsing() {
    check_cases(&[
        ("@{dateformat(0)}", "1970-01-01", false),
        ("@{upper(\"test\")}", "TEST", false),
        ("@{datestring(\"2024-03-15\")}", "19797", false),
        ("@{datestring(\"1970-01-01\")}", "0", false),
        ("@{datestring('2024年03月15日')}", "19797", false),
        ("@{datestring('1970年01月01日')}", "0", false),
        ("@{datestring('2024年01月01日')}", "19723", false),
        ("@{datestring('1972年02月29日')}", "789", false),
        ("@{datestring('1969年12月31日')}", "-1", false),
        ("@{datestring(\"2024년 03월 15일\")}", "19797", false),
        ("@{datestring(\"1970년 01월 01일\")}", "0", false),
        ("@{datestring(\"2024년 01월 01일\")}", "19723", false),
        ("@{datestring(\"1972년 02월 29일\")}", "789", false),
        ("@{datestring(\"1969년 12월 31일\")}", "-1", false),
        ("@{datestring(\"2024년03월15일\")}", "19797", false),
        ("@{datestring(\"1970년01월01일\")}", "0", false),
        ("@{dateformat(datestring('2024年03월15日'), 'ISO')}", "2024-03-15", false),
        ("@{dateformat(datestring('2024년 03월 15일'), 'ISO')}", "2024-03-15", false),
        ("@{dateformat(datestring('1970年01月01日'), 'US')}", "01/01/1970", false),
        ("@{dateformat(datestring('1970년 01월 01일'), 'EU')}", "01/01/1970", false),
        ("@{dateformat(datestring('2024年03월15日'), 'Chinese')}", "2024年03月15日", false),
        ("@{dateformat(datestring('2024년 03월 15일'), 'Korean')}", "2024년 03월 15일", false),
        ("@{datestring('2024年13月15日')}", "", true),
        ("@{datestring('2024년 02월 30일')}", "", true),
        ("@{datestring('2024年02月')}", "", true),
        ("@{datestring('2024년')}", "", true),
    ]);
}

#[test]
fn date_edge_cases() {
    check_cases(&[
        ("@{dateformat(365 + 365 + 59)}", "1972-02-29", false),
        ("@{dateformat(365 + 365 + 60)}", "1972-03-01", false),
        ("@{dateformat(365 - 1)}", "1970-12-31", false),
        ("@{dateformat(365)}", "1971-01-01", false),
        ("@{dateformat(30)}", "1970-01-31", false),
        ("@{dateformat(31)}", "1970-02-01", false),
        ("@{dateformat(58)}", "1970-02-28", false),
        ("@{dateformat(59)}", "1970-03-01", false),
        ("@{dateformat(36525)}", "2070-01-01", false),
        ("@{dateformat(-365)}", "1969-01-01", false),
        ("@{dateformat(-1)}", "1969-12-31", false),
        ("@{weekdayname(-1)}", "Wednesday", false),
        ("@{weekdayname(-7)}", "Thursday", false),
        ("@{weekdayname(7000)}", "Thursday", false),
    ]);
}
