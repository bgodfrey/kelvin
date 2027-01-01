use super::*;
use super::super::store;
use crate::shell::agentbar::Home;

#[test]
fn switching_windows_keeps_undo_until_the_deleted_chat_expires() {
    let folder = crate::test_ref::scratch("undo-chat");
    let home = Home::in_folder(&folder, vec![], None);
    let mut rt = crate::shell::layout_tests::runtime(960., 640.);
    rt.update(|s: &mut State, _| {
        store::load(&mut s.bots, home.clone());
        for id in ["keep", "remove"] {
            s.bots.chats.push(Chat {
                id: id.into(), name: id.into(), bot: "projects".into(), project: None,
                title: String::new(), crew: Default::default(), draft: id.into(), draft_images: vec![], unread: false, held: false,
            });
        }
        store::sync(&mut s.bots);
        let disk = folder.join("desk/chats/remove.json");
        assert!(disk.is_file());
        remove(s, "remove");
        store::retry(&mut s.bots);
        store::tick(&mut s.bots, s.ui.now + 4.9);
        restore(s);
        assert_eq!(s.bots.chats.len(), 2);
        assert_eq!(s.bots.chats[1].draft, "remove");
        assert!(disk.is_file());
        remove(s, "remove");
        store::retry(&mut s.bots);
        assert!(store::tick(&mut s.bots, s.ui.now + 5.0));
        restore(s);
        assert_eq!(s.bots.chats.len(), 1);
        assert!(!disk.exists());
        assert_eq!(store::kept(&home, "keep").draft, "keep");
    });
    drop(rt);
    std::fs::remove_dir_all(folder).unwrap();
}
