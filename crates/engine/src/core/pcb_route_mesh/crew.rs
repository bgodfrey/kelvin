use std::sync::atomic::{AtomicUsize, Ordering};

use crate::pcb::board::Board;
use crate::router::router_tool::RouterTool;

use super::super::CommandError;
use super::super::pcb_route::RouterInputs;

const MOST: usize = 16;

pub(super) struct Crew {
    tools: Vec<RouterTool>,
}

impl Crew {
    pub(super) fn of(first: RouterTool, board: &Board, inputs: &RouterInputs) -> Result<Crew, CommandError> {
        let helpers = std::thread::available_parallelism().map_or(1, |cores| cores.get()).min(MOST) - 1;
        let build = || {
            let mut tool = inputs.build(board)?;
            tool.use_command_settings();
            Ok(tool)
        };
        let others: Result<Vec<RouterTool>, CommandError> = std::thread::scope(|scope| {
            let builders: Vec<_> = (0..helpers).map(|_| scope.spawn(build)).collect();
            builders.into_iter().map(|builder| builder.join().expect("a router tool is built")).collect()
        });
        Ok(Crew { tools: std::iter::once(first).chain(others?).collect() })
    }

    pub(super) fn each<T: Send>(&mut self, count: usize, run: impl Fn(&mut RouterTool, usize) -> T + Sync) -> Vec<T> {
        let next = AtomicUsize::new(0);
        let work = |tool: &mut RouterTool| {
            let mut done: Vec<(usize, T)> = Vec::new();
            loop {
                let at = next.fetch_add(1, Ordering::Relaxed);
                if at >= count {
                    return done;
                }
                done.push((at, run(tool, at)));
            }
        };
        let mut done: Vec<(usize, T)> = std::thread::scope(|scope| {
            let workers: Vec<_> = self.tools.iter_mut().map(|tool| scope.spawn(|| work(tool))).collect();
            workers.into_iter().flat_map(|worker| worker.join().expect("a survey worker ends")).collect()
        });
        done.sort_unstable_by_key(|&(at, _)| at);
        done.into_iter().map(|(_, value)| value).collect()
    }
}
