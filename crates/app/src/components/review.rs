use super::*;
use kelvin_engine::core::{LinkState, LinkedSymbol};
use serde_json::json;

pub(super) struct Review {
    symbols: Vec<LinkedSymbol>,
    unlinked: Vec<String>,
    selected: usize,
    revision: u64,
}

pub(super) fn open(s: &mut State) {
    let (Some(engine), Some(v)) = (&s.engine, &mut s.components) else { return };
    let (mut symbols, unlinked) = engine.component_review(v.sources.iter().map(|source| &source.library), None);
    symbols.sort_by_key(|part| match part.state {
        LinkState::Differs => 0,
        LinkState::Current => 2,
        _ => 1,
    });
    v.review = Some(Review { symbols, unlinked, selected: 0, revision: engine.revision() });
    v.error = None;
}

fn back(s: &mut State) {
    if let Some(v) = s.components.as_mut() {
        v.review = None;
        v.error = None;
    }
}

fn apply(s: &mut State) {
    let Some(v) = s.components.as_ref() else { return };
    let Some(review) = &v.review else { return };
    let Some(part) = review.symbols.get(review.selected) else { return };
    if s.view_only() || tools::revision(s) != Some(review.revision) || !matches!(part.state, LinkState::Differs) {
        return;
    }
    let Some(source) = v.sources.iter().find(|entry| entry.library.name == part.library) else { return };
    let fields: Vec<_> = part.changes.iter().map(|change| &change.field).collect();
    let args = json!({"ids":[part.id], "fields":fields, "revision":source.revision});
    close(s);
    s.run_command("component.update", args);
}

fn status(part: &LinkedSymbol) -> &'static str {
    match part.state {
        LinkState::LibraryNotListed => "Add library",
        LinkState::Missing => "Missing part",
        LinkState::Draft => "Draft",
        LinkState::Retired => "Retired",
        LinkState::Current => "Current",
        LinkState::Differs => "Changed",
    }
}

fn review(s: &State) -> Option<&Review> {
    s.components.as_ref()?.review.as_ref()
}

fn row_id(s: &State, at: usize) -> Cow<'_, str> {
    match review(s).and_then(|r| r.symbols.get(at)) {
        Some(part) => Cow::Owned(format!("project-component-{}", part.id)),
        None => Cow::Borrowed(""),
    }
}

fn select(s: &mut State, index: usize) {
    if let Some(r) = s.components.as_mut().and_then(|v| v.review.as_mut()) {
        r.selected = index;
    }
}

fn navigate(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(r) = review(s) else { return false };
    let index = match ev.key {
        Key::Down if r.selected + 1 < r.symbols.len() => r.selected + 1,
        Key::Up if r.selected > 0 => r.selected - 1,
        _ => return false,
    };
    select(s, index);
    tx.scroll_into_view(row_id(s, index).into_owned());
    tx.instant();
    true
}

fn item(s: &State, at: usize) -> El {
    let Some(r) = review(s) else { return el() };
    let Some(part) = r.symbols.get(at) else { return el() };
    let c = &s.theme.c;
    let name = format!("{} · {}", part.reference, part.component);
    let label = format!("{} · {} · {}", name, part.library, status(part));
    library_list::line(c, Line { name: &name, label, on: at == r.selected, wash: c.selected_wash, keys: navigate })
        .on_press(move |s: &mut State| select(s, at))
        .child(text(status(part)).font(ty::LABEL).color(c.ink).w(96.0))
}

pub(super) fn view(s: &State, v: &Browser, r: &Review, window: [f32; 2]) -> El {
    let c = &s.theme.c;
    let rows = col().key("project-components").growth(GrowthSpec::default()).virtual_rows(r.symbols.len(), ROW_H, row_id, item);
    let unlinked = if r.unlinked.is_empty() { el() } else {
        col().gap(4.0).px(12.0).py(8.0).child(group_label(c, "Not linked to a library"))
            .child(scrolled(col().max_h(96.0)).child(text(r.unlinked.join(", ")).font(ty::LABEL).color(c.ink_muted).wrap()))
    };
    let empty = r.symbols.is_empty().then_some("No components are linked to a library.");
    let list = library_list::pane(c, "Project components", (window[0] * 0.36).clamp(258.0, 410.0), unlinked, rows, empty);
    let mut detail = scrolled(col().grow(1.0).min_w(0.0).min_h(0.0).px(16.0).py(16.0).gap(12.0));
    let mut primary = Primary::None;
    if let Some(part) = r.symbols.get(r.selected) {
        let cell = |value: &str| text(if value.is_empty() { "(empty)".to_owned() } else { value.to_owned() })
            .font(ty::LABEL).color(c.ink).grow(1.0).min_w(0.0).wrap();
        detail = detail.child(group_label(c, &format!("{} / {}", part.library, part.component)))
            .child(text(format!("{} · {}", part.reference, status(part))).font(ty::LABEL_STRONG).color(c.ink));
        if !part.changes.is_empty() {
            detail = detail.child(row().gap(12.0).child(el().w(104.0)).child(cell("Project")).child(cell("Library")));
            for change in &part.changes {
                detail = detail.child(row().gap(12.0)
                    .child(text(change.field.clone()).font(ty::LABEL).color(c.ink_muted).w(104.0).wrap())
                    .child(cell(&change.old)).child(cell(&change.new)));
            }
        }
        let reason = match part.state {
            LinkState::Current => Some("The project matches this library part."),
            LinkState::Draft | LinkState::Retired => Some("Only approved components can update the project."),
            LinkState::Missing => Some("This part is missing from the library. Check the component ID."),
            LinkState::LibraryNotListed => Some("Add this library to compare its parts."),
            LinkState::Differs if s.view_only() => Some("The project is read-only."),
            LinkState::Differs if tools::revision(s) != Some(r.revision) => Some("The project changed. Return to the library and review it again."),
            LinkState::Differs => None,
        };
        if let Some(reason) = reason {
            detail = detail.child(text(reason).font(ty::LABEL).color(c.ink_muted).wrap());
        } else {
            primary = Primary::Ready { key: "component-update".into(), label: format!("Update {}", part.reference), press: apply };
        }
    }
    let changed = r.symbols.iter().filter(|p| matches!(p.state, LinkState::Differs)).count();
    let footer = Footer::Actions {
        summary: Some(v.error.clone().unwrap_or_else(|| format!("{} linked · {} changed · {} unlinked", r.symbols.len(), changed, r.unlinked.len()))),
        error: v.error.is_some(), extra: Vec::new(), cancel: Some(("Back to library", back)), primary,
    };
    let body = row().w_full().h_full().min_h(0.0).child(list).child(detail);
    dialog_shell::dialog(s, window, spec("Review project components"), Body::Fill(body), footer)
}
