
use super::model::{Body, Material, Part};
use crate::jobs::{Export3dFormat, ExportPcb3d};
use crate::pcb::export::jobs::ERR_UNKNOWN;
use crate::pcb::export::{Reporter, Severity};
use super::step_writer::{write_step, StepNames};
use crate::geom::V2;

const MATERIAL: Material = Material { name: "board", color: [0.2, 0.5, 0.2, 1.0], metallic: 0.0, roughness: 0.5 };

fn entities<'a>(text: &'a str, name: &str) -> Vec<&'a str> {
    let prefix = format!("={name}(");
    text.lines().filter(|line| line.contains(&prefix)).collect()
}

const TOROID_GEOMETRY: &str = include_str!("../../model3d/step/toroid_shell.step");

const TOROID_PRODUCT: &str = "#1=APPLICATION_CONTEXT('core data for automotive mechanical design processes');\n#2=PRODUCT_CONTEXT('',#1,'mechanical');\n#3=PRODUCT('Toroid','Toroid','',(#2));\n#4=PRODUCT_DEFINITION_FORMATION('','',#3);\n#5=PRODUCT_DEFINITION_CONTEXT('part definition',#1,'design');\n#6=PRODUCT_DEFINITION('design','',#4,#5);\n#7=PRODUCT_DEFINITION_SHAPE('','',#6);\n#8=SHAPE_DEFINITION_REPRESENTATION(#7,#10);\n";

fn model_footprint(reference: &str, x: f64, model: &str) -> String {
    format!(
        "(footprint \"P\" (layer \"F.Cu\") (at {x} 10) (attr smd) (property \"Reference\" \"{reference}\" (at 0 0 0) (layer \"F.SilkS\") (effects (font (size 1 1)))) (model \"{model}\" (offset (xyz 0 0 0)) (scale (xyz 1 1 1)) (rotate (xyz 0 0 0))))"
    )
}

fn export_step(folder: &std::path::Path, footprints: &[String], overrides: &[(&str, &str)]) -> (i32, String, Reporter) {
    let board = format!(
        "(kicad_pcb (version 20260206) (generator \"pcbnew\") (generator_version \"10.0\") (general (thickness 1.6)) (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user)) (setup) (net 0 \"\") {} (gr_rect (start 0 0) (end 60 20) (stroke (width 0.1) (type default)) (fill no) (layer \"Edge.Cuts\")))",
        footprints.concat()
    );
    let board_path = folder.join("board.kicad_pcb");
    std::fs::write(&board_path, board).expect("write the board");
    let output = folder.join("board.step");
    let mut job = ExportPcb3d { format: Export3dFormat::Step, subst_models: false, filename: board_path.to_string_lossy().into_owned(), ..ExportPcb3d::default() };
    job.base.output_path = output.to_string_lossy().into_owned();
    job.base.var_overrides = overrides.iter().map(|(name, value)| (name.to_string(), value.to_string())).collect();
    let mut reporter = Reporter::default();
    let code = super::job_export_occt(&job, &mut reporter);
    (code, std::fs::read_to_string(&output).unwrap_or_default(), reporter)
}

fn dangling_references(text: &str) -> Vec<String> {
    let defined: std::collections::HashSet<&str> = text.lines().filter_map(|line| line.strip_prefix('#')?.split_once('=').map(|(id, _)| id)).collect();
    let mut dangling = Vec::new();
    for line in text.lines().filter(|line| line.starts_with('#')) {
        let body = line.split_once('=').map_or("", |(_, body)| body);
        for part in body.split('\'').step_by(2) {
            for word in part.split('#').skip(1) {
                let id: String = word.chars().take_while(char::is_ascii_digit).collect();
                if !defined.contains(id.as_str()) {
                    dangling.push(format!("#{id} in {line}"));
                }
            }
        }
    }
    dangling
}

#[test]
fn issue_24_a_step_model_keeps_its_exact_solid_and_surfaces() {
    let folder = crate::test_ref::scratch("step-exact");
    std::fs::write(folder.join("toroid.step"), TOROID_GEOMETRY.replacen("DATA;\n", &format!("DATA;\n{TOROID_PRODUCT}"), 1)).expect("write the model");
    let (code, text, reporter) = export_step(&folder, &[model_footprint("L1", 15.0, "toroid.step"), model_footprint("L2", 45.0, "toroid.step")], &[]);
    assert_eq!(code, 0, "{:?}", reporter.messages);
    let counts = |name: &str| entities(&text, name).len();
    assert_eq!((counts("MANIFOLD_SOLID_BREP"), counts("CYLINDRICAL_SURFACE"), counts("OPEN_SHELL"), counts("SHELL_BASED_SURFACE_MODEL")), (2, 2, 0, 0), "the board body and one shared toroid solid");
    assert!(text.contains("CYLINDRICAL_SURFACE('',") && text.contains(",15.945);") && text.contains(",0.564);"), "the source radii are kept");
    assert_eq!(dangling_references(&text), Vec::<String>::new());
    let products: Vec<&str> = entities(&text, "PRODUCT").into_iter().map(|line| line.split('\'').nth(1).unwrap_or("")).collect();
    assert_eq!(products, ["toroid", "Toroid", "board_PCB", "board 1"]);
    let usages: Vec<&str> = entities(&text, "NEXT_ASSEMBLY_USAGE_OCCURRENCE").into_iter().map(|line| line.split('\'').nth(3).unwrap_or("")).collect();
    assert_eq!(usages, ["toroid", "L1", "L2", "board_PCB"]);
}

#[test]
fn issue_24_a_define_var_names_the_3d_model_folder() {
    let folder = crate::test_ref::scratch("step-define-var");
    std::fs::create_dir_all(folder.join("models")).expect("a model folder");
    std::fs::write(folder.join("models/toroid.step"), TOROID_GEOMETRY.replacen("DATA;\n", &format!("DATA;\n{TOROID_PRODUCT}"), 1)).expect("write the model");
    let footprints = [model_footprint("L1", 15.0, "${KELVIN_TEST_PARTS}/toroid.step")];
    let (code, text, _) = export_step(&folder, &footprints, &[("KELVIN_TEST_PARTS", &folder.join("models").to_string_lossy())]);
    assert_eq!((code, entities(&text, "CYLINDRICAL_SURFACE").len()), (0, 2));
    let (code, text, reporter) = export_step(&folder, &footprints, &[]);
    assert_eq!((code, entities(&text, "CYLINDRICAL_SURFACE").len()), (0, 0));
    assert!(reporter.messages.iter().any(|(severity, message)| *severity == Severity::Warning && message == "Could not add 3D model for L1.\nFile not found: ${KELVIN_TEST_PARTS}/toroid.step\n"), "{:?}", reporter.messages);
}

#[test]
fn issue_24_a_vrml_model_fails_a_step_export_with_kicads_exit_code() {
    let folder = crate::test_ref::scratch("step-vrml");
    std::fs::write(folder.join("part.wrl"), "#VRML V2.0 utf8\n").expect("write the model");
    let (code, text, reporter) = export_step(&folder, &[model_footprint("R1", 15.0, "part.wrl")], &[]);
    assert_eq!(code, ERR_UNKNOWN, "{:?}", reporter.messages);
    assert!(text.contains("MANIFOLD_SOLID_BREP"), "the file is still written");
    assert!(reporter.messages.contains(&(Severity::Error, "Cannot use VRML models when exporting to non-mesh formats.\n".to_string())), "{:?}", reporter.messages);
}

#[test]
fn a_watertight_mesh_part_is_a_solid_and_an_open_one_a_surface() {
    let [a, b, c, d] = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    let tetrahedron = vec![[a, c, b], [a, b, d], [b, c, d], [c, a, d]];
    let lid = vec![[[5.0, 0.0, 0.0], [6.0, 0.0, 0.0], [5.0, 1.0, 0.0]]];
    let part = |triangles| Part { material: MATERIAL, triangles };
    let body = Body { name: "m".into(), product: "m".into(), label: "Component", material: MATERIAL, solids: Vec::new(), parts: vec![part(tetrahedron), part(lid)], instance: None };
    let text = String::from_utf8(write_step(&[body], V2::new(0, 0), &StepNames { file_name: "m.step", product_name: "m" }, "test")).expect("a STEP file is text");
    let counts = |name: &str| entities(&text, name).len();
    assert_eq!((counts("CLOSED_SHELL"), counts("MANIFOLD_SOLID_BREP"), counts("OPEN_SHELL"), counts("SHELL_BASED_SURFACE_MODEL")), (1, 1, 1, 1));
}
