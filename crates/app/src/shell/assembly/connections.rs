use super::view::button;
use super::*;
use crate::theme::{radius, space, text as ty};
use rune::{El, col, el, row, text};
use std::fs;

fn pins(l: &Loaded, part: &PartRef) -> Vec<PinRef> {
    let Some((_, _, fp)) = l.part(part) else { return vec![] };
    let mut result = vec![];
    for pad in &fp.pads {
        if !pad.number.is_empty() && !result.iter().any(|p: &PinRef| p.pin == pad.number) {
            result.push(PinRef { part: part.clone(), pin: pad.number.clone() });
        }
    }
    result
}

fn net<'a>(l: &'a Loaded, pin: &PinRef) -> &'a str {
    let Some((_, board, fp)) = l.part(&pin.part) else { return "" };
    fp.pads.iter().find(|p| p.number == pin.pin).map_or("", |pad| board.net_name(pad.net))
}

fn choose(s: &mut State, part: PartRef) {
    let Some(p) = s.product.as_mut() else { return };
    let Some(first) = p.first.take() else {
        p.first = Some(part);
        return;
    };
    if first == part {
        return;
    }
    let by_net = wiring::propose(&p.loaded, &first, &part, true);
    let by_number = wiring::propose(&p.loaded, &first, &part, false);
    let pairs = if by_net.len() >= by_number.len() { by_net } else { by_number };
    if pairs.is_empty() {
        p.error = "No matching nets or pin numbers. Import a pin map.".into();
    } else {
        p.error.clear();
        p.proposal = Some(Link { id: unique(&p.loaded.assembly, "link"), kind: LinkKind::Wires, pins: pairs, unused: vec![], thing: None });
    }
}

pub(super) fn import(_s: &mut State, tx: &mut Tx) {
    let options = FileDialogOptions { title: "Import pin map".into(), ..Default::default() }.filter("Pin pairs", &["csv"]);
    tx.open_file(options, |s: &mut State, result, _| {
        let Ok(Some(path)) = result else { return };
        let Some(p) = s.product.as_mut() else { return };
        let loaded = p.loaded.clone();
        let file = path.clone();
        let read = move || -> Result<Vec<[PinRef; 2]>, String> {
            let data = fs::read_to_string(&file).map_err(|e| e.to_string())?;
            let mut pairs = vec![];
            for (i, row) in kelvin_engine::csv::parse_csv(data.as_bytes(), b',').iter().enumerate() {
                let [left, right] = row.as_slice() else { return Err(format!("Enter two pins on line {}.", i + 1)) };
                let pair = [left.trim().parse::<PinRef>()?, right.trim().parse::<PinRef>()?];
                for pin in &pair {
                    if !pins(&loaded, &pin.part).contains(pin) {
                        return Err(format!("Check pin {pin} on line {}.", i + 1));
                    }
                }
                pairs.push(pair);
            }
            if pairs.is_empty() {
                return Err("Choose a map with pin pairs.".into());
            }
            Ok(pairs)
        };
        let destination = path.clone();
        let done = move |s: &mut State, result: Result<Vec<[PinRef; 2]>, String>| {
            let Some(p) = s.product.as_mut() else { return };
            match result {
                Ok(pairs) => {
                    let existing =
                        p.loaded.assembly.links.iter().find(|l| l.pins.first().is_some_and(|a| a[0].part == pairs[0][0].part && a[1].part == pairs[0][1].part));
                    let mut link = existing.cloned().unwrap_or_else(|| Link {
                        id: unique(&p.loaded.assembly, "link"),
                        kind: LinkKind::Wires,
                        pins: vec![],
                        unused: vec![],
                        thing: None,
                    });
                    link.pins = pairs;
                    p.proposal = Some(link);
                    p.error.clear();
                }
                Err(e) => p.error = format!("Cannot import {}. {e}", path.display()),
            }
        };
        if let Err(error) = crate::shell::palette::form_export::off_the_frame(s, "Import pin map", destination, read, done) {
            s.say(crate::shell::feedback::Kind::LoadFailed, "Cannot import pin map", error);
        }
    });
}

pub(super) fn view(s: &State, p: &Product) -> El {
    let c = &s.theme.c;
    let l = &p.loaded;
    let mut body = col().w_full().gap(crate::theme::step::S1).px(space::DIALOG_PAD).py(space::ROW_PAD).child(
        row().items_center().child(text("Connections").font(ty::BODY_STRONG).color(c.ink)).child(rune::spacer()).child(button(s, "Import pin map", import)),
    );
    let mut ends = row().flex_wrap().gap(space::DIALOG_PAD).w_full();
    for b in &l.assembly.boards {
        let Some(board) = l.boards.get(&b.id) else { continue };
        let mut line = row().items_center().child(text(b.id.clone()).font(ty::MONO).color(c.ink_muted));
        for fp in board.board.footprints.iter().filter(|fp| fp.reference().starts_with(['J', 'P']) && !fp.pads.is_empty()) {
            let part = PartRef { board: b.id.clone(), reference: fp.reference().into() };
            let selected = p.first.as_ref() == Some(&part);
            let key = format!("asm-{part}");
            let item = button(s, fp.reference(), move |s, _| choose(s, part.clone())).key(key);
            line = line.child(if selected { item.fill(c.active) } else { item });
        }
        ends = ends.child(line);
    }
    body = body.child(ends);
    for link in p.proposal.iter().chain(l.assembly.links.iter().filter(|l| p.proposal.as_ref().is_none_or(|draft| draft.id != l.id))) {
        let draft = p.proposal.as_ref() == Some(link);
        let edit = link.clone();
        let mut head = row().flex_wrap().items_center().child(text(link.id.clone()).font(ty::BODY_STRONG).color(c.ink));
        if draft {
            for (label, kind) in [("Wires", LinkKind::Wires), ("Cable", LinkKind::Cable), ("Mate", LinkKind::Mate)] {
                let item = button(s, label, move |s, _| {
                    if let Some(l) = s.product.as_mut().and_then(|p| p.proposal.as_mut()) {
                        l.kind = kind;
                    }
                });
                head = head.child(if kind == link.kind { item.fill(c.active) } else { item });
            }
            head = head
                .child(
                    button(s, "Apply", |s, _| {
                        change(s, |p| {
                            if let Some(link) = p.proposal.take() {
                                if let Some(old) = p.loaded.assembly.links.iter_mut().find(|l| l.id == link.id) {
                                    *old = link
                                } else {
                                    p.loaded.assembly.links.push(link);
                                }
                            }
                        })
                    })
                    .key("asm-apply"),
                )
                .child(button(s, "Cancel", |s, _| {
                    if let Some(p) = s.product.as_mut() {
                        p.proposal = None;
                    }
                }));
        } else {
            head = head.child(button(s, "Edit map", move |s, _| {
                if let Some(p) = s.product.as_mut() {
                    p.proposal = Some(edit.clone());
                }
            }));
        }
        body = body.child(head);
        for (i, [left, right]) in link.pins.iter().enumerate() {
            let name = net(l, left);
            let color = wire_color(name, i);
            let selected = p.marked.contains(&left.to_string());
            let pin = left.clone();
            let mut line = row()
                .items_center()
                .gap(space::ROW_PAD)
                .child(text(left.to_string()).font(ty::MONO).color(c.ink))
                .child(el().size(space::ROW_PAD, space::ROW_PAD).radius(radius::FULL).fill(color))
                .child(el().grow(1.).h(1.0).fill(color))
                .child(button(s, crate::shell::net_name::display_net(name), move |s, _| trace(s, &pin)).key(format!("asm-net-{left}")))
                .child(el().grow(1.).h(1.0).fill(color))
                .child(el().size(space::ROW_PAD, space::ROW_PAD).radius(radius::FULL).fill(color));
            if draft {
                let options = pins(l, &right.part);
                line = line.child(
                    button(s, right.to_string(), move |s, _| {
                        if let Some(link) = s.product.as_mut().and_then(|p| p.proposal.as_mut())
                            && let Some(pair) = link.pins.get_mut(i)
                            && let Some(j) = options.iter().position(|pin| pin == &pair[1])
                        {
                            pair[1] = options[(j + 1) % options.len()].clone();
                        }
                    })
                    .fill(c.hover),
                );
            } else {
                line = line.child(text(right.to_string()).font(ty::MONO).color(c.ink));
            }
            body = body.child(if selected { line.fill(c.active).radius(radius::ROW) } else { line });
        }
    }
    crate::shell::chrome::scrolled(col().w_full().min_h(0.).shrink()).child(body)
}

fn trace(s: &mut State, pin: &PinRef) {
    if let Some(p) = s.product.as_mut() {
        p.marked = wiring::traces(&p.loaded)
            .iter()
            .find(|t| t.pins.contains(pin))
            .map_or_else(|| vec![pin.to_string()], |t| t.pins.iter().map(ToString::to_string).collect());
    }
}
fn wire_color(name: &str, i: usize) -> rune::Color {
    let net = name.trim_start_matches('/').to_ascii_uppercase();
    let voltage = wiring::nominal_voltage(&net);
    let index = if matches!(net.as_str(), "GND" | "VSS" | "0V") || voltage == Some(0.) {
        0
    } else if voltage.is_some() || matches!(net.as_str(), "VIN" | "VBUS" | "VCC" | "VDD") {
        1
    } else {
        2 + i % 6
    };
    crate::theme::marks::assembly_wire(index)
}

pub(super) fn wires(s: &State, p: &Product, image: El, project: impl Fn([f64; 3]) -> [f32; 2], w: f32, h: f32) -> El {
    use rune::{LineCap, Shape};
    let mut shape = Shape::new();
    let mut segments = Vec::new();
    let c = &s.theme.c;
    let point = |pin: &PinRef| {
        let (link, board, fp) = p.loaded.part(&pin.part)?;
        let pad = fp.pads.iter().find(|pad| pad.number == pin.pin)?;
        let z = if fp.layer == kelvin_engine::pcb::layer::B_CU { -f64::from(board.design.board_thickness) / 1e6 } else { 0. };
        Some(project(link.world(pad.pos, z)))
    };
    for link in p.proposal.iter().chain(p.loaded.assembly.links.iter().filter(|l| p.proposal.as_ref().is_none_or(|draft| draft.id != l.id))) {
        for (i, [a, b]) in link.pins.iter().enumerate() {
            let (Some(start), Some(end)) = (point(a), point(b)) else { continue };
            let active = p.marked.contains(&a.to_string());
            let color = wire_color(net(&p.loaded, a), i);
            let thickness = if active { 4. } else { 2. };
            shape = shape.line(start, end, thickness + 2., LineCap::Round, c.overlay).line(start, end, thickness, LineCap::Round, color);
            for [x, y] in [start, end] {
                let size = if active { space::ROW_PAD * 1.5 } else { space::ROW_PAD };
                shape = shape.line([x, y], [x + 0.1, y], size + 2., LineCap::Round, c.overlay).line([x, y], [x + 0.1, y], size, LineCap::Round, color);
            }
            segments.push((start, end, a.clone()));
        }
    }
    image
        .on_drag(move |s: &mut State, d: &mut rune::Drag, tx| {
            if d.phase != rune::Phase::Down {
                return;
            }
            tx.instant();
            let nearest = segments
                .iter()
                .map(|(from, to, pin)| {
                    let [x, y] = [d.x - from[0], d.y - from[1]];
                    let [u, v] = [to[0] - from[0], to[1] - from[1]];
                    let t = ((x * u + y * v) / (u * u + v * v).max(f32::EPSILON)).clamp(0., 1.);
                    ((x - t * u).hypot(y - t * v), pin)
                })
                .min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((distance, pin)) = nearest
                && distance <= space::ROW_PAD
            {
                trace(s, pin);
            } else if let Some(p) = s.product.as_mut() {
                p.canvas.contact = None;
                p.marked.clear();
            }
        })
        .child(rune::canvas(shape).size(w, h).absolute(0., 0.).inert())
}
