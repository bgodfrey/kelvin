use rune::{El, col, el, row, text};

use super::{Active, route_hud};
use crate::shell::State;
use crate::shell::chrome::Cut;
use crate::shell::model::LayerId;
use crate::theme::{radius, text as ty};

const ROW: f32 = 18.0;

pub fn routed_nets(s: &State) -> Vec<i32> {
    let Some(Active::Route(route)) = &s.tools.active else { return Vec::new() };
    route.hud.meter().map(|meter| meter.nets.iter().map(|net| net.code).collect()).unwrap_or_default()
}

fn corner_label(mode: &str) -> &'static str {
    match mode {
        "mitered_90" => "90\u{b0} mitered",
        "rounded_45" => "45\u{b0} rounded",
        "rounded_90" => "90\u{b0} rounded",
        _ => "45\u{b0} mitered",
    }
}

pub fn inspector(s: &State) -> Option<(El, f32)> {
    let Some(Active::Route(r)) = &s.tools.active else { return None };
    if !r.routing {
        return None;
    }
    let c = &s.theme.c;
    let lines = route_hud::lines(s, &r.hud);
    let docked = lines.as_ref().filter(|_| r.hud.docked() && !r.dragging);
    let layer = lines.as_ref().map_or_else(|| s.shown_layer(s.active_layer()).map(|l| l.name.clone()).unwrap_or_default(), |lines| lines.layer.clone());
    let layer_id = r.hud.meter().map_or(s.active_layer(), |meter| LayerId(meter.layer.0 as u8));
    let line = |name: &str, value: El| row().h(ROW).items_center().justify_between().gap(8.0).child(text(name.to_owned()).font(ty::LABEL).color(c.ink_muted)).child(value);
    let value = |words: String| Cut::Middle.text(words).font(ty::FIGURE).color(c.ink);
    let swatch = el().w(8.0).h(8.0).radius(radius::MARK).fill(s.layer_color(layer_id)).a11y_hidden();
    let mut rows = vec![line("Layer", row().items_center().gap(crate::theme::step::S1H).min_w(0.0).child(swatch).child(value(layer)))];
    if let Some(lines) = &lines {
        rows.push(line("Width", value(lines.width.clone())));
        rows.push(line("Clearance", value(lines.clearance.clone())));
        if let Some(gap) = &lines.gap {
            rows.push(line("Gap", value(gap.clone())));
        }
        if let Some(via) = &lines.via {
            rows.push(Cut::Middle.text(via.title.clone()).font(ty::LABEL_STRONG).color(c.ink).h(ROW));
            rows.push(value(via.size.clone()).h(ROW));
        }
    }
    rows.push(line("Corner", value(corner_label(super::corner_mode(s).as_deref().unwrap_or("mitered_45")).to_owned())));
    rows.push(line("Mode", value(s.tools.router_mode.label().to_owned())));
    rows.push(crate::shell::signals::while_routing(s));
    if let Some(lines) = docked {
        rows.push(line("Length", value(lines.length.clone())));
        if let Some(delay) = &lines.head_delay {
            rows.push(line("Preview delay", value(delay.clone())));
        }
        if let Some(ohms) = &lines.impedance {
            rows.push(line("Impedance", value(ohms.clone())));
        }
        if let Some(pair) = &lines.pair {
            rows.push(line("P / N", value(format!("{} \u{b7} {}", pair.nets[0], pair.nets[1]))));
            rows.push(Cut::Middle.text(pair.skew.clone()).font(ty::LABEL_STRONG).color(c.ink).h(ROW));
        }
    }
    if let Some(lines) = &lines {
        if let Some(total) = &lines.total {
            rows.push(Cut::Middle.text(total.clone()).font(ty::FIGURE).color(c.ink_muted).h(ROW));
        }
        rows.push(Cut::Middle.text(lines.model.clone()).font(ty::MICRO).color(c.ink_muted).h(ROW));
        rows.push(text(lines.pad_exits).font(ty::MICRO).color(c.ink_muted).h(ROW));
    }
    let height = (rows.len() - 1) as f32 * (ROW + crate::theme::step::HALF) + crate::shell::signals::WHILE_ROUTING_H;
    Some((col().key("route-inspector").px(crate::theme::step::S3).gap(crate::theme::step::HALF).children(rows), height))
}
