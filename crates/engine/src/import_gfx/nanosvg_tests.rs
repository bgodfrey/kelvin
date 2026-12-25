use super::nanosvg::{Bounds, Paint, parse};

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

#[test]
fn a_group_transform_and_a_class_style_apply() {
    let svg = br##"<svg width="100" height="100"><style>.a { fill: #00ff00; }</style><g transform="translate(10 20) scale(2)"><circle class="a" cx="5" cy="5" r="5"/></g></svg>"##;
    let image = parse(svg, "px", 96.0);
    let shape = &image.shapes[0];
    assert_eq!(shape.fill, Paint::Color(0xff00_ff00));
    let Bounds { min, max } = shape.bounds;
    assert!(near(min.x, 10.0) && near(min.y, 20.0) && near(max.x, 30.0) && near(max.y, 40.0), "{min:?} {max:?}");
}
