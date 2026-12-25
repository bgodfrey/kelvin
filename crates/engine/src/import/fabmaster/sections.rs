// Port of KiCad 10.0.8 pcbnew/pcb_io/fabmaster/import_fabmaster.cpp: processCustomPads, processGeometry,
// processVias, processTraces, processFootprints, processPins and processNets.

use crate::pcb::units::ki_round;

use super::model::{wx, Bytes, Component, Fabmaster, FmVia, GeomGraphic, GraphicData, GraphicElement, Pin, Trace};
use super::read::{read_double, scan_ints, IoResult, Section};

impl Fabmaster {
    pub fn process_custom_pads(&mut self, section: &Section, scale_factor: f64) -> IoResult<()> {
        let cols = section.columns([
            "SUBCLASS", "PADSHAPENAME", "GRAPHICDATANAME", "GRAPHICDATANUMBER", "RECORDTAG", "GRAPHICDATA1", "GRAPHICDATA2", "GRAPHICDATA3", "GRAPHICDATA4",
            "GRAPHICDATA5", "GRAPHICDATA6", "GRAPHICDATA7", "GRAPHICDATA8", "GRAPHICDATA9", "PADSTACKNAME", "REFDES", "PINNUMBER",
        ])?;
        for (at, cells) in section.rows() {
            if !self.row_fits(section, at, cells) {
                continue;
            }
            let [pad_layer, pad_shape_name, name, _, pad_record_tag, data @ .., pad_stack_name, pad_refdes, pad_pin_num] = cols.map(|col| cells[col].as_slice());
            let Some(shape_name) = pad_shape_name.strip_prefix(b"FIG_SHAPE ").filter(|name| !name.is_empty()) else { continue };
            let mut tag = [-1, -1];
            if scan_ints(pad_record_tag, &mut tag) != 2 {
                let message = format!("Invalid format for id string '{}' in custom pad row {at}.", wx(pad_record_tag));
                self.log.error(&message);
                continue;
            }
            let [id, seq] = tag;
            let graphic = self.process_graphic(&GraphicData { name, data }, scale_factor);
            let custom_pad = self.pad_shapes.entry([shape_name, pad_refdes, pad_pin_num].join(&b'_')).or_default();
            match graphic {
                Some(mut gr_item) => {
                    gr_item.layer = pad_layer.to_vec();
                    gr_item.refdes = pad_refdes.to_vec();
                    gr_item.seq = seq;
                    gr_item.subseq = 0;
                    if !custom_pad.elements.entry(id).or_default().insert(gr_item) {
                        let message = format!("Could not insert graphical item {seq} into padstack '{}'.", wx(pad_stack_name));
                        self.log.error(&message);
                    }
                }
                None => {
                    let message = format!("Unrecognized pad shape primitive '{}' in row {at}.", wx(name));
                    self.log.error(&message);
                }
            }
        }
        Ok(())
    }

    pub fn process_geometry(&mut self, section: &Section, scale_factor: f64) -> IoResult<()> {
        let cols = section.columns([
            "GRAPHICDATANAME", "GRAPHICDATANUMBER", "RECORDTAG", "GRAPHICDATA1", "GRAPHICDATA2", "GRAPHICDATA3", "GRAPHICDATA4", "GRAPHICDATA5", "GRAPHICDATA6",
            "GRAPHICDATA7", "GRAPHICDATA8", "GRAPHICDATA9", "SUBCLASS", "SYMNAME", "REFDES",
        ])?;
        for (at, cells) in section.rows() {
            if !self.row_fits(section, at, cells) {
                continue;
            }
            let [name, _, geo_tag, data @ .., subclass, _, geo_refdes] = cols.map(|col| cells[col].as_slice());
            let mut tag = [-1, -1, 0];
            if scan_ints(geo_tag, &mut tag) < 2 {
                let message = format!("Invalid format for record_tag string '{}' in row {at}.", wx(geo_tag));
                self.log.error(&message);
                continue;
            }
            let [id, seq, subseq] = tag;
            let Some(mut gr_item) = self.process_graphic(&GraphicData { name, data }, scale_factor) else { continue };
            gr_item.layer = subclass.to_vec();
            gr_item.seq = seq;
            gr_item.subseq = subseq;
            let new_graphic = || GeomGraphic { subclass: subclass.to_vec(), id, elements: GraphicElement::default() };
            let graphic = if geo_refdes.is_empty() {
                match self.board_graphics.last_mut() {
                    Some(graphic) if graphic.id == id => graphic,
                    _ => self.board_graphics.push_mut(new_graphic()),
                }
            } else {
                self.comp_graphics.entry(geo_refdes.to_vec()).or_default().entry(id).or_insert_with(new_graphic)
            };
            graphic.elements.insert(gr_item);
        }
        Ok(())
    }

    pub fn process_vias(&mut self, section: &Section, scale_factor: f64) -> IoResult<()> {
        let cols = section.columns(["VIAX", "VIAY", "PADSTACKNAME", "NETNAME", "TESTPOINT"])?;
        for (at, cells) in section.rows() {
            if !self.row_fits(section, at, cells) {
                continue;
            }
            let [x, y, padstack, net, _] = cols.map(|col| &cells[col]);
            self.vias.push(FmVia {
                x: ki_round(read_double(x) * scale_factor),
                y: -ki_round(read_double(y) * scale_factor),
                padstack: padstack.clone(),
                net: net.clone(),
            });
        }
        Ok(())
    }

    pub fn process_traces(&mut self, section: &Section, scale_factor: f64) -> IoResult<()> {
        let cols = section.columns([
            "CLASS", "SUBCLASS", "GRAPHICDATANAME", "GRAPHICDATANUMBER", "RECORDTAG", "GRAPHICDATA1", "GRAPHICDATA2", "GRAPHICDATA3", "GRAPHICDATA4", "GRAPHICDATA5",
            "GRAPHICDATA6", "GRAPHICDATA7", "GRAPHICDATA8", "GRAPHICDATA9", "NETNAME",
        ])?;
        for (at, cells) in section.rows() {
            if cells.len() != section.header_len() {
                let message = format!("Invalid row size in row {at}.  Expecting {} elements but found {}.", section.header_len(), cells.len());
                self.log.error(&message);
                continue;
            }
            let [lclass, layer, name, _, geo_tag, data @ .., netname] = cols.map(|col| cells[col].as_slice());
            let mut tag = [-1, -1, 0];
            if scan_ints(geo_tag, &mut tag) < 2 {
                let message = format!("Invalid format for record_tag string '{}' in row {at}.", wx(geo_tag));
                self.log.error(&message);
                continue;
            }
            let [id, seq, subseq] = tag;
            let Some(mut gr_item) = self.process_graphic(&GraphicData { name, data }, scale_factor) else { continue };
            gr_item.layer = layer.to_vec();
            gr_item.seq = seq;
            gr_item.subseq = subseq;
            let set = match lclass {
                b"REF DES" => &mut self.refdes,
                b"DEVICE TYPE" | b"COMPONENT VALUE" | b"TOLERANCE" => continue,
                _ if gr_item.width == 0 => &mut self.zones,
                _ => &mut self.traces,
            };
            let new_trace = || Trace { lclass: lclass.to_vec(), layer: layer.to_vec(), netname: netname.to_vec(), segment: GraphicElement::default() };
            if !set.entry(id).or_insert_with(new_trace).segment.insert(gr_item) && lclass != b"REF DES" {
                self.log.error(&format!("Duplicate item for ID {id} and sequence {seq} in row {at}."));
            }
        }
        Ok(())
    }

    pub fn process_footprints(&mut self, section: &Section, scale_factor: f64) -> IoResult<()> {
        let cols = section.columns([
            "REFDES", "COMPCLASS", "COMPPARTNUMBER", "COMPHEIGHT", "COMPDEVICELABEL", "COMPINSERTIONCODE", "SYMTYPE", "SYMNAME", "SYMMIRROR",
            "SYMROTATE", "SYMX", "SYMY", "COMPVALUE", "COMPTOL", "COMPVOLTAGE",
        ])?;
        for (at, cells) in section.rows() {
            if !self.row_fits(section, at, cells) {
                continue;
            }
            let [refdes, _, _, _, _, _, _, name, mirror, rotate, x, y, value, _, _] = cols.map(|col| &cells[col]);
            let refdes = wx(refdes);
            if x.is_empty() || y.is_empty() || rotate.is_empty() {
                self.log.error(&format!("Missing X, Y, or rotation data in row {at} for refdes {refdes}. This may be an unplaced component."));
                continue;
            }
            let cmp = Component {
                refdes: refdes.into_bytes(),
                name: name.clone(),
                mirror: mirror == b"YES",
                rotate: read_double(rotate),
                x: ki_round(read_double(x) * scale_factor),
                y: -ki_round(read_double(y) * scale_factor),
                value: value.clone(),
            };
            self.components.entry(cmp.refdes.clone()).or_default().push(cmp);
        }
        Ok(())
    }

    pub fn process_pins(&mut self, section: &Section, scale_factor: f64) -> IoResult<()> {
        let cols = section.columns(["SYMNAME", "SYMMIRROR", "PINNAME", "PINNUMBER", "PINX", "PINY", "PADSTACKNAME", "REFDES", "PINROTATION", "TESTPOINT"])?;
        for (at, cells) in section.rows() {
            if !self.row_fits(section, at, cells) {
                continue;
            }
            let [name, mirror, _, pin_number, x, y, padstack, refdes, rotation, _] = cols.map(|col| &cells[col]);
            let owner: &Bytes = if refdes.is_empty() { name } else { refdes };
            self.pins.entry(owner.clone()).or_default().entry(pin_number.clone()).or_insert_with(|| Pin {
                name: name.clone(),
                mirror: mirror == b"YES",
                pin_number: pin_number.clone(),
                pin_x: ki_round(read_double(x) * scale_factor),
                pin_y: -ki_round(read_double(y) * scale_factor),
                padstack: padstack.clone(),
                refdes: refdes.clone(),
                rotation: read_double(rotation),
            });
        }
        Ok(())
    }

    pub fn process_nets(&mut self, section: &Section, _scale_factor: f64) -> IoResult<()> {
        let cols = section.columns(["NETNAME", "REFDES", "PINNUMBER", "PINNAME", "PINGROUND", "PINPOWER"])?;
        for (at, cells) in section.rows() {
            if !self.row_fits(section, at, cells) {
                continue;
            }
            let [name, refdes, pin_number, ..] = cols.map(|col| &cells[col]);
            self.pin_nets.entry((refdes.clone(), pin_number.clone())).or_insert_with(|| name.clone());
            self.netnames.insert(name.clone());
        }
        Ok(())
    }
}
