// Port of KiCad 10.0.8 qa/tests/common/io/cadstar/test_cadstar_parts_parser.cpp.

use super::archive_parts::{CadstarPinPosition, CadstarPinType};
use super::parts_lib_model::{CadstarPartPin, CadstarPartSymbolEntry};
use super::parts_lib_parser::read_content;

fn pin(identifier: i64, position: CadstarPinPosition, pin_type: CadstarPinType, loading: Option<i64>) -> CadstarPartPin {
    CadstarPartPin { identifier, position, pin_type, loading }
}

#[test]
fn read_content_test() {
    let test = "# Format 32\r\n\
        \r\n\
        \r\n\
        +N0 'root' &\r\n\
        'part1' &\r\n\
        'part2'\r\n\
        +N1 N0 'subnode1' &\r\n\
        'part3' &\r\n\
        'part4'\r\n\
        \r\n \r\n\
        \r\n\
        .<Part name> (<Part number>):<Part version>;<Description>\r\n\
        <PCB Component Refname> (<PCB Alternate Refname>)\r\n\
        *VALUE <Value>\r\n\
        *PNM 1=A1 2=A2 3=B1 4=B2 5=C1 6=C2\r\n\
        *PLB 1=\"VCC\" 2=\"GND\" 3=\"'EN\" 4=\"OUT\" 5=\"OUT\" 6=\"IN\"\r\n\
        *EQU 4=5, 6=7=8, 9=10=11\r\n\
        *SYM Group1\r\n\
        *INT 4  5\r\n\
        *INT 6 7\r\n\
        *SYM Group2\r\n\
        *EXT 1 2\r\n\
        *EXT 4 7\r\n\
        *DFN <Definition name>\r\n\
        *NGS\r\n\
        *NPV\r\n\
        *STM <Component name stem>\r\n\
        *MXP 32\r\n\
        *SPI (<Part name>) <Model> <Value>\r\n\
        *PAC (<Part name>) <Acceptance Text>\r\n\
        *userAttribute userAttributeVal\r\n\
        *\"User spaced name\" userSpacedAttributeVal\r\n\
        $<SCM Attribute name1>(<Attribute value for name1>)\r\n\
        $!<SCM Attribute name2>(\"<Attribute value for name2>\")\r\n\
        %<PCB Attribute name1>(\"<Attribute value1>\")\r\n\
        %!\"<PCB Attribute name2>\"(<Attribute value2>)\r\n\
        ~<Parts Attribute name1>(<Attribute value1>)\r\n\
        ~!<Parts Attribute name2>(<Attribute value2>)\r\n\
        @<SCM/PCB Attribute name1>(<Attribute value1>)\r\n\
        @!<SCM/PCB Attribute name2>(<Attribute value2>)\r\n\
        <SCM Symbol Refname1> (<SCM Alternate Refname>)\r\n\
        1.0!TD:2000 2.1!TI 3.2!T\r\n\
        <SCM Symbol Refname2>\r\n\
        4.2!U:1000 5.1!I 6.3!Q\r\n\
        /GND 7.0!G:2000\r\n\
        /VCC 8.0!P:2000 9.1 10.0\r\n";

    let (result, error) = read_content(test.as_bytes());
    assert_eq!(error, None);
    assert_eq!(result.format_number, Some(32));
    assert_eq!(result.hierarchy_nodes.len(), 2);
    assert_eq!(result.part_entries.len(), 1);
    let part = &result.part_entries[0];
    assert_eq!(part.name, "<Part name>");
    assert_eq!(part.number.as_deref(), Some("<Part number>"));
    assert_eq!(part.version.as_deref(), Some("<Part version>"));
    assert_eq!(part.description.as_deref(), Some("<Description>"));
    assert_eq!(part.pcb_component, "<PCB Component Refname>");
    assert_eq!(part.pcb_alternate.as_deref(), Some("<PCB Alternate Refname>"));
    assert_eq!(part.value.as_deref(), Some("<Value>"));

    let names: Vec<(i64, &str)> = part.pin_names_map.iter().map(|(k, v)| (*k, v.as_str())).collect();
    assert_eq!(names, [(1, "A1"), (2, "A2"), (3, "B1"), (4, "B2"), (5, "C1"), (6, "C2")]);
    let labels: Vec<(i64, &str)> = part.pin_labels_map.iter().map(|(k, v)| (*k, v.as_str())).collect();
    assert_eq!(labels, [(1, "VCC"), (2, "GND"), (3, "'EN"), (4, "OUT"), (5, "OUT"), (6, "IN")]);
    assert_eq!(part.pin_equivalences, vec![vec![4, 5], vec![6, 7, 8], vec![9, 10, 11]]);

    assert_eq!(part.internal_swap_group.len(), 1);
    assert_eq!(part.internal_swap_group[0].name.as_deref(), Some("Group1"));
    assert_eq!(part.internal_swap_group[0].gates, vec![vec![4, 5], vec![6, 7]]);
    assert_eq!(part.external_swap_group.len(), 1);
    assert_eq!(part.external_swap_group[0].name.as_deref(), Some("Group2"));
    assert_eq!(part.external_swap_group[0].gates, vec![vec![1, 2], vec![4, 7]]);

    assert_eq!(part.part_definition_name.as_deref(), Some("<Definition name>"));
    assert!(!part.gate_swapping_allowed);
    assert!(!part.pins_visible);
    assert_eq!(part.component_stem, "<Component name stem>");
    assert_eq!(part.max_pin_count, Some(32));
    assert_eq!(part.spice_part_name.as_deref(), Some("<Part name>"));
    assert_eq!(part.spice_model.as_deref(), Some("<Model> <Value>"));
    assert_eq!(part.acceptance_part_name.as_deref(), Some("<Part name>"));
    assert_eq!(part.acceptance_text.as_deref(), Some("<Acceptance Text>"));

    assert_eq!(part.user_attributes.len(), 2);
    assert_eq!(part.user_attributes["userAttribute"], "userAttributeVal");
    assert_eq!(part.user_attributes["User spaced name"], "userSpacedAttributeVal");

    let check = |attributes: &std::collections::BTreeMap<String, super::parts_lib_model::CadstarAttributeValue>,
                 expected: [(&str, bool, &str); 2]| {
        assert_eq!(attributes.len(), 2);
        for (name, read_only, value) in expected {
            assert_eq!(attributes[name].read_only, read_only, "{name}");
            assert_eq!(attributes[name].value, value, "{name}");
        }
    };
    check(
        &part.sch_attributes,
        [
            ("<SCM Attribute name1>", false, "<Attribute value for name1>"),
            ("<SCM Attribute name2>", true, "<Attribute value for name2>"),
        ],
    );
    check(
        &part.pcb_attributes,
        [("<PCB Attribute name1>", false, "<Attribute value1>"), ("<PCB Attribute name2>", true, "<Attribute value2>")],
    );
    check(
        &part.part_attributes,
        [("<Parts Attribute name1>", false, "<Attribute value1>"), ("<Parts Attribute name2>", true, "<Attribute value2>")],
    );
    check(
        &part.sch_and_pcb_attributes,
        [
            ("<SCM/PCB Attribute name1>", false, "<Attribute value1>"),
            ("<SCM/PCB Attribute name2>", true, "<Attribute value2>"),
        ],
    );

    use CadstarPinPosition::*;
    use CadstarPinType::*;
    let expected_symbols = vec![
        CadstarPartSymbolEntry {
            symbol_name: "<SCM Symbol Refname1>".to_string(),
            symbol_alternate_name: Some("<SCM Alternate Refname>".to_string()),
            pins: vec![
                pin(1, TopRight, TristateDriver, Some(2000)),
                pin(2, TopLeft, TristateInput, None),
                pin(3, BottomLeft, TristateBidir, None),
            ],
        },
        CadstarPartSymbolEntry {
            symbol_name: "<SCM Symbol Refname2>".to_string(),
            symbol_alternate_name: None,
            pins: vec![pin(4, BottomLeft, Uncommitted, Some(1000)), pin(5, TopLeft, PinInput, None), pin(6, BottomRight, OutputNotNormOr, None)],
        },
    ];
    assert_eq!(part.symbols, expected_symbols);

    let hidden: Vec<(&str, &Vec<CadstarPartPin>)> = part.hidden_pins.iter().map(|(k, v)| (k.as_str(), v)).collect();
    assert_eq!(
        hidden,
        [
            ("GND", &vec![pin(7, TopRight, Ground, Some(2000))]),
            (
                "VCC",
                &vec![pin(8, TopRight, Power, Some(2000)), pin(9, TopLeft, Uncommitted, None), pin(10, TopRight, Uncommitted, None)]
            ),
        ]
    );
}
