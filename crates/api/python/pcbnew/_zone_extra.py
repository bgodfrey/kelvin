from kipy.proto.board import board_types_pb2 as proto
from kipy.proto.common.types import base_types_pb2 as base

from . import _constants as C
from . import _wire
from ._geometry import EDA_ANGLE, VECTOR2I
from ._layer_ids import IsCopperLayer
from ._structs import SwigPyObject
from ._swig import _swig_int

BORDER_STYLE_TO_PROTO = {
    C.ZONE_BORDER_DISPLAY_STYLE_NO_HATCH: proto.ZoneBorderStyle.ZBS_SOLID,
    C.ZONE_BORDER_DISPLAY_STYLE_DIAGONAL_FULL: proto.ZoneBorderStyle.ZBS_DIAGONAL_FULL,
    C.ZONE_BORDER_DISPLAY_STYLE_DIAGONAL_EDGE: proto.ZoneBorderStyle.ZBS_DIAGONAL_EDGE,
    C.ZONE_BORDER_DISPLAY_STYLE_INVISIBLE_BORDER: proto.ZoneBorderStyle.ZBS_INVISIBLE,
}
GETTERS_WITH_OVERLAY = {
    "GetFillMode": "fill_mode",
    "GetLocalClearance": "local_clearance",
    "GetMinThickness": "min_thickness",
    "GetThermalReliefGap": "thermal_gap",
    "GetThermalReliefSpokeWidth": "thermal_spoke_width",
    "GetPadConnection": "pad_connection",
    "GetHatchThickness": "hatch_thickness",
    "GetHatchGap": "hatch_gap",
    "GetHatchOrientation": "hatch_orientation",
    "GetHatchSmoothingValue": "hatch_smoothing_value",
    "GetHatchSmoothingLevel": "hatch_smoothing_level",
    "GetHatchHoleMinArea": "hatch_hole_min_area",
    "GetHatchBorderAlgorithm": "hatch_border_algorithm",
    "GetBorderHatchPitch": "border_hatch_pitch",
    "GetHatchStyle": "border_style",
    "GetIslandRemovalMode": "island_mode",
    "GetMinIslandArea": "min_island_area",
    "GetCornerSmoothingType": "corner_smoothing",
    "GetCornerRadius": "corner_radius",
    "GetDoNotAllowZoneFills": "keepout_zone_fills",
    "GetDoNotAllowVias": "keepout_vias",
    "GetDoNotAllowTracks": "keepout_tracks",
    "GetDoNotAllowPads": "keepout_pads",
    "GetDoNotAllowFootprints": "keepout_footprints",
    "GetPlacementAreaEnabled": "placement_enabled",
    "GetPlacementAreaSource": "placement_source",
    "GetPlacementAreaSourceType": "placement_source_type",
    "GetIsRuleArea": "is_rule_area",
    "IsFilled": "is_filled",
    "GetLocalFlags": "local_flags",
}


def install_overlays(zone_class):
    for name, key in GETTERS_WITH_OVERLAY.items():
        original = getattr(zone_class, name)

        def getter(self, *args, original=original, key=key):
            members = self.__dict__.get("_members")
            if members is not None and key in members:
                return members[key]
            return original(self, *args)

        getter.__name__ = name
        setattr(zone_class, name, getter)


def _type_error(method, position, kind):
    return TypeError(f"in method '{method}', argument {position} of type '{kind}'")


def _int_argument(value, method, position=2, kind="int"):
    if not isinstance(value, int):
        raise _type_error(method, position, kind)
    return int(value)


def _double_argument(value, method, position=2):
    if isinstance(value, bool) or not isinstance(value, (int, float)):
        raise _type_error(method, position, "double")
    return float(value)


def _bool_argument(value, method, position=2):
    if not isinstance(value, bool):
        raise _type_error(method, position, "bool")
    return value


class ZONE_EXTRA:
    def _member(self, key, value):
        members = self.__dict__.get("_members")
        if members is None:
            members = self._members = {}
        members[key] = value

    def _copper_message(self):
        return self._proto.copper_settings if self._proto.WhichOneof("settings") == "copper_settings" else None

    def _rule_message(self):
        return self._proto.rule_area_settings if self._proto.WhichOneof("settings") == "rule_area_settings" else None

    def _changed_refill(self, key, value):
        members = self.__dict__.get("_members", {})
        current = members.get(key)
        self._member(key, value)
        return current != value

    def SetFillMode(self, mode):
        mode = _int_argument(mode, "ZONE_SetFillMode")
        self._member("fill_mode", mode)
        copper = self._copper_message()
        if copper is not None:
            copper.fill_mode = proto.ZoneFillMode.ZFM_HATCHED if mode == C.ZONE_FILL_MODE_HATCH_PATTERN else proto.ZoneFillMode.ZFM_SOLID
            self._touch()

    def SetLocalClearance(self, clearance):
        if clearance is not None and not isinstance(clearance, int):
            raise _type_error("ZONE_SetLocalClearance", 2, "std::optional< int >")
        value = 0 if clearance is None else int(clearance)
        self._member("local_clearance", value)
        copper = self._copper_message()
        if copper is not None:
            copper.clearance.value_nm = value
            self._touch()

    def SetMinThickness(self, thickness):
        thickness = _int_argument(thickness, "ZONE_SetMinThickness")
        self._member("min_thickness", thickness)
        self._member("hatch_thickness", max(self.GetHatchThickness(), thickness))
        self._member("hatch_gap", max(self.GetHatchGap(), thickness))
        self.SetNeedRefill(True)
        copper = self._copper_message()
        if copper is not None:
            copper.min_thickness.value_nm = thickness
            copper.hatch_settings.thickness.value_nm = self.GetHatchThickness()
            copper.hatch_settings.gap.value_nm = self.GetHatchGap()
            self._touch()

    def SetThermalReliefGap(self, gap):
        gap = _int_argument(gap, "ZONE_SetThermalReliefGap")
        if gap != self.GetThermalReliefGap():
            self.SetNeedRefill(True)
        self._member("thermal_gap", gap)
        copper = self._copper_message()
        if copper is not None:
            copper.connection.thermal_spokes.gap.value_nm = gap
            self._touch()

    def SetThermalReliefSpokeWidth(self, width):
        width = _int_argument(width, "ZONE_SetThermalReliefSpokeWidth")
        if width != self.GetThermalReliefSpokeWidth():
            self.SetNeedRefill(True)
        self._member("thermal_spoke_width", width)
        copper = self._copper_message()
        if copper is not None:
            copper.connection.thermal_spokes.width.value_nm = width
            self._touch()

    def SetPadConnection(self, connection):
        from ._items import ZONE_CONNECTIONS_TO_PROTO

        connection = _int_argument(connection, "ZONE_SetPadConnection", 2, "ZONE_CONNECTION")
        self._member("pad_connection", connection)
        copper = self._copper_message()
        if copper is not None and connection in ZONE_CONNECTIONS_TO_PROTO:
            copper.connection.zone_connection = ZONE_CONNECTIONS_TO_PROTO[connection]
            self._touch()

    def SetHatchThickness(self, thickness):
        thickness = _int_argument(thickness, "ZONE_SetHatchThickness")
        self._member("hatch_thickness", thickness)
        copper = self._copper_message()
        if copper is not None:
            copper.hatch_settings.thickness.value_nm = thickness
            self._touch()

    def SetHatchGap(self, gap):
        gap = _int_argument(gap, "ZONE_SetHatchGap")
        self._member("hatch_gap", gap)
        copper = self._copper_message()
        if copper is not None:
            copper.hatch_settings.gap.value_nm = gap
            self._touch()

    def SetHatchOrientation(self, angle):
        if not isinstance(angle, EDA_ANGLE):
            raise _type_error("ZONE_SetHatchOrientation", 2, "EDA_ANGLE const &")
        self._member("hatch_orientation", EDA_ANGLE(angle.AsDegrees()))
        copper = self._copper_message()
        if copper is not None:
            copper.hatch_settings.orientation.value_degrees = angle.AsDegrees()
            self._touch()

    def SetHatchSmoothingLevel(self, level):
        self._member("hatch_smoothing_level", _int_argument(level, "ZONE_SetHatchSmoothingLevel"))

    def SetHatchSmoothingValue(self, value):
        value = _double_argument(value, "ZONE_SetHatchSmoothingValue")
        self._member("hatch_smoothing_value", value)
        copper = self._copper_message()
        if copper is not None:
            copper.hatch_settings.hatch_smoothing_ratio = value
            self._touch()

    def SetHatchHoleMinArea(self, value):
        value = _double_argument(value, "ZONE_SetHatchHoleMinArea")
        self._member("hatch_hole_min_area", value)
        copper = self._copper_message()
        if copper is not None:
            copper.hatch_settings.hatch_hole_min_area_ratio = value
            self._touch()

    def SetHatchBorderAlgorithm(self, algorithm):
        algorithm = _int_argument(algorithm, "ZONE_SetHatchBorderAlgorithm")
        self._member("hatch_border_algorithm", algorithm)
        copper = self._copper_message()
        if copper is not None:
            copper.hatch_settings.border_mode = proto.ZoneHatchFillBorderMode.ZHFBM_USE_HATCH_THICKNESS if algorithm else proto.ZoneHatchFillBorderMode.ZHFBM_USE_MIN_ZONE_THICKNESS
            self._touch()

    def SetBorderHatchPitch(self, pitch):
        pitch = _int_argument(pitch, "ZONE_SetBorderHatchPitch")
        self._member("border_hatch_pitch", pitch)
        self._proto.border.pitch.value_nm = pitch
        self._touch()

    def SetHatchStyle(self, style):
        style = _int_argument(style, "ZONE_SetHatchStyle", 2, "ZONE_BORDER_DISPLAY_STYLE")
        self._member("border_style", style)
        if style in BORDER_STYLE_TO_PROTO:
            self._proto.border.style = BORDER_STYLE_TO_PROTO[style]
            self._touch()

    def SetBorderDisplayStyle(self, style, pitch, rebuild):
        style = _int_argument(style, "ZONE_SetBorderDisplayStyle", 2, "ZONE_BORDER_DISPLAY_STYLE")
        pitch = _int_argument(pitch, "ZONE_SetBorderDisplayStyle", 3)
        _bool_argument(rebuild, "ZONE_SetBorderDisplayStyle", 4)
        self.SetHatchStyle(style)
        self.SetBorderHatchPitch(pitch)

    def SetIslandRemovalMode(self, mode):
        mode = _int_argument(mode, "ZONE_SetIslandRemovalMode", 2, "ISLAND_REMOVAL_MODE")
        self._member("island_mode", mode)
        copper = self._copper_message()
        if copper is not None:
            copper.island_mode = mode + 1
            self._touch()

    def SetMinIslandArea(self, area):
        area = _int_argument(area, "ZONE_SetMinIslandArea", 2, "long long")
        self._member("min_island_area", area)
        copper = self._copper_message()
        if copper is not None:
            copper.min_island_area = area
            self._touch()

    def SetCornerSmoothingType(self, kind):
        kind = _int_argument(kind, "ZONE_SetCornerSmoothingType", 2, "ZONE_SETTINGS::CORNER_SMOOTHING")
        self._member("corner_smoothing", kind)
        copper = self._copper_message()
        if copper is not None:
            _wire.append_varint(copper, 11, kind + 1)
            self._touch()

    def SetCornerRadius(self, radius):
        radius = _int_argument(radius, "ZONE_SetCornerRadius", 2, "unsigned int")
        if radius < 0:
            raise OverflowError("in method 'ZONE_SetCornerRadius', argument 2 of type 'unsigned int'")
        if radius != self.GetCornerRadius():
            self.SetNeedRefill(True)
        self._member("corner_radius", radius)

    def SetIsRuleArea(self, enable):
        enable = _bool_argument(enable, "ZONE_SetIsRuleArea")
        self._member("is_rule_area", enable)
        message = self._proto
        if enable == (message.type == proto.ZoneType.ZT_RULE_AREA):
            return
        if enable:
            settings = proto.RuleAreaSettings(
                keepout_copper=self.GetDoNotAllowZoneFills(),
                keepout_vias=self.GetDoNotAllowVias(),
                keepout_tracks=self.GetDoNotAllowTracks(),
                keepout_pads=self.GetDoNotAllowPads(),
                keepout_footprints=self.GetDoNotAllowFootprints(),
                placement_enabled=self.GetPlacementAreaEnabled(),
                placement_source_type=self.GetPlacementAreaSourceType() + 1,
                placement_source=self.GetPlacementAreaSource(),
            )
            if message.WhichOneof("settings") == "copper_settings":
                self._copper_before = proto.CopperZoneSettings()
                self._copper_before.CopyFrom(message.copper_settings)
            message.type = proto.ZoneType.ZT_RULE_AREA
            message.rule_area_settings.CopyFrom(settings)
        else:
            message.type = proto.ZoneType.ZT_COPPER
            message.copper_settings.CopyFrom(self.__dict__.get("_copper_before") or self._new_message().copper_settings)
        self._touch()

    def SetPlacementAreaEnabled(self, enabled):
        enabled = _bool_argument(enabled, "ZONE_SetPlacementAreaEnabled")
        self._member("placement_enabled", enabled)
        rule = self._rule_message()
        if rule is not None:
            rule.placement_enabled = enabled
            self._touch()

    def SetPlacementAreaSource(self, source):
        if isinstance(source, bytes):
            source = source.decode("utf-8")
        if not isinstance(source, str):
            source = str(source)
        self._member("placement_source", source)
        rule = self._rule_message()
        if rule is not None:
            rule.placement_source = source
            self._touch()

    def SetPlacementAreaSourceType(self, kind):
        kind = _int_argument(kind, "ZONE_SetPlacementAreaSourceType", 2, "PLACEMENT_SOURCE_T")
        self._member("placement_source_type", kind)
        rule = self._rule_message()
        if rule is not None:
            rule.placement_source_type = kind + 1
            self._touch()

    def _set_keepout(self, key, field, method, enable):
        enable = _bool_argument(enable, method)
        self._member(key, enable)
        rule = self._rule_message()
        if rule is not None:
            setattr(rule, field, enable)
            self._touch()

    def SetDoNotAllowZoneFills(self, enable):
        self._set_keepout("keepout_zone_fills", "keepout_copper", "ZONE_SetDoNotAllowZoneFills", enable)

    def SetDoNotAllowVias(self, enable):
        self._set_keepout("keepout_vias", "keepout_vias", "ZONE_SetDoNotAllowVias", enable)

    def SetDoNotAllowTracks(self, enable):
        self._set_keepout("keepout_tracks", "keepout_tracks", "ZONE_SetDoNotAllowTracks", enable)

    def SetDoNotAllowPads(self, enable):
        self._set_keepout("keepout_pads", "keepout_pads", "ZONE_SetDoNotAllowPads", enable)

    def SetDoNotAllowFootprints(self, enable):
        self._set_keepout("keepout_footprints", "keepout_footprints", "ZONE_SetDoNotAllowFootprints", enable)

    def SetIsFilled(self, filled):
        self._member("is_filled", _bool_argument(filled, "ZONE_SetIsFilled"))

    def NeedRefill(self):
        return self.__dict__.get("_members", {}).get("need_refill", False)

    def SetNeedRefill(self, need):
        self._member("need_refill", _bool_argument(need, "ZONE_SetNeedRefill"))

    def SetLocalFlags(self, flags):
        self._member("local_flags", _int_argument(flags, "ZONE_SetLocalFlags"))

    def GetFillFlag(self, layer):
        _int_argument(layer, "ZONE_GetFillFlag", 2, "PCB_LAYER_ID")
        return int(layer in self.__dict__.get("_members", {}).get("fill_flags", set()))

    def SetFillFlag(self, layer, flag):
        layer = _swig_int(layer, "ZONE_SetFillFlag", 2, "PCB_LAYER_ID")
        flags = set(self.__dict__.get("_members", {}).get("fill_flags", set()))
        (flags.add if _bool_argument(flag, "ZONE_SetFillFlag", 3) else flags.discard)(layer)
        self._member("fill_flags", flags)

    def SetTeardropAreaType(self, kind):
        if kind is None:
            raise TypeError("invalid null reference in method 'ZONE_SetTeardropAreaType', argument 2 of type 'TEARDROP_TYPE'")
        if not isinstance(kind, SwigPyObject):
            raise _type_error("ZONE_SetTeardropAreaType", 2, "TEARDROP_TYPE")
        self._member("teardrop_type", kind)

    def GetTeardropAreaType(self):
        return self.__dict__.get("_members", {}).get("teardrop_type") or SwigPyObject("TEARDROP_TYPE *")

    def SetNetCode(self, code, no_assert=False):
        if self.GetBoard() is not None:
            super().SetNetCode(code if self.IsOnCopperLayer() else 0)

    def SameNet(self, other):
        if not isinstance(other, ZONE_EXTRA):
            raise _type_error("ZONE_SameNet", 2, "ZONE const *")
        return self.GetNetCode() == other.GetNetCode()

    def HigherPriority(self, other):
        if not isinstance(other, ZONE_EXTRA):
            raise _type_error("ZONE_HigherPriority", 2, "ZONE const *")
        if self.GetAssignedPriority() != other.GetAssignedPriority():
            return self.GetAssignedPriority() > other.GetAssignedPriority()
        return self.m_Uuid.AsString() > other.m_Uuid.AsString()

    def SetLayerSetAndRemoveUnusedFills(self, layers):
        from ._lset import LSET

        if not isinstance(layers, LSET):
            raise _type_error("ZONE_SetLayerSetAndRemoveUnusedFills", 2, "LSET")
        self.SetLayerSet(layers)
        wanted = {int(layer) for layer in layers.Seq()}
        kept = [fill for fill in self._proto.filled_polygons if int(_layer_of(fill)) in wanted]
        del self._proto.filled_polygons[:]
        self._proto.filled_polygons.extend(kept)
        self._touch()

    def UnFill(self):
        had = bool(len(self._proto.filled_polygons))
        del self._proto.filled_polygons[:]
        self._member("is_filled", False)
        self._proto.filled = False
        self._touch()
        return had

    def Serialize(self, container):
        raise _type_error("ZONE_Serialize", 2, "google::protobuf::Any &")

    def Deserialize(self, container):
        raise _type_error("ZONE_Deserialize", 2, "google::protobuf::Any const &")

    def ViewGetLOD(self, layer, view):
        _int_argument(layer, "ZONE_ViewGetLOD", 2)
        if view is not None:
            raise _type_error("ZONE_ViewGetLOD", 3, "KIGFX::VIEW const *")
        return 0.0

    def InitDataFromSrcInCopyCtor(self, source, layer=C.UNDEFINED_LAYER):
        if not isinstance(source, ZONE_EXTRA):
            raise _type_error("ZONE_InitDataFromSrcInCopyCtor", 2, "ZONE const &")
        self._proto.CopyFrom(source._proto)
        self._members = dict(source.__dict__.get("_members", {}))
        self._touch()

    def CacheBoundingBox(self):
        return None

    def CacheTriangulation(self, layer=C.UNDEFINED_LAYER):
        return None


def _layer_of(fill):
    from ._layers import layer_from_proto

    return layer_from_proto(fill.layer)
