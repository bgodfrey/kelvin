use serde_json::json;

use super::State;

use crate::test_ref::pic_schematic as schematic;

fn symbol_field(s: &State, reference: &str, name: &str) -> Option<String> {
    use kelvin_engine::sch::screen::SchItem;
    let design = s.engine.as_ref()?.design();
    let screen = s.sheets.as_ref()?.screen(design.schematic.as_ref()?);
    screen.items.iter().find_map(|item| match item {
        SchItem::Symbol(symbol) if symbol.fields.iter().any(|field| field.name == "Reference" && field.text.text == reference) => {
            symbol.fields.iter().find(|field| field.name == name).map(|field| field.text.text.clone())
        }
        _ => None,
    })
}

#[test]
fn the_simulation_model_editor_embeds_a_library_file_in_the_schematic() {
    let mut s = schematic();
    crate::sim_model_dialog::scenes::embedded(&mut s);
    let dialog = s.sim_model_dialog.as_ref().expect("the editor opens on D1");
    assert!(dialog.embed);
    assert_eq!(dialog.view["library"]["path"], "kicad-embed://kelvin-sim-model-embed.lib");
    assert_eq!(dialog.view["library"]["models"], json!(["DSWITCH", "DFAST"]));
    s.apply_sim_model_dialog();
    assert_eq!(symbol_field(&s, "D1", "Sim.Library").as_deref(), Some("kicad-embed://kelvin-sim-model-embed.lib"));
    assert!(s.engine.as_ref().unwrap().design().schematic().embedded_files.0.contains_key("kelvin-sim-model-embed.lib"));
}
