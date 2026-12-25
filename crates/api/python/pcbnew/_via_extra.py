from . import _constants as C
from . import _wire
from ._layer_ids import IsCopperLayer, IsCopperLayerLowerThan
from ._pad_extra import PADSTACK_FORWARD, _edit, _enum, _flag, _int, _layer, _view
from ._structs import SwigPyObject

UNDEFINED_DRILL_DIAMETER = -1
MODES = (0, 1, 2)


def _mode(value):
    value = _enum(value)
    return {1: True, 2: False}.get(value)


def _sanitize(model, via_type, copper_count):
    from ._geometry import VECTOR2I

    drill = model.drill
    if via_type == C.VIATYPE_THROUGH:
        drill.start, drill.end = C.F_Cu, C.B_Cu
    if not IsCopperLayerLowerThan(drill.end, drill.start):
        drill.start, drill.end = drill.end, drill.start
    allowed = None
    if copper_count > 0:
        from ._lset import LSET

        allowed = LSET.AllCuMask(copper_count)
    for backdrill in (model.secondary, model.tertiary):
        if backdrill.start != C.UNDEFINED_LAYER and not IsCopperLayer(backdrill.start):
            backdrill.start = C.UNDEFINED_LAYER
        if backdrill.end != C.UNDEFINED_LAYER and not IsCopperLayer(backdrill.end):
            backdrill.end = C.UNDEFINED_LAYER
        if allowed is not None:
            if backdrill.start != C.UNDEFINED_LAYER and not allowed.Contains(backdrill.start):
                backdrill.start = C.UNDEFINED_LAYER
            if backdrill.end != C.UNDEFINED_LAYER and not allowed.Contains(backdrill.end):
                backdrill.end = C.UNDEFINED_LAYER
        if backdrill.end == C.UNDEFINED_LAYER:
            backdrill.size = VECTOR2I(0, 0)


def layer_range(start, stop, layer_count):
    layer_count = max(layer_count, 2)
    if start == C.B_Cu and stop != C.B_Cu:
        reverse = True
    elif stop == C.B_Cu or stop >= start:
        reverse = False
    else:
        reverse = True
    last_inner = C.F_Cu + 2 * (layer_count - 2) + 2

    def following(layer):
        if reverse:
            if layer == C.B_Cu:
                return C.F_Cu if layer_count == 2 else last_inner
            if layer == stop or layer == C.UNDEFINED_LAYER:
                return C.UNDEFINED_LAYER
            if layer == C.In1_Cu:
                return C.F_Cu
            return layer - 2
        if layer == C.F_Cu and layer_count == 2:
            return C.B_Cu
        if layer == stop or layer == C.UNDEFINED_LAYER:
            return C.UNDEFINED_LAYER
        if layer == last_inner:
            return C.B_Cu
        if layer == C.F_Cu:
            return C.In1_Cu
        return layer + 2

    result, current = [], start
    while True:
        result.append(current)
        if current == stop:
            return result
        current = following(current)
        if current == C.UNDEFINED_LAYER or len(result) > 64:
            return result


def range_contains(start, end, layer):
    big = 2**31 - 1
    start, end, layer = (big if value == C.B_Cu else value for value in (start, end, layer))
    if start > end:
        start, end = end, start
    return start <= layer <= end


class VIA_EXTRA(PADSTACK_FORWARD):
    _overrides_field = 9

    def _sanitize(self, model):
        _sanitize(model, self.GetViaType(), self.BoardCopperLayerCount())

    def SanitizeLayers(self):
        _edit(self, self._sanitize)

    def SetViaType(self, via_type):
        from ._items import VIA_TYPES_TO_PROTO

        self._proto.type = VIA_TYPES_TO_PROTO[via_type]
        self.SanitizeLayers()

    def HasSolderMask(self):
        return getattr(self, "_track_has_mask", False)

    def GetLocalSolderMaskMargin(self):
        return getattr(self, "_track_mask_margin", None)

    def SetHasSolderMask(self, value):
        if not isinstance(value, bool):
            raise TypeError("in method 'PCB_TRACK_SetHasSolderMask', argument 2 of type 'bool'")
        self._track_has_mask = value

    def SetLocalSolderMaskMargin(self, margin):
        self._track_mask_margin = None if margin is None else _int(margin)

    def SetLayerPair(self, top_layer, bottom_layer):
        top_layer, bottom_layer = _layer(top_layer), _layer(bottom_layer)

        def change(model):
            model.drill.start, model.drill.end = top_layer, bottom_layer
            self._sanitize(model)

        _edit(self, change)

    def SetTopLayer(self, layer):
        layer = _layer(layer)
        if layer == _view(self).drill.end:
            return

        def change(model):
            model.drill.start = layer
            self._sanitize(model)

        _edit(self, change)

    def SetBottomLayer(self, layer):
        layer = _layer(layer)
        if layer == _view(self).drill.start:
            return

        def change(model):
            model.drill.end = layer
            self._sanitize(model)

        _edit(self, change)

    def SetLayer(self, layer):
        layer = _layer(layer)
        _edit(self, lambda model: setattr(model.drill, "start", layer))

    def LayerPair(self, top_layer, bottom_layer):
        raise TypeError("in method 'PCB_VIA_LayerPair', argument 2 of type 'PCB_LAYER_ID *'")

    def HasValidLayerPair(self, copper_layer_count):
        copper_layer_count = _int(copper_layer_count)
        limit = copper_layer_count * 2
        drill = _view(self).drill
        for layer in (drill.start, drill.end):
            if layer > C.B_Cu and layer > limit:
                return False
        return True

    def SetDrillDefault(self):
        from ._geometry import VECTOR2I

        _edit(self, lambda model: setattr(model.drill, "size", VECTOR2I(UNDEFINED_DRILL_DIAMETER, UNDEFINED_DRILL_DIAMETER)))

    def SetIsFree(self, free=True):
        _wire.append_varint(self._proto, 10, 1 if _flag(free) else 0)
        self._touch()

    def SetIsNotFree(self, not_free):
        self.SetIsFree(not _flag(not_free))

    def SetFrontWidth(self, width):
        self.SetWidth(C.F_Cu, width)

    def SetKeepStartEnd(self, keep):
        mode = C.UNCONNECTED_LAYER_MODE_REMOVE_EXCEPT_START_AND_END if _flag(keep) else C.UNCONNECTED_LAYER_MODE_REMOVE_ALL
        _edit(self, lambda model: setattr(model, "unconnected", mode))

    def SetFrontTentingMode(self, mode):
        value = _mode(mode)
        _edit(self, lambda model: setattr(model.front, "has_solder_mask", value))

    def SetBackTentingMode(self, mode):
        value = _mode(mode)
        _edit(self, lambda model: setattr(model.back, "has_solder_mask", value))

    def SetFrontCoveringMode(self, mode):
        value = _mode(mode)
        _edit(self, lambda model: setattr(model.front, "has_covering", value))

    def SetBackCoveringMode(self, mode):
        value = _mode(mode)
        _edit(self, lambda model: setattr(model.back, "has_covering", value))

    def SetFrontPluggingMode(self, mode):
        value = _mode(mode)
        _edit(self, lambda model: setattr(model.front, "has_plugging", value))

    def SetBackPluggingMode(self, mode):
        value = _mode(mode)
        _edit(self, lambda model: setattr(model.back, "has_plugging", value))

    def SetCappingMode(self, mode):
        value = _mode(mode)
        _edit(self, lambda model: setattr(model.drill, "is_capped", value))

    def SetFillingMode(self, mode):
        value = _mode(mode)
        _edit(self, lambda model: setattr(model.drill, "is_filled", value))

    def IsOnLayer(self, layer):
        layer = _layer(layer)
        drill = _view(self).drill
        if IsCopperLayer(layer) and range_contains(drill.start, drill.end, layer):
            return True
        if layer == C.F_Mask:
            return drill.start == C.F_Cu and not self.IsTented(C.F_Mask)
        if layer == C.B_Mask:
            return drill.end == C.B_Cu and not self.IsTented(C.B_Mask)
        return False

    def GetLayerSet(self):
        from ._lset import LSET

        layers = set()
        drill = _view(self).drill
        if drill.start < 0:
            return LSET()
        count = self.BoardCopperLayerCount()
        if self.GetViaType() == C.VIATYPE_THROUGH:
            layers = set(LSET.AllCuMask(count).Seq())
        else:
            budget = count
            for layer in layer_range(drill.start, drill.end, count):
                layers.add(layer)
                budget -= 1
                if budget <= 0:
                    break
        if not self.IsTented(C.F_Mask) and C.F_Cu in layers:
            layers.add(C.F_Mask)
        if not self.IsTented(C.B_Mask) and C.B_Cu in layers:
            layers.add(C.B_Mask)
        return LSET._from(layers)

    def FlashLayer(self, layer):
        from ._lset import LSET

        if isinstance(layer, LSET):
            return any(self.FlashLayer(int(item)) for item in layer.Seq())
        layer = _int(layer)
        if layer == C.UNDEFINED_LAYER:
            return True
        board = self.GetBoard()
        if board is None:
            return True
        if not self.IsOnLayer(layer):
            return False
        if not IsCopperLayer(layer):
            return True
        model = _view(self)
        mode = model.unconnected
        if mode == C.UNCONNECTED_LAYER_MODE_KEEP_ALL:
            return True
        if mode == C.UNCONNECTED_LAYER_MODE_REMOVE_EXCEPT_START_AND_END:
            if layer == model.drill.start or layer == model.drill.end:
                return True
        elif mode == C.UNCONNECTED_LAYER_MODE_START_END_ONLY:
            return layer == model.drill.start or layer == model.drill.end
        if self.GetZoneLayerOverride(layer) == C.ZLO_FORCE_FLASHED:
            return True
        return bool(self.m_Uuid.AsString()) and board.GetConnectivity().IsConnectedOnLayer(self, layer)

    def GetOutermostConnectedLayers(self, topmost, bottommost):
        raise TypeError("in method 'PCB_VIA_GetOutermostConnectedLayers', argument 2 of type 'PCB_LAYER_ID *'")

    def GetWidthConstraint(self, source=None):
        return SwigPyObject("MINOPTMAX< int > *")

    def GetDrillConstraint(self, source=None):
        return SwigPyObject("MINOPTMAX< int > *")

    def GetMinAnnulus(self, layer, source):
        layer = _layer(layer)
        if not self.FlashLayer(layer):
            return 0
        board = self.GetBoard()
        return board.GetDesignSettings().m_ViasMinAnnularWidth if board is not None else 0

    @staticmethod
    def ValidateViaParameters(diameter, primary_drill, *rest):
        for value in (diameter, primary_drill):
            if value is not None:
                _int(value)
        return SwigPyObject("std::optional< PCB_VIA::VIA_PARAMETER_ERROR > *")
