// Port of KiCad 10.0.8 qa/tests/eeschema/test_annotation_refdes_tracker_units.cpp, test_annotation_units_conflicts.cpp, test_annotation_units_integration.cpp and test_issue24314_power_flag_designators.cpp.

use super::*;
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::sch::annotate::LibPart;
use crate::sch::common::KiidPath;

fn part(prefix: &str, value: &str, lib_name: &str, unit: i32) -> Reference {
    Reference {
        screen: 0,
        symbol: Kiid::default(),
        sheet_path: KiidPath::default(),
        reference: prefix.to_string(),
        position: V2::default(),
        unit,
        value: value.to_string(),
        is_new: false,
        sheet_num: 0,
        num_ref: -1,
        num_ref_str: String::new(),
        flag: false,
        lib: Some(LibPart { item_name: lib_name.to_string(), unit_count: 0, is_power: false, unit_display_names: BTreeMap::new() }),
    }
}

fn reference(prefix: &str, value: &str, unit: i32) -> Reference {
    part(prefix, value, "", unit)
}

fn no_reuse(preloads: &[&str]) -> RefDesTracker {
    let mut tracker = RefDesTracker::default();
    for name in preloads {
        tracker.insert(name);
    }
    tracker.reuse_ref_des = false;
    tracker
}

fn next(tracker: &mut RefDesTracker, target: &Reference, used: &BTreeMap<i32, Vec<Reference>>, units: &[i32], min: i32) -> i32 {
    let list: Vec<Reference> = used.values().flatten().cloned().collect();
    let mut at = 0;
    let by_number = used
        .iter()
        .map(|(&number, references)| {
            let users = (at..at + references.len()).collect();
            at += references.len();
            (number, users)
        })
        .collect();
    tracker.next_ref_des_for_units(target, &by_number, &list, units, min)
}

fn unused() -> BTreeMap<i32, Vec<Reference>> {
    BTreeMap::new()
}

fn used(prefix: &str, entries: &[(i32, &[(&str, i32)])]) -> BTreeMap<i32, Vec<Reference>> {
    entries.iter().map(|(number, users)| (*number, users.iter().map(|(value, unit)| reference(prefix, value, *unit)).collect())).collect()
}

mod refdes_tracker_units {
    use super::*;

    struct Case {
        name: &'static str,
        prefix: &'static str,
        value: &'static str,
        used: &'static [(i32, &'static [(&'static str, i32)])],
        required: &'static [i32],
        min: i32,
        expected: i32,
        preloads: &'static [&'static str],
    }

    const CASES: &[Case] = &[
        Case { name: "Case 1: Completely unused reference - empty units", prefix: "U", value: "LM358", used: &[], required: &[], min: 1, expected: 1, preloads: &[] },
        Case { name: "Case 2: Completely unused reference - with units", prefix: "U", value: "LM358", used: &[], required: &[1, 2], min: 1, expected: 1, preloads: &[] },
        Case { name: "Case 3: Skip currently in use reference", prefix: "U", value: "LM358", used: &[(1, &[("LM358", 1)])], required: &[1, 2], min: 1, expected: 2, preloads: &[] },
        Case {
            name: "Case 4: Units available in currently used reference",
            prefix: "U",
            value: "LM358",
            used: &[(1, &[("LM358", 3), ("LM358", 4)])],
            required: &[1, 2],
            min: 1,
            expected: 1,
            preloads: &[],
        },
        Case { name: "Case 5: Different value conflict", prefix: "U", value: "LM358", used: &[(1, &[("LM741", 1)])], required: &[1], min: 1, expected: 2, preloads: &[] },
        Case { name: "Case 6: Previously used reference in tracker", prefix: "U", value: "LM358", used: &[], required: &[1], min: 1, expected: 2, preloads: &["U1"] },
        Case { name: "Case 7: Min value higher than available", prefix: "U", value: "LM358", used: &[(5, &[("LM358", 1)])], required: &[2], min: 10, expected: 10, preloads: &[] },
        Case { name: "Case 8: Negative units filtered out", prefix: "U", value: "LM358", used: &[], required: &[-1, 1, -5, 2], min: 1, expected: 1, preloads: &[] },
        Case {
            name: "Case 9: Complex scenario with gaps",
            prefix: "IC",
            value: "74HC00",
            used: &[(2, &[("74HC00", 1)]), (4, &[("74HC00", 2)])],
            required: &[1, 3],
            min: 1,
            expected: 3,
            preloads: &["IC1"],
        },
    ];

    #[test]
    fn get_next_ref_des_for_units_basic_cases() {
        for case in CASES {
            let mut tracker = no_reuse(case.preloads);
            let target = reference(case.prefix, case.value, 1);
            let used = used(case.prefix, case.used);
            let result = next(&mut tracker, &target, &used, case.required, case.min);
            assert_eq!(result, case.expected, "{}", case.name);
            if !used.contains_key(&result) && !case.required.is_empty() {
                assert!(tracker.contains(&format!("{}{result}", case.prefix)), "{}", case.name);
            }
        }
    }

    #[test]
    fn next_refdes_sequence_cases() {
        let cases: [(&str, fn()); 6] = [
            ("get_next_ref_des_for_units_edge_cases", || {
                let mut tracker = no_reuse(&[]);
                let target = reference("R", "1k", 1);
                assert_eq!(next(&mut tracker, &target, &unused(), &[], 1), 1);
                assert!(tracker.contains("R1"));
                tracker.insert("R3");
                assert_eq!(next(&mut tracker, &target, &unused(), &[], 1), 2);
                let capacitor = reference("C", "100nF", 1);
                assert_eq!(next(&mut tracker, &capacitor, &unused(), &[-1, 1, -5, 2], 1), 1);
            }),
            ("get_next_ref_des_for_units_usage_pattern", || {
                let mut tracker = no_reuse(&[]);
                let target = reference("U", "LM358", 1);
                let mut used = used("U", &[(1, &[("LM358", 1), ("LM358", 2)]), (3, &[("LM358", 1)])]);
                assert_eq!(next(&mut tracker, &target, &used, &[1, 2], 1), 2);
                assert!(tracker.contains("U2"));
                used.insert(3, vec![reference("U", "LM358", 1)]);
                assert_eq!(next(&mut tracker, &target, &used, &[3, 4], 1), 1);
                let different_value = reference("U", "LM741", 1);
                used.insert(4, vec![reference("U", "LM358", 1)]);
                assert_eq!(next(&mut tracker, &different_value, &used, &[1], 4), 5);
            }),
            ("get_next_ref_des_for_units_integration", || {
                let mut tracker = no_reuse(&["U1", "U5"]);
                let target = reference("U", "LM358", 1);
                assert_eq!(next(&mut tracker, &target, &unused(), &[], 1), 2);
                assert_eq!(next(&mut tracker, &target, &unused(), &[], 10), 10);
                assert!(tracker.contains("U2") && tracker.contains("U10"));
                let ic = reference("IC", "74HC00", 1);
                assert_eq!(next(&mut tracker, &ic, &unused(), &[], 1), 1);
                assert!(tracker.contains("IC1"));
            }),
            ("ref_des_tracker_state_consistency", || {
                let mut tracker = no_reuse(&[]);
                assert!(tracker.insert("R1") && tracker.insert("R3") && tracker.insert("R5"));
                assert!(tracker.contains("R1") && tracker.contains("R3") && tracker.contains("R5"));
                assert!(!tracker.contains("R2") && !tracker.contains("R4"));
                let target = reference("R", "1k", 1);
                for expected in [2, 4, 6] {
                    assert_eq!(next(&mut tracker, &target, &unused(), &[], 1), expected);
                    assert!(tracker.contains(&format!("R{expected}")));
                }
                assert_eq!(tracker.size(), 6);
            }),
            ("cache_consistency_after_inserts", || {
                let mut tracker = no_reuse(&["C1", "C5", "C10"]);
                let target = reference("C", "100nF", 1);
                assert_eq!(next(&mut tracker, &target, &unused(), &[], 1), 2);
                tracker.insert("C3");
                assert_eq!(next(&mut tracker, &target, &unused(), &[], 1), 4);
                assert_eq!(next(&mut tracker, &target, &unused(), &[], 7), 7);
                for name in ["C1", "C2", "C3", "C4", "C5", "C7", "C10"] {
                    assert!(tracker.contains(name), "{name}");
                }
                assert!(!tracker.contains("C6"));
            }),
            ("ref_des_tracker_integration", || {
                let mut tracker = no_reuse(&["U1", "U3", "R1", "R2", "R5"]);
                let u = reference("U", "LM358", 1);
                assert_eq!(next(&mut tracker, &u, &unused(), &[], 1), 2);
                let r = reference("R", "1k", 1);
                assert_eq!(next(&mut tracker, &r, &unused(), &[], 1), 3);
                let ic = reference("IC", "74HC00", 1);
                assert_eq!(next(&mut tracker, &ic, &unused(), &[], 1), 1);
                assert_eq!(next(&mut tracker, &u, &unused(), &[], 5), 5);
                for name in ["U2", "R3", "IC1", "U5"] {
                    assert!(tracker.contains(name), "{name}");
                }
            }),
        ];
        crate::test_ref::run_cases(&cases);
    }

    #[test]
    fn refdes_serialize_restore_cases() {
        let cases: [(&str, fn()); 3] = [
            ("get_next_ref_des_for_units_integration", || {
                let mut tracker = RefDesTracker::default();
                tracker.insert("U1");
                tracker.insert("U3");
                assert!(tracker.contains("U1") && tracker.contains("U3") && !tracker.contains("U2"));
                let target = reference("U", "LM358", 1);
                tracker.reuse_ref_des = false;
                assert_eq!(next(&mut tracker, &target, &unused(), &[1, 2], 1), 2);
                assert!(tracker.contains("U2"));
                assert_eq!(next(&mut tracker, &target, &unused(), &[1, 2], 5), 5);
                assert!(tracker.contains("U5"));
                let mut restored = RefDesTracker::default();
                assert!(restored.deserialize(&tracker.serialize()));
                for name in ["U1", "U2", "U3", "U5"] {
                    assert!(restored.contains(name), "{name}");
                }
                restored.reuse_ref_des = false;
                assert_eq!(next(&mut restored, &target, &unused(), &[1, 2], 1), 4);
            }),
            ("serialization_with_tracked_references", || {
                let mut tracker = no_reuse(&["R1", "R3"]);
                let target = reference("R", "1k", 1);
                assert_eq!(next(&mut tracker, &target, &unused(), &[1], 1), 2);
                let capacitor = reference("C", "100nF", 1);
                assert_eq!(next(&mut tracker, &capacitor, &unused(), &[1], 5), 5);
                let serialized = tracker.serialize();
                assert!(!serialized.is_empty());
                let mut restored = RefDesTracker::default();
                assert!(restored.deserialize(&serialized));
                for name in ["R1", "R2", "R3", "C5"] {
                    assert!(restored.contains(name), "{name}");
                }
                restored.reuse_ref_des = false;
                assert_eq!(next(&mut restored, &target, &unused(), &[1], 1), 4);
                let conflict = used("R", &[(4, &[("2k", 1)])]);
                assert_eq!(next(&mut restored, &target, &conflict, &[1], 1), 5);
            }),
            ("serialization_with_complex_refs", || {
                let mut tracker = no_reuse(&["U1", "U3"]);
                let u = reference("U", "LM358", 1);
                assert_eq!(next(&mut tracker, &u, &unused(), &[], 1), 2);
                tracker.insert("IC1");
                tracker.insert("IC5");
                let ic = reference("IC", "74HC00", 1);
                assert_eq!(next(&mut tracker, &ic, &unused(), &[], 3), 3);
                let mut restored = RefDesTracker::default();
                assert!(restored.deserialize(&tracker.serialize()));
                for name in ["U1", "U2", "U3", "IC1", "IC3", "IC5"] {
                    assert!(restored.contains(name), "{name}");
                }
                restored.reuse_ref_des = false;
                assert_eq!(next(&mut restored, &u, &unused(), &[], 1), 4);
                assert_eq!(next(&mut restored, &ic, &unused(), &[], 1), 2);
            }),
        ];
        crate::test_ref::run_cases(&cases);
    }

}

mod units_conflicts {
    use super::*;

    struct Case {
        name: &'static str,
        prefix: &'static str,
        value: &'static str,
        lib_name: &'static str,
        existing_units: &'static [i32],
        existing_value: &'static str,
        existing_lib_name: &'static str,
        requested_units: &'static [i32],
        expected_available: bool,
    }

    const CASES: &[Case] = &[
        Case {
            name: "Units available - no conflicts",
            prefix: "U",
            value: "LM358",
            lib_name: "OpAmp_Dual",
            existing_units: &[3, 4],
            existing_value: "LM358",
            existing_lib_name: "OpAmp_Dual",
            requested_units: &[1, 2],
            expected_available: true,
        },
        Case {
            name: "Units conflict - same unit requested",
            prefix: "U",
            value: "LM358",
            lib_name: "OpAmp_Dual",
            existing_units: &[1, 2],
            existing_value: "LM358",
            existing_lib_name: "OpAmp_Dual",
            requested_units: &[2, 3],
            expected_available: false,
        },
        Case {
            name: "Value mismatch - can't share reference",
            prefix: "R",
            value: "1k",
            lib_name: "Resistor",
            existing_units: &[1],
            existing_value: "2k",
            existing_lib_name: "Resistor",
            requested_units: &[2],
            expected_available: false,
        },
        Case {
            name: "Library mismatch - can't share reference",
            prefix: "U",
            value: "LM358",
            lib_name: "OpAmp_Dual",
            existing_units: &[1],
            existing_value: "LM358",
            existing_lib_name: "OpAmp_Single",
            requested_units: &[2],
            expected_available: false,
        },
        Case {
            name: "Empty existing units - should be available",
            prefix: "IC",
            value: "74HC00",
            lib_name: "Logic_Gate",
            existing_units: &[],
            existing_value: "74HC00",
            existing_lib_name: "Logic_Gate",
            requested_units: &[1, 2, 3, 4],
            expected_available: true,
        },
        Case {
            name: "Negative units filtered out",
            prefix: "U",
            value: "LM324",
            lib_name: "OpAmp_Quad",
            existing_units: &[2],
            existing_value: "LM324",
            existing_lib_name: "OpAmp_Quad",
            requested_units: &[-1, 1, -5, 3],
            expected_available: true,
        },
        Case {
            name: "All units conflict",
            prefix: "U",
            value: "LM324",
            lib_name: "OpAmp_Quad",
            existing_units: &[1, 2, 3, 4],
            existing_value: "LM324",
            existing_lib_name: "OpAmp_Quad",
            requested_units: &[1, 2, 3, 4],
            expected_available: false,
        },
        Case {
            name: "Partial conflict with mixed values",
            prefix: "R",
            value: "1k",
            lib_name: "Resistor",
            existing_units: &[1],
            existing_value: "1k",
            existing_lib_name: "Resistor",
            requested_units: &[1, 2],
            expected_available: false,
        },
        Case {
            name: "Complex multi-unit scenario",
            prefix: "U",
            value: "LM339",
            lib_name: "Comparator_Quad",
            existing_units: &[1, 3],
            existing_value: "LM339",
            existing_lib_name: "Comparator_Quad",
            requested_units: &[2, 4],
            expected_available: true,
        },
    ];

    #[test]
    fn validate_unit_conflict_detection() {
        for case in CASES {
            let target = part(case.prefix, case.value, case.lib_name, 1);
            let existing: Vec<Reference> = case.existing_units.iter().map(|&unit| part(case.prefix, case.existing_value, case.existing_lib_name, unit)).collect();
            let used = BTreeMap::from([(1, existing)]);
            let mut tracker = RefDesTracker::default();
            let available = next(&mut tracker, &target, &used, case.requested_units, 1) == 1;
            assert_eq!(available, case.expected_available, "{}", case.name);
        }
    }

}

mod issue24314_power_flag_designators {
    use super::*;

    fn tracker(names: &[&str]) -> RefDesTracker {
        let mut tracker = RefDesTracker::default();
        for name in names {
            tracker.insert(name);
        }
        tracker
    }

    fn restored(serialized: &str) -> RefDesTracker {
        let mut tracker = RefDesTracker::default();
        assert!(tracker.deserialize(serialized), "{serialized}");
        tracker
    }

    #[test]
    fn serialize_round_trip_includes_power_flags() {
        let original = tracker(&["C254", "C257", "C258", "#PWR304"]);
        let serialized = original.serialize();
        assert!(serialized.contains("C254") && serialized.contains("#PWR304"));
        let second = restored(&serialized);
        let third = restored(&second.serialize());
        assert_eq!(third.serialize(), serialized);
        assert_eq!(third.size(), original.size());
        for name in ["C254", "C257", "C258", "#PWR304"] {
            assert!(second.contains(name) && third.contains(name), "{name}");
        }
    }

    #[test]
    fn serialization_is_sorted_and_stable() {
        let original = tracker(&["R2", "C3", "#PWR1", "C1", "TP", "C2"]);
        assert_eq!(original.serialize(), "#PWR1,C1-3,R2,TP");
        assert_eq!(restored("TP,C1-3,#PWR1,R2").serialize(), original.serialize());
    }

    #[test]
    fn deserialize_legacy_prefix_only_power_flag() {
        let tracker = restored("C254,C257-258,#PWR304");
        for name in ["C254", "C257", "C258", "#PWR304"] {
            assert!(tracker.contains(name), "{name}");
        }
    }

    #[test]
    fn refdes_roundtrip_name_cases() {
        let cases: [(&str, fn()); 2] = [
            ("prefix_containing_digit_round_trips", || {
                let mut original = RefDesTracker::default();
                assert!(original.insert("U1U2") && original.insert("U1U3"));
                let serialized = original.serialize();
                assert!(!serialized.is_empty());
                let second = restored(&serialized);
                assert!(second.contains("U1U2") && second.contains("U1U3"));
            }),
            ("pure_numeric_ref_des_round_trips", || {
                let mut original = RefDesTracker::default();
                assert!(original.insert("304"));
                assert!(original.contains("304"));
                let serialized = original.serialize();
                assert!(!serialized.is_empty());
                assert!(restored(&serialized).contains("304"));
            }),
        ];
        crate::test_ref::run_cases(&cases);
    }

    #[test]
    fn overflow_number_fails_cleanly() {
        let mut tracker = RefDesTracker::default();
        assert!(!tracker.deserialize("R99999999999999999999"));
        assert_eq!(tracker.size(), 0);
    }
}
