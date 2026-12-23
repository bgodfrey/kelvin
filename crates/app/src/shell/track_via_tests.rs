use serde_json::Value;

use super::palette::form;
use super::State;
use crate::dialogs::pcb::track_via_properties::scene;

use crate::test_ref::installed_pic as board;

fn args(s: &State) -> Value {
    s.palette.form.as_ref().expect("a form is open").call().args
}

fn fill(s: &mut State, name: &str, text: &str) {
    assert!(s.palette.form.as_mut().unwrap().fill(name, text), "{name} is a text field");
    form::check(s);
}

#[test]
fn a_net_change_names_what_it_shorts_and_the_two_choices_let_it_through() {
    use crate::shell::palette::form::Outcome;
    use kelvin_engine::pcb::track::BoardTrack;
    let mut s = board();
    scene(&mut s, 1, 0);
    let id = s.shown_selection()[0];
    let net_of = |s: &State| {
        let board = s.engine.as_ref().unwrap().design().board.as_ref().map(|(_, board)| board.clone()).unwrap();
        let track = board.tracks.iter().find(|track| track.uuid() == id).unwrap();
        let code = match track {
            BoardTrack::Track(track) => track.net,
            BoardTrack::Via(via) => via.net,
        };
        board.nets[code as usize].clone()
    };
    let old = net_of(&s);
    let other = s.engine.as_ref().unwrap().design().board.as_ref().map(|(_, board)| board.nets.iter().find(|net| !net.is_empty() && **net != old).cloned().unwrap()).unwrap();
    fill(&mut s, "net", &other);
    let Outcome::Failed(refusal) = &s.palette.form.as_ref().unwrap().outcome else { panic!("the net change asks first") };
    assert!(!refusal.contains("Pass ") && refusal.contains(" Choose "), "the refusal names the choices of the dialog: {refusal}");
    assert!(refusal.ends_with("Choose Change nets or Leave nets at Pads on the old net.") || refusal.ends_with("Choose Apply anyway at If the net shorts other nets."), "{refusal}");
    s.palette.form.as_mut().unwrap().choose("shorting_nets", "apply");
    s.palette.form.as_mut().unwrap().choose("connected_pads", "change");
    let call = args(&s);
    assert_eq!((call["shorting_nets"].as_str(), call["connected_pads"].as_str(), call["net"].as_str()), (Some("apply"), Some("change"), Some(other.as_str())));
    form::apply(&mut s);
    assert_eq!(net_of(&s), other, "the track takes the net");
}
