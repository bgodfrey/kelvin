
use kelvin_engine::core::Call;
use serde_json::json;

use super::board_rebuild_tests::board;
use super::{BOARD, State};


type Drawn = ((Vec<u64>, usize, usize), Vec<String>, Vec<u8>);

fn settled(s: &mut State) -> Drawn {
    s.finish_board_rebuild();
    s.await_connected();
    let scene = &mut s.canvases[BOARD].scene;
    let pcb = s.pcb.as_mut().unwrap();
    let drawn = pcb.drawn_digest(scene);
    (drawn, pcb.ratsnest_drawn(scene), s.doc.layers.iter().map(|row| row.opacity).collect())
}

#[test]
fn hidden_nets_stay_hidden_when_an_edit_rebuilds_the_board() {
    for in_background in [false, true] {
        let mut s = board(in_background);
        let footprint = s.engine.as_ref().unwrap().design().pcb().footprints.iter().max_by_key(|f| f.pads.len()).unwrap().uuid.to_string();
        let shown = Call { command: "item.move".into(), args: json!({ "ids": [footprint], "dx": 5_270_000, "dy": -3_635_000 }) };
        s.engine_apply(shown).unwrap();
        settled(&mut s);
        assert!(s.pcb.as_ref().unwrap().ratsnest_lines() > 0, "the move leaves ratsnest lines");
        let names: Vec<String> = s.doc.nets.iter().map(|net| net.name.clone()).collect();
        s.appearance.hidden_nets.extend(names);
        s.show_appearance();
        settled(&mut s);
        assert_eq!(s.pcb.as_ref().unwrap().ratsnest_lines(), 0, "every net hidden, in the background {in_background}");
        s.engine_apply(Call { command: "item.move".into(), args: json!({ "ids": [footprint], "dx": 1_270_000, "dy": 635_000 }) }).unwrap();
        settled(&mut s);
        assert_eq!(s.pcb.as_ref().unwrap().ratsnest_lines(), 0, "the hidden nets stay hidden after the edit, in the background {in_background}");
    }
}
