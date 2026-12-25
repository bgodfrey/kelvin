from kipy.proto.board import board_types_pb2 as proto

from . import _constants as C
from . import _wire
from ._geometry import EDA_ANGLE, VECTOR2I, KiROUND
from ._layers import layer_from_proto, layer_to_proto
from ._swig import _swig_int, _swig_optional_int

MODES = {1: 1, 2: 2}
DRILL_SHAPES_TO_PROTO = {C.PAD_DRILL_SHAPE_CIRCLE: 1, C.PAD_DRILL_SHAPE_OBLONG: 2, C.PAD_DRILL_SHAPE_UNDEFINED: 3}


_DRILL_RANKS = ("Primary", "Secondary", "Tertiary")


class PADSTACK_READS:
    def Padstack(self):
        from ._padstack import PADSTACK

        return PADSTACK._bound(self)

    def _outer(self, front):
        stack = self._proto.pad_stack
        return stack.front_outer_layers if front else stack.back_outer_layers

    def _machining(self, front):
        stack = self._proto.pad_stack
        return stack.front_post_machining if front else stack.back_post_machining

    def _outer_mode(self, front, name):
        return MODES.get(getattr(self._outer(front), name), 0)

    def GetFrontTentingMode(self):
        return self._outer_mode(True, "solder_mask_mode")

    def GetBackTentingMode(self):
        return self._outer_mode(False, "solder_mask_mode")

    def GetFrontCoveringMode(self):
        return self._outer_mode(True, "covering_mode")

    def GetBackCoveringMode(self):
        return self._outer_mode(False, "covering_mode")

    def GetFrontPluggingMode(self):
        return self._outer_mode(True, "plugging_mode")

    def GetBackPluggingMode(self):
        return self._outer_mode(False, "plugging_mode")

    def GetCappingMode(self):
        return MODES.get(self._proto.pad_stack.drill.capped, 0)

    def GetFillingMode(self):
        return MODES.get(self._proto.pad_stack.drill.filled, 0)

    def GetPrimaryDrillCappedFlag(self):
        return self._proto.pad_stack.drill.capped == proto.ViaDrillCappingMode.VDCM_CAPPED

    def GetPrimaryDrillFilledFlag(self):
        return self._proto.pad_stack.drill.filled == proto.ViaDrillFillingMode.VDFM_FILLED

    def GetFrontPostMachiningMode(self):
        return self._machining(True).mode or 1

    def GetBackPostMachiningMode(self):
        return self._machining(False).mode or 1

    def GetFrontPostMachiningSize(self):
        return self._machining(True).size

    def GetBackPostMachiningSize(self):
        return self._machining(False).size

    def GetFrontPostMachiningDepth(self):
        return self._machining(True).depth

    def GetBackPostMachiningDepth(self):
        return self._machining(False).depth

    def GetFrontPostMachiningAngle(self):
        return self._machining(True).angle

    def GetBackPostMachiningAngle(self):
        return self._machining(False).angle

    def GetBackdrillMode(self):
        return self.Padstack().GetBackdrillMode()

    def GetBottomBackdrillSize(self):
        return self.Padstack().GetBackdrillSize(False)

    def GetTopBackdrillSize(self):
        return self.Padstack().GetBackdrillSize(True)

    def GetBottomBackdrillLayer(self):
        return self.Padstack().GetBackdrillEndLayer(False)

    def GetTopBackdrillLayer(self):
        return self.Padstack().GetBackdrillEndLayer(True)

    def GetFrontWidth(self):
        layers = self._proto.pad_stack.copper_layers
        return layers[0].size.x_nm if len(layers) else 0

    def GetKeepStartEnd(self):
        return self._proto.pad_stack.unconnected_layer_removal == proto.UnconnectedLayerRemoval.ULR_REMOVE_EXCEPT_START_AND_END

    def GetRemoveUnconnected(self):
        return self._proto.pad_stack.unconnected_layer_removal in (proto.UnconnectedLayerRemoval.ULR_REMOVE, proto.UnconnectedLayerRemoval.ULR_REMOVE_EXCEPT_START_AND_END)


    def _drill(self, rank):
        stack = self._proto.pad_stack
        return {0: stack.drill, 1: stack.secondary_drill, 2: stack.tertiary_drill}[rank]

    def _drill_size(self, rank):
        drill = self._drill(rank)
        return VECTOR2I(drill.diameter.x_nm, drill.diameter.y_nm)

    def _set_drill_size(self, rank, size):
        diameter = self._drill(rank).diameter
        diameter.x_nm, diameter.y_nm = int(size.x), int(size.y)
        self._touch()

    def _drill_shape(self, rank):
        return {proto.DrillShape.DS_CIRCLE: C.PAD_DRILL_SHAPE_CIRCLE, proto.DrillShape.DS_OBLONG: C.PAD_DRILL_SHAPE_OBLONG}.get(self._drill(rank).shape, C.PAD_DRILL_SHAPE_UNDEFINED)

    def _set_drill_shape(self, rank, shape):
        name = f"{self._class_name}_Set{_DRILL_RANKS[rank]}DrillShape"
        self._drill(rank).shape = DRILL_SHAPES_TO_PROTO[_swig_int(shape, name, 2, "PAD_DRILL_SHAPE")]
        self._touch()

    def _drill_layer(self, rank, name):
        stack = self._proto.pad_stack
        field = ("drill", "secondary_drill", "tertiary_drill")[rank]
        if rank and not stack.HasField(field):
            return C.UNDEFINED_LAYER
        return layer_from_proto(getattr(self._drill(rank), name))

    def _set_drill_layer(self, rank, name, layer):
        method = f"{self._class_name}_Set{_DRILL_RANKS[rank]}Drill{'Start' if name == 'start_layer' else 'End'}Layer"
        layer = _swig_int(layer, method, 2, "PCB_LAYER_ID")
        setattr(self._drill(rank), name, layer_to_proto(layer))
        self._touch()

    def GetPrimaryDrillSize(self):
        return self._drill_size(0)

    def SetPrimaryDrillSize(self, size):
        self._set_drill_size(0, size)

    def GetPrimaryDrillSizeX(self):
        return self._drill(0).diameter.x_nm

    def GetPrimaryDrillSizeY(self):
        return self._drill(0).diameter.y_nm

    def SetPrimaryDrillSizeX(self, value):
        value = _swig_int(value, f"{self._class_name}_SetPrimaryDrillSizeX")
        self._drill(0).diameter.x_nm = value
        if self.GetPrimaryDrillShape() == C.PAD_DRILL_SHAPE_CIRCLE:
            self._drill(0).diameter.y_nm = value
        self._touch()

    def SetPrimaryDrillSizeY(self, value):
        value = _swig_int(value, f"{self._class_name}_SetPrimaryDrillSizeY")
        self._drill(0).diameter.y_nm = value
        self._touch()

    def GetPrimaryDrillShape(self):
        return self._drill_shape(0)

    def SetPrimaryDrillShape(self, shape):
        self._set_drill_shape(0, shape)

    def GetPrimaryDrillStartLayer(self):
        return self._drill_layer(0, "start_layer")

    def GetPrimaryDrillEndLayer(self):
        return self._drill_layer(0, "end_layer")

    def SetPrimaryDrillStartLayer(self, layer):
        self._set_drill_layer(0, "start_layer", layer)

    def SetPrimaryDrillEndLayer(self, layer):
        self._set_drill_layer(0, "end_layer", layer)

    def GetSecondaryDrillSize(self):
        return self._drill_size(1)

    def SetSecondaryDrillSize(self, size):
        self._set_drill_size(1, size)

    def GetSecondaryDrillSizeX(self):
        return self._drill(1).diameter.x_nm

    def GetSecondaryDrillSizeY(self):
        return self._drill(1).diameter.y_nm

    def GetSecondaryDrillShape(self):
        return self._drill_shape(1)

    def SetSecondaryDrillShape(self, shape):
        self._set_drill_shape(1, shape)

    def GetSecondaryDrillStartLayer(self):
        return self._drill_layer(1, "start_layer")

    def GetSecondaryDrillEndLayer(self):
        return self._drill_layer(1, "end_layer")

    def GetTertiaryDrillSize(self):
        return self._drill_size(2)

    def SetTertiaryDrillSize(self, size):
        self._set_drill_size(2, size)

    def GetTertiaryDrillSizeX(self):
        return self._drill(2).diameter.x_nm

    def GetTertiaryDrillSizeY(self):
        return self._drill(2).diameter.y_nm

    def GetTertiaryDrillShape(self):
        return self._drill_shape(2)

    def SetTertiaryDrillShape(self, shape):
        self._set_drill_shape(2, shape)

    def GetTertiaryDrillStartLayer(self):
        return self._drill_layer(2, "start_layer")

    def GetTertiaryDrillEndLayer(self):
        return self._drill_layer(2, "end_layer")


class SOLDER_MASK_READS:
    _mask_field = 0

    def _solder_mask(self):
        return _wire.unknown_message(self._proto, self._mask_field, proto.SolderMaskOverrides)

    def _is_on_layer(self, layer):
        own = self.GetLayer()
        if layer == own:
            return True
        return self.HasSolderMask() and ((layer == C.F_Mask and own == C.F_Cu) or (layer == C.B_Mask and own == C.B_Cu))

    def HasSolderMask(self):
        return bool(_wire.unknown_varint(self._solder_mask(), 2))

    def GetLocalSolderMaskMargin(self):
        margin = self._solder_mask()
        return margin.solder_mask_margin.value_nm if margin.HasField("solder_mask_margin") else None

    def GetSolderMaskExpansion(self):
        if not self.HasSolderMask():
            return 0
        return self.GetLocalSolderMaskMargin() or 0

    def SetHasSolderMask(self, aVal):
        message = self._solder_mask()
        _wire.append_varint(message, 2, 1 if aVal else 0)
        _wire.append_message(self._proto, self._mask_field, message)
        self._touch()

    def SetLocalSolderMaskMargin(self, aMargin):
        aMargin = _swig_optional_int(aMargin, f"{self._class_name}_SetLocalSolderMaskMargin")
        message = self._solder_mask()
        if aMargin is None:
            message.ClearField("solder_mask_margin")
        else:
            message.solder_mask_margin.value_nm = aMargin
        _wire.append_message(self._proto, self._mask_field, message)
        self._touch()


PAD_ATTRIBUTE_NAMES = {C.PAD_ATTRIB_PTH: "PTH", C.PAD_ATTRIB_SMD: "SMD", C.PAD_ATTRIB_CONN: "Conn", C.PAD_ATTRIB_NPTH: "NPTH"}


class PAD_READS:
    def HasHole(self):
        drill = self.GetDrillSize()
        return drill.x > 0 and drill.y > 0

    def HasDrilledHole(self):
        drill = self.GetDrillSize()
        return self.HasHole() and drill.x == drill.y

    def GetEffectiveHoleShape(self):
        from ._shape import SHAPE_SEGMENT

        return SHAPE_SEGMENT(self.GetPosition(), self.GetPosition(), self.GetDrillSize().x)

    def GetFriendlyName(self):
        return "Pad"

    def _front_entry(self):
        return self._entry(C.F_Cu)

    def GetFrontShape(self):
        return self.GetShape(C.F_Cu)

    def GetFrontRoundRectRadiusRatio(self):
        return self.GetRoundRectRadiusRatio(C.F_Cu)

    def GetFrontRoundRectRadiusSize(self):
        entry = self._front_entry()
        if entry is None:
            return 0
        return KiROUND(self.GetFrontRoundRectRadiusRatio() * min(entry.size.x_nm, entry.size.y_nm))

    def IsAperturePad(self):
        from ._lset import LSET

        return not (self.GetLayerSet()._layers & LSET.AllCuMask()._layers)

    def CanHaveNumber(self):
        return not self.IsAperturePad() and self.GetAttribute() != C.PAD_ATTRIB_NPTH

    def GetPrincipalLayer(self):
        layers = self.GetLayerSet().Seq()
        if self.GetAttribute() in (C.PAD_ATTRIB_SMD, C.PAD_ATTRIB_CONN) or not layers:
            return self.GetLayer()
        return layers[0]

    def GetFPRelativeOrientation(self):
        parent = self.GetParentFootprint()
        return self.GetOrientation() - parent.GetOrientation() if parent is not None else self.GetOrientation()

    def IsFlipped(self):
        parent = self.GetParentFootprint()
        return parent is not None and parent.GetLayer() == C.B_Cu

    def IsDirty(self):
        return True

    def GetSubRatsnest(self):
        return getattr(self, "_sub_ratsnest", 0)

    def GetPadToDieDelay(self):
        return self._proto.pad_to_die_delay.value_as

    def IsNoConnectPad(self):
        return "no_connect" in self.GetPinType()

    def IsFreePad(self):
        return self.GetShortNetname().startswith("unconnected-(") and self.GetPinType() == "free"

    def IsNPTHWithNoCopper(self):
        if self.GetAttribute() != C.PAD_ATTRIB_NPTH:
            return False
        from ._items import PAD_SHAPES

        drill = self.GetDrillSize()
        for entry in self._proto.pad_stack.copper_layers:
            shape = PAD_SHAPES.get(entry.shape)
            if shape == C.PAD_SHAPE_CIRCLE:
                if entry.size.x_nm > drill.x:
                    return False
            elif shape == C.PAD_SHAPE_OVAL:
                if entry.size.x_nm > drill.x or entry.size.y_nm > drill.y:
                    return False
            else:
                return False
        return True

    def ShowPadAttr(self):
        return PAD_ATTRIBUTE_NAMES.get(self.GetAttribute(), "???")

    def _spokes(self):
        return self._proto.pad_stack.zone_settings.thermal_spokes

    def GetThermalGap(self):
        return self._spokes().gap.value_nm

    def GetLocalSpokeWidthOverride(self, *_source):
        return self._spokes().width.value_nm

    def GetThermalSpokeAngle(self):
        spokes = self._spokes()
        return EDA_ANGLE(spokes.angle.value_degrees if spokes.HasField("angle") else 90.0)

    def GetThermalSpokeAngleDegrees(self):
        return self.GetThermalSpokeAngle().AsDegrees()
