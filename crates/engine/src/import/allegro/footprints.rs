// Port of KiCad 10.0.8 pcbnew/pcb_io/allegro/allegro_builder.cpp: getFpInstRef, buildFootprint and the footprint loop of BuildBoard.

use crate::pcb::footprint::Footprint;
use crate::pcb::footprint_flip::flip_footprint;
use crate::pcb::footprint_rotate::rotate_footprint;
use crate::pcb::item::Drawing;
use crate::pcb::layer::{B_CRTYD, F_CRTYD};
use crate::pcb::shape::FillType;
use crate::pcb::text::{Field, FieldId, Text};
use crate::pcb::trigo::ANGLE_180;

use super::block_types::{Block, FootprintInst};
use super::builder::{data_as, from_millidegrees, Builder, R};
use super::layers::{layer_is_zone, try_layer_from_block};
use super::structs::{layer_class, subclass};
use super::walker::WalkNext;

fn field_mut(footprint: &mut Footprint, id: FieldId) -> &mut Field {
    footprint.fields.iter_mut().find(|field| field.id == id).expect("mandatory fields exist")
}

fn push_user_field(footprint: &mut Footprint, text: Text, name: &str, visible: bool) {
    let mut text = text;
    text.base.visible = visible;
    let ordinal = footprint.next_field_ordinal();
    footprint.fields.push(Field { text, id: FieldId::User, ordinal, name: name.to_string() });
}

impl<'a> Builder<'a> {
    fn get_fp_inst_ref(&mut self, instance: &FootprintInst) -> Option<&'a Block> {
        let mut ref_key = instance.inst_ref;
        if ref_key == 0 {
            ref_key = instance.inst_ref_16x;
        }
        if ref_key == 0 {
            return None;
        }
        self.expect_block(ref_key, 0x07)
    }

    fn flip_left_right(&self, footprint: &mut Footprint) {
        flip_footprint(self.board, footprint);
        rotate_footprint(footprint, ANGLE_180, self.board.design.max_error);
    }

    fn build_footprint(&mut self, block: &Block) -> R<Footprint> {
        let instance = data_as!(block, FootprintInst);
        let mut footprint = Footprint::new();
        let component_instance = self.get_fp_inst_ref(instance);
        let back_side = instance.layer != 0;

        let mut ref_des = String::new();
        if let Some(component_block) = component_instance {
            let component = data_as!(component_block, ComponentInst);
            ref_des = self.db.string(component.ref_des_str_ptr);
            if ref_des.is_empty() {
                self.warn(&format!("Empty ref des for 0x2D key {:#010x}", block.key));
            }
        }
        field_mut(&mut footprint, FieldId::Reference).text.base.text = ref_des;
        field_mut(&mut footprint, FieldId::Reference).text.base.visible = false;

        let footprint_pos = self.scale_point(instance.coord_x, instance.coord_y);
        footprint.set_position(footprint_pos);

        for pad_block in self.walk_with(instance.first_pad_ptr, block.key, WalkNext::PadInFootprint)? {
            let placed = data_as!(pad_block, PlacedPad);
            let net_assignment = self.expect_block(placed.net_ptr, 0x04);
            let Some(pad_info_block) = self.expect_block(placed.pad_ptr, 0x0D) else { continue };
            let pad_info = data_as!(pad_info_block, PadDef);
            let Some(padstack_block) = self.expect_block(pad_info.pad_stack, 0x1C) else { continue };
            let padstack = data_as!(padstack_block, Padstack);

            let mut net_code = 0;
            if let Some(assignment_block) = net_assignment {
                let assignment = data_as!(assignment_block, NetAssignment);
                if let Some(&code) = self.net_cache.get(&assignment.net) {
                    net_code = code;
                }
            }
            let pad_name = self.db.string(pad_info.name_str_id);
            let local_pos = self.scale_point(pad_info.coords_x, pad_info.coords_y);
            let local_rotation = from_millidegrees(pad_info.rotation);
            let mut pad = self.build_pad_items(padstack, &pad_name, net_code);
            pad.set_orientation(local_rotation + footprint.orient);
            pad.pos = footprint_pos + local_pos;
            footprint.pads.push(pad);
        }

        let rotation = from_millidegrees(instance.rotation);
        if back_side {
            self.flip_left_right(&mut footprint);
        }
        rotate_footprint(&mut footprint, rotation, self.board.design.max_error);
        for graphics_block in self.walk(instance.graphic_ptr, block.key) {
            if graphics_block.block_type == 0x14 {
                for shape in self.build_shapes(graphics_block)? {
                    footprint.drawings.push(Drawing::Shape(shape));
                }
            } else {
                self.warn(&format!("Unexpected type in graphics list: {:#04x}", graphics_block.block_type));
            }
        }

        let mut value_field_set = false;
        for text_block in self.walk(instance.text_ptr, block.key) {
            if text_block.block_type != 0x30 {
                continue;
            }
            let wrapper = data_as!(text_block, StrWrapper);
            let Some(mut text) = self.build_pcb_text(wrapper, text_block.key) else { continue };
            let text_class = wrapper.layer.class;
            let text_subclass = wrapper.layer.subclass;
            let is_silk = text_subclass == subclass::SILKSCREEN_TOP || text_subclass == subclass::SILKSCREEN_BOTTOM;
            let is_assembly = text_subclass == subclass::ASSEMBLY_TOP || text_subclass == subclass::ASSEMBLY_BOTTOM;

            if text_class == layer_class::REF_DES && is_silk {
                if text.base.text.chars().next().is_some_and(|first| !first.is_alphabetic()) {
                    text.base.text = format!("UNK{}", text.base.text);
                }
                field_mut(&mut footprint, FieldId::Reference).text = text;
            } else if text_class == layer_class::REF_DES && is_assembly {
                text.base.text = "${REFERENCE}".to_string();
                push_user_field(&mut footprint, text, "Ref Des", false);
            } else if text_class == layer_class::COMPONENT_VALUE && is_assembly {
                if !value_field_set {
                    let field = field_mut(&mut footprint, FieldId::Value);
                    field.text = text;
                    field.text.base.visible = false;
                    value_field_set = true;
                } else {
                    push_user_field(&mut footprint, text, "Component Value", false);
                }
            } else if text_class == layer_class::DEVICE_TYPE {
                push_user_field(&mut footprint, text, "Device Type", !is_assembly);
            } else if text_class == layer_class::TOLERANCE {
                push_user_field(&mut footprint, text, "Tolerance", is_silk);
            } else if text_class == layer_class::USER_PART_NUMBER {
                push_user_field(&mut footprint, text, "User Part Number", is_silk);
            } else if text_class == layer_class::COMPONENT_VALUE && is_silk {
                push_user_field(&mut footprint, text, "Component Value", true);
            } else {
                footprint.drawings.push(Drawing::Text(Box::new(text)));
            }
        }

        for assembly_block in self.walk(instance.assembly_ptr, block.key) {
            footprint.drawings.extend(self.build_graphic_items(assembly_block)?);
        }

        for area_block in self.walk(instance.areas_ptr, block.key) {
            let is_zone = try_layer_from_block(area_block).is_some_and(layer_is_zone);
            if is_zone {
                if let Some((zone, _)) = self.build_zone(area_block, &[]) {
                    footprint.zones.push(zone);
                }
            } else {
                for mut item in self.build_graphic_items(area_block)? {
                    if let Drawing::Shape(shape) = &mut item && shape.layer != F_CRTYD && shape.layer != B_CRTYD {
                        shape.base.fill = FillType::FilledShape;
                    }
                    footprint.drawings.push(item);
                }
            }
        }
        Ok(footprint)
    }

    pub fn create_footprints(&mut self) -> R<()> {
        let list = self.db.header.ll_0x2b;
        for container in self.walk(list.head, list.tail) {
            if container.block_type != 0x2B {
                continue;
            }
            let definition = data_as!(container, FootprintDef);
            for instance_block in self.walk(definition.first_inst_ptr, container.key) {
                if instance_block.block_type != 0x2D {
                    self.error(&format!("Unexpected object of type {:#04x} found in footprint {:#010x}", instance_block.block_type, container.key));
                    continue;
                }
                let footprint = self.build_footprint(instance_block)?;
                self.board.footprints.push(footprint.into());
            }
        }
        Ok(())
    }
}
