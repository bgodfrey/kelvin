use super::*;

pub fn scene(s: &mut State, kind: Kind, state: &str) {
    if s.ui.view != View::Footprint {
        s.ui.view = View::Board;
    }
    let scene_layer = if matches!(kind, Kind::Zone | Kind::RuleArea | Kind::Via) { "top_layer" } else { "F.Silkscreen" };
    if let Some(row) = s.shown_layers().iter().find(|l| l.name == scene_layer) {
        s.set_active_layer(row.id);
    }
    let mut d = Draw::new(kind);
    if kind == Kind::Zone {
        d.net = super::super::zone_settings::start_net(s);
    }
    if matches!(kind, Kind::ZoneCutout | Kind::ZoneSimilar) {
        d.source = s.board().and_then(|board| board.zones.first().map(|zone| zone.uuid));
        s.set_selection(d.source.into_iter().collect());
    }
    let [centre_x, centre_y] = s.canvases[s.ui.view.canvas()].center;
    let unit = if s.ui.view == View::Footprint { 2e5 } else { 1e6 };
    let at = |x: f64, y: f64| V2::new((centre_x + x * unit) as i32, (centre_y + y * unit) as i32);
    match (state, kind) {
        ("idle", _) => {}
        ("settings", _) => d.points = vec![at(-14.0, -6.0)],
        ("arc-radius", _) => {
            d.points = vec![at(0.0, 0.0)];
            d.end = at(9.0, -6.0);
        }
        (_, Kind::Line) if state == "snap-line" => {
            d.points = vec![world(s, [500.0, 420.0])];
            d.end = world(s, [820.0, 420.0]);
            d.cursor = Some((d.end, None));
            d.snapper.lines.set_snap_line_origin(d.points[0]);
            d.snapper.lines.set_snap_line_end(Some(d.end));
        }
        (_, Kind::Line) if state == "commit" => {
            d.points = vec![at(-12.0, 6.0)];
            d.end = at(10.0, -4.0);
        }
        (_, Kind::Line) => {
            d.points = vec![at(10.0, 8.0)];
            d.segments = vec![(at(-12.0, 6.0), at(-2.0, -4.0)), (at(-2.0, -4.0), at(10.0, 8.0))];
            d.end = at(18.0, -2.0);
        }
        (_, Kind::Rectangle | Kind::TextBox | Kind::Table) => {
            d.points = vec![at(-12.0, -8.0)];
            d.end = at(12.0, 8.0);
        }
        (_, Kind::Circle) => {
            d.points = vec![at(0.0, 0.0)];
            d.end = at(10.0, 6.0);
        }
        (_, Kind::Polygon | Kind::Zone | Kind::RuleArea | Kind::ZoneCutout | Kind::ZoneSimilar) => {
            d.points = vec![at(-14.0, -6.0), at(-2.0, -10.0), at(12.0, -4.0), at(14.0, 8.0)];
            d.end = at(-6.0, 10.0);
        }
        (_, Kind::Text | Kind::Barcode | Kind::ReferenceImage | Kind::ImportGraphics) => {}
        (_, Kind::Characteristics | Kind::StackupTable) => {
            d.end = at(-20.0, -12.0);
            d.cursor = Some((d.end, None));
            if state == "started" {
                s.ui.pointer = Some(screen(s, d.end));
            }
        }
        (_, Kind::Via | Kind::Point) => {
            if kind == Kind::Via && let Some(engine) = &s.engine {
                d.via_size = engine.via_size();
            }
            d.end = at(8.0, -3.0);
            d.cursor = Some((d.end, None));
            if state == "started" {
                s.ui.pointer = Some(screen(s, d.end));
            }
        }
        (_, Kind::DimAligned | Kind::DimOrthogonal) => {
            d.points = vec![at(-14.0, 2.0), at(10.0, -6.0)];
            d.height = 0;
            let cursor = at(6.0, 10.0);
            draw_dimension::follow(&mut d, cursor, false);
            d.end = cursor;
            d.cursor = Some((cursor, None));
        }
        (_, Kind::DimCenter | Kind::DimRadial | Kind::DimLeader) => {
            d.points = vec![at(-4.0, 0.0)];
            let cursor = at(9.0, -4.0);
            draw_dimension::follow(&mut d, cursor, false);
            d.cursor = Some((d.end, None));
        }
        (_, Kind::Bezier) if state == "control" => {
            d.points = vec![at(-14.0, 5.0)];
            d.end = at(-6.0, -9.0);
        }
        (_, Kind::Bezier) => {
            d.points = vec![at(-14.0, 5.0), at(-6.0, -9.0), at(10.0, 4.0)];
            d.end = at(16.0, 12.0);
        }
        (_, Kind::Arc) => {
            d.points = vec![at(0.0, 0.0), at(10.0, 0.0)];
            d.end = at(-6.0, -8.0);
            d.clockwise = false;
        }
    }
    s.tools.active = Some(Active::Draw(d));
    if state == "settings" {
        super::super::zone_settings::ask(s);
    }
    if state == "commit" && kind == Kind::Barcode {
        draw(s).expect("the tool was just set").end = at(0.0, 0.0);
        let mut tx = Tx::default();
        place_text(s, &mut tx);
        if let Some(form) = s.palette.form.as_mut() {
            form.fill("text", "KELVIN");
        }
        crate::shell::palette::form::apply(s);
    } else if state == "commit" && kind == Kind::TextBox {
        super::place_between(s, &mut Tx::default(), "board.add_text_box", super::active_layer_name(s));
    } else if state == "commit" {
        if kind.outline() {
            finish_outline(s);
        } else {
            click(s, false);
        }
    }
}
