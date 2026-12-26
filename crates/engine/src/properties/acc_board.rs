// Port of KiCad 10.0.8 pcbnew/board_item.cpp, board_connected_item.cpp, pcb_text.cpp, pcb_shape.cpp, pcb_track.cpp, footprint.cpp: the getters and setters of BOARD_ITEM, BOARD_CONNECTED_ITEM, PCB_TEXT, PCB_SHAPE, PCB_TRACK, PCB_VIA and FOOTPRINT.

use crate::geom::V2;
use crate::pcb::component_class::ComponentClass;
use crate::pcb::footprint::{FP_BOARD_ONLY, FP_DNP, FP_EXCLUDE_FROM_BOM, FP_EXCLUDE_FROM_POS_FILES, Footprint};
use crate::pcb::layer::{F_CU, Lset, PcbLayerId, UNDEFINED_LAYER};
use crate::pcb::padstack::Teardrop;
use crate::pcb::units::mm_to_iu;
use crate::pcb::track::Via;
use crate::pcb::trigo::{EdaAngle, calc_arc_center};

use super::access::*;
use super::core::Accessor;
use super::{acc_padstack, via_validators};
use super::item::{Cx, ItemMut, ItemRef};
use super::value::Value;

pub fn accessor(class: &str, name: &str) -> Option<Accessor> {
    match class {
        "BOARD_ITEM" => board_item(name),
        "BOARD_CONNECTED_ITEM" => board_connected_item(name),
        "PCB_TEXT" => pcb_text(name),
        "PCB_TEXTBOX" if name == "Knockout" => pcb_text(name),
        "PCB_TEXTBOX" => pcb_textbox(name),
        "PCB_FIELD" => pcb_field(name),
        "PCB_GENERATOR" => super::acc_generator::generator(name),
        "PCB_TUNING_PATTERN" => super::acc_generator::tuning_pattern(name),
        "PCB_REFERENCE_IMAGE" if name == "Associated Layer" => board_item("Layer"),
        "PCB_REFERENCE_IMAGE" => super::acc_image::image(name),
        "PCB_TABLE" => super::acc_table::pcb_table_class(name),
        "PCB_TABLECELL" => super::acc_table::table_cell(name),
        "PCB_SHAPE" => pcb_shape(name),
        "PCB_TRACK" => pcb_track(name),
        "PCB_VIA" => pcb_via(name),
        "FOOTPRINT" => footprint(name),
        _ => None,
    }
}

pub fn position(item: &ItemRef) -> Option<V2> {
    Some(match item {
        ItemRef::Footprint(f) => f.pos,
        ItemRef::Pad(p) => p.pos,
        ItemRef::PcbShape(s) => shape_position(&s.base),
        ItemRef::PcbText(t) => t.base.pos,
        ItemRef::PcbField(f) => f.text.base.pos,
        ItemRef::PcbTextBox(t) => shape_position(&t.shape),
        ItemRef::PcbTable(t) => shape_position(&t.cells.first()?.textbox.shape),
        ItemRef::Track(t) if t.mid.is_some() => calc_arc_center(t.start, t.mid?, t.end),
        ItemRef::Track(t) => t.start,
        ItemRef::Via(v) => v.pos,
        ItemRef::Dimension(d) => d.start,
        ItemRef::ReferenceImage(i) => i.pos,
        ItemRef::Barcode(b) => b.pos,
        ItemRef::Target(t) => t.pos,
        ItemRef::TuningPattern(g) => g.pattern.origin,
        ItemRef::Point(p) => p.pos,
        ItemRef::Zone(z) => z.outline.iter().find_map(|chain| chain.points.first().copied()).unwrap_or_default(),
        _ => return None,
    })
}

fn shape_position(shape: &crate::pcb::shape::EdaShape) -> V2 {
    use crate::pcb::shape::ShapeType;
    match shape.shape {
        ShapeType::Arc | ShapeType::EllipseArc => shape.arc_center,
        ShapeType::Poly => crate::pcb::shape::poly_set_vertices(&shape.poly).next().unwrap_or_default(),
        _ => shape.start,
    }
}

fn set_position(item: &mut ItemMut, pos: V2) {
    match item {
        ItemMut::Footprint(f) => {
            let delta = pos - f.pos;
            crate::core::pcb_item::move_footprint(f, delta);
        }
        ItemMut::PcbTable(t) => {
            let delta = pos - position(&ItemRef::PcbTable(t)).unwrap_or_default();
            for cell in &mut t.cells {
                crate::core::pcb_item::move_text_box(&mut cell.textbox, delta);
            }
        }
        ItemMut::Zone(_) => {}
        ItemMut::Pad(p) => p.pos = pos,
        ItemMut::PcbShape(s) => {
            let delta = pos - shape_position(&s.base);
            s.base.move_by(delta);
        }
        ItemMut::PcbText(t) => t.base.pos = pos,
        ItemMut::PcbField(f) => f.text.base.pos = pos,
        ItemMut::PcbTextBox(t) => {
            let delta = pos - shape_position(&t.shape);
            t.shape.move_by(delta);
            t.text.pos += delta;
        }
        ItemMut::Track(t) if t.mid.is_some() => {
            let delta = pos - calc_arc_center(t.start, t.mid.unwrap_or_default(), t.end);
            t.start += delta;
        }
        ItemMut::Track(t) => t.start = pos,
        ItemMut::Via(v) => v.pos = pos,
        ItemMut::Dimension(d) => d.start = pos,
        ItemMut::ReferenceImage(i) => i.pos = pos,
        ItemMut::Barcode(b) => b.pos = pos,
        ItemMut::Target(t) => t.pos = pos,
        ItemMut::TuningPattern(g) => g.pattern.origin = pos,
        ItemMut::Point(p) => p.pos = pos,
        _ => wrong_item(),
    }
}

pub fn layer(item: &ItemRef) -> Option<PcbLayerId> {
    Some(match item {
        ItemRef::Footprint(f) => f.layer,
        ItemRef::PcbShape(s) => s.layer,
        ItemRef::PcbText(t) => t.layer,
        ItemRef::PcbField(f) => f.text.layer,
        ItemRef::PcbTextBox(t) => t.layer,
        ItemRef::PcbTableCell(c) => c.textbox.layer,
        ItemRef::PcbTable(t) => t.layer,
        ItemRef::Track(t) => t.layer,
        ItemRef::Via(v) => v.padstack.drill.start,
        ItemRef::Zone(z) if z.layers.count() == 1 => z.first_layer(),
        ItemRef::Zone(_) => UNDEFINED_LAYER,
        ItemRef::Dimension(d) => d.text.layer,
        ItemRef::ReferenceImage(i) => i.layer,
        ItemRef::Barcode(b) => b.layer,
        ItemRef::Target(t) => t.layer,
        ItemRef::TuningPattern(g) => g.layer,
        ItemRef::Point(p) => p.layer,
        ItemRef::PcbGroup(_) => F_CU,
        _ => return None,
    })
}

fn set_layer(item: &mut ItemMut, layer: PcbLayerId) -> Done {
    match item {
        ItemMut::Footprint(f) if f.layer != layer => return unported(FLIP),
        ItemMut::Footprint(_) => {}
        ItemMut::PcbShape(s) => s.set_layer(layer),
        ItemMut::PcbText(t) => t.layer = layer,
        ItemMut::PcbField(f) => f.text.layer = layer,
        ItemMut::PcbTextBox(t) => t.layer = layer,
        ItemMut::PcbTableCell(c) => c.textbox.layer = layer,
        ItemMut::PcbTable(t) => {
            t.layer = layer;
            for cell in &mut t.cells {
                cell.textbox.layer = layer;
            }
        }
        ItemMut::Track(t) => t.layer = layer,
        ItemMut::Via(v) => v.padstack.drill.start = layer,
        ItemMut::Zone(z) => {
            let layers = Lset::of(&[layer]);
            if z.layers != layers {
                z.fills.clear();
            }
            z.set_layer_set(layers);
        }
        ItemMut::Dimension(d) => d.text.layer = layer,
        ItemMut::ReferenceImage(i) => i.layer = layer,
        ItemMut::Barcode(b) => b.layer = layer,
        ItemMut::Target(t) => t.layer = layer,
        ItemMut::TuningPattern(g) => g.layer = layer,
        ItemMut::Point(p) => p.layer = layer,
        ItemMut::PcbGroup(_) => {}
        _ => wrong_item(),
    }
    Ok(())
}

const FLIP: &str = "FOOTPRINT::SetLayerAndFlip flips every child item of the footprint (the transform port of pcb-edit)";

fn locked(item: &ItemRef) -> Option<bool> {
    Some(match item {
        ItemRef::Footprint(f) => f.locked,
        ItemRef::PcbShape(s) => s.locked,
        ItemRef::PcbText(t) => t.locked,
        ItemRef::PcbField(f) => f.text.locked,
        ItemRef::PcbTextBox(t) => t.locked,
        ItemRef::PcbTableCell(c) => c.textbox.locked,
        ItemRef::PcbTable(t) => t.locked,
        ItemRef::Track(t) => t.locked,
        ItemRef::Via(v) => v.locked,
        ItemRef::Zone(z) => z.locked,
        ItemRef::Dimension(d) => d.text.locked,
        ItemRef::PcbGroup(g) => g.locked,
        ItemRef::ReferenceImage(i) => i.locked,
        ItemRef::Barcode(b) => b.locked,
        ItemRef::TuningPattern(g) => g.locked,
        ItemRef::Target(t) => t.locked,
        ItemRef::Point(p) => p.locked,
        _ => return None,
    })
}

fn is_locked(cx: &Cx, item: &ItemRef) -> Option<bool> {
    let flag = locked(item)?;
    Some(match item {
        ItemRef::Footprint(_) => flag,
        _ if cx.in_locked_group => true,
        _ if !cx.has_board || cx.footprint_holder => false,
        _ => flag,
    })
}

fn set_locked(item: &mut ItemMut, flag: bool) {
    match item {
        ItemMut::Footprint(f) => f.locked = flag,
        ItemMut::PcbShape(s) => s.locked = flag,
        ItemMut::PcbText(t) => t.locked = flag,
        ItemMut::PcbField(f) => f.text.locked = flag,
        ItemMut::PcbTextBox(t) => t.locked = flag,
        ItemMut::PcbTableCell(c) => c.textbox.locked = flag,
        ItemMut::PcbTable(t) => t.locked = flag,
        ItemMut::Track(t) => t.locked = flag,
        ItemMut::Via(v) => v.locked = flag,
        ItemMut::Zone(z) => z.locked = flag,
        ItemMut::Dimension(d) => d.text.locked = flag,
        ItemMut::PcbGroup(g) => g.locked = flag,
        ItemMut::ReferenceImage(i) => i.locked = flag,
        ItemMut::Barcode(b) => b.locked = flag,
        ItemMut::TuningPattern(g) => g.locked = flag,
        ItemMut::Target(t) => t.locked = flag,
        ItemMut::Point(p) => p.locked = flag,
        _ => wrong_item(),
    }
}

const MEMBER_POSITION: &str = "FOOTPRINT::SetPosition moves its children (pads, drawings, zones, groups), which are items of the board (pcb-edit)";

const MEMBER_LOCK: &str = "PCB_GROUP::SetLocked locks the members, which are items of the board (pcb-edit)";

pub(super) fn board_item(name: &str) -> Option<Accessor> {
    match name {
        "Parent" => read_only(|cx, _| Ok(Value::Str(cx.parent.to_string()))),
        "Position X" => partial(
            |_, i| position(i).map(|p| Value::Int(p.x)).ok_or(()).or_else(|()| unported("a position for this item kind")),
            |_, i, v| {
                let y = position(&i.as_ref()).map_or(0, |p| p.y);
                set_position(i, V2 { x: int(v), y });
                Ok(())
            },
            MEMBER_POSITION,
        ),
        "Position Y" => partial(
            |_, i| position(i).map(|p| Value::Int(p.y)).ok_or(()).or_else(|()| unported("a position for this item kind")),
            |_, i, v| {
                let x = position(&i.as_ref()).map_or(0, |p| p.x);
                set_position(i, V2 { x, y: int(v) });
                Ok(())
            },
            MEMBER_POSITION,
        ),
        "Layer" => read_write(
            |_, i| layer(i).map(|l| Value::Enum(l.0)).ok_or(()).or_else(|()| unported("a layer for this item kind")),
            |_, i, v| set_layer(i, PcbLayerId(int(v))),
        ),
        "Locked" => partial(
            |cx, i| is_locked(cx, i).map(Value::Bool).ok_or(()).or_else(|()| unported("a lock for this item kind")),
            |_, i, v| {
                set_locked(i, boolean(v));
                Ok(())
            },
            MEMBER_LOCK,
        ),
        _ => None,
    }
}

fn net_of(item: &ItemRef) -> Option<i32> {
    Some(match item {
        ItemRef::PcbShape(s) => s.net,
        ItemRef::Track(t) => t.net,
        ItemRef::Via(v) => v.net,
        ItemRef::Pad(p) => p.net,
        ItemRef::Zone(z) => z.net,
        ItemRef::PcbTextBox(t) => t.net,
        _ => return None,
    })
}

pub(crate) fn item_net_class(item: &ItemRef, cx: &Cx, settings: &crate::project::project_file::NetSettings) -> Option<String> {
    let net = cx.nets.get(usize::try_from(net_of(item)?).ok()?)?;
    Some(super::net_classes(settings).effective_name(net))
}

fn is_on_copper(item: &ItemMut) -> bool {
    match item {
        ItemMut::PcbShape(s) => s.layer.is_copper(),
        ItemMut::Track(t) => t.layer.is_copper(),
        ItemMut::Via(_) => true,
        ItemMut::Pad(p) => p.is_on_copper_layer(),
        ItemMut::Zone(z) => z.layers.and(Lset::all_cu()).any(),
        ItemMut::PcbTextBox(t) => t.layer.is_copper(),
        _ => wrong_item(),
    }
}

fn teardrop<'a>(item: &'a ItemRef) -> &'a Teardrop {
    match item {
        ItemRef::Pad(p) => &p.teardrop,
        ItemRef::Via(v) => &v.teardrop,
        _ => wrong_item(),
    }
}

fn teardrop_mut<'a>(item: &'a mut ItemMut) -> &'a mut Teardrop {
    match item {
        ItemMut::Pad(p) => &mut p.teardrop,
        ItemMut::Via(v) => &mut v.teardrop,
        _ => wrong_item(),
    }
}

fn board_connected_item(name: &str) -> Option<Accessor> {
    macro_rules! td {
        ($t:ident => $get:expr, $v:ident => $set:expr) => {
            read_write(
                |_, i| {
                    let $t = teardrop(i);
                    Ok($get)
                },
                |_, i, $v| {
                    let $t = teardrop_mut(i);
                    $set;
                    Ok(())
                },
            )
        };
    }
    match name {
        "Layer" => board_item("Layer"),
        "Net" => read_write(
            |_, i| net_of(i).map(Value::Enum).ok_or(()).or_else(|()| unported("a net for this item kind")),
            |cx, i, v| {
                let requested = int(v);
                let code = if is_on_copper(i) { requested } else { 0 };
                let code = if cx.has_board && code >= 0 && (code as usize) < cx.nets.len() { code } else { -1 };
                match i {
                    ItemMut::PcbShape(s) => s.net = code,
                    ItemMut::Track(t) => t.net = code,
                    ItemMut::Via(x) => x.net = code,
                    ItemMut::Pad(p) => p.net = code,
                    ItemMut::Zone(z) => z.net = code,
                    ItemMut::PcbTextBox(t) => t.net = code,
                    _ => wrong_item(),
                }
                Ok(())
            },
        ),
        "Net Class" | "NetClass" => read_only(|cx, i| {
            let name = cx.item_net_class.or_else(|| {
                let code = usize::try_from(net_of(i)?).ok()?;
                cx.net_classes.get(code).map(String::as_str)
            });
            Ok(Value::Str(name.unwrap_or("Default").to_string()))
        }),
        "NetName" => read_only(|cx, i| {
            let code = net_of(i).unwrap_or(0);
            Ok(Value::Str(usize::try_from(code).ok().and_then(|c| cx.nets.get(c)).cloned().unwrap_or_default()))
        }),
        "Enable Teardrops" => td!(t => Value::Bool(t.enabled), v => t.enabled = boolean(v)),
        "Best Length Ratio" => td!(t => Value::Double(t.best_length_ratio), v => t.best_length_ratio = double(v)),
        "Max Length" => td!(t => Value::Int(t.max_len), v => t.max_len = int(v)),
        "Best Width Ratio" => td!(t => Value::Double(t.best_width_ratio), v => t.best_width_ratio = double(v)),
        "Max Width" => td!(t => Value::Int(t.max_width), v => t.max_width = int(v)),
        "Curved Teardrops" => td!(t => Value::Bool(t.curved_edges), v => t.curved_edges = boolean(v)),
        "Prefer Zone Connections" => td!(t => Value::Bool(!t.on_pads_in_zones), v => t.on_pads_in_zones = !boolean(v)),
        "Allow Teardrops To Span Two Tracks" => td!(t => Value::Bool(t.allow_two_tracks), v => t.allow_two_tracks = boolean(v)),
        "Max Width Ratio" => td!(t => Value::Double(t.filter_ratio), v => t.filter_ratio = double(v)),
        _ => None,
    }
}

fn textbox_of<'a>(item: &'a ItemRef) -> &'a crate::pcb::textbox::TextBox {
    match item {
        ItemRef::PcbTextBox(t) => t,
        ItemRef::PcbTableCell(c) => &c.textbox,
        _ => wrong_item(),
    }
}

fn textbox_mut<'a>(item: &'a mut ItemMut) -> &'a mut crate::pcb::textbox::TextBox {
    match item {
        ItemMut::PcbTextBox(t) => t,
        ItemMut::PcbTableCell(c) => &mut c.textbox,
        _ => wrong_item(),
    }
}

fn pcb_textbox(name: &str) -> Option<Accessor> {
    use crate::pcb::shape::LineStyle;
    match name {
        "Border" => read_write(|_, i| Ok(Value::Bool(textbox_of(i).border_enabled)), |_, i, v| {
            textbox_mut(i).border_enabled = boolean(v);
            Ok(())
        }),
        "Border Style" => read_write(
            |_, i| {
                let style = textbox_of(i).shape.stroke.style;
                Ok(Value::Enum(style.or_solid() as i32))
            },
            |_, i, v| {
                textbox_mut(i).shape.stroke.style = LineStyle::from_value(int(v).into()).or_solid();
                Ok(())
            },
        ),
        "Border Width" => read_write(|_, i| Ok(Value::Int(textbox_of(i).shape.stroke.width)), |_, i, v| {
            textbox_mut(i).shape.stroke.width = int(v);
            Ok(())
        }),
        "Margin Left" => read_write(|_, i| Ok(Value::Int(textbox_of(i).margin_left)), |_, i, v| {
            textbox_mut(i).margin_left = int(v);
            Ok(())
        }),
        "Margin Top" => read_write(|_, i| Ok(Value::Int(textbox_of(i).margin_top)), |_, i, v| {
            textbox_mut(i).margin_top = int(v);
            Ok(())
        }),
        "Margin Right" => read_write(|_, i| Ok(Value::Int(textbox_of(i).margin_right)), |_, i, v| {
            textbox_mut(i).margin_right = int(v);
            Ok(())
        }),
        "Margin Bottom" => read_write(|_, i| Ok(Value::Int(textbox_of(i).margin_bottom)), |_, i, v| {
            textbox_mut(i).margin_bottom = int(v);
            Ok(())
        }),
        _ => None,
    }
}

fn pcb_field(name: &str) -> Option<Accessor> {
    match name {
        "Name" => read_only(|_, i| match i {
            ItemRef::PcbField(f) => Ok(Value::Str(f.name())),
            _ => wrong_item(),
        }),
        _ => None,
    }
}

fn pcb_text(name: &str) -> Option<Accessor> {
    match name {
        "Knockout" => read_write(
            |_, i| match i {
                ItemRef::PcbText(t) => Ok(Value::Bool(t.knockout)),
                ItemRef::PcbTextBox(t) => Ok(Value::Bool(t.knockout)),
                ItemRef::PcbTableCell(c) => Ok(Value::Bool(c.textbox.knockout)),
                ItemRef::PcbField(f) => Ok(Value::Bool(f.text.knockout)),
                ItemRef::Dimension(d) => Ok(Value::Bool(d.text.knockout)),
                _ => wrong_item(),
            },
            |_, i, v| {
                let flag = boolean(v);
                match i {
                    ItemMut::PcbText(t) => t.knockout = flag,
                    ItemMut::PcbTextBox(t) => t.knockout = flag,
                    ItemMut::PcbTableCell(c) => c.textbox.knockout = flag,
                    ItemMut::PcbField(f) => f.text.knockout = flag,
                    ItemMut::Dimension(d) => d.text.knockout = flag,
                    _ => wrong_item(),
                }
                Ok(())
            },
        ),
        "Keep Upright" => read_write(
            |_, i| match crate::properties::access::text_ref(i) {
                TextRef::Pcb(t) => Ok(Value::Bool(t.keep_upright)),
                TextRef::Sch(_) => wrong_item(),
            },
            |_, i, v| {
                if let TextMut::Pcb(t) = crate::properties::access::text_mut(i) {
                    t.keep_upright = boolean(v);
                }
                Ok(())
            },
        ),
        _ => None,
    }
}

fn set_is_proxy_item(shape: &mut crate::pcb::shape::EdaShape, proxy: bool, parent_spoke_width: Option<i32>) {
    if proxy && !shape.proxy_item {
        shape.stroke.width = if shape.shape == crate::pcb::shape::ShapeType::Segment { parent_spoke_width.unwrap_or(mm_to_iu(0.5)) } else { 1 };
    } else if shape.proxy_item && !proxy {
        shape.stroke.width = mm_to_iu(crate::pcb::shape::DEFAULT_LINE_WIDTH_MM);
    }
    shape.proxy_item = proxy;
}

fn pcb_shape(name: &str) -> Option<Accessor> {
    match name {
        "Layer" => board_item("Layer"),
        "Soldermask" => read_write(
            |_, i| match i {
                ItemRef::PcbShape(s) => Ok(Value::Bool(s.has_solder_mask)),
                _ => wrong_item(),
            },
            |_, i, v| {
                if let ItemMut::PcbShape(s) = i {
                    s.has_solder_mask = boolean(v);
                }
                Ok(())
            },
        ),
        "Soldermask Margin Override" => read_write(
            |_, i| match i {
                ItemRef::PcbShape(s) => Ok(Value::OptInt(s.local_solder_mask_margin)),
                _ => wrong_item(),
            },
            |_, i, v| {
                if let ItemMut::PcbShape(s) = i {
                    s.local_solder_mask_margin = opt_int(v);
                }
                Ok(())
            },
        ),
        "Number Box" | "Thermal Spoke Template" => read_write(
            |_, i| match i {
                ItemRef::PcbShape(s) => Ok(Value::Bool(s.base.proxy_item)),
                _ => wrong_item(),
            },
            |cx, i, v| {
                let ItemMut::PcbShape(s) = i else { wrong_item() };
                set_is_proxy_item(&mut s.base, boolean(v), cx.entered_pad_spoke_width);
                Ok(())
            },
        ),
        _ => None,
    }
}

fn track_of<'a>(item: &'a ItemRef) -> &'a crate::pcb::track::Track {
    match item {
        ItemRef::Track(t) => t,
        _ => wrong_item(),
    }
}

fn track_mut<'a>(item: &'a mut ItemMut) -> &'a mut crate::pcb::track::Track {
    match item {
        ItemMut::Track(t) => t,
        _ => wrong_item(),
    }
}

fn pcb_track(name: &str) -> Option<Accessor> {
    match name {
        "Width" => read_write(|_, i| Ok(Value::Int(track_of(i).width)), |_, i, v| {
            track_mut(i).width = int(v);
            Ok(())
        }),
        "Start X" => read_write(|_, i| Ok(Value::Int(track_of(i).start.x)), |_, i, v| {
            track_mut(i).start.x = int(v);
            Ok(())
        }),
        "Start Y" => read_write(|_, i| Ok(Value::Int(track_of(i).start.y)), |_, i, v| {
            track_mut(i).start.y = int(v);
            Ok(())
        }),
        "End X" => read_write(|_, i| Ok(Value::Int(track_of(i).end.x)), |_, i, v| {
            track_mut(i).end.x = int(v);
            Ok(())
        }),
        "End Y" => read_write(|_, i| Ok(Value::Int(track_of(i).end.y)), |_, i, v| {
            track_mut(i).end.y = int(v);
            Ok(())
        }),
        "Soldermask" => read_write(|_, i| Ok(Value::Bool(track_of(i).has_solder_mask)), |_, i, v| {
            track_mut(i).has_solder_mask = boolean(v);
            Ok(())
        }),
        "Soldermask Margin Override" => read_write(|_, i| Ok(Value::OptInt(track_of(i).local_solder_mask_margin)), |_, i, v| {
            track_mut(i).local_solder_mask_margin = opt_int(v);
            Ok(())
        }),
        _ => None,
    }
}

fn via_of<'a>(item: &'a ItemRef) -> &'a Via {
    match item {
        ItemRef::Via(v) => v,
        _ => wrong_item(),
    }
}

fn via_mut<'a>(item: &'a mut ItemMut) -> &'a mut Via {
    match item {
        ItemMut::Via(v) => v,
        _ => wrong_item(),
    }
}

fn mode_of(value: Option<bool>) -> i32 {
    match value {
        None => 0,
        Some(true) => 1,
        Some(false) => 2,
    }
}

fn mode_to(value: i32) -> Option<bool> {
    match value {
        1 => Some(true),
        2 => Some(false),
        _ => None,
    }
}

fn pcb_via(name: &str) -> Option<Accessor> {
    match name {
        "Automatically Update Net" => read_write(|_, i| Ok(Value::Bool(!via_of(i).is_free)), |_, i, v| {
            via_mut(i).is_free = !boolean(v);
            Ok(())
        }),
        "Diameter" => read_write(
            |_, i| Ok(Value::Int(via_of(i).padstack.copper_layer(F_CU).shape.size.x)),
            |_, i, v| {
                let width = int(v);
                via_mut(i).padstack.set_size(V2 { x: width, y: width }, F_CU);
                Ok(())
            },
        ),
        "Hole" => read_write(
            |cx, i| Ok(Value::Int(via_validators::drill_value(cx, via_of(i)))),
            |_, i, v| {
                let drill = int(v);
                via_mut(i).padstack.drill.size = V2 { x: drill, y: drill };
                Ok(())
            },
        ),
        "Layer Top" => read_write(
            |_, i| Ok(Value::Enum(via_of(i).padstack.drill.start.0)),
            |cx, i, v| {
                let layer = PcbLayerId(int(v));
                let via = via_mut(i);
                if layer != via.padstack.drill.end {
                    via.padstack.drill.start = layer;
                    via.sanitize_layers(via_validators::copper_layer_count(cx));
                }
                Ok(())
            },
        ),
        "Layer Bottom" => read_write(
            |_, i| Ok(Value::Enum(via_of(i).padstack.drill.end.0)),
            |cx, i, v| {
                let layer = PcbLayerId(int(v));
                let via = via_mut(i);
                if layer != via.padstack.drill.start {
                    via.padstack.drill.end = layer;
                    via.sanitize_layers(via_validators::copper_layer_count(cx));
                }
                Ok(())
            },
        ),
        "Via Type" => read_write(
            |_, i| Ok(Value::Enum(match via_of(i).via_type {
                crate::pcb::track::ViaType::Through => 4,
                crate::pcb::track::ViaType::Blind => 2,
                crate::pcb::track::ViaType::Buried => 3,
                crate::pcb::track::ViaType::Micro => 1,
            })),
            |_, i, v| {
                via_mut(i).via_type = match int(v) {
                    2 => crate::pcb::track::ViaType::Blind,
                    3 => crate::pcb::track::ViaType::Buried,
                    1 => crate::pcb::track::ViaType::Micro,
                    _ => crate::pcb::track::ViaType::Through,
                };
                Ok(())
            },
        ),
        "Front tenting" => read_write(|_, i| Ok(Value::Enum(mode_of(via_of(i).padstack.front_mask))), |_, i, v| {
            via_mut(i).padstack.front_mask = mode_to(int(v));
            Ok(())
        }),
        "Back tenting" => read_write(|_, i| Ok(Value::Enum(mode_of(via_of(i).padstack.back_mask))), |_, i, v| {
            via_mut(i).padstack.back_mask = mode_to(int(v));
            Ok(())
        }),
        "Front covering" => read_write(|_, i| Ok(Value::Enum(mode_of(via_of(i).padstack.front_covering))), |_, i, v| {
            via_mut(i).padstack.front_covering = mode_to(int(v));
            Ok(())
        }),
        "Back covering" => read_write(|_, i| Ok(Value::Enum(mode_of(via_of(i).padstack.back_covering))), |_, i, v| {
            via_mut(i).padstack.back_covering = mode_to(int(v));
            Ok(())
        }),
        "Front plugging" => read_write(|_, i| Ok(Value::Enum(mode_of(via_of(i).padstack.front_plugging))), |_, i, v| {
            via_mut(i).padstack.front_plugging = mode_to(int(v));
            Ok(())
        }),
        "Back plugging" => read_write(|_, i| Ok(Value::Enum(mode_of(via_of(i).padstack.back_plugging))), |_, i, v| {
            via_mut(i).padstack.back_plugging = mode_to(int(v));
            Ok(())
        }),
        "Capping" => read_write(|_, i| Ok(Value::Enum(mode_of(via_of(i).padstack.drill.is_capped))), |_, i, v| {
            via_mut(i).padstack.drill.is_capped = mode_to(int(v));
            Ok(())
        }),
        "Filling" => read_write(|_, i| Ok(Value::Enum(mode_of(via_of(i).padstack.drill.is_filled))), |_, i, v| {
            via_mut(i).padstack.drill.is_filled = mode_to(int(v));
            Ok(())
        }),
        name => acc_padstack::backdrill(name).or_else(|| acc_padstack::via_post_machining(name)),
    }
}

fn footprint_of<'a>(item: &'a ItemRef) -> &'a Footprint {
    match item {
        ItemRef::Footprint(f) => f,
        _ => wrong_item(),
    }
}

fn footprint_mut<'a>(item: &'a mut ItemMut) -> &'a mut Footprint {
    match item {
        ItemMut::Footprint(f) => f,
        _ => wrong_item(),
    }
}

const NO_FLIP: &str = "the children of the footprint: pads, drawings, zones and groups move and rotate with it (FOOTPRINT::SetPosition, SetOrientation, Flip)";

fn footprint(name: &str) -> Option<Accessor> {
    macro_rules! attr {
        ($flag:expr) => {
            read_write(
                |_, i| Ok(Value::Bool(footprint_of(i).attributes & $flag != 0)),
                |_, i, v| {
                    let f = footprint_mut(i);
                    f.attributes = if boolean(v) { f.attributes | $flag } else { f.attributes & !$flag };
                    Ok(())
                },
            )
        };
    }
    match name {
        "Layer" => partial(
            |_, i| Ok(Value::Enum(footprint_of(i).layer.0)),
            |_, i, v| {
                footprint_mut(i).layer = PcbLayerId(int(v));
                Ok(())
            },
            NO_FLIP,
        ),
        "Orientation" => partial(
            |_, i| Ok(Value::Double(footprint_of(i).orient.degrees())),
            |_, i, v| {
                footprint_mut(i).set_orientation(EdaAngle(double(v)));
                Ok(())
            },
            NO_FLIP,
        ),
        "Reference" => read_write(
            |_, i| Ok(Value::Str(footprint_of(i).fields[0].text.base.text.clone())),
            |_, i, v| {
                footprint_mut(i).fields[0].text.base.text = string(v);
                Ok(())
            },
        ),
        "Library Link" => read_only(|_, i| Ok(Value::Str(footprint_of(i).fpid.format()))),
        "Library Description" => read_only(|_, i| Ok(Value::Str(footprint_of(i).lib_description.clone()))),
        "Keywords" => read_only(|_, i| Ok(Value::Str(footprint_of(i).keywords.clone()))),
        "Component Class" => read_only(|cx, i| {
            Ok(Value::Str(match cx.component_class {
                Some(name) => name.to_string(),
                None => ComponentClass::of(footprint_of(i).component_classes.iter().map(String::as_str)).name(),
            }))
        }),
        "Not in Schematic" => attr!(FP_BOARD_ONLY),
        "Exclude From Position Files" => attr!(FP_EXCLUDE_FROM_POS_FILES),
        "Exclude From Bill of Materials" => attr!(FP_EXCLUDE_FROM_BOM),
        "Do not Populate" => attr!(FP_DNP),
        "Exempt From Courtyard Requirement" => read_write(
            |_, i| Ok(Value::Bool(footprint_of(i).allow_missing_courtyard)),
            |_, i, v| {
                footprint_mut(i).allow_missing_courtyard = boolean(v);
                Ok(())
            },
        ),
        "Clearance Override" => read_write(|_, i| Ok(Value::OptInt(footprint_of(i).clearance)), |_, i, v| {
            footprint_mut(i).clearance = opt_int(v);
            Ok(())
        }),
        "Solderpaste Margin Override" => read_write(|_, i| Ok(Value::OptInt(footprint_of(i).solder_paste_margin)), |_, i, v| {
            footprint_mut(i).solder_paste_margin = opt_int(v);
            Ok(())
        }),
        "Solderpaste Margin Ratio Override" => read_write(|_, i| Ok(Value::OptDouble(footprint_of(i).solder_paste_margin_ratio)), |_, i, v| {
            footprint_mut(i).solder_paste_margin_ratio = opt_double(v);
            Ok(())
        }),
        "Zone Connection Style" => read_write(|_, i| Ok(Value::Enum(footprint_of(i).zone_connection)), |_, i, v| {
            footprint_mut(i).zone_connection = int(v);
            Ok(())
        }),
        _ => None,
    }
}
