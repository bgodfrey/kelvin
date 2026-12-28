use std::sync::mpsc::{self, Receiver, TryRecvError};

use kelvin_ax::project_run::Material;
use kelvin_engine::threads::run_on_thread_or_here;

use super::{Home, Product, State, current};
use crate::shell::datasheet::Document;

#[derive(PartialEq, Eq)]
struct Key {
    run: String,
    editor_revision: Option<u64>,
    modified: bool,
    needs_case: bool,
}

pub(in crate::shell::agentbar::jobs) struct Audit {
    key: Key,
    response: Receiver<Result<Vec<Material>, String>>,
    result: Option<Result<Vec<Material>, String>>,
    open_order: bool,
    pub(super) expanded: bool,
    pub(super) parts: bool,
    pub(super) selected: Option<usize>,
}

fn key(s: &State) -> Option<Key> {
    let project = current(&s.agent_bar)?;
    let product = project.product.as_ref()?;
    Some(Key {
        run: product.run.clone(),
        needs_case: project.brief.case,
        editor_revision: s.engine.as_ref().map(|engine| engine.revision()),
        modified: s.engine.as_ref().is_some_and(|engine| !engine.modified().is_empty()),
    })
}

fn check(product: &Product, home: &Home, key: &Key) -> Result<Vec<Material>, String> {
    if key.modified { return Err("You edited this board. These results apply to the saved version.".into()); }
    let root = product.root(home)?;
    let materials = product.board.materials(&root)?;
    if product.package.is_some() && key.needs_case && !matches!(&product.case, Some(Ok(_))) {
        return Err("This brief includes a case. Check the fit before ordering.".into());
    }
    if let Some(Ok(case)) = &product.case {
        if kelvin_ax::package::case_files(&root.join("case"), None)? != case.files {
            return Err("The case files changed after the fit check. Check them again before printing.".into());
        }
        if product.package.is_some() && !case.findings.is_empty() { return Err("Review the case clearances before ordering.".into()); }
    }
    if product.package.is_some() {
        let review = product.review.as_ref().ok_or("Missing review.")?;
        if !product.board.checked() || !review.concerns.is_empty() || review.requirements.is_empty() || !review.requirements.iter().all(|item| item.met) {
            return Err("Resolve the open checks before ordering.".into());
        }
        let actual = kelvin_ax::package::contents(&root.join("package"))?;
        if product.files.as_ref() != Some(&actual) {
            return Err("The factory files have changed. Prepare the package again.".into());
        }
    }
    Ok(materials)
}

pub(super) fn status(s: &State) -> Option<&Result<Vec<Material>, String>> {
    let audit = s.agent_bar.jobs.audit.as_ref()?;
    (key(s)? == audit.key).then_some(audit.result.as_ref()?)
}

fn begin(s: &mut State, key: Key, open_order: bool) {
    let bar = &mut s.agent_bar;
    let Some(home) = bar.home.clone() else { return };
    let Some(product) = current(bar).and_then(|p| p.product.clone()) else { return };
    let (send, response) = mpsc::channel();
    let wake = s.waker.clone();
    let old = bar.jobs.audit.as_ref().filter(|old| old.key.run == key.run);
    let expanded = old.is_some_and(|old| old.expanded);
    let parts = old.is_some_and(|old| old.parts);
    let selected = old.and_then(|old| old.selected);
    let revision = Key { run: key.run.clone(), ..key };
    bar.jobs.audit = Some(Audit { key, response, result: None, open_order, expanded, parts, selected });
    run_on_thread_or_here("kelvin-check-delivery", move || {
        if send.send(check(&product, &home, &revision)).is_ok() && let Some(wake) = wake { wake(); }
    });
}

pub(super) fn order(s: &mut State) {
    if let Some(key) = key(s) && status(s).is_some_and(Result::is_ok)
        && current(&s.agent_bar).is_some_and(|p| p.product.as_ref().is_some_and(|p| p.package.is_some() && p.board.passes())) {
        begin(s, key, true);
    }
}

pub(in crate::shell::agentbar::jobs) fn poll(s: &mut State) -> bool {
    let Some(key) = key(s).filter(|_| !s.agent_bar.busy()) else {
        return s.agent_bar.jobs.audit.take().is_some();
    };
    let eligible = current(&s.agent_bar).and_then(|p| p.product.as_ref()).is_some_and(|p| p.board.passes());
    let Some(audit) = s.agent_bar.jobs.audit.as_mut().filter(|audit| audit.key == key) else {
        begin(s, key, false);
        return true;
    };
    if audit.result.is_some() { return false; }
    let result = match audit.response.try_recv() {
        Ok(result) => result,
        Err(TryRecvError::Disconnected) => Err("Could not check the saved design.".into()),
        Err(TryRecvError::Empty) => return false,
    };
    let open = audit.open_order && eligible && result.is_ok() && !rune::is_headless() && !cfg!(test);
    audit.result = Some(result);
    if open {
        s.launch_document(Document::Url("https://cart.jlcpcb.com/quote/".into()));
    }
    true
}
