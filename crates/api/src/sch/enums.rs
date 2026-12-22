// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) eeschema/api/api_sch_enums.cpp, with the text, stroke and
// fill enums of common/api/api_enums.cpp for the schematic model.

use kelvin_engine::sch::common::{FillType, HAlign, LineStyle, VAlign};
use kelvin_engine::sch::label::{LabelShape, SpinStyle};
use kelvin_engine::sch::lib_symbol::{PinOrientation, PinShape, PinType, PowerKind};
use kelvin_engine::sch::sheet::SheetSide;

use crate::kiapi::common::types as ct;
use crate::kiapi::schematic::types as st;

macro_rules! to_proto {
    ($name:ident, $model:ident, $proto:path, { $($from:ident => $to:ident),+ $(,)? }) => {
        pub(super) fn $name(value: $model) -> i32 {
            use $proto as P;
            (match value {
                $($model::$from => P::$to),+
            }) as i32
        }
    };
}

macro_rules! from_proto {
    ($name:ident, $model:ident, $proto:path, $unknown:ident, { $($from:ident => $to:ident),+ $(,)? }) => {
        pub(super) fn $name(value: i32) -> $model {
            use $proto as P;
            match P::try_from(value) {
                $(Ok(P::$from) => $model::$to,)+
                _ => $model::$unknown,
            }
        }
    };
}

to_proto!(label_shape, LabelShape, st::SchematicLabelShape, {
    Input => SlshInput, Output => SlshOutput, Bidi => SlshBidi, TriState => SlshTristate, Unspecified => SlshPassive,
    Dot => SlshDot, Round => SlshCircle, Diamond => SlshDiamond, Rectangle => SlshRectangle,
});
to_proto!(spin_style, SpinStyle, st::SchematicLabelSpinStyle, { Left => SlssLeft, Up => SlssUp, Right => SlssRight, Bottom => SlssBottom });
to_proto!(sheet_side, SheetSide, st::SheetSide, { Left => ShsLeft, Right => ShsRight, Top => ShsTop, Bottom => ShsBottom });
to_proto!(symbol_type, PowerKind, st::SchematicSymbolType, { Normal => SstNormal, Global => SstGlobalPower, Local => SstLocalPower });
to_proto!(pin_orientation, PinOrientation, st::SchematicPinOrientation, { Right => SpoRight, Left => SpoLeft, Up => SpoUp, Down => SpoDown });
to_proto!(pin_shape, PinShape, st::SchematicPinShape, {
    Line => SpsLine, Inverted => SpsInverted, Clock => SpsClock, InvertedClock => SpsInvertedClock, InputLow => SpsInputLow,
    ClockLow => SpsClockLow, OutputLow => SpsOutputLow, FallingEdgeClock => SpsFallingEdgeClock, NonLogic => SpsNonlogic,
});
to_proto!(pin_type, PinType, ct::ElectricalPinType, {
    Input => EptInput, Output => EptOutput, Bidi => EptBidirectional, TriState => EptTristate, Passive => EptPassive, Nic => EptFree,
    Unspecified => EptUnspecified, PowerIn => EptPowerInput, PowerOut => EptPowerOutput, OpenCollector => EptOpenCollector,
    OpenEmitter => EptOpenEmitter, Nc => EptNoConnect,
});
to_proto!(h_align, HAlign, ct::HorizontalAlignment, { Left => HaLeft, Center => HaCenter, Right => HaRight });
to_proto!(v_align, VAlign, ct::VerticalAlignment, { Top => VaTop, Center => VaCenter, Bottom => VaBottom });
to_proto!(line_style, LineStyle, ct::StrokeLineStyle, {
    Default => SlsDefault, Solid => SlsSolid, Dash => SlsDash, Dot => SlsDot, DashDot => SlsDashdot, DashDotDot => SlsDashdotdot,
});
to_proto!(fill_type, FillType, ct::GraphicFillType, {
    None => GftUnfilled, Outline => GftFilled, Background => GftFilledWithBackgroundBodyColor, Color => GftFilledWithColor,
    Hatch => GftHatch, ReverseHatch => GftReverseHatch, CrossHatch => GftCrossHatch,
});

from_proto!(to_label_shape, LabelShape, st::SchematicLabelShape, Unspecified, {
    SlshInput => Input, SlshOutput => Output, SlshBidi => Bidi, SlshTristate => TriState, SlshPassive => Unspecified,
    SlshDot => Dot, SlshCircle => Round, SlshDiamond => Diamond, SlshRectangle => Rectangle,
});
from_proto!(to_spin_style, SpinStyle, st::SchematicLabelSpinStyle, Left, {
    SlssLeft => Left, SlssUp => Up, SlssRight => Right, SlssBottom => Bottom,
});
from_proto!(to_sheet_side, SheetSide, st::SheetSide, Left, {
    ShsLeft => Left, ShsRight => Right, ShsTop => Top, ShsBottom => Bottom,
});
from_proto!(to_symbol_type, PowerKind, st::SchematicSymbolType, Normal, {
    SstNormal => Normal, SstGlobalPower => Global, SstLocalPower => Local,
});
from_proto!(to_pin_orientation, PinOrientation, st::SchematicPinOrientation, Left, {
    SpoRight => Right, SpoLeft => Left, SpoUp => Up, SpoDown => Down,
});
from_proto!(to_pin_shape, PinShape, st::SchematicPinShape, Line, {
    SpsLine => Line, SpsInverted => Inverted, SpsClock => Clock, SpsInvertedClock => InvertedClock, SpsInputLow => InputLow,
    SpsClockLow => ClockLow, SpsOutputLow => OutputLow, SpsFallingEdgeClock => FallingEdgeClock, SpsNonlogic => NonLogic,
});
from_proto!(to_pin_type, PinType, ct::ElectricalPinType, Unspecified, {
    EptInput => Input, EptOutput => Output, EptBidirectional => Bidi, EptTristate => TriState, EptPassive => Passive,
    EptFree => Nic, EptUnspecified => Unspecified, EptPowerInput => PowerIn, EptPowerOutput => PowerOut,
    EptOpenCollector => OpenCollector, EptOpenEmitter => OpenEmitter, EptNoConnect => Nc,
});
from_proto!(to_h_align, HAlign, ct::HorizontalAlignment, Center, {
    HaLeft => Left, HaCenter => Center, HaRight => Right,
});
from_proto!(to_v_align, VAlign, ct::VerticalAlignment, Center, {
    VaTop => Top, VaCenter => Center, VaBottom => Bottom,
});
from_proto!(to_line_style, LineStyle, ct::StrokeLineStyle, Default, {
    SlsDefault => Default, SlsSolid => Solid, SlsDash => Dash, SlsDot => Dot, SlsDashdot => DashDot,
    SlsDashdotdot => DashDotDot,
});
from_proto!(to_fill_type, FillType, ct::GraphicFillType, None, {
    GftUnfilled => None, GftFilled => Outline, GftFilledWithBackgroundBodyColor => Background, GftFilledWithColor => Color,
    GftHatch => Hatch, GftReverseHatch => ReverseHatch, GftCrossHatch => CrossHatch,
});
