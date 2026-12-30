// Port of KiCad 10.0.8 pcbnew/router/pns_kicad_iface.cpp (PNS_KICAD_IFACE::DisplayItem, HideItem and EraseView) and of
// the part of pcbnew/router/router_preview_item.cpp that decides what a preview item draws (ROUTER_PREVIEW_ITEM::Update),
// as data for the view of the caller.

use crate::geom::shape::ErrorLoc;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::layer::PcbLayerId;
use crate::router::pns_item::{ItemRef, ARC_T, LINE_T, MK_VIOLATION, SEGMENT_T, SOLID_T, VIA_T};
use crate::router::pns_router::{RouterIface, PNS_HEAD_TRACE};

use super::KicadIface;

#[derive(Clone, Debug, PartialEq)]
pub enum PreviewShape {
    Chain { points: Vec<V2>, width: i32 },
    Via { center: V2, diameter: i32, drill: i32 },
    Solid { outlines: Vec<Vec<V2>> },
}

#[derive(Clone, Debug, PartialEq)]
pub struct PreviewItem {
    pub shape: PreviewShape,
    pub net: i32,
    pub layer: PcbLayerId,
    pub clearance: i32,
    pub head: bool,
    pub collision: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Preview {
    pub items: Vec<PreviewItem>,
    pub hidden: Vec<Kiid>,
}

impl KicadIface<'_> {
    pub fn preview(&self) -> Preview {
        self.preview.borrow().clone()
    }

    pub(in crate::router) fn drawn<'i>(&self, items: impl Iterator<Item = ItemRef<'i>>) -> Preview {
        Preview { items: items.filter_map(|item| self.drawing(item, 0, false, 0)).collect(), hidden: Vec::new() }
    }

    pub(super) fn record_display(&self, item: ItemRef<'_>, clearance: i32, edit: bool, flags: i32) {
        self.preview.borrow_mut().items.extend(self.drawing(item, clearance, edit, flags));
    }

    fn drawing(&self, item: ItemRef<'_>, clearance: i32, edit: bool, flags: i32) -> Option<PreviewItem> {
        if item.is_virtual() {
            return None;
        }
        let kind = item.kind();
        let (shape, layer) = match kind {
            LINE_T => {
                let Some(line) = item.as_line().filter(|line| line.segment_count() > 0) else { return None };
                (PreviewShape::Chain { points: line.line.cpoints().to_vec(), width: line.width() }, item.layer())
            }
            SEGMENT_T => (PreviewShape::Chain { points: vec![item.anchor(0), item.anchor(1)], width: item.width() }, item.layer()),
            ARC_T => {
                let Some(arc) = item.as_arc() else { return None };
                let points = arc.arc.convert_to_polyline(self.rules.design().max_error, None).cpoints().to_vec();
                (PreviewShape::Chain { points, width: item.width() }, item.layer())
            }
            VIA_T => {
                let Some(via) = item.as_via() else { return None };
                let diameter = via.unique_shape_layers().into_iter().map(|layer| via.diameter(layer)).max().unwrap_or(0);
                (PreviewShape::Via { center: via.pos, diameter, drill: via.drill }, item.layer())
            }
            SOLID_T => {
                let layer = item.layer();
                let Some(solid) = item.shape(layer) else { return None };
                let mut polygon = ShapePolySet::new();
                solid.transform_to_polygon(&mut polygon, self.rules.design().max_error, ErrorLoc::Inside);
                let outlines: Vec<Vec<V2>> = (0..polygon.outline_count()).map(|i| polygon.coutline(i).cpoints().to_vec()).collect();
                if outlines.is_empty() {
                    return None;
                }
                (PreviewShape::Solid { outlines }, layer)
            }
            _ => return None,
        };
        let on_track = kind & (SEGMENT_T | ARC_T | LINE_T | VIA_T) != 0;
        Some(PreviewItem {
            shape,
            net: super::net_code(item.net()).max(0),
            layer: PcbLayerId(self.get_board_layer_from_pns_layer(layer).max(0)),
            clearance: if clearance >= 0 && on_track && !edit { clearance } else { 0 },
            head: flags & PNS_HEAD_TRACE != 0,
            collision: item.marker() & MK_VIOLATION != 0,
        })
    }

    pub(super) fn record_hide(&self, item: ItemRef<'_>) {
        let Some(parent) = item.parent() else { return };
        let mut preview = self.preview.borrow_mut();
        if !preview.hidden.contains(&parent.uuid) {
            preview.hidden.push(parent.uuid);
        }
    }

    pub(super) fn record_erase_view(&self) {
        *self.preview.borrow_mut() = Preview::default();
    }
}
