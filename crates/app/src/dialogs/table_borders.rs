use super::{Values, on};

pub const STYLES: [&str; 5] = ["solid", "dash", "dot", "dash_dot", "dash_dot_dot"];
pub const STYLE_LABELS: [&str; 5] = ["Solid", "Dash", "Dot", "Dash-dot", "Dash-dot-dot"];

pub fn shown(values: &Values, name: &str) -> bool {
    match name {
        "border_width" | "border_style" | "border_color" => on(values, "external_border") || on(values, "header_border"),
        "separators_width" | "separators_style" | "separators_color" => on(values, "row_lines") || on(values, "column_lines"),
        _ => true,
    }
}

pub fn border_args(values: &Values, names: &[&str]) -> Values {
    let mut args = Values::new();
    let border = on(values, "external_border") || on(values, "header_border");
    let separators = on(values, "row_lines") || on(values, "column_lines");
    for name in names {
        if let Some(value) = values.get(*name).filter(|value| value.as_str() != Some("")) {
            args.insert((*name).to_owned(), value.clone());
        }
    }
    for (name, wanted) in [("border_width", border), ("separators_width", separators)] {
        if let Some(value) = values.get(name).filter(|_| wanted) {
            args.insert(name.to_owned(), value.clone());
        }
    }
    args
}
