use super::*;

pub struct Connected {
    pub board: Arc<Board>,
    pub(super) inputs: Inputs,
    pub(super) edges: Vec<UnconnectedEdge>,
}

impl Connected {
    pub fn from_connectivity(board: &Arc<Board>, connectivity: &ConnectivityData) -> Connected {
        Connected { board: board.clone(), inputs: Inputs::from_connectivity(board, connectivity), edges: connectivity.unconnected_edges() }
    }
}

pub fn spawn_connectivity(snapshot: Arc<Board>, waker: Option<Waker>) -> Receiver<Connected> {
    let (send, result) = channel();
    std::thread::Builder::new()
        .name("kelvin-connectivity".into())
        .spawn(move || {
            let started = Instant::now();
            let mut shared = ReadOnly { board: &snapshot, wrote: false };
            let mut connectivity = ConnectivityData::build(&mut shared);
            let mut written = None;
            if shared.wrote {
                let board = written.insert(Board::clone(&snapshot));
                connectivity = ConnectivityData::build(board);
            }
            let board = written.as_ref().unwrap_or(&snapshot);
            let inputs = Inputs::from_connectivity(board, &connectivity);
            let edges = connectivity.unconnected_edges();
            eprintln!("kelvin: connectivity {:.0} ms, {} ratsnest lines", started.elapsed().as_secs_f64() * 1000.0, edges.len());
            let _ = send.send(Connected { board: snapshot, inputs, edges });
            if let Some(waker) = waker {
                waker();
            }
        })
        .expect("the connectivity thread starts");
    result
}

pub struct BoardEmphasis {
    pub selected: Arc<HashSet<Kiid>>,
    pub brightened: HashSet<Kiid>,
    pub nets: Vec<i32>,
    pub dim: bool,
}

pub struct Rebuild {
    pub snapshot: Arc<Board>,
    pub view: ViewOptions,
    pub viewport: [f64; 2],
    pub carry: Option<Carry>,
    pub connected: Option<Connected>,
    pub rules: Rules,
    pub hidden_nets: HashSet<i32>,
    pub emphasis: BoardEmphasis,
    pub uploaded: Scene,
    pub stager: Option<Stager>,
}

pub struct Look {
    pub layers: Lset,
    pub active: i32,
    pub palette: Palette,
    pub theme: Option<Theme>,
    pub hidden: HashSet<i32>,
    pub opacity: Opacities,
    pub mode: HighContrastMode,
    pub hi_contrast_factor: f64,
    pub hidden_nets: HashSet<i32>,
    pub rules: Rules,
    pub net_color_mode: NetColorMode,
    pub net_colors: HashMap<i32, [f32; 4]>,
}

pub struct Restyle {
    pub pcb: Pcb,
    pub scene: Scene,
    pub uploaded: Scene,
    pub look: Look,
    pub stager: Option<Stager>,
}

pub fn spawn_restyle(job: Restyle, waker: Option<Waker>) -> Receiver<(Pcb, Scene)> {
    let (send, done) = channel();
    std::thread::Builder::new()
        .name("kelvin-board-restyle".into())
        .spawn(move || {
            let Restyle { mut pcb, mut scene, uploaded, look, stager } = job;
            pcb.restyle(&mut scene, look);
            scene.build_hit_index();
            scene.share_with(&uploaded);
            drop(uploaded);
            if let Some(stager) = stager {
                stager.stage(&mut scene);
            }
            let _ = send.send((pcb, scene));
            if let Some(waker) = waker {
                waker();
            }
        })
        .expect("the board restyle thread starts");
    done
}

pub fn spawn_display(mut pcb: Pcb, mut scene: Scene, options: DisplayOptions, waker: Option<Waker>) -> Receiver<(Pcb, Scene)> {
    let (send, done) = channel();
    let uploaded = scene.clone();
    std::thread::Builder::new()
        .name("kelvin-board-display".into())
        .spawn(move || {
            let board = pcb.board().clone();
            pcb.display(&mut scene, &board, options);
            scene.share_with(&uploaded);
            drop(uploaded);
            let _ = send.send((pcb, scene));
            if let Some(waker) = waker {
                waker();
            }
        })
        .expect("the board display thread starts");
    done
}

pub fn spawn_rebuild(job: Rebuild, waker: Option<Waker>) -> Receiver<(Pcb, Scene)> {
    let (send, done) = channel();
    std::thread::Builder::new()
        .name("kelvin-board-rebuild".into())
        .spawn(move || {
            let connecting = job.connected.is_none().then(|| spawn_connectivity(job.snapshot.clone(), None));
            let (mut pcb, mut scene) = Pcb::rebuilt(&job.snapshot, job.view, job.viewport, job.carry);
            pcb.hide_nets(&mut scene, job.hidden_nets);
            if let Some(connected) = job.connected.or_else(|| connecting.and_then(|connecting| connecting.recv().ok())) {
                pcb.set_ratsnest_rules(&mut scene, job.rules);
                pcb.connect(&mut scene, &job.snapshot, connected);
            }
            pcb.select_footprints(&mut scene, &job.snapshot, &job.emphasis.selected);
            pcb.emphasize(&mut scene, &job.emphasis.brightened, &job.emphasis.nets, job.emphasis.dim);
            scene.share_with(&job.uploaded);
            drop(job.uploaded);
            if let Some(stager) = job.stager {
                stager.stage(&mut scene);
            }
            let _ = send.send((pcb, scene));
            if let Some(waker) = waker {
                waker();
            }
        })
        .expect("the board rebuild thread starts");
    done
}

pub struct Shown {
    pub(super) builder: BoardScene,
    pub(super) inputs: Inputs,
    pub(super) board: Arc<Board>,
    pub(super) changed: Vec<Kiid>,
    pub(super) ratsnest: LayerId,
    pub(super) marker_layers: [LayerId; 5],
    pub(super) colored: Vec<(LayerId, [f32; 4])>,
    pub(super) drawn: Vec<Handle>,
}

pub(super) type ViewLayers = (LayerId, [LayerId; 5], Vec<(LayerId, [f32; 4])>);

impl Shown {
    pub(super) fn patched(self, board: &Board, view: ViewOptions, zoom: f64, in_place: bool) -> Option<(BoardScene, Inputs, ViewLayers)> {
        let Shown { mut builder, inputs, board: old, changed, ratsnest, marker_layers, colored, drawn } = self;
        drawn.into_iter().for_each(|h| builder.scene.remove(h));
        builder.scene.clear_emphasis();
        if in_place && builder.caught_up(board, &inputs, &view, zoom, &changed) {
            return Some((builder, inputs, (ratsnest, marker_layers, colored)));
        }
        let builder = builder.patched(&old, board, &inputs, view, zoom, &changed).ok()?;
        Some((builder, inputs, (ratsnest, marker_layers, colored)))
    }
}

pub enum Carry {
    Picks { picks: Carried, shown: Shown },
    Shown { geometry: Arc<PickGeometry>, shown: Shown },
}

pub fn board_page_source(engine: &Engine) -> (Option<std::sync::Arc<DrawingSheet>>, String) {
    let sheet = board_page_sheet(engine.project.as_ref());
    let file_name = engine.design().board.is_some().then(|| engine.design().file(DocId::Board).to_string_lossy().into_owned());
    (sheet, file_name.unwrap_or_default())
}

pub fn board_page_sheet(project: Option<&kelvin_engine::project::Project>) -> Option<std::sync::Arc<DrawingSheet>> {
    let sheet = project.and_then(|project| project.board_drawing_sheet_file.as_deref()).and_then(|path| read_drawing_sheet(Some(path)).ok());
    sheet.map(std::sync::Arc::new)
}

pub(super) fn same_lists(a: &Board, b: &Board) -> bool {
    (a.footprints.len(), a.drawings.len(), a.tracks.len(), a.zones.len(), a.points.len(), a.groups.len(), a.generators.len())
        == (b.footprints.len(), b.drawings.len(), b.tracks.len(), b.zones.len(), b.points.len(), b.groups.len(), b.generators.len())
}

pub(super) fn same_footprint_parts(a: &Footprint, b: &Footprint) -> bool {
    let fields = |f: &Footprint| f.fields.iter().map(|field| (field.text.base.text.clone(), field.text.base.visible)).collect::<Vec<_>>();
    let pads = |f: &Footprint| f.pads.iter().map(|pad| pad.uuid).collect::<Vec<_>>();
    let drawings = |f: &Footprint| f.drawings.iter().map(|drawing| (drawing.uuid(), std::mem::discriminant(drawing))).collect::<Vec<_>>();
    a.uuid == b.uuid
        && fields(a) == fields(b)
        && pads(a) == pads(b)
        && drawings(a) == drawings(b)
        && (a.zones.len(), a.points.len(), a.groups.len()) == (b.zones.len(), b.points.len(), b.groups.len())
        && a.private_layers == b.private_layers
}
