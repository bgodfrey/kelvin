use super::netinfo::{has_auto_generated_netname, rebuild_display_netnames, short_netname};

fn names(nets: &[&str]) -> Vec<String> {
    rebuild_display_netnames(&nets.iter().map(|net| net.to_string()).collect::<Vec<_>>())
}

#[test]
fn net_display_name_cases() {
    let cases: [(&str, fn()); 3] = [
        ("a_short_name_that_one_net_has_is_its_display_name", || {
            assert_eq!(names(&["", "/a/GND", "VCC", "/sheet/{slash}x"]), ["", "GND", "VCC", "/x"]);
        }),
        ("nets_that_share_a_short_name_keep_the_part_of_the_path_that_tells_them_apart", || {
            assert_eq!(names(&["", "/a/GND", "/b/GND", "VCC"]), ["", "a/GND", "b/GND", "VCC"]);
            assert_eq!(names(&["/x/a/GND", "/x/b/c/GND"]), ["a/GND", "b/c/GND"]);
        }),
        ("a_net_that_differs_at_the_root_keeps_its_full_name", || {
            assert_eq!(names(&["/GND", "GND"]), ["/GND", "GND"]);
        }),
    ];
    crate::test_ref::run_cases(&cases);
}

#[test]
fn short_and_auto_generated_names_follow_the_last_slash() {
    assert_eq!(short_netname("/a/b/Net-(R1-Pad1)"), "Net-(R1-Pad1)");
    assert!(has_auto_generated_netname("/a/Net-(R1-Pad1)") && has_auto_generated_netname("unconnected-(U1-NC)"));
    assert!(!has_auto_generated_netname("/Net-(R1)/GND"));
}
