use kelvin_ax::programs::{agents::Like, install::Worker};
use super::{State, programs};

#[derive(Default)]
pub(super) struct Setup {
    checked: bool,
    path: Option<String>,
    worker: Option<Worker>,
    pub(super) installing: Option<Like>,
    pub(super) installed: Option<Like>,
    pub(super) failed: Option<(Like, String)>,
}

pub(super) fn start(s: &mut State, like: Option<Like>) {
    let setup = &mut s.bots.setup;
    if setup.worker.is_some() { return; }
    if kelvin_engine::offline::network_is_forbidden() {
        setup.failed = like.map(|like| (like, "Kelvin is offline. Connect to install an agent.".into()));
        return;
    }
    setup.checked = true;
    match Worker::start(like, setup.path.clone(), s.waker.clone()) {
        Ok(worker) => {
            setup.worker = Some(worker);
            setup.installing = like;
            setup.failed = None;
        }
        Err(error) => setup.failed = like.map(|like| (like, format!("Could not start the installer. {error}"))),
    }
}

pub(super) fn stop(s: &mut State) {
    if let Some(worker) = &s.bots.setup.worker { worker.stop(); s.bots.setup.installing = None; }
}

pub(super) fn busy(s: &State) -> bool {
    s.bots.setup.worker.is_some()
}

pub(super) fn poll(s: &mut State) -> bool {
    if !s.bots.setup.checked && s.agent_bar.home.is_some() && !kelvin_engine::offline::network_is_forbidden() {
        start(s, None);
        return true;
    }
    let setup = &mut s.bots.setup;
    let Some(result) = setup.worker.as_mut().and_then(Worker::poll) else { return false };
    setup.worker = None;
    let like = setup.installing.take();
    match result {
        Err(error) => setup.failed = like.map(|like| (like, error)),
        Ok((path, dirs)) => {
            setup.path = path;
            if let Some(home) = &mut s.agent_bar.home {
                home.dirs.clone_from(&dirs);
                if !s.agent_bar.busy() { s.agent_bar.scan(); }
            }
            if let Some(feed) = &s.bots.feed { feed.found(&dirs); }
            if let Some(home) = &mut s.bots.store.home {
                home.dirs = dirs;
                programs::scan(s);
            }
            if let Some(like) = like {
                s.bots.setup.installed = Some(like);
                s.bots.places.installed(like);
            }
        }
    }
    true
}
