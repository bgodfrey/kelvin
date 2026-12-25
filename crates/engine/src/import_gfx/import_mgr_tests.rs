use super::import_mgr::{GfxFileT, get_plugin, get_plugin_by_ext};

const TYPE_TO_EXTS: [(GfxFileT, &[&str], &str); 2] = [(GfxFileT::Dxf, &["dxf"], "AutoCAD DXF"), (GfxFileT::Svg, &["svg"], "Scalable Vector Graphics")];

#[test]
fn gfx_plugin_lookup() {
    let cases: &[(&str, fn())] = &[
        ("a_plugin_is_found_by_type_and_handles_the_expected_extensions", || {
    for (file_type, extensions, _) in TYPE_TO_EXTS {
        let plugin = get_plugin(file_type);
        for extension in extensions {
            assert!(plugin.file_extensions.iter().any(|handled| handled.eq_ignore_ascii_case(extension)), "plugin '{}' handles extension: {extension}", plugin.name);
        }
    }
}),
        ("a_plugin_is_found_by_extension_and_has_the_expected_name", || {
    for (_, extensions, name) in TYPE_TO_EXTS {
        for extension in extensions {
            let plugin = get_plugin_by_ext(extension).expect("a plugin handles the extension");
            assert_eq!(plugin.name, name);
        }
    }
}),
        ("the_extension_match_ignores_case_and_refuses_other_extensions", || {
    assert_eq!(get_plugin_by_ext("SVG").map(|plugin| plugin.file_type), Some(GfxFileT::Svg));
    assert_eq!(get_plugin_by_ext("DxF").map(|plugin| plugin.file_type), Some(GfxFileT::Dxf));
    assert!(get_plugin_by_ext("svgz").is_none() && get_plugin_by_ext("").is_none());
}),
    ];
    crate::test_ref::run_cases(cases);
}

