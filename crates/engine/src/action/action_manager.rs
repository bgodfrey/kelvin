// Port of KiCad 10.0.8 common/tool/action_manager.cpp.

use super::tool_action::BoundAction;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameType {
    Sch,
    SchSymbolEditor,
    SchViewer,
    Simulator,
    PcbEditor,
    FootprintEditor,
    FootprintViewer,
    Gerber,
    PlEditor,
}

pub fn frame_namespace_prefix(frame_type: FrameType) -> &'static str {
    match frame_type {
        FrameType::PcbEditor | FrameType::FootprintEditor | FrameType::FootprintViewer => "pcbnew.",
        FrameType::Sch | FrameType::SchSymbolEditor | FrameType::SchViewer | FrameType::Simulator => "eeschema.",
        FrameType::Gerber => "gerbview.",
        FrameType::PlEditor => "plEditor.",
    }
}

pub fn promote_user_bound_frame_action(global_actions: &mut [BoundAction], frame_type: FrameType, matched_hot_key: i32) {
    let frame_prefix = frame_namespace_prefix(frame_type);
    let user_bound_in_frame =
        |bound: &BoundAction| bound.action.name.starts_with(frame_prefix) && bound.is_hot_key_user_bound(matched_hot_key);

    if global_actions.iter().any(user_bound_in_frame) {
        global_actions.sort_by_key(|bound| !user_bound_in_frame(bound));
    }
}

#[cfg(test)]
mod tests {
    use super::super::tool_action::{Action, ActionScope};
    use super::*;

    const fn test_action(name: &'static str, friendly_name: &'static str, hotkey: i32) -> Action {
        Action { name, friendly_name, scope: ActionScope::Global, default_hotkey: hotkey, ..Action::EMPTY }
    }

    static COMMON_COPY: Action = test_action("common.Interactive.copy", "Copy", 'C' as i32);
    static FRAME_COPY: Action = test_action("pcbnew.InteractiveMove.copyWithReference", "Copy With Reference", 'X' as i32);
    static FRAME_COPY_SAME_KEY: Action =
        test_action("pcbnew.InteractiveMove.copyWithReference", "Copy With Reference", 'C' as i32);

    fn first_name(frame_type: FrameType, frame_copy: &'static Action, rebind: bool) -> &'static str {
        let mut frame = BoundAction::new(frame_copy);
        if rebind {
            frame.set_hot_key('C' as i32, 0);
        }
        let mut global = [BoundAction::new(&COMMON_COPY), frame];
        promote_user_bound_frame_action(&mut global, frame_type, 'C' as i32);
        global[0].action.name
    }

    #[test]
    fn hotkey_promotion_cases() {
        let cases: [(&str, fn()); 4] = [("promotion_user_bound_frame_action_wins", || {
                    assert_eq!(first_name(FrameType::PcbEditor, &FRAME_COPY, true), "pcbnew.InteractiveMove.copyWithReference");
                                        }),
            ("promotion_other_frame_leaves_order_unchanged", || {
                    assert_eq!(first_name(FrameType::Sch, &FRAME_COPY, true), "common.Interactive.copy");
                                        }),
            ("promotion_default_binding_leaves_order_unchanged", || {
                    assert_eq!(first_name(FrameType::PcbEditor, &FRAME_COPY_SAME_KEY, false), "common.Interactive.copy");
                                        }),
            ("promotion_keeps_the_order_inside_each_group", || {
                    static SECOND: Action = test_action("pcbnew.second", "Second", 'Y' as i32);
                    static THIRD: Action = test_action("common.third", "Third", 'Z' as i32);
                    let mut frame = BoundAction::new(&FRAME_COPY);
                    frame.set_hot_key('C' as i32, 0);
                    let mut second = BoundAction::new(&SECOND);
                    second.set_hot_key('C' as i32, 0);
                    let mut global = [BoundAction::new(&COMMON_COPY), frame, BoundAction::new(&THIRD), second];
                    promote_user_bound_frame_action(&mut global, FrameType::PcbEditor, 'C' as i32);
                    let names: Vec<_> = global.iter().map(|bound| bound.action.name).collect();
                    assert_eq!(names, ["pcbnew.InteractiveMove.copyWithReference", "pcbnew.second", "common.Interactive.copy", "common.third"]);
                                        }),
        ];
        crate::test_ref::run_cases(&cases);
    }

}
