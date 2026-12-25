// Port of KiCad 10.0.8 qa/tests/eeschema/test_issue24044_expression_net_names.cpp (Issue24044ExpressionNetNames),
// test_issue25508_intersheet_refs_recursion.cpp, test_issue24360_root_sheetname.cpp and
// test_variant_field_text_vars.cpp, and cases for the net tokens of SCH_LABEL_BASE::ResolveTextVar
// (eeschema/sch_label.cpp), which no corpus label uses.

use std::collections::BTreeSet;
use std::path::PathBuf;

use crate::jobs::other::{ExportSchPlot, SchPlotFormat};
use crate::sch::label::LabelKind;
use crate::sch::screen::SchItem;

use super::job::{open_session, SchPlotSession};
use super::label::{label_shown_text, sheet_pin_shown_text};
use super::resolve::FieldOwner;

pub(super) fn session(file: &str) -> SchPlotSession {
    let reference = std::env::var("KELVIN_REF").expect("KELVIN_REF names the reference directory");
    let mut job = ExportSchPlot::new(SchPlotFormat::Svg);
    job.plot.filename = PathBuf::from(reference).join("kicad/qa/data/eeschema").join(file).to_string_lossy().into_owned();
    open_session(&job).unwrap_or_else(|error| panic!("{file}: {error:?}"))
}

#[test]
fn issue24044_expression_net_names() {
    let session = session("issue24044/issue24044.kicad_sch");
    let hierarchy = &session.schematic.hierarchy;
    let children: Vec<usize> = (0..hierarchy.len()).filter(|&index| hierarchy[index].path.0.len() == 2).collect();
    assert_eq!(children.len(), 2);
    let mut all_pins = BTreeSet::new();
    for &child in &children {
        let child_ctx = session.context(child);
        let labels: BTreeSet<String> = child_ctx
            .screen()
            .items
            .iter()
            .filter_map(|item| match item {
                SchItem::Label(label) if label.kind == LabelKind::Hierarchical => Some(label_shown_text(label, &child_ctx)),
                _ => None,
            })
            .collect();
        let path = &hierarchy[child].path.0;
        let parent = hierarchy.iter().position(|entry| entry.path.0 == path[..1]).expect("the child has a parent path");
        let parent_ctx = session.context(parent);
        let sheet = parent_ctx
            .screen()
            .sheets()
            .find(|sheet| sheet.uuid == path[1])
            .expect("the parent screen holds the child sheet");
        let page: i64 = hierarchy[child].page_number.parse().expect("a numeric page number");
        let expected: BTreeSet<String> = [0, 1].iter().map(|n| format!("Ch{}", (page - 2) * 2 + n)).collect();
        let pins: BTreeSet<String> = sheet.pins.iter().map(|pin| sheet_pin_shown_text(pin, sheet.uuid, &parent_ctx)).collect();
        for pin in &pins {
            assert!(!pin.contains("@{") && !pin.contains("${"), "sheet pin '{pin}' did not resolve");
            assert!(labels.contains(pin), "sheet pin '{pin}' has no hierarchical label in {labels:?}");
        }
        assert_eq!(pins, expected);
        all_pins.extend(pins);
    }
    assert_eq!(all_pins.len(), 4);
}

#[test]
fn issue25508_intersheet_refs_recursion() {
    let mut session = session("issue25508/issue25508.kicad_sch");
    session.page_refs.clear();
    let first = (0..session.schematic.hierarchy.len())
        .min_by_key(|&index| session.schematic.hierarchy[index].virtual_page_number)
        .expect("the schematic has a sheet");
    let ctx = session.context(first);
    let label = ctx
        .screen()
        .items
        .iter()
        .filter_map(|item| match item {
            SchItem::Label(label) if label.kind == LabelKind::Global => Some(label),
            _ => None,
        })
        .last()
        .expect("the sheet has a global label");
    let expected = format!("foo ({}?{})", ctx.settings.intersheet_refs_prefix, ctx.settings.intersheet_refs_suffix);
    assert_eq!(label_shown_text(label, &ctx), expected);
}

fn root_sheet_name(file: &str) -> Option<String> {
    let session = session(file);
    assert_eq!(session.schematic.hierarchy.len(), 1);
    session.context(0).schematic_text_var("SHEETNAME")
}

#[test]
fn issue24360_root_sheet_name_cases() {
    let cases: [(&str, fn()); 2] = [
        ("issue24360_root_sheet_name_fallback", || {
            assert_eq!(root_sheet_name("issue24360/issue24360.kicad_sch").as_deref(), Some("Root"));
        }),
        ("issue24360_root_sheet_name_from_project", || {
            assert_eq!(root_sheet_name("issue24360_project/issue24360_project.kicad_sch").as_deref(), Some("Custom Display Name"));
        }),
    ];
    crate::test_ref::run_cases(&cases);
}

const FONT: &str = "(effects (font (size 1.27 1.27)))";

fn label_with_info(kind: &str, text: &str, x: f64, uuid: &str) -> String {
    let tokens = "${SHORT_NET_NAME}|${NET_NAME}|${NET_CLASS}|${CONNECTION_TYPE}|${OP}|${OP.2V}";
    let shape = if kind == "label" { String::new() } else { "(shape input) ".to_string() };
    format!(
        "({kind} \"{text}\" {shape}(at {x} 50.8 0) {FONT} (uuid \"{uuid}\") \
         (property \"Info\" \"{tokens}\" (at {x} 53.34 0) {FONT}))"
    )
}

fn label_infos(name: &str) -> Vec<(String, String)> {
    let dir = crate::test_ref::scratch(&format!("label-tokens-{name}"));
    let file = dir.join("t.kicad_sch");
    let labels = [
        label_with_info("label", "SIG", 50.8, "eeeeeeee-0000-4000-8000-000000000001"),
        label_with_info("global_label", "GSIG", 101.6, "eeeeeeee-0000-4000-8000-000000000002"),
        label_with_info("hierarchical_label", "HSIG", 152.4, "eeeeeeee-0000-4000-8000-000000000003"),
        label_with_info("global_label", "GND", 203.2, "eeeeeeee-0000-4000-8000-000000000004"),
    ];
    std::fs::write(
        &file,
        format!(
            "(kicad_sch (version 20260306) (generator \"eeschema\") (generator_version \"10.0\") \
             (uuid \"eeeeeeee-0000-4000-8000-0000000000ff\") (paper \"A4\") (lib_symbols) {} (embedded_fonts no))\n",
            labels.join(" ")
        ),
    )
    .unwrap();
    let mut job = ExportSchPlot::new(SchPlotFormat::Svg);
    job.plot.filename = file.to_string_lossy().into_owned();
    let session = open_session(&job).unwrap_or_else(|error| panic!("{error:?}"));
    let ctx = session.context(0);
    ctx.screen()
        .items
        .iter()
        .filter_map(|item| match item {
            SchItem::Label(label) => {
                let info = label.fields.iter().find(|field| field.name == "Info").expect("the label has its field");
                Some((label.text.text.clone(), ctx.field_shown_text(info, FieldOwner::Label(label), false, 0)))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn label_net_tokens_resolve_from_the_label_connection() {
    assert_eq!(
        label_infos("net"),
        [
            ("SIG".to_string(), "SIG|/SIG|Default|${CONNECTION_TYPE}|--|--".to_string()),
            ("GSIG".to_string(), "GSIG|GSIG|Default|Input|--|--".to_string()),
            ("HSIG".to_string(), "HSIG|/HSIG|Default|Input|--|--".to_string()),
            ("GND".to_string(), "GND|GND|Default|Input||".to_string()),
        ]
    );
}

fn resistor(reference: &str, value: &str, uuid: &str, variant: &str) -> String {
    format!(
        "(symbol (lib_id \"Device:R\") (at 50.8 50.8 0) (unit 1) (exclude_from_sim no) (in_bom yes) (on_board yes) \
         (dnp no) (uuid \"{uuid}\") (property \"Reference\" \"{reference}\" (at 50.8 50.8 0) {FONT}) \
         (property \"Value\" \"{value}\" (at 50.8 53.34 0) {FONT}) (property \"Description\" \"\" (at 50.8 55.88 0) {FONT}) \
         (property \"MPN\" \"ABC123\" (at 50.8 58.42 0) {FONT}) (instances (project \"t\" \
         (path \"/eeeeeeee-0000-4000-8000-0000000000ff\" (reference \"{reference}\") (unit 1) {variant}))))"
    )
}

fn variant_field_texts(variant: &str) -> Vec<(String, String, String)> {
    let dir = crate::test_ref::scratch("variant-text-vars");
    let file = dir.join("t.kicad_sch");
    let overrides = "(variant (name \"TextVars\") (field (name \"Value\") (value \"${MPN}-ALT\")) \
                     (field (name \"Description\") (value \"${MPN}-DESC\")))";
    let symbols = [
        resistor("R1", "R", "eeeeeeee-0000-4000-8000-000000000001", overrides),
        resistor("R2", "${MPN}-OWN", "eeeeeeee-0000-4000-8000-000000000002", ""),
    ];
    std::fs::write(
        &file,
        format!(
            "(kicad_sch (version 20260306) (generator \"eeschema\") (generator_version \"10.0\") \
             (uuid \"eeeeeeee-0000-4000-8000-0000000000ff\") (paper \"A4\") (lib_symbols) {} (embedded_fonts no))\n",
            symbols.join(" ")
        ),
    )
    .unwrap();
    let mut job = ExportSchPlot::new(SchPlotFormat::Svg);
    job.plot.filename = file.to_string_lossy().into_owned();
    job.plot.variant = variant.to_string();
    let session = open_session(&job).unwrap_or_else(|error| panic!("{error:?}"));
    let ctx = session.context(0);
    let mut found: Vec<(String, String, String)> = ctx
        .screen()
        .items
        .iter()
        .filter_map(|item| match item {
            SchItem::Symbol(symbol) => {
                let shown = |name: &str| {
                    let field = symbol.fields.iter().find(|field| field.display_name() == name).expect("the symbol has the field");
                    ctx.field_shown_text(field, FieldOwner::Symbol(symbol), false, 0)
                };
                Some((ctx.symbol_ref(symbol, false), shown("Value"), shown("Description")))
            }
            _ => None,
        })
        .collect();
    found.sort();
    found
}

#[test]
fn variant_overrides_resolve_text_vars_and_the_own_text_still_resolves() {
    let row = |reference: &str, value: &str, description: &str| (reference.to_string(), value.to_string(), description.to_string());
    assert_eq!(variant_field_texts("TextVars"), [row("R1", "ABC123-ALT", "ABC123-DESC"), row("R2", "ABC123-OWN", "")]);
    assert_eq!(variant_field_texts(""), [row("R1", "R", ""), row("R2", "ABC123-OWN", "")]);
}
