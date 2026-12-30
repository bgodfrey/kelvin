// Port of KiCad 10.0.8 qa/tests/common/test_expand_text_vars.cpp (suite ExpandTextVarsTests).
use kelvin_engine::font::strings::{expand_text_vars, ExpandFlags};

fn resolver(token: &mut String) -> bool {
    let value = match token.as_str() {
        "VAR" => "value",
        "X" => "5",
        "Y" => "2",
        _ => return false,
    };
    *token = value.to_string();
    true
}

fn expand(source: &str) -> String {
    expand_text_vars(source, Some(&resolver), ExpandFlags::default(), 0)
}

const ESC_DOLLAR: &str = "<<<ESC_DOLLAR:";

#[test]
fn font_expand_escape_cases() {
    let cases: [(&str, fn()); 12] = [
        ("simple_variable", || {
            assert_eq!(expand("${VAR}"), "value");
        }),
        ("multiple_variables", || {
            assert_eq!(expand("${X}+${Y}"), "5+2");
        }),
        ("escaped_variable", || {
            assert!(expand(r"\${VAR}").contains(ESC_DOLLAR));
        }),
        ("escaped_then_regular_variable", || {
            let result = expand(r"\${literal}${VAR}");
            assert!(result.contains(ESC_DOLLAR) && result.contains("value"));
        }),
        ("regular_then_escaped_variable", || {
            let result = expand(r"${VAR}\${literal}");
            assert!(result.starts_with("value") && result.contains(ESC_DOLLAR));
        }),
        ("escaped_inside_math_expression", || {
            let result = expand(r"@{\${X}+${Y}}");
            assert!(result.contains(ESC_DOLLAR) && result.contains("+2"));
            assert_eq!(result, "@{<<<ESC_DOLLAR:X}+2}");
        }),
        ("escaped_inside_variable_reference", || {
            assert!(expand(r"${prefix\${suffix}}").contains(ESC_DOLLAR));
        }),
        ("multiple_escaped_in_math_expression", || {
            let result = expand(r"@{\${A}+\${B}+${Y}}");
            assert!(result.contains("+2"), "{result}");
            assert_eq!(result.matches(ESC_DOLLAR).count(), 2);
        }),
        ("escaped_at_in_expression", || {
            let result = expand(r"${VAR}\@{literal}");
            assert!(result.starts_with("value") && result.contains("<<<ESC_AT:"));
        }),
        ("consecutive_escaped", || {
            assert_eq!(expand(r"\${A}\${B}").matches(ESC_DOLLAR).count(), 2);
        }),
        ("backslash_before_variable_is_escape", || {
            assert!(expand(r"subdir\${VAR}_file.txt").contains(ESC_DOLLAR));
        }),
        ("forward_slash_before_variable_expands", || {
            assert_eq!(expand("subdir/${VAR}_file.txt"), "subdir/value_file.txt");
        }),
    ];
    for (label, case) in cases {
        if let Err(payload) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(case)) {
            let message = payload.downcast_ref::<&str>().map(|text| (*text).to_owned()).or_else(|| payload.downcast_ref::<String>().cloned()).unwrap_or_default();
            panic!("{label}: {message}");
        }
    }
}

