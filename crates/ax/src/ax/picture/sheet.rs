use kelvin_engine::project::drawing_sheet::DrawingSheet;
use kelvin_engine::project::{read_drawing_sheet, user_settings_dir};
use kelvin_engine::settings::eeschema_settings::new_eeschema_settings;
use kelvin_engine::settings::color4d::Color4d;
use kelvin_render::sch::{Connectivity, SchRenderSettings, SchematicSettings, SheetContext, SheetScene, build_sheet_scene, sheet_nets};

use super::*;

pub(super) struct SheetFrame {
    pub index: usize,
    pub frame: Box2I,
    pub lit: Vec<Handle>,
}

pub(super) fn sheet_frame(engine: &Engine, views: &mut Views, args: &RenderArgs, spot: Option<&Violation>, marks: &[MarkDraw]) -> Result<SheetFrame, AxError> {
    let schematic = engine.design().schematic.as_ref().ok_or_else(AxError::no_schematic)?;
    if !args.annotate.is_empty() {
        return Err(AxError::argument("annotate", "annotations draw on the board", "leave annotate out for a schematic sheet"));
    }
    let ax = engine.ax();
    let symbol = match args.focus.as_deref() {
        Some(name) => Some(ax.names().symbols(name)?.first().expect("a known reference has a symbol")),
        None => None,
    };
    let page = args.sheet.as_deref();
    let index = match (page, symbol, spot) {
        (Some(page), ..) => schematic.hierarchy.iter().position(|path| path.page_number == page).or_else(|| ax.names().sheet_called(page)).ok_or_else(|| {
            let pages: Vec<String> = schematic.hierarchy.iter().enumerate().map(|(at, path)| format!("{} {}", path.page_number, ax.names().sheet(at))).collect();
            AxError::argument("sheet", format!("no sheet has the page number or name {page}"), format!("the pages are {}", pages.join(", ")))
        })?,
        (None, Some(symbol), _) => symbol.sheet,
        (None, None, Some(&Violation { sheet: Some(sheet), .. })) => sheet,
        _ => 0,
    };
    let revision = engine.revision();
    if views.sheet.as_ref().is_none_or(|view| view.revision != revision || view.index != index) {
        let mut built = sheet_scene(engine, index);
        let overlay = Overlay::add(&mut built.scene);
        views.sheet = Some(SheetView { revision, index, built, overlay });
    }
    let view = views.sheet.as_ref().expect("the sheet view was just built");
    let mut lit: Vec<Handle> = Vec::new();
    let mut frame = match (symbol, spot, args.area.filter(|_| args.focus.is_none())) {
        (Some(symbol), None, None) => {
            if symbol.sheet != index {
                return Err(AxError::argument("sheet", format!("{} is on another sheet", args.focus.as_deref().unwrap_or_default()), "leave sheet out to go to the symbol"));
            }
            lit = view.built.items.iter().filter(|item| item.uuid == symbol.uuid).flat_map(|item| item.handles.iter().copied()).collect();
            lit.iter().filter_map(|&handle| view.built.scene.bounds(handle)).map(|(lo, hi)| Box2I::by_corners(lo, hi)).reduce(|mut a, b| *a.merge(&b)).ok_or_else(|| {
                AxError::new(Fault::Refused, args.focus.as_deref(), "the symbol draws nothing on its sheet", "render the whole sheet instead")
            })?
        }
        (None, Some(violation), None) => around(violation.at, SPOT_SPAN_MM * SCH_IU_PER_MM),
        (None, None, Some(area)) => mm_box(area, SCH_IU_PER_MM),
        (None, None, None) if !marks.is_empty() => {
            let mut frame = marks_bbox(marks).expect("marks are not empty");
            frame.inflate(5 * SCH_IU_PER_MM as i32, 5 * SCH_IU_PER_MM as i32);
            frame
        }
        (None, None, None) => Box2I::by_corners(V2::ZERO, view.built.page_size),
        _ => return Err(AxError::argument("violation", "violation, focus and box each pick the frame", "pass one of them")),
    };
    if let Some(area) = args.area {
        frame = mm_box(area, SCH_IU_PER_MM);
    }
    pad_frame(&mut frame, SCH_IU_PER_MM);
    Ok(SheetFrame { index, frame, lit })
}

pub(super) fn render_sheet(engine: &Engine, views: &mut Views, args: &RenderArgs, spot: Option<Violation>, size: u32, marks: Vec<MarkDraw>, save: Option<SaveSpec>, show: bool, save_size: u32) -> Result<(Picture, Vec<u8>), AxError> {
    let SheetFrame { index, frame, lit } = sheet_frame(engine, views, args, spot.as_ref(), &marks)?;
    let schematic = engine.design().schematic.as_ref().expect("sheet_frame checked the schematic");
    let revision = engine.revision();
    let gpu = gpu(&mut views.gpu)?;
    let view = views.sheet.as_mut().expect("the sheet view was just built");
    let shown_pixels = camera(frame, size).2;
    let mut drawn: Vec<String> = spot.as_ref().map(|violation| violation.said.clone()).into_iter().collect();
    let mut rendered: Vec<(u32, Vec<u8>, (u32, u32))> = Vec::new();
    for (round, target) in targets(show, save.as_ref(), size, save_size).iter().enumerate() {
        let (px, camera, pixels) = camera(frame, *target);
        let mut added = Vec::new();
        for &handle in &lit {
            view.built.scene.set_emphasis(handle, Emphasis::Highlight);
        }
        view.built.scene.dim_normal = !lit.is_empty();
        if let Some(violation) = &spot {
            mark(&mut view.built.scene, view.overlay, &mut added, &violation.n.to_string(), violation.at, px);
        }
        let mut outside = draw_marks(&mut view.built.scene, view.overlay, &mut added, &marks, &frame, px);
        if round == 0 {
            drawn.append(&mut outside);
        }
        for &handle in &added {
            view.built.scene.set_emphasis(handle, Emphasis::Keep);
        }
        let png = gpu.png(&mut view.built.scene, &camera, pixels);
        for handle in added {
            view.built.scene.remove(handle);
        }
        if !lit.is_empty() {
            view.built.scene.clear_emphasis();
        }
        rendered.push((*target, png, pixels));
    }
    let Delivered { pixels, png, saved } = deliver(&rendered, size, save_size, show, save.as_ref(), shown_pixels, box_mm(frame, SCH_IU_PER_MM))?;
    let sheet = Some(schematic.hierarchy[index].page_number.clone());
    Ok((Picture { view: View::Schematic, sheet, box_mm: box_mm(frame, SCH_IU_PER_MM), size: [pixels.0, pixels.1], revision, drawn, saved }, png))
}

pub fn sheet_scene(engine: &Engine, index: usize) -> SheetScene {
    sheet_scene_in(engine, index, Vec::new())
}

pub(super) fn sheet_scene_in(engine: &Engine, index: usize, colors: Vec<(i32, Color4d)>) -> SheetScene {
    let schematic = engine.design().schematic.as_ref().expect("the caller checked the schematic");
    let project = engine.project.as_ref();
    let settings = project.map_or_else(SchematicSettings::default, |p| SchematicSettings::from_project(&p.file));
    let mut context = SheetContext::new(schematic, index, &settings.text_vars);
    context.drawing_sheet = read_drawing_sheet(project.and_then(|p| p.schematic_drawing_sheet_file.as_deref())).unwrap_or_else(|_| DrawingSheet::default_sheet());
    let mut connectivity = Connectivity::defaults(&settings);
    if let Some(nets) = sheet_nets(schematic, project.map(|p| &p.file), &settings).get(index) {
        nets.apply(&mut connectivity);
    }
    let mut eeschema = new_eeschema_settings();
    let _ = eeschema.load_from_file(user_settings_dir().as_deref());
    let mut render = SchRenderSettings::editor(&settings);
    render.default_font = eeschema.values.appearance_default_font.clone();
    render.layer_colors.extend(colors);
    build_sheet_scene(&context, &render, &settings, &connectivity)
}
