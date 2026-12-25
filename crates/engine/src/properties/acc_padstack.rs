// Port of KiCad 10.0.8 pcbnew/pad.h, pcbnew/pcb_track.h, pcbnew/padstack.cpp: the getters and setters that PAD and PCB_VIA share through their padstack: backdrill and post-machining.

use crate::pcb::layer::PcbLayerId;
use crate::pcb::padstack::{Padstack, PostMachining, PostMachiningMode};
use crate::pcb::padstack_backdrill::BackdrillMode;

use super::access::*;
use super::core::Accessor;
use super::item::{ItemMut, ItemRef};
use super::value::Value;

fn padstack_of<'a>(item: &'a ItemRef) -> &'a Padstack {
    match item {
        ItemRef::Pad(p) => &p.padstack,
        ItemRef::Via(v) => &v.padstack,
        _ => wrong_item(),
    }
}

fn padstack_mut<'a>(item: &'a mut ItemMut) -> &'a mut Padstack {
    match item {
        ItemMut::Pad(p) => &mut p.padstack,
        ItemMut::Via(v) => &mut v.padstack,
        _ => wrong_item(),
    }
}

fn backdrill_mode_value(mode: BackdrillMode) -> i32 {
    match mode {
        BackdrillMode::NoBackdrill => 0,
        BackdrillMode::BackdrillBottom => 1,
        BackdrillMode::BackdrillTop => 2,
        BackdrillMode::BackdrillBoth => 3,
    }
}

fn backdrill_mode_from(value: i32) -> BackdrillMode {
    match value {
        1 => BackdrillMode::BackdrillBottom,
        2 => BackdrillMode::BackdrillTop,
        3 => BackdrillMode::BackdrillBoth,
        _ => BackdrillMode::NoBackdrill,
    }
}

fn machining_mode_value(mode: Option<PostMachiningMode>) -> i32 {
    match mode {
        None => 1,
        Some(PostMachiningMode::Counterbore) => 2,
        Some(PostMachiningMode::Countersink) => 3,
    }
}

fn machining_mode_from(value: i32) -> Option<PostMachiningMode> {
    match value {
        2 => Some(PostMachiningMode::Counterbore),
        3 => Some(PostMachiningMode::Countersink),
        _ => None,
    }
}

pub fn backdrill(name: &str) -> Option<Accessor> {
    macro_rules! side {
        ($top:expr, $size:expr) => {
            match $size {
                true => read_write(
                    |_, i| Ok(Value::OptInt(padstack_of(i).backdrill_size($top))),
                    |_, i, v| {
                        padstack_mut(i).set_backdrill_size($top, opt_int(v));
                        Ok(())
                    },
                ),
                false => read_write(
                    |_, i| Ok(Value::Enum(padstack_of(i).backdrill_end_layer($top).0)),
                    |_, i, v| {
                        padstack_mut(i).set_backdrill_end_layer($top, PcbLayerId(int(v)));
                        Ok(())
                    },
                ),
            }
        };
    }
    match name {
        "Backdrill Mode" => read_write(
            |_, i| Ok(Value::Enum(backdrill_mode_value(padstack_of(i).backdrill_mode()))),
            |_, i, v| {
                padstack_mut(i).set_backdrill_mode(backdrill_mode_from(int(v)));
                Ok(())
            },
        ),
        "Bottom Backdrill Size" => side!(false, true),
        "Bottom Backdrill Must-Cut" => side!(false, false),
        "Top Backdrill Size" => side!(true, true),
        "Top Backdrill Must-Cut" => side!(true, false),
        _ => None,
    }
}

enum Field {
    Mode,
    Size,
    Depth,
    Angle,
}

fn machining(front: bool, field: Field) -> Option<Accessor> {
    fn props(front: bool, padstack: &Padstack) -> &PostMachining {
        if front { &padstack.front_post_machining } else { &padstack.back_post_machining }
    }
    macro_rules! face {
        ($front:expr) => {
            match field {
                Field::Mode => read_write(
                    |_, i| Ok(Value::Enum(machining_mode_value(props($front, padstack_of(i)).mode))),
                    |_, i, v| {
                        let padstack = padstack_mut(i);
                        let target = if $front { &mut padstack.front_post_machining } else { &mut padstack.back_post_machining };
                        target.mode = machining_mode_from(int(v));
                        Ok(())
                    },
                ),
                Field::Size => read_write(
                    |_, i| Ok(Value::Int(props($front, padstack_of(i)).size)),
                    |_, i, v| {
                        let padstack = padstack_mut(i);
                        let target = if $front { &mut padstack.front_post_machining } else { &mut padstack.back_post_machining };
                        target.size = int(v);
                        Ok(())
                    },
                ),
                Field::Depth => read_write(
                    |_, i| Ok(Value::Int(props($front, padstack_of(i)).depth)),
                    |_, i, v| {
                        let padstack = padstack_mut(i);
                        let target = if $front { &mut padstack.front_post_machining } else { &mut padstack.back_post_machining };
                        target.depth = int(v);
                        Ok(())
                    },
                ),
                Field::Angle => read_write(
                    |_, i| Ok(Value::Int(props($front, padstack_of(i)).angle)),
                    |_, i, v| {
                        let padstack = padstack_mut(i);
                        let target = if $front { &mut padstack.front_post_machining } else { &mut padstack.back_post_machining };
                        target.angle = int(v);
                        Ok(())
                    },
                ),
            }
        };
    }
    if front { face!(true) } else { face!(false) }
}

pub fn pad_post_machining(name: &str) -> Option<Accessor> {
    match name {
        "Top Post-machining" => machining(true, Field::Mode),
        "Top Post-machining Size" => machining(true, Field::Size),
        "Top Counterbore Depth" => machining(true, Field::Depth),
        "Top Countersink Angle" => machining(true, Field::Angle),
        "Bottom Post-machining" => machining(false, Field::Mode),
        "Bottom Post-machining Size" => machining(false, Field::Size),
        "Bottom Counterbore Depth" => machining(false, Field::Depth),
        "Bottom Countersink Angle" => machining(false, Field::Angle),
        _ => None,
    }
}

pub fn via_post_machining(name: &str) -> Option<Accessor> {
    match name {
        "Front Post-machining" => machining(true, Field::Mode),
        "Front Post-machining Size" => machining(true, Field::Size),
        "Front Post-machining Depth" => machining(true, Field::Depth),
        "Front Post-machining Angle" => machining(true, Field::Angle),
        "Back Post-machining" => machining(false, Field::Mode),
        "Back Post-machining Size" => machining(false, Field::Size),
        "Back Post-machining Depth" => machining(false, Field::Depth),
        "Back Post-machining Angle" => machining(false, Field::Angle),
        _ => None,
    }
}
