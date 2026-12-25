use std::path::Path;

use super::State;

pub(crate) fn opened(project: impl AsRef<Path>) -> State {
    let mut s = State::blank();
    s.open_for_test(project.as_ref());
    s
}
