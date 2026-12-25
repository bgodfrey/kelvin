from kipy.proto.board import board_types_pb2 as proto
from kipy.proto.common.types import base_types_pb2 as base

from . import _constants as C
from . import _wire
from ._geometry import EDA_ANGLE, VECTOR2I, KiROUND
from ._layer_ids import IsBackLayer, IsFrontLayer, IsNonCopperLayer
from ._layers import layer_from_proto, layer_to_proto
from ._structs import SwigPyObject

PAD_SHAPE_TO_PROTO = {
    C.PAD_SHAPE_CIRCLE: proto.PadStackShape.PSS_CIRCLE,
    C.PAD_SHAPE_RECT: proto.PadStackShape.PSS_RECTANGLE,
    C.PAD_SHAPE_OVAL: proto.PadStackShape.PSS_OVAL,
    C.PAD_SHAPE_TRAPEZOID: proto.PadStackShape.PSS_TRAPEZOID,
    C.PAD_SHAPE_ROUNDRECT: proto.PadStackShape.PSS_ROUNDRECT,
    C.PAD_SHAPE_CHAMFERED_RECT: proto.PadStackShape.PSS_CHAMFEREDRECT,
    C.PAD_SHAPE_CUSTOM: proto.PadStackShape.PSS_CUSTOM,
}
PAD_SHAPE_FROM_PROTO = {value: key for key, value in PAD_SHAPE_TO_PROTO.items()}
MODE_TO_PROTO = {0: proto.PadStackType.PST_NORMAL, 1: proto.PadStackType.PST_FRONT_INNER_BACK, 2: proto.PadStackType.PST_CUSTOM}
MODE_FROM_PROTO = {value: key for key, value in MODE_TO_PROTO.items()}
DRILL_SHAPE_TO_PROTO = {C.PAD_DRILL_SHAPE_CIRCLE: proto.DrillShape.DS_CIRCLE, C.PAD_DRILL_SHAPE_OBLONG: proto.DrillShape.DS_OBLONG, C.PAD_DRILL_SHAPE_UNDEFINED: proto.DrillShape.DS_UNDEFINED}
DRILL_SHAPE_FROM_PROTO = {value: key for key, value in DRILL_SHAPE_TO_PROTO.items()}
UNCONNECTED_TO_PROTO = {
    C.UNCONNECTED_LAYER_MODE_KEEP_ALL: proto.UnconnectedLayerRemoval.ULR_KEEP,
    C.UNCONNECTED_LAYER_MODE_REMOVE_ALL: proto.UnconnectedLayerRemoval.ULR_REMOVE,
    C.UNCONNECTED_LAYER_MODE_REMOVE_EXCEPT_START_AND_END: proto.UnconnectedLayerRemoval.ULR_REMOVE_EXCEPT_START_AND_END,
    C.UNCONNECTED_LAYER_MODE_START_END_ONLY: proto.UnconnectedLayerRemoval.ULR_START_END_ONLY,
}
UNCONNECTED_FROM_PROTO = {value: key for key, value in UNCONNECTED_TO_PROTO.items()}
ZONE_CONNECTION_TO_PROTO = {
    C.ZONE_CONNECTION_INHERITED: proto.ZoneConnectionStyle.ZCS_INHERITED,
    C.ZONE_CONNECTION_NONE: proto.ZoneConnectionStyle.ZCS_NONE,
    C.ZONE_CONNECTION_THERMAL: proto.ZoneConnectionStyle.ZCS_THERMAL,
    C.ZONE_CONNECTION_FULL: proto.ZoneConnectionStyle.ZCS_FULL,
    C.ZONE_CONNECTION_THT_THERMAL: proto.ZoneConnectionStyle.ZCS_PTH_THERMAL,
}
ZONE_CONNECTION_FROM_PROTO = {value: key for key, value in ZONE_CONNECTION_TO_PROTO.items()}
POST_MACHINING_TO_PROTO = {
    C.PAD_DRILL_POST_MACHINING_MODE_NOT_POST_MACHINED: proto.ViaDrillPostMachiningMode.VDPM_NOT_POST_MACHINED,
    C.PAD_DRILL_POST_MACHINING_MODE_COUNTERBORE: proto.ViaDrillPostMachiningMode.VDPM_COUNTERBORE,
    C.PAD_DRILL_POST_MACHINING_MODE_COUNTERSINK: proto.ViaDrillPostMachiningMode.VDPM_COUNTERSINK,
}
POST_MACHINING_FROM_PROTO = {value: key for key, value in POST_MACHINING_TO_PROTO.items()}

ALL_LAYERS = C.F_Cu
INNER_LAYERS = C.In1_Cu
RECT_CHAMFER_TOP_LEFT = 1
RECT_CHAMFER_TOP_RIGHT = 2
RECT_CHAMFER_BOTTOM_LEFT = 4
RECT_CHAMFER_BOTTOM_RIGHT = 8


class _Shape:
    def __init__(self):
        self.shape = C.PAD_SHAPE_CIRCLE
        self.anchor_shape = C.PAD_SHAPE_RECT
        self.size = VECTOR2I(0, 0)
        self.offset = VECTOR2I(0, 0)
        self.round_rect_radius_ratio = 0.0
        self.chamfered_rect_ratio = 0.0
        self.chamfered_rect_positions = 0
        self.trapezoid_delta_size = VECTOR2I(0, 0)

    def key(self):
        return (self.shape, self.anchor_shape, self.size.x, self.size.y, self.offset.x, self.offset.y, self.round_rect_radius_ratio, self.chamfered_rect_ratio, self.chamfered_rect_positions, self.trapezoid_delta_size.x, self.trapezoid_delta_size.y)


class _Copper:
    def __init__(self):
        self.shape = _Shape()
        self.zone_connection = None
        self.thermal_spoke_width = None
        self.thermal_spoke_angle = None
        self.thermal_gap = None
        self.clearance = None
        self.custom_shapes = []


class _Mask:
    def __init__(self):
        self.solder_mask_margin = None
        self.solder_paste_margin = None
        self.solder_paste_margin_ratio = None
        self.has_solder_mask = None
        self.has_solder_paste = None
        self.has_covering = None
        self.has_plugging = None

    def key(self):
        return tuple(vars(self).values())


class _Drill:
    def __init__(self, shape=C.PAD_DRILL_SHAPE_UNDEFINED, start=C.UNDEFINED_LAYER, end=C.UNDEFINED_LAYER):
        self.size = VECTOR2I(0, 0)
        self.shape = shape
        self.start = start
        self.end = end
        self.is_filled = None
        self.is_capped = None

    def key(self):
        return (self.size.x, self.size.y, self.shape, self.start, self.end, self.is_filled, self.is_capped)


class _PostMachining:
    def __init__(self):
        self.mode = None
        self.size = 0
        self.depth = 0
        self.angle = 0

    def key(self):
        return (self.mode, self.size, self.depth, self.angle)


class _Model:
    def __init__(self):
        from ._lset import LSET

        self.mode = 0
        self.layer_set = LSET()
        self.custom_name = None
        self.orientation = EDA_ANGLE(0.0)
        self.copper = {ALL_LAYERS: _Copper()}
        self.front = _Mask()
        self.back = _Mask()
        self.unconnected = C.UNCONNECTED_LAYER_MODE_KEEP_ALL
        self.custom_shape_in_zone = C.CUSTOM_SHAPE_ZONE_MODE_OUTLINE
        self.drill = _Drill(C.PAD_DRILL_SHAPE_CIRCLE, C.F_Cu, C.B_Cu)
        self.secondary = _Drill()
        self.tertiary = _Drill()
        self.front_post = _PostMachining()
        self.back_post = _PostMachining()
        props = self.copper[ALL_LAYERS]
        props.zone_connection = C.ZONE_CONNECTION_INHERITED
        props.thermal_spoke_angle = EDA_ANGLE(45.0)

    def copy(self):
        import copy

        return copy.deepcopy(self)

    def copper_for(self, layer, create=False):
        mode, props = self.mode, self.copper
        if mode == 0:
            return props.setdefault(ALL_LAYERS, _Copper())
        if mode == 1:
            key = C.F_Cu if IsFrontLayer(layer) else (C.B_Cu if IsBackLayer(layer) else INNER_LAYERS)
            return props.setdefault(key, _Copper())
        if create:
            return props.setdefault(layer, _Copper())
        if IsFrontLayer(layer) and C.F_Cu in props:
            return props[C.F_Cu]
        if IsBackLayer(layer) and C.B_Cu in props:
            return props[C.B_Cu]
        if layer in props:
            return props[layer]
        if ALL_LAYERS in props:
            return props[ALL_LAYERS]
        return next(iter(props.values()))

    def unique_layers(self):
        if self.mode == 0:
            return [ALL_LAYERS]
        if self.mode == 1:
            return [C.F_Cu, INNER_LAYERS, C.B_Cu]
        return list(self.copper)

    def effective_layer(self, layer):
        if self.mode == 0:
            return ALL_LAYERS
        if self.mode == 1 or IsNonCopperLayer(layer):
            candidate = C.F_Cu if IsFrontLayer(layer) else (C.B_Cu if IsBackLayer(layer) else INNER_LAYERS)
            if self.mode == 1 or candidate in self.copper:
                return candidate
        if layer in self.copper:
            return layer
        if ALL_LAYERS in self.copper:
            return ALL_LAYERS
        return next(iter(self.copper))

    def outer(self, layer):
        return self.back if IsBackLayer(layer) and not IsFrontLayer(layer) else self.front

    def mask_for(self, layer):
        if IsFrontLayer(layer):
            return self.front
        if IsBackLayer(layer):
            return self.back
        return self.front

    def find_backdrill(self, top):
        side = C.F_Cu if top else C.B_Cu
        for drill in (self.secondary, self.tertiary):
            if drill.size.x > 0 and drill.start == side:
                return drill
        return None

    def backdrill_slot(self, top):
        existing = self.find_backdrill(top)
        if existing is not None:
            return existing
        home, other = (self.secondary, self.tertiary) if top else (self.tertiary, self.secondary)
        other_side = C.B_Cu if top else C.F_Cu
        if home.size.x > 0 and home.start == other_side:
            return other
        return home

    def clear_backdrill(self, top):
        side = C.F_Cu if top else C.B_Cu
        for drill in (self.secondary, self.tertiary):
            if drill.start == side:
                drill.size = VECTOR2I(0, 0)


def _optional_flag(value, true_value, false_value):
    if value == true_value:
        return True
    if value == false_value:
        return False
    return None


def _unpack_post_machining(message):
    result = _PostMachining()
    result.mode = POST_MACHINING_FROM_PROTO.get(message.mode)
    result.size, result.depth, result.angle = message.size, message.depth, message.angle
    return result


def _unpack_drill(message, drill):
    drill.size = VECTOR2I(message.diameter.x_nm, message.diameter.y_nm)
    drill.start = layer_from_proto(message.start_layer)
    drill.end = layer_from_proto(message.end_layer)
    drill.shape = DRILL_SHAPE_FROM_PROTO.get(message.shape, C.PAD_DRILL_SHAPE_UNDEFINED)
    drill.is_capped = _optional_flag(message.capped, proto.ViaDrillCappingMode.VDCM_CAPPED, proto.ViaDrillCappingMode.VDCM_UNCAPPED)
    drill.is_filled = _optional_flag(message.filled, proto.ViaDrillFillingMode.VDFM_FILLED, proto.ViaDrillFillingMode.VDFM_UNFILLED)


def _unpack_copper_layer(model, message):
    from ._items import wrap

    layer = layer_from_proto(message.layer)
    if model.mode == 0 and layer != ALL_LAYERS:
        return False
    if model.mode == 1 and layer not in (C.F_Cu, INNER_LAYERS, C.B_Cu):
        return False
    props = model.copper_for(layer, create=True)
    shape = props.shape
    shape.size = VECTOR2I(max(message.size.x_nm, 0), max(message.size.y_nm, 0))
    shape.shape = PAD_SHAPE_FROM_PROTO.get(message.shape, C.PAD_SHAPE_CIRCLE)
    shape.offset = VECTOR2I(message.offset.x_nm, message.offset.y_nm)
    shape.anchor_shape = PAD_SHAPE_FROM_PROTO.get(message.custom_anchor_shape, C.PAD_SHAPE_CIRCLE)
    shape.chamfered_rect_ratio = message.chamfer_ratio
    shape.round_rect_radius_ratio = message.corner_rounding_ratio
    if message.HasField("trapezoid_delta"):
        shape.trapezoid_delta_size = VECTOR2I(message.trapezoid_delta.x_nm, message.trapezoid_delta.y_nm)
    corners = message.chamfered_corners
    shape.chamfered_rect_positions |= (RECT_CHAMFER_TOP_LEFT if corners.top_left else 0) | (RECT_CHAMFER_TOP_RIGHT if corners.top_right else 0) | (RECT_CHAMFER_BOTTOM_LEFT if corners.bottom_left else 0) | (RECT_CHAMFER_BOTTOM_RIGHT if corners.bottom_right else 0)
    props.custom_shapes = [wrapped for wrapped in (wrap(shape_message, None) for shape_message in message.custom_shapes) if wrapped is not None]
    return True


def _unpack_outer(message, mask):
    mask.has_solder_mask = _optional_flag(message.solder_mask_mode, proto.SolderMaskMode.SMM_MASKED, proto.SolderMaskMode.SMM_UNMASKED)
    mask.has_covering = _optional_flag(message.covering_mode, proto.ViaCoveringMode.VCM_COVERED, proto.ViaCoveringMode.VCM_UNCOVERED)
    mask.has_plugging = _optional_flag(message.plugging_mode, proto.ViaPluggingMode.VPM_PLUGGED, proto.ViaPluggingMode.VPM_UNPLUGGED)
    mask.has_solder_paste = _optional_flag(message.solder_paste_mode, proto.SolderPasteMode.SPM_PASTE, proto.SolderPasteMode.SPM_NO_PASTE)
    mask.solder_mask_margin = message.solder_mask_settings.solder_mask_margin.value_nm if message.HasField("solder_mask_settings") and message.solder_mask_settings.HasField("solder_mask_margin") else None
    paste = message.solder_paste_settings
    has_paste = message.HasField("solder_paste_settings")
    mask.solder_paste_margin = paste.solder_paste_margin.value_nm if has_paste and paste.HasField("solder_paste_margin") else None
    mask.solder_paste_margin_ratio = paste.solder_paste_margin_ratio.value if has_paste and paste.HasField("solder_paste_margin_ratio") else None


CUSTOM_ZONE_FIELD = 14
CUSTOM_NAME_FIELD = 15


def unpack(message):
    from ._lset import LSET

    model = _Model()
    model.mode = MODE_FROM_PROTO.get(message.type, 0)
    model.layer_set = LSET._from([layer_from_proto(layer) for layer in message.layers])
    model.orientation = EDA_ANGLE(message.angle.value_degrees)
    for number, _, value, _ in _wire.fields(message.SerializeToString()):
        if number == CUSTOM_ZONE_FIELD:
            model.custom_shape_in_zone = value
        elif number == CUSTOM_NAME_FIELD:
            model.custom_name = value.decode("utf-8") or None
    drill = message.drill
    _unpack_drill(drill, model.drill)
    if message.HasField("front_post_machining"):
        model.front_post = _unpack_post_machining(message.front_post_machining)
    if message.HasField("back_post_machining"):
        model.back_post = _unpack_post_machining(message.back_post_machining)
    for name, target in (("secondary_drill", model.secondary), ("tertiary_drill", model.tertiary)):
        if message.HasField(name):
            _unpack_drill(getattr(message, name), target)
    for layer in message.copper_layers:
        if not _unpack_copper_layer(model, layer):
            break
    base_props = model.copper_for(ALL_LAYERS)
    base_props.thermal_gap = None
    base_props.thermal_spoke_width = None
    if message.HasField("zone_settings"):
        settings = message.zone_settings
        base_props.zone_connection = ZONE_CONNECTION_FROM_PROTO.get(settings.zone_connection, C.ZONE_CONNECTION_INHERITED)
        if settings.HasField("thermal_spokes"):
            spokes = settings.thermal_spokes
            if spokes.HasField("gap"):
                base_props.thermal_gap = spokes.gap.value_nm
            if spokes.HasField("width"):
                base_props.thermal_spoke_width = spokes.width.value_nm
            model.copper_for(C.F_Cu).thermal_spoke_angle = EDA_ANGLE(spokes.angle.value_degrees)
    else:
        base_props.zone_connection = C.ZONE_CONNECTION_INHERITED
        base_props.thermal_spoke_angle = default_spoke_angle(model, C.F_Cu)
    model.unconnected = UNCONNECTED_FROM_PROTO.get(message.unconnected_layer_removal, C.UNCONNECTED_LAYER_MODE_KEEP_ALL)
    _unpack_outer(message.front_outer_layers, model.front)
    _unpack_outer(message.back_outer_layers, model.back)
    return model


def _pack_drill(drill, message):
    message.diameter.x_nm, message.diameter.y_nm = drill.size.x, drill.size.y
    message.start_layer = layer_to_proto(drill.start)
    message.end_layer = layer_to_proto(drill.end)
    message.shape = DRILL_SHAPE_TO_PROTO.get(drill.shape, proto.DrillShape.DS_UNDEFINED)
    if drill.is_capped is not None:
        message.capped = proto.ViaDrillCappingMode.VDCM_CAPPED if drill.is_capped else proto.ViaDrillCappingMode.VDCM_UNCAPPED
    if drill.is_filled is not None:
        message.filled = proto.ViaDrillFillingMode.VDFM_FILLED if drill.is_filled else proto.ViaDrillFillingMode.VDFM_UNFILLED


def _pack_outer(mask, message):
    if mask.has_solder_mask is not None:
        message.solder_mask_mode = proto.SolderMaskMode.SMM_MASKED if mask.has_solder_mask else proto.SolderMaskMode.SMM_UNMASKED
    if mask.has_covering is not None:
        message.covering_mode = proto.ViaCoveringMode.VCM_COVERED if mask.has_covering else proto.ViaCoveringMode.VCM_UNCOVERED
    if mask.has_plugging is not None:
        message.plugging_mode = proto.ViaPluggingMode.VPM_PLUGGED if mask.has_plugging else proto.ViaPluggingMode.VPM_UNPLUGGED
    if mask.has_solder_paste is not None:
        message.solder_paste_mode = proto.SolderPasteMode.SPM_PASTE if mask.has_solder_paste else proto.SolderPasteMode.SPM_NO_PASTE
    if mask.solder_mask_margin is not None:
        message.solder_mask_settings.solder_mask_margin.value_nm = mask.solder_mask_margin
    if mask.solder_paste_margin is not None:
        message.solder_paste_settings.solder_paste_margin.value_nm = mask.solder_paste_margin
    if mask.solder_paste_margin_ratio is not None:
        message.solder_paste_settings.solder_paste_margin_ratio.value = mask.solder_paste_margin_ratio


def pack(model, message=None):
    message = message if message is not None else proto.PadStack()
    message.Clear()
    message.type = MODE_TO_PROTO[model.mode]
    message.layers.extend(layer_to_proto(layer) for layer in model.layer_set.Seq())
    message.angle.value_degrees = model.orientation.AsDegrees()
    _pack_drill(model.drill, message.drill)
    for drill, name in ((model.secondary, "secondary_drill"), (model.tertiary, "tertiary_drill")):
        if drill.size.x > 0 or drill.start != C.UNDEFINED_LAYER or drill.end != C.UNDEFINED_LAYER:
            _pack_drill(drill, getattr(message, name))
    for machining, name in ((model.front_post, "front_post_machining"), (model.back_post, "back_post_machining")):
        if machining.mode is not None or machining.size > 0:
            target = getattr(message, name)
            if machining.mode in POST_MACHINING_TO_PROTO:
                target.mode = POST_MACHINING_TO_PROTO[machining.mode]
            target.size, target.depth, target.angle = machining.size, machining.depth, machining.angle
    for layer in model.unique_layers():
        props = model.copper_for(layer)
        entry = message.copper_layers.add()
        shape = props.shape
        entry.layer = layer_to_proto(layer)
        entry.size.x_nm, entry.size.y_nm = shape.size.x, shape.size.y
        entry.shape = PAD_SHAPE_TO_PROTO[shape.shape]
        entry.offset.x_nm, entry.offset.y_nm = shape.offset.x, shape.offset.y
        entry.custom_anchor_shape = PAD_SHAPE_TO_PROTO[shape.anchor_shape]
        entry.chamfer_ratio = shape.chamfered_rect_ratio
        entry.corner_rounding_ratio = shape.round_rect_radius_ratio
        if shape.shape == C.PAD_SHAPE_TRAPEZOID or shape.trapezoid_delta_size.x or shape.trapezoid_delta_size.y:
            entry.trapezoid_delta.x_nm, entry.trapezoid_delta.y_nm = shape.trapezoid_delta_size.x, shape.trapezoid_delta_size.y
        if shape.chamfered_rect_positions & RECT_CHAMFER_TOP_LEFT:
            entry.chamfered_corners.top_left = True
        if shape.chamfered_rect_positions & RECT_CHAMFER_TOP_RIGHT:
            entry.chamfered_corners.top_right = True
        if shape.chamfered_rect_positions & RECT_CHAMFER_BOTTOM_LEFT:
            entry.chamfered_corners.bottom_left = True
        if shape.chamfered_rect_positions & RECT_CHAMFER_BOTTOM_RIGHT:
            entry.chamfered_corners.bottom_right = True
        for custom in props.custom_shapes:
            entry.custom_shapes.add().CopyFrom(custom._proto)
    base_props = model.copper_for(ALL_LAYERS)
    if base_props.zone_connection is not None:
        message.zone_settings.zone_connection = ZONE_CONNECTION_TO_PROTO[base_props.zone_connection]
    if base_props.thermal_gap is not None:
        message.zone_settings.thermal_spokes.gap.value_nm = base_props.thermal_gap
    if base_props.thermal_spoke_width is not None:
        message.zone_settings.thermal_spokes.width.value_nm = base_props.thermal_spoke_width
    if base_props.thermal_spoke_angle is not None:
        message.zone_settings.thermal_spokes.angle.value_degrees = base_props.thermal_spoke_angle.AsDegrees()
    message.unconnected_layer_removal = UNCONNECTED_TO_PROTO[model.unconnected]
    _pack_outer(model.front, message.front_outer_layers)
    _pack_outer(model.back, message.back_outer_layers)
    if model.custom_shape_in_zone:
        _wire.append_varint(message, CUSTOM_ZONE_FIELD, int(model.custom_shape_in_zone))
    if model.custom_name:
        message.MergeFromString(_wire.bytes_field(CUSTOM_NAME_FIELD, model.custom_name.encode("utf-8")))
    return message


def default_spoke_angle(model, layer):
    shape = model.copper_for(layer).shape.shape
    if shape in (C.PAD_SHAPE_OVAL, C.PAD_SHAPE_RECT, C.PAD_SHAPE_ROUNDRECT, C.PAD_SHAPE_CHAMFERED_RECT):
        return EDA_ANGLE(90.0)
    return EDA_ANGLE(45.0)


def _layer(value):
    if isinstance(value, bool) or not isinstance(value, int):
        raise TypeError("in method 'PADSTACK', argument of type 'PCB_LAYER_ID'")
    return int(value)


def _int(value):
    if isinstance(value, bool) or not isinstance(value, int):
        raise TypeError("in method 'PADSTACK', argument of type 'int'")
    return int(value)


def _real(value):
    if isinstance(value, bool) or not isinstance(value, (int, float)):
        raise TypeError("in method 'PADSTACK', argument of type 'double'")
    return float(value)


def _vector(value):
    if not isinstance(value, VECTOR2I):
        raise TypeError("in method 'PADSTACK', argument of type 'VECTOR2I const &'")
    return VECTOR2I(value.x, value.y)


def _angle(value):
    if not isinstance(value, EDA_ANGLE):
        raise TypeError("in method 'PADSTACK', argument of type 'EDA_ANGLE'")
    return EDA_ANGLE(value.AsDegrees())


def _enum(value):
    if isinstance(value, bool) or not isinstance(value, int):
        raise TypeError("in method 'PADSTACK', argument of type 'enum'")
    return int(value)


def _read(function):
    def method(self, *arguments):
        return function(self, self._model(), *arguments)

    method.__name__ = function.__name__
    return method


def _mirror_message(message, axis):
    for field, value in message.ListFields():
        if field.name == axis:
            setattr(message, axis, -value)
        elif field.type == field.TYPE_MESSAGE:
            for item in value if field.label == field.LABEL_REPEATED else [value]:
                _mirror_message(item, axis)


def _write(function):
    def method(self, *arguments):
        model = self._model(True)
        result = function(self, model, *arguments)
        self._commit(model)
        return result

    method.__name__ = function.__name__
    return method


class PADSTACK:
    thisown = True
    ALL_LAYERS = ALL_LAYERS
    INNER_LAYERS = INNER_LAYERS
    TYPE_NORMAL = 0
    TYPE_VIA = 1
    TYPE_MOUNTING = 2
    MODE_NORMAL = 0
    MODE_FRONT_INNER_BACK = 1
    MODE_CUSTOM = 2

    def __init__(self, owner):
        self._owner = None
        self._stored = None
        if isinstance(owner, PADSTACK):
            self._stored = owner._model().copy()
        else:
            if owner is not None and not hasattr(owner, "_proto"):
                raise TypeError("in method 'new_PADSTACK', argument 1 of type 'BOARD_ITEM *'")
            self._stored = _Model()

    @classmethod
    def _bound(cls, owner):
        stack = cls(None)
        stack._owner = owner
        stack._stored = None
        return stack

    def _model(self, for_write=False):
        if self._owner is None:
            return self._stored
        model = unpack(self._owner._proto.pad_stack)
        if getattr(self._owner, "_class_name", "") == "PCB_VIA":
            model.layer_set = type(model.layer_set)()
        return model

    def _commit(self, model):
        if self._owner is None:
            self._stored = model
            return
        message = self._owner._proto.pad_stack
        layers = list(message.layers) if getattr(self._owner, "_class_name", "") == "PCB_VIA" else None
        pack(model, message)
        if layers is not None:
            del message.layers[:]
            message.layers.extend(layers)
        self._owner._touch()

    def __eq__(self, other):
        return isinstance(other, PADSTACK) and self.Compare(self, other) == 0

    def __ne__(self, other):
        return not self.__eq__(other)

    __hash__ = None

    @staticmethod
    def Compare(left, right):
        a, b = left._model(), right._model()

        def test(x, y):
            return x - y

        for pair in ((a.mode, b.mode),):
            if pair[0] != pair[1]:
                return test(*pair)
        if a.layer_set._layers != b.layer_set._layers:
            return 1 if list(a.layer_set.Seq()) < list(b.layer_set.Seq()) else 0
        name_a, name_b = a.custom_name or "", b.custom_name or ""
        if name_a != name_b:
            return -1 if name_a < name_b else 1
        angle_a, angle_b = a.orientation.AsTenthsOfADegree(), b.orientation.AsTenthsOfADegree()
        if angle_a != angle_b:
            return angle_a - angle_b
        for first, second in ((a.front, b.front), (a.back, b.back)):
            diff = _compare_mask(first, second)
            if diff:
                return diff
        for first, second in ((a.unconnected, b.unconnected), (a.custom_shape_in_zone, b.custom_shape_in_zone)):
            if first != second:
                return first - second
        for first, second in ((a.drill, b.drill), (a.secondary, b.secondary), (a.tertiary, b.tertiary)):
            diff = _compare_drill(first, second)
            if diff:
                return diff
        for first, second in ((a.front_post, b.front_post), (a.back_post, b.back_post)):
            diff = _compare_post(first, second)
            if diff:
                return diff
        for layer in a.unique_layers():
            diff = _compare_copper(a.copper_for(layer), b.copper_for(layer))
            if diff:
                return diff
        return 0

    @_read
    def HasExplicitDefinitionForLayer(self, model, layer):
        return _layer(layer) in model.copper

    @_read
    def Similarity(self, model, other):
        if not isinstance(other, PADSTACK):
            raise TypeError("in method 'PADSTACK_Similarity', argument 2 of type 'PADSTACK const &'")
        theirs = other._model()
        similarity = 1.0
        for same in (model.mode == theirs.mode, model.layer_set._layers == theirs.layer_set._layers, (model.custom_name or "") == (theirs.custom_name or ""), model.orientation.AsDegrees() == theirs.orientation.AsDegrees(), model.front.key() == theirs.front.key(), model.back.key() == theirs.back.key(), model.unconnected == theirs.unconnected, model.custom_shape_in_zone == theirs.custom_shape_in_zone, model.drill.key() == theirs.drill.key(), model.secondary.key() == theirs.secondary.key(), model.tertiary.key() == theirs.tertiary.key(), model.front_post.key() == theirs.front_post.key(), model.back_post.key() == theirs.back_post.key()):
            if not same:
                similarity *= 0.9
        for layer in model.unique_layers():
            similarity *= _copper_similarity(model.copper_for(layer), theirs.copper_for(layer))
        return similarity

    @_read
    def LayerSet(self, model):
        return model.layer_set

    @_write
    def SetLayerSet(self, model, layers):
        from ._lset import LSET

        if not isinstance(layers, LSET):
            raise TypeError("in method 'PADSTACK_SetLayerSet', argument 2 of type 'LSET const &'")
        model.layer_set = LSET._from(list(layers.Seq()))

    def FlipLayers(self, board):
        model = self._model(True)
        if model.mode == 1:
            old = dict(model.copper)
            model.copper = {board.FlipLayer(C.F_Cu): old.get(C.F_Cu, _Copper()), INNER_LAYERS: old.get(INNER_LAYERS, _Copper()), board.FlipLayer(C.B_Cu): old.get(C.B_Cu, _Copper())}
        elif model.mode == 2:
            model.copper = {board.FlipLayer(layer): props for layer, props in model.copper.items()}
        model.front, model.back = model.back, model.front
        for drill in (model.drill, model.secondary, model.tertiary):
            drill.start = board.FlipLayer(drill.start)
            drill.end = board.FlipLayer(drill.end)
        model.front_post, model.back_post = model.back_post, model.front_post
        self._commit(model)

    @_read
    def StartLayer(self, model):
        return model.drill.start

    @_read
    def EndLayer(self, model):
        return model.drill.end

    @_read
    def Mode(self, model):
        return model.mode

    @_write
    def SetMode(self, model, mode):
        model.mode = _enum(mode)

    @_read
    def Name(self, model):
        return model.custom_name or ""

    @_read
    def CustomName(self, model):
        return SwigPyObject("wxChar const *")

    @_write
    def SetCustomName(self, model, name):
        model.custom_name = str(name) or None

    @_read
    def GetOrientation(self, model):
        return EDA_ANGLE(model.orientation.AsDegrees())

    @_write
    def SetOrientation(self, model, angle):
        value = _angle(angle)
        value.Normalize()
        model.orientation = value

    @_read
    def Drill(self, model):
        return SwigPyObject("PADSTACK::DRILL_PROPS *")

    @_read
    def SecondaryDrill(self, model):
        return SwigPyObject("PADSTACK::DRILL_PROPS *")

    @_read
    def TertiaryDrill(self, model):
        return SwigPyObject("PADSTACK::DRILL_PROPS *")

    @_read
    def FrontPostMachining(self, model):
        return SwigPyObject("PADSTACK::POST_MACHINING_PROPS *")

    @_read
    def BackPostMachining(self, model):
        return SwigPyObject("PADSTACK::POST_MACHINING_PROPS *")

    @_read
    def FrontOuterLayers(self, model):
        return SwigPyObject("PADSTACK::MASK_LAYER_PROPS *")

    @_read
    def BackOuterLayers(self, model):
        return SwigPyObject("PADSTACK::MASK_LAYER_PROPS *")

    @_read
    def UnconnectedLayerMode(self, model):
        return {C.UNCONNECTED_LAYER_MODE_KEEP_ALL: 0, C.UNCONNECTED_LAYER_MODE_REMOVE_ALL: 2, C.UNCONNECTED_LAYER_MODE_REMOVE_EXCEPT_START_AND_END: 3}.get(model.unconnected, model.unconnected)

    @_write
    def SetUnconnectedLayerMode(self, model, mode):
        model.unconnected = _enum(mode)

    @_read
    def CopperLayer(self, model, layer):
        _layer(layer)
        return SwigPyObject("PADSTACK::COPPER_LAYER_PROPS *")

    @_read
    def IsTented(self, model, side):
        return SwigPyObject("std::optional< bool > *")

    @_read
    def IsCovered(self, model, side):
        return SwigPyObject("std::optional< bool > *")

    @_read
    def IsPlugged(self, model, side):
        return SwigPyObject("std::optional< bool > *")

    @_read
    def IsCapped(self, model):
        return SwigPyObject("std::optional< bool > *")

    @_read
    def IsFilled(self, model):
        return SwigPyObject("std::optional< bool > *")

    @_read
    def CustomShapeInZoneMode(self, model):
        return model.custom_shape_in_zone

    @_write
    def SetCustomShapeInZoneMode(self, model, mode):
        model.custom_shape_in_zone = _enum(mode)

    def ForEachUniqueLayer(self, method):
        if not callable(method):
            raise TypeError("in method 'PADSTACK_ForEachUniqueLayer', argument 2 of type 'std::function< void (PCB_LAYER_ID) > const &'")
        raise TypeError("in method 'PADSTACK_ForEachUniqueLayer', argument 2 of type 'std::function< void (PCB_LAYER_ID) > const &'")

    @_read
    def UniqueLayers(self, model):
        return tuple(model.unique_layers())

    @_read
    def EffectiveLayerFor(self, model, layer):
        return model.effective_layer(_layer(layer))

    @_read
    def RelevantShapeLayers(self, model, other):
        from ._lset import LSET

        if not isinstance(other, PADSTACK):
            raise TypeError("in method 'PADSTACK_RelevantShapeLayers', argument 2 of type 'PADSTACK const &'")
        theirs = other._model()
        if model.mode == 0 and theirs.mode == 0:
            return LSET._from([ALL_LAYERS])
        return LSET._from(model.unique_layers() + theirs.unique_layers())

    @_read
    def Shape(self, model, layer):
        return model.copper_for(_layer(layer)).shape.shape

    @_write
    def SetShape(self, model, shape, layer):
        model.copper_for(_layer(layer), True).shape.shape = _enum(shape)

    @_write
    def SetSize(self, model, size, layer):
        size = _vector(size)
        model.copper_for(_layer(layer), True).shape.size = VECTOR2I(max(size.x, 0), max(size.y, 0))

    @_read
    def Size(self, model, layer):
        shape = model.copper_for(_layer(layer)).shape
        return VECTOR2I(shape.size.x, shape.size.y)

    @_read
    def DrillShape(self, model):
        return model.drill.shape

    @_write
    def SetDrillShape(self, model, shape):
        model.drill.shape = _enum(shape)

    @_read
    def Offset(self, model, layer):
        shape = model.copper_for(_layer(layer)).shape
        return VECTOR2I(shape.offset.x, shape.offset.y)

    @_read
    def AnchorShape(self, model, layer):
        return model.copper_for(_layer(layer)).shape.anchor_shape

    @_write
    def SetAnchorShape(self, model, shape, layer):
        model.copper_for(_layer(layer), True).shape.anchor_shape = _enum(shape)

    @_read
    def TrapezoidDeltaSize(self, model, layer):
        shape = model.copper_for(_layer(layer)).shape
        return VECTOR2I(shape.trapezoid_delta_size.x, shape.trapezoid_delta_size.y)

    @_read
    def RoundRectRadiusRatio(self, model, layer):
        return model.copper_for(_layer(layer)).shape.round_rect_radius_ratio

    @_write
    def SetRoundRectRadiusRatio(self, model, ratio, layer):
        model.copper_for(_layer(layer), True).shape.round_rect_radius_ratio = _real(ratio)

    @_read
    def RoundRectRadius(self, model, layer):
        shape = model.copper_for(_layer(layer)).shape
        return KiROUND(min(shape.size.x, shape.size.y) * shape.round_rect_radius_ratio)

    @_write
    def SetRoundRectRadius(self, model, radius, layer):
        shape = model.copper_for(_layer(layer), True).shape
        radius = _real(radius)
        smallest = min(shape.size.x, shape.size.y)
        if smallest > 0:
            shape.round_rect_radius_ratio = radius / smallest

    @_read
    def ChamferRatio(self, model, layer):
        return model.copper_for(_layer(layer)).shape.chamfered_rect_ratio

    @_write
    def SetChamferRatio(self, model, ratio, layer):
        model.copper_for(_layer(layer), True).shape.chamfered_rect_ratio = _real(ratio)

    @_read
    def ChamferPositions(self, model, layer):
        _layer(layer)
        return SwigPyObject("int *")

    @_write
    def SetChamferPositions(self, model, positions, layer):
        model.copper_for(_layer(layer), True).shape.chamfered_rect_positions = _int(positions)

    @_read
    def Clearance(self, model, layer=C.F_Cu):
        _layer(layer)
        return SwigPyObject("std::optional< int > *")

    @_read
    def SolderMaskMargin(self, model, layer=C.F_Cu):
        _layer(layer)
        return SwigPyObject("std::optional< int > *")

    @_read
    def SolderPasteMargin(self, model, layer=C.F_Cu):
        _layer(layer)
        return SwigPyObject("std::optional< int > *")

    @_read
    def SolderPasteMarginRatio(self, model, layer=C.F_Cu):
        _layer(layer)
        return SwigPyObject("std::optional< double > *")

    @_read
    def ZoneConnection(self, model, layer=C.F_Cu):
        _layer(layer)
        return SwigPyObject("std::optional< ZONE_CONNECTION > *")

    @_read
    def ThermalSpokeWidth(self, model, layer=C.F_Cu):
        _layer(layer)
        return SwigPyObject("std::optional< int > *")

    @_read
    def ThermalGap(self, model, layer=C.F_Cu):
        _layer(layer)
        return SwigPyObject("std::optional< int > *")

    @_read
    def DefaultThermalSpokeAngleForShape(self, model, layer=C.F_Cu):
        return default_spoke_angle(model, _layer(layer))

    @_read
    def ThermalSpokeAngle(self, model, layer=C.F_Cu):
        props = model.copper_for(_layer(layer))
        if props.thermal_spoke_angle is not None:
            return EDA_ANGLE(props.thermal_spoke_angle.AsDegrees())
        return default_spoke_angle(model, layer)

    @_write
    def SetThermalSpokeAngle(self, model, angle, layer=C.F_Cu):
        model.copper_for(_layer(layer), True).thermal_spoke_angle = _angle(angle)

    @_read
    def Primitives(self, model, layer):
        _layer(layer)
        return SwigPyObject("std::vector< std::shared_ptr< PCB_SHAPE > > *")

    @_write
    def AddPrimitive(self, model, shape, layer):
        from ._items_text import PCB_SHAPE

        if not isinstance(shape, PCB_SHAPE):
            raise TypeError("in method 'PADSTACK_AddPrimitive', argument 2 of type 'PCB_SHAPE *'")
        model.copper_for(_layer(layer), True).custom_shapes.append(shape)

    def AppendPrimitives(self, shapes, layer):
        raise TypeError("in method 'PADSTACK_AppendPrimitives', argument 2 of type 'std::vector< std::shared_ptr< PCB_SHAPE >,std::allocator< std::shared_ptr< PCB_SHAPE > > > const &'")

    def ReplacePrimitives(self, shapes, layer):
        raise TypeError("in method 'PADSTACK_ReplacePrimitives', argument 2 of type 'std::vector< std::shared_ptr< PCB_SHAPE >,std::allocator< std::shared_ptr< PCB_SHAPE > > > const &'")

    @_write
    def _flip_primitives(self, model, direction):
        axis = "x_nm" if int(direction) == C.FLIP_DIRECTION_LEFT_RIGHT else "y_nm"
        for layer in model.unique_layers():
            for shape in model.copper_for(layer, True).custom_shapes:
                _mirror_message(shape._proto.shape, axis)

    @_write
    def ClearPrimitives(self, model, layer):
        model.copper_for(_layer(layer), True).custom_shapes = []

    @_read
    def GetBackdrillMode(self, model):
        top, bottom = model.find_backdrill(True) is not None, model.find_backdrill(False) is not None
        if top and bottom:
            return C.BACKDRILL_MODE_BACKDRILL_BOTH
        if top:
            return C.BACKDRILL_MODE_BACKDRILL_TOP
        if bottom:
            return C.BACKDRILL_MODE_BACKDRILL_BOTTOM
        return C.BACKDRILL_MODE_NO_BACKDRILL

    @_write
    def SetBackdrillMode(self, model, mode):
        mode = _enum(mode)
        for top, want in ((True, mode in (C.BACKDRILL_MODE_BACKDRILL_TOP, C.BACKDRILL_MODE_BACKDRILL_BOTH)), (False, mode in (C.BACKDRILL_MODE_BACKDRILL_BOTTOM, C.BACKDRILL_MODE_BACKDRILL_BOTH))):
            if want:
                drill = model.backdrill_slot(top)
                drill.start = C.F_Cu if top else C.B_Cu
                drill.shape = C.PAD_DRILL_SHAPE_CIRCLE
                if drill.size.x <= 0:
                    drill.size = VECTOR2I(int(model.drill.size.x * 1.1), int(model.drill.size.y * 1.1))
            else:
                model.clear_backdrill(top)

    @_read
    def GetBackdrillSize(self, model, top):
        drill = model.find_backdrill(bool(top))
        return drill.size.x if drill is not None else None

    @_write
    def SetBackdrillSize(self, model, top, size):
        top = bool(top)
        if size is not None:
            size = _int(size)
            drill = model.backdrill_slot(top)
            drill.size = VECTOR2I(size, size)
            drill.shape = C.PAD_DRILL_SHAPE_CIRCLE
            drill.start = C.F_Cu if top else C.B_Cu
        else:
            model.clear_backdrill(top)

    @_read
    def GetBackdrillEndLayer(self, model, top):
        drill = model.find_backdrill(bool(top))
        return drill.end if drill is not None else C.UNDEFINED_LAYER

    @_write
    def SetBackdrillEndLayer(self, model, top, layer):
        top, layer = bool(top), _layer(layer)
        if layer == C.UNDEFINED_LAYER:
            model.clear_backdrill(top)
            return
        drill = model.backdrill_slot(top)
        drill.end = layer
        drill.start = C.F_Cu if top else C.B_Cu

    def Serialize(self, *_arguments):
        raise TypeError("in method 'PADSTACK_Serialize', argument 2 of type 'google::protobuf::Any &'")

    def Deserialize(self, *_arguments):
        raise TypeError("in method 'PADSTACK_Deserialize', argument 2 of type 'google::protobuf::Any const &'")


def _compare_opt(first, second, fallback):
    if (first is not None) != (second is not None):
        return int(first is not None) - int(second is not None)
    return int(first if first is not None else fallback) - int(second if second is not None else fallback)


def _compare_mask(first, second):
    for name, fallback in (("solder_mask_margin", 0), ("solder_paste_margin", 0), ("has_solder_mask", False), ("has_solder_paste", False), ("has_covering", False), ("has_plugging", False)):
        diff = _compare_opt(getattr(first, name), getattr(second, name), fallback)
        if diff:
            return diff
    return 0


def _compare_drill(first, second):
    if first.shape != second.shape:
        return first.shape - second.shape
    if first.size.x != second.size.x:
        return first.size.x - second.size.x
    if first.shape != C.PAD_DRILL_SHAPE_CIRCLE and first.size.y != second.size.y:
        return first.size.y - second.size.y
    for left, right in ((first.start, second.start), (first.end, second.end)):
        if left != right:
            return left - right
    for name in ("is_filled", "is_capped"):
        diff = _compare_opt(getattr(first, name), getattr(second, name), False)
        if diff:
            return diff
    return 0


def _compare_post(first, second):
    diff = _compare_opt(first.mode, second.mode, 0)
    if diff:
        return diff
    for name in ("size", "depth", "angle"):
        if getattr(first, name) != getattr(second, name):
            return getattr(first, name) - getattr(second, name)
    return 0


def _compare_shape(first, second):
    for left, right in ((first.shape, second.shape), (first.anchor_shape, second.anchor_shape), (first.size.x, second.size.x), (first.size.y, second.size.y), (first.offset.x, second.offset.x), (first.offset.y, second.offset.y)):
        if left != right:
            return left - right
    for left, right in ((first.round_rect_radius_ratio, second.round_rect_radius_ratio), (first.chamfered_rect_ratio, second.chamfered_rect_ratio)):
        if left != right:
            return 1 if left > right else -1
    for left, right in ((first.chamfered_rect_positions, second.chamfered_rect_positions), (first.trapezoid_delta_size.x, second.trapezoid_delta_size.x), (first.trapezoid_delta_size.y, second.trapezoid_delta_size.y)):
        if left != right:
            return left - right
    return 0


def _compare_copper(first, second):
    diff = _compare_shape(first.shape, second.shape)
    if diff:
        return diff
    for name, fallback in (("zone_connection", C.ZONE_CONNECTION_NONE), ("thermal_spoke_width", 0)):
        diff = _compare_opt(getattr(first, name), getattr(second, name), fallback)
        if diff:
            return diff
    if (first.thermal_spoke_angle is None) != (second.thermal_spoke_angle is None):
        return int(first.thermal_spoke_angle is not None) - int(second.thermal_spoke_angle is not None)
    if first.thermal_spoke_angle is not None and abs(first.thermal_spoke_angle.AsDegrees() - second.thermal_spoke_angle.AsDegrees()) > 0.001:
        return 1 if first.thermal_spoke_angle.AsDegrees() > second.thermal_spoke_angle.AsDegrees() else -1
    for name in ("thermal_gap", "clearance"):
        diff = _compare_opt(getattr(first, name), getattr(second, name), 0)
        if diff:
            return diff
    diff = len(first.custom_shapes) - len(second.custom_shapes)
    if diff:
        return diff
    for left, right in zip(first.custom_shapes, second.custom_shapes):
        diff = left.Compare(right)
        if diff:
            return diff
    return 0


def _copper_similarity(first, second):
    similarity = 1.0
    if first.shape.key() != second.shape.key():
        similarity *= 0.5
    for name in ("zone_connection", "thermal_spoke_width", "thermal_gap", "clearance"):
        if getattr(first, name) != getattr(second, name):
            similarity *= 0.9
    angles = (first.thermal_spoke_angle, second.thermal_spoke_angle)
    if (angles[0] is None) != (angles[1] is None) or (angles[0] is not None and angles[0].AsDegrees() != angles[1].AsDegrees()):
        similarity *= 0.9
    if first.custom_shapes != second.custom_shapes:
        similarity *= 0.5
    return similarity
