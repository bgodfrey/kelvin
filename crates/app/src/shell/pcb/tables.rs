use super::*;

#[derive(Clone)]
pub(super) enum Tables {
    Ready(Carried),
    Coming(Arc<Coming>),
}

pub(super) struct Coming {
    tables: OnceLock<Carried>,
    thread: Mutex<Option<JoinHandle<Carried>>>,
}

impl Coming {
    pub(super) fn spawn(make: impl FnOnce() -> Carried + Send + 'static) -> Arc<Coming> {
        match kelvin_engine::threads::spawn_or_give_back("kelvin-pick-tables", make) {
            Ok(thread) => Arc::new(Coming { tables: OnceLock::new(), thread: Mutex::new(Some(thread)) }),
            Err(make) => Arc::new(Coming { tables: OnceLock::from(make()), thread: Mutex::new(None) }),
        }
    }

    pub(super) fn waited(&self) -> &Carried {
        self.tables.get_or_init(|| {
            let thread = self.thread.lock().unwrap_or_else(PoisonError::into_inner).take().expect("the pick tables thread is joined once");
            thread.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic))
        })
    }

    pub(super) fn ready(&self) -> bool {
        self.tables.get().is_some() || self.thread.lock().unwrap_or_else(PoisonError::into_inner).as_ref().is_some_and(JoinHandle::is_finished)
    }
}

pub(super) fn spawn_pick_fill(board: &Arc<Board>, tables: &Tables, stopped: Arc<AtomicBool>) {
    let (tables, board) = (tables.clone(), board.clone());
    std::thread::Builder::new()
        .name("kelvin-pick-fill".into())
        .spawn(move || {
            let filling = tables.get().geometry.clone();
            drop(tables);
            let started = Instant::now();
            if Arc::strong_count(&filling) > 1 && !stopped.load(Ordering::Relaxed) {
                filling.prepare(&board);
            }
            eprintln!("kelvin: pick geometry {:.0} ms", started.elapsed().as_secs_f64() * 1000.0);
        })
        .expect("the pick fill thread starts");
}

pub fn spawn_pick_job<T: Send + 'static>(pcb: &Pcb, job: impl FnOnce(&Board, &PickGeometry) -> T + Send + 'static, waker: Option<Waker>) -> (Receiver<T>, Arc<PickGeometry>) {
    let (send, done) = channel();
    let (geometry, board) = (pcb.tables.get().geometry.clone(), pcb.board().clone());
    let held = geometry.clone();
    std::thread::Builder::new()
        .name("kelvin-pick".into())
        .spawn(move || {
            let _ = send.send(job(&board, &geometry));
            if let Some(waker) = waker {
                waker();
            }
        })
        .expect("the pick thread starts");
    (done, held)
}

pub fn spawn_pick_warm(pcb: &Pcb, items: Vec<kelvin_engine::pcb::expr::item::ItemId>, pixel: f64, waker: Option<Waker>) -> Receiver<()> {
    let (send, done) = channel();
    let (geometry, board) = (pcb.tables.get().geometry.clone(), pcb.board().clone());
    std::thread::Builder::new()
        .name("kelvin-pick-warm".into())
        .spawn(move || {
            geometry.warm(&board, &items, pixel);
            let _ = send.send(());
            if let Some(waker) = waker {
                waker();
            }
        })
        .expect("the pick warm thread starts");
    done
}

#[derive(Clone)]
pub struct Carried {
    pub(super) geometry: Arc<PickGeometry>,
    pub(super) footprint_boxes: Vec<(Option<Box2I>, Option<Box2I>)>,
    pub(super) picks: Arc<Picks>,
    pub(super) nets: Arc<HashMap<i32, Vec<ItemId>>>,
}

impl Carried {
    pub(super) fn fresh(board: &Board, geometry: Arc<PickGeometry>) -> Carried {
        let (footprint_boxes, nets, picks) = std::thread::scope(|s| {
            let boxes = s.spawn(|| board.footprints.iter().map(|fp| (footprint_bbox(board, fp, false), footprint_bbox(board, fp, true))).collect());
            let nets = s.spawn(|| nets(board));
            let picks = picks(board);
            (joined(boxes), joined(nets), picks)
        });
        Carried { geometry, footprint_boxes, picks: Arc::new(picks), nets: Arc::new(nets) }
    }
}

fn joined<T>(thread: std::thread::ScopedJoinHandle<'_, T>) -> T {
    thread.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic))
}

impl Tables {
    pub(super) fn get(&self) -> &Carried {
        match self {
            Tables::Ready(tables) => tables,
            Tables::Coming(coming) => coming.waited(),
        }
    }

    pub(super) fn get_mut(&mut self) -> &mut Carried {
        if let Tables::Coming(coming) = self {
            *self = Tables::Ready(coming.waited().clone());
        }
        match self {
            Tables::Ready(tables) => tables,
            Tables::Coming(_) => unreachable!("the pick tables were made ready"),
        }
    }
}

#[derive(Default)]
pub(super) struct Picks {
    keys: Vec<Kiid>,
    by_key: Vec<u32>,
    starts: Vec<u32>,
    items: Vec<ItemId>,
    held: Mutex<Option<(Weak<HashSet<Kiid>>, Vec<Kiid>)>>,
}

impl Picks {
    pub(super) fn get(&self, id: &Kiid) -> Option<(usize, &[ItemId])> {
        let at = self.by_key.binary_search_by(|&order| self.keys[order as usize].cmp(id)).ok()?;
        let order = self.by_key[at] as usize;
        Some((order, &self.items[self.starts[order] as usize..self.starts[order + 1] as usize]))
    }

    pub(super) fn held(&self, ids: &Arc<HashSet<Kiid>>) -> Vec<Kiid> {
        let mut last = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((of, found)) = &*last
            && of.as_ptr() == Arc::as_ptr(ids)
        {
            return found.clone();
        }
        let mut found: Vec<(usize, Kiid)> = ids.iter().filter_map(|&id| Some((self.get(&id)?.0, id))).collect();
        found.sort_unstable();
        let found: Vec<Kiid> = found.into_iter().map(|(_, id)| id).collect();
        *last = Some((Arc::downgrade(ids), found.clone()));
        found
    }

    fn packed(building: Building) -> Picks {
        let mut starts = Vec::with_capacity(building.ends.len() + 1);
        let mut items = Vec::with_capacity(building.pool.len());
        for order in 0..building.keys.len() {
            starts.push(items.len() as u32);
            items.extend(building.items(order as u32));
        }
        starts.push(items.len() as u32);
        let keys = building.keys;
        let mut by_key: Vec<u32> = (0..keys.len() as u32).collect();
        by_key.sort_unstable_by_key(|&order| keys[order as usize]);
        Picks { keys, by_key, starts, items, held: Mutex::default() }
    }
}

const NONE: u32 = u32::MAX;

#[derive(Default)]
struct Building {
    index: HashMap<Kiid, u32>,
    keys: Vec<Kiid>,
    ends: Vec<(u32, u32)>,
    pool: Vec<(ItemId, u32)>,
}

impl Building {
    fn order(&mut self, id: Kiid) -> u32 {
        let next = self.keys.len() as u32;
        let order = *self.index.entry(id).or_insert(next);
        if order == next {
            self.keys.push(id);
            self.ends.push((NONE, NONE));
        }
        order
    }

    fn push(&mut self, order: u32, item: ItemId) {
        let at = self.pool.len() as u32;
        self.pool.push((item, NONE));
        let (head, tail) = &mut self.ends[order as usize];
        if *head == NONE {
            *head = at;
        } else {
            self.pool[*tail as usize].1 = at;
        }
        *tail = at;
    }

    fn items(&self, order: u32) -> impl Iterator<Item = ItemId> + '_ {
        let mut at = self.ends[order as usize].0;
        std::iter::from_fn(move || {
            (at != NONE).then(|| {
                let (item, next) = self.pool[at as usize];
                at = next;
                item
            })
        })
    }

    fn held_by(&self, members: impl Iterator<Item = Kiid>) -> Vec<ItemId> {
        members.filter_map(|member| self.index.get(&member).copied()).flat_map(|order| self.items(order)).collect()
    }
}

pub(super) fn picks(board: &Board) -> Picks {
    let mut building = Building::default();
    for id in top_level_ids(board) {
        building.order(id);
    }
    for drawing in &board.drawings {
        if let Drawing::Table(table) = drawing {
            for cell in &table.cells {
                building.order(cell.textbox.uuid);
            }
        }
    }
    for item in board_item_iter(board) {
        let own = engine_item(item).map(|i| i.uuid(board));
        let by = owner(board, item);
        for id in by.into_iter().chain(own.filter(|&id| Some(id) != by)) {
            let order = building.order(id);
            building.push(order, item);
        }
    }
    let groups = super::super::groups::Groups::of_board(board);
    let group_ids: Vec<Kiid> = board.groups.iter().chain(board.footprints.iter().flat_map(|footprint| footprint.groups.iter())).map(|group| group.uuid).collect();
    for &group in &group_ids {
        let held = building.held_by(groups.descendants(group).into_iter());
        let order = building.order(group);
        for item in held {
            building.push(order, item);
        }
    }
    for generator in &board.generators {
        let held = building.held_by(generator.members.iter().copied());
        let order = building.order(generator.uuid);
        for item in held {
            building.push(order, item);
        }
    }
    Picks::packed(building)
}
