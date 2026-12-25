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
    fn serialization_is_sorted_and_stable() {
        let original = tracker(&["R2", "C3", "#PWR1", "C1", "TP", "C2"]);
        assert_eq!(original.serialize(), "#PWR1,C1-3,R2,TP");
        assert_eq!(restored("TP,C1-3,#PWR1,R2").serialize(), original.serialize());
    }

    #[test]
    fn overflow_number_fails_cleanly() {
        let mut tracker = RefDesTracker::default();
        assert!(!tracker.deserialize("R99999999999999999999"));
        assert_eq!(tracker.size(), 0);
    }
}
