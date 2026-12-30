from . import _constants as C
from . import _wire
from ._geometry import VECTOR2I
from ._layers import is_copper_layer

TYPE_DESCRIPTIONS = {
    "FOOTPRINT": "Footprint",
    "PAD": "Pad",
    "PCB_SHAPE": "Graphic",
    "PCB_TEXT": "Text",
    "PCB_TRACK": "Track",
    "PCB_ARC": "Track",
    "PCB_VIA": "Via",
    "ZONE": "Zone",
}
ESCAPES = {
    "{dblquote}": '"',
    "{quote}": "'",
    "{lt}": "<",
    "{gt}": ">",
    "{backslash}": "\\",
    "{slash}": "/",
    "{bar}": "|",
    "{comma}": ",",
    "{colon}": ":",
    "{tab}": "\t",
    "{return}": "\n",
}
SIDE_SPECIFIC_LAYERS = {
    C.F_Adhes, C.B_Adhes, C.F_Paste, C.B_Paste, C.F_SilkS, C.B_SilkS, C.F_Mask, C.B_Mask, C.F_CrtYd, C.B_CrtYd, C.F_Fab, C.B_Fab,
}
SHAPE_FRIENDLY_NAMES = {"circle": "Circle", "arc": "Arc", "bezier": "Curve", "polygon": "Polygon", "rectangle": "Rectangle", "segment": "Segment"}


def unescape(text):
    for escaped, plain in ESCAPES.items():
        text = text.replace(escaped, plain)
    return text


class EDA_ITEM_READS:
    def IsReplaceable(self):
        return False

    def HasSelectedAncestorGroup(self):
        return False

    def IsGroupableType(self):
        return True

    def IsIndexedInBoard(self):
        return not self._unplaced_copy

    def IsKnockout(self):
        return False

    def HasHole(self):
        return False

    def HasDrilledHole(self):
        return False

    def HasLineStroke(self):
        return False

    def IsSideSpecific(self):
        return any(int(layer) in SIDE_SPECIFIC_LAYERS or is_copper_layer(int(layer)) for layer in self.GetLayerSet().Seq())

    def IsConnected(self):
        return False

    def GetTypeDesc(self):
        return TYPE_DESCRIPTIONS.get(self._class_name, self._class_name)

    def GetFriendlyName(self):
        return self.GetTypeDesc()

    def GetSortPosition(self):
        return self.GetPosition()

    def GetFocusPosition(self):
        return self.GetPosition()

    def GetParentGroupId(self):
        from ._items import KIID

        group = self.GetParentGroup()
        return group.m_Uuid if group is not None else KIID("00000000-0000-0000-0000-000000000000")

    def GetEffectiveHoleShape(self):
        return None


TEARDROP_DEFAULTS = {
    "enabled": False,
    "curved": False,
    "allow_two_tracks": True,
    "prefer_zone_connections": True,
    "max_length": 1000000,
    "max_width": 2000000,
    "best_length_ratio": 0.5,
    "best_width_ratio": 1.0,
    "max_track_width": 0.9,
}


class TEARDROP_READS:
    _teardrop_field = 0

    def _teardrop(self):
        values = dict(TEARDROP_DEFAULTS)
        if not self._teardrop_field:
            values.update(getattr(self, "_local_teardrop", {}))
            return values
        from ._kelvin import KelvinPadTeardropSettings

        message = _wire.unknown_message(self._proto, self._teardrop_field, KelvinPadTeardropSettings)
        if message.mode:
            values["enabled"] = message.mode == 2
            values["curved"] = message.curved_edges
            values["allow_two_tracks"] = message.allow_multiple_track_segments
            values["prefer_zone_connections"] = message.prefer_zone_connection
            values["max_length"] = message.max_length.value_nm if message.HasField("max_length") else values["max_length"]
            values["max_width"] = message.max_width.value_nm if message.HasField("max_width") else values["max_width"]
            values["best_length_ratio"] = message.best_length_ratio
            values["best_width_ratio"] = message.best_width_ratio
            values["max_track_width"] = message.max_track_width_ratio
        return values

    def GetTeardropsEnabled(self):
        return self._teardrop()["enabled"]

    def GetTeardropCurved(self):
        return self._teardrop()["curved"]

    def GetTeardropAllowSpanTwoTracks(self):
        return self._teardrop()["allow_two_tracks"]

    def GetTeardropPreferZoneConnections(self):
        return self._teardrop()["prefer_zone_connections"]

    def GetTeardropMaxLength(self):
        return self._teardrop()["max_length"]

    def GetTeardropMaxWidth(self):
        return self._teardrop()["max_width"]

    def GetTeardropBestLengthRatio(self):
        return self._teardrop()["best_length_ratio"]

    def GetTeardropBestWidthRatio(self):
        return self._teardrop()["best_width_ratio"]

    def GetTeardropMaxTrackWidth(self):
        return self._teardrop()["max_track_width"]

    def GetDisplayNetname(self):
        return unescape(self.GetShortNetname())

    def GetNetnameMsg(self):
        name = unescape(self.GetNetname())
        return f"[{name}]" if name else "[<no net>]"

    def GetLocalClearance(self, _source=""):
        return None
