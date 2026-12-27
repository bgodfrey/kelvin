import json
import os
import re

from ._design_extra import BDS_EXTRA
from ._geometry import VECTOR2I
from ._swig import _swig_int

FILE_KEYS = {
    "m_SolderMaskExpansion": "pad_to_mask_clearance",
    "m_SolderMaskMinWidth": "solder_mask_min_width",
    "m_SolderPasteMargin": "pad_to_paste_clearance",
}
RATIO_KEY = "pad_to_paste_clearance_ratio"
MASK_PASTE_ARGUMENTS = {
    "m_SolderMaskExpansion": "solder_mask_expansion",
    "m_SolderMaskMinWidth": "solder_mask_min_width",
    "m_TentViasFront": "tent_vias_front",
    "m_TentViasBack": "tent_vias_back",
    "m_SolderPasteMargin": "solder_paste_margin",
    "m_SolderPasteMarginRatio": "solder_paste_margin_ratio",
    "m_AllowSoldermaskBridgesInFPs": "allow_soldermask_bridges_in_fps",
}
NO_PROJECT_ANNULAR_WIDTH = 100000


SCALED_RULES = {
    "min_clearance": ("m_MinClearance", 0.0, 0.0, 25.0),
    "min_connection": ("m_MinConn", 0.0, 0.0, 100.0),
    "min_track_width": ("m_TrackMinWidth", 0.2, 0.0, 25.0),
    "min_via_annular_width": ("m_ViasMinAnnularWidth", 0.5, 0.0, 25.0),
    "min_via_diameter": ("m_ViasMinSize", 0.5, 0.0, 25.0),
    "min_through_hole_diameter": ("m_MinThroughDrill", 0.3, 0.0, 25.0),
    "min_microvia_diameter": ("m_MicroViasMinSize", 0.2, 0.0, 10.0),
    "min_microvia_drill": ("m_MicroViasMinDrill", 0.1, 0.0, 10.0),
    "min_hole_to_hole": ("m_HoleToHoleMin", 0.25, 0.0, 10.0),
    "min_hole_clearance": ("m_HoleClearance", 0.25, 0.0, 100.0),
    "min_silk_clearance": ("m_SilkClearance", 0.0, -10.0, 100.0),
    "min_groove_width": ("m_MinGrooveWidth", 0.0, 0.0, 25.0),
    "min_text_height": ("m_MinSilkTextHeight", 0.8, 0.0, 100.0),
    "min_text_thickness": ("m_MinSilkTextThickness", 0.08, 0.0, 25.0),
    "min_copper_edge_clearance": ("m_CopperEdgeClearance", 0.5, -0.01, 25.0),
    "max_error": ("m_MaxError", 0.005, 0.0001, 1.0),
    "solder_mask_to_copper_clearance": ("m_SolderMaskToCopperClearance", 0.0, 0.0, 25.0),
}


def _kiround(value):
    return int(value - 0.5) if value < 0 else int(value + 0.5)


def _scaled(millimetres, default, low, high):
    value = _kiround(millimetres * 1e6)
    default_units = _kiround(default * 1e6)
    return default_units if value > _kiround(high * 1e6) or value < _kiround(low * 1e6) else value


def _nanometres(text):
    return int(round(float(text) * 1e6))


def _millimetres(value):
    return f"{value / 1e6:.6f}".rstrip("0").rstrip(".") or "0"


def _read(text, key):
    match = re.search(r"\(" + key + r"\s+(-?[0-9.]+)\)", text)
    return float(match.group(1)) if match else None


LEGACY_RULES = {
    "clearance_min": "m_MinClearance",
    "trace_min": "m_TrackMinWidth",
    "via_min_annulus": "m_ViasMinAnnularWidth",
    "via_min_size": "m_ViasMinSize",
    "through_hole_min": "m_MinThroughDrill",
    "via_min_drill": "m_MinThroughDrill",
    "hole_to_hole_min": "m_HoleToHoleMin",
    "uvia_min_size": "m_MicroViasMinSize",
    "uvia_min_drill": "m_MicroViasMinDrill",
    "max_error": "m_MaxError",
}
LEGACY_MARKERS = frozenset(("trace_clearance", "zone_clearance", "zone_45_only", "via_size", "via_drill", "uvia_size", "uvia_drill", "uvias_allowed", "blind_buried_vias_allowed", "pad_size", "pad_drill", "defaults", "user_via", "user_diff_pair"))
LEGACY_LINES = {
    "segment_width": ("copper", "line"),
    "edge_width": ("edges", "line"),
    "mod_edge_width": ("silk", "line"),
    "pcb_text_width": ("copper", "thickness"),
    "mod_text_width": ("silk", "thickness"),
    "pcb_text_size": ("copper", "size"),
    "mod_text_size": ("silk", "size"),
}
DEFAULT_LINES = {
    "copper_line_width": "copper",
    "courtyard_line_width": "courtyard",
    "edge_cuts_line_width": "edges",
    "silk_line_width": "silk",
    "fab_layers_line_width": "fab",
    "other_layers_line_width": "other",
}
DEFAULT_TEXTS = {
    "copper_text_dims": "copper",
    "silk_text_dims": "silk",
    "fab_layers_text_dims": "fab",
    "other_layers_text_dims": "other",
}


def _tree(text):
    stack = [[]]
    for token in re.findall(r'\(|\)|"(?:[^"\\]|\\.)*"|[^\s()"]+', text):
        if token == "(":
            stack.append([])
        elif token == ")":
            if len(stack) > 1:
                done = stack.pop()
                stack[-1].append(done)
        else:
            stack[-1].append(token.strip('"'))
    return stack[0]


def _units(token):
    return _kiround(float(token) * 1e6)


def _legacy_setup(setup):
    block = _block(setup, "setup")
    found = {"loaded": False, "edge": False, "values": {}, "classes": {}, "track_widths": [], "vias": [], "pairs": [], "pad": {}, "zone_clearance": None}
    if block is None:
        return found
    nodes = _tree(block)
    if not nodes or not isinstance(nodes[0], list):
        return found
    values = found["values"]
    classes = found["classes"]

    def update(name, field, value):
        classes.setdefault(name, {})[field] = value

    def apply(node):
        key = node[0] if node and isinstance(node[0], str) else None
        arguments = [argument for argument in node[1:] if isinstance(argument, str)]
        try:
            if key in LEGACY_RULES:
                values[LEGACY_RULES[key]] = _units(arguments[0])
            elif key == "user_trace_width":
                if not found["track_widths"]:
                    found["track_widths"].append(0)
                found["track_widths"].append(_units(arguments[0]))
            elif key == "pad_size":
                found["pad"]["size"] = (_units(arguments[0]), _units(arguments[1]))
            elif key == "pad_drill":
                found["pad"]["drill"] = _units(arguments[0])
            elif key == "zone_clearance":
                found["zone_clearance"] = _units(arguments[0])
            elif key == "user_via":
                if not found["vias"]:
                    found["vias"].append((0, 0))
                found["vias"].append((_units(arguments[0]), _units(arguments[1])))
            elif key == "user_diff_pair":
                found["pairs"].append(tuple(_units(argument) for argument in arguments[:3]))
            elif key in LEGACY_LINES:
                name, field = LEGACY_LINES[key]
                update(name, field, (_units(arguments[0]), _units(arguments[1])) if field == "size" else _units(arguments[0]))
            elif key in DEFAULT_LINES:
                update(DEFAULT_LINES[key], "line", _units(arguments[0]))
            elif key in DEFAULT_TEXTS:
                name = DEFAULT_TEXTS[key]
                for child in node[1:]:
                    if isinstance(child, list) and child and child[0] == "size":
                        update(name, "size", (_units(child[1]), _units(child[2])))
                    elif isinstance(child, list) and child and child[0] == "thickness":
                        update(name, "thickness", _units(child[1]))
                    elif child == "italic" or (isinstance(child, list) and child[:1] == ["italic"]):
                        update(name, "italic", True)
                    elif child == "keep_upright" or (isinstance(child, list) and child[:1] == ["keep_upright"]):
                        update(name, "upright", True)
            elif key == "edge_clearance":
                values["m_CopperEdgeClearance"] = _units(arguments[0])
                found["edge"] = True
            elif key == "dimension_units":
                values["m_DimensionUnitsMode"] = int(arguments[0])
            elif key == "dimension_precision":
                values["m_DimensionPrecision"] = int(arguments[0])
        except (IndexError, ValueError):
            return

    for node in nodes[0][1:]:
        if not isinstance(node, list) or not node or not isinstance(node[0], str):
            continue
        key = node[0]
        if key in LEGACY_RULES or key in LEGACY_MARKERS or key in LEGACY_LINES or key == "user_trace_width":
            found["loaded"] = True
        if key == "defaults":
            for child in node[1:]:
                if isinstance(child, list) and child:
                    apply(child)
        else:
            apply(node)
    return found


class VIA_DIMENSION:
    m_Diameter = 0
    m_Drill = 0

    def __init__(self, diameter=0, drill=0):
        self.m_Diameter = diameter
        self.m_Drill = drill

    def __eq__(self, other):
        return isinstance(other, VIA_DIMENSION) and (self.m_Diameter, self.m_Drill) == (other.m_Diameter, other.m_Drill)


class DIFF_PAIR_DIMENSION:
    m_Width = 0
    m_Gap = 0
    m_ViaGap = 0

    def __init__(self, width=0, gap=0, via_gap=0):
        self.m_Width = width
        self.m_Gap = gap
        self.m_ViaGap = via_gap

    def __eq__(self, other):
        return isinstance(other, DIFF_PAIR_DIMENSION) and (self.m_Width, self.m_Gap, self.m_ViaGap) == (other.m_Width, other.m_Gap, other.m_ViaGap)


LAYER_CLASSES = {
    "silk": (0.1, 1.0, 0.1),
    "copper": (0.2, 1.5, 0.3),
    "fab": (0.1, 1.0, 0.15),
    "other": (0.1, 1.0, 0.15),
}
STROKE = (1e-6, 100.0)
TEXT = (0.001, 250.0)


def _class_values(defaults):
    classes = {}

    def number(key, default, limits):
        found = defaults.get(key)
        millimetres = float(found) if isinstance(found, (int, float)) and not isinstance(found, bool) else default
        return _scaled(millimetres, default, limits[0], limits[1])

    def flag(key, default):
        found = defaults.get(key)
        return found if isinstance(found, bool) else default

    for name, (line, size, thickness) in LAYER_CLASSES.items():
        classes[name] = {
            "line": number(name + "_line_width", line, STROKE),
            "size": (number(name + "_text_size_h", size, TEXT), number(name + "_text_size_v", size, TEXT)),
            "thickness": number(name + "_text_thickness", thickness, STROKE),
            "italic": flag(name + "_text_italic", False),
            "upright": flag(name + "_text_upright", True),
        }
    for name, key, line in (("edges", "board_outline_line_width", 0.05), ("courtyard", "courtyard_line_width", 0.05)):
        classes[name] = {"line": number(key, line, STROKE), "size": (1000000, 1000000), "thickness": 150000, "italic": False, "upright": False}
    return classes


DEFAULT_FLAGS = (
    ("m_DimensionSuppressZeroes", ("dimensions", "suppress_zeroes"), True),
    ("m_DimensionKeepTextAligned", ("dimensions", "keep_text_aligned"), True),
    ("m_StyleFPFields", ("apply_defaults_to_fp_fields",), False),
    ("m_StyleFPText", ("apply_defaults_to_fp_text",), False),
    ("m_StyleFPShapes", ("apply_defaults_to_fp_shapes",), False),
    ("m_StyleFPDimensions", ("apply_defaults_to_fp_dimensions",), False),
    ("m_StyleFPBarcodes", ("apply_defaults_to_fp_barcodes",), False),
)
DEFAULT_INTEGERS = (
    ("m_DimensionUnitsMode", ("dimension_units",), 3),
    ("m_DimensionPrecision", ("dimension_precision",), 4),
    ("m_DimensionUnitsFormat", ("dimensions", "units_format"), 1),
    ("m_DimensionTextPosition", ("dimensions", "text_position"), 0),
    ("m_DimensionArrowLength", ("dimensions", "arrow_length"), 1270000),
    ("m_DimensionExtensionOffset", ("dimensions", "extension_offset"), 500000),
)


def _block(text, name):
    start = text.find("(" + name)
    if start < 0:
        return None
    end = start + 1
    depth = 1
    while end < len(text) and depth:
        depth += {"(": 1, ")": -1}.get(text[end], 0)
        end += 1
    return text[start:end]


def _front_back(setup, name, default):
    block = _block(setup, name)
    if block is None:
        return default, default
    result = []
    for side in ("front", "back"):
        found = re.search(r"\(" + side + r"\s+(yes|no|true|false)\)", block)
        if found:
            result.append(found.group(1) in ("yes", "true"))
        else:
            result.append(re.search(r"\b" + side + r"\b", block) is not None)
    return result[0], result[1]


def _boolean(setup, name, default):
    found = re.search(r"\(" + name + r"\s+(yes|no|true|false)\)", setup)
    return default if found is None else found.group(1) in ("yes", "true")


def _path(document, keys):
    for key in keys:
        if not isinstance(document, dict) or key not in document:
            return None
        document = document[key]
    return document


def _entries(items, keys):
    found = []
    for entry in items if isinstance(items, list) else []:
        if not isinstance(entry, dict) or not all(isinstance(entry.get(key), (int, float)) for key in keys):
            continue
        found.append(tuple(_kiround(float(entry[key]) * 1e6) for key in keys))
    return found


class BOARD_DESIGN_SETTINGS(BDS_EXTRA):
    def __init__(self, path=None):
        object.__setattr__(self, "_original", {})
        object.__setattr__(self, "_sent_settings", {})
        object.__setattr__(self, "_aux_origin", VECTOR2I(0, 0))
        object.__setattr__(self, "_grid_origin", VECTOR2I(0, 0))
        legacy = {"loaded": False}
        values = {"m_BoardThickness": 1600000, "m_ZoneKeepExternalFillets": False, "m_TentViasFront": True, "m_TentViasBack": True, "m_CoverViasFront": False, "m_CoverViasBack": False, "m_PlugViasFront": False, "m_PlugViasBack": False, "m_CapVias": False, "m_FillVias": False, "m_AllowSoldermaskBridgesInFPs": False, "m_HasStackup": False, "m_UseConnectedTrackWidth": False, "m_CurrentViaType": 4, "m_TempOverrideTrackWidth": False, "m_SolderMaskExpansion": 0, "m_SolderMaskMinWidth": 0, "m_SolderMaskToCopperClearance": 0, "m_SolderPasteMargin": 0, "m_SolderPasteMarginRatio": 0.0}
        if path:
            try:
                with open(path, encoding="utf-8") as handle:
                    text = handle.read()
            except OSError:
                text = ""
            setup = text[text.find("(setup") :] if "(setup" in text else ""
            legacy = _legacy_setup(setup)
            general = re.search(r"\(general\s+\(thickness\s+(-?[0-9.]+)\)", text)
            if general:
                values["m_BoardThickness"] = _nanometres(general.group(1))
            for attribute, key in FILE_KEYS.items():
                found = _read(setup, key)
                if found is not None:
                    values[attribute] = _nanometres(found)
            values["m_TentViasFront"], values["m_TentViasBack"] = _front_back(setup, "tenting", True)
            values["m_CoverViasFront"], values["m_CoverViasBack"] = _front_back(setup, "covering", False)
            values["m_PlugViasFront"], values["m_PlugViasBack"] = _front_back(setup, "plugging", False)
            values["m_CapVias"] = _boolean(setup, "capping", False)
            values["m_FillVias"] = _boolean(setup, "filling", False)
            values["m_AllowSoldermaskBridgesInFPs"] = _boolean(setup, "allow_soldermask_bridges_in_footprints", False)
            values["m_HasStackup"] = "(stackup" in setup
            ratio = _read(setup, RATIO_KEY)
            if ratio is not None:
                values["m_SolderPasteMarginRatio"] = ratio
            for name, field in (("_aux_origin", "aux_axis_origin"), ("_grid_origin", "grid_origin")):
                match = re.search(r"\(" + field + r"\s+(-?[0-9.]+)\s+(-?[0-9.]+)\)", setup)
                if match:
                    object.__setattr__(self, name, VECTOR2I(_nanometres(match.group(1)), _nanometres(match.group(2))))
        object.__setattr__(self, "_file_origins", {name: VECTOR2I(getattr(self, name).x, getattr(self, name).y) for name in ("_aux_origin", "_grid_origin")})
        rules = {}
        settings = {}
        project_loaded = False
        if path and not legacy["loaded"]:
            project = os.path.splitext(path)[0] + ".kicad_pro"
            try:
                with open(project, encoding="utf-8") as handle:
                    settings = json.load(handle).get("board", {}).get("design_settings", {})
                    rules = settings.get("rules", {})
                    project_loaded = True
            except (OSError, ValueError, AttributeError):
                settings = {}
                rules = {}
        fillets = settings.get("zones_allow_external_fillets")
        values["m_ZoneKeepExternalFillets"] = fillets if isinstance(fillets, bool) else False
        widths = settings.get("track_widths")
        values["m_TrackWidthList"] = [_kiround(float(width) * 1e6) for width in widths if isinstance(width, (int, float)) and not isinstance(width, bool)] if isinstance(widths, list) else []
        values["m_ViasDimensionsList"] = [VIA_DIMENSION(*found) for found in _entries(settings.get("via_dimensions"), ("diameter", "drill"))]
        values["m_DiffPairDimensionsList"] = [DIFF_PAIR_DIMENSION(*found) for found in _entries(settings.get("diff_pair_dimensions"), ("width", "gap", "via_gap"))]
        defaults = settings.get("defaults")
        for attribute, keys, default in DEFAULT_FLAGS:
            found = _path(defaults if isinstance(defaults, dict) else {}, keys)
            values[attribute] = found if isinstance(found, bool) else default
        for attribute, keys, default in DEFAULT_INTEGERS:
            found = _path(defaults if isinstance(defaults, dict) else {}, keys)
            values[attribute] = found if isinstance(found, int) and not isinstance(found, bool) else default
        values["_classes"] = _class_values(defaults if isinstance(defaults, dict) else {})
        values["_track_width_index"] = 0
        values["_via_size_index"] = 0
        values["_diff_pair_index"] = 0
        values["_use_custom_track_via"] = False
        values["_use_custom_diff_pair"] = False
        values["_custom"] = None
        for key, (attribute, default, low, high) in SCALED_RULES.items():
            found = rules.get(key)
            millimetres = float(found) if isinstance(found, (int, float)) and not isinstance(found, bool) else default
            values[attribute] = _scaled(millimetres, default, low, high)
        spokes = rules.get("min_resolved_spokes")
        values["m_MinResolvedSpokes"] = spokes if isinstance(spokes, int) and 0 <= spokes <= 99 else 2
        use_height = rules.get("use_height_for_length_calcs")
        values["m_UseHeightForLengthCalcs"] = use_height if isinstance(use_height, bool) else True
        if not project_loaded:
            values["m_ViasMinAnnularWidth"] = NO_PROJECT_ANNULAR_WIDTH
            values["m_DimensionUnitsFormat"] = 0
            for layer_class in values["_classes"].values():
                layer_class["upright"] = False
        if legacy["loaded"]:
            values.update(legacy["values"])
            for name, fields in legacy["classes"].items():
                values["_classes"][name].update(fields)
            if legacy["track_widths"]:
                values["m_TrackWidthList"] = list(legacy["track_widths"])
            if legacy["vias"]:
                values["m_ViasDimensionsList"] = [VIA_DIMENSION(*via) for via in legacy["vias"]]
            if legacy["pairs"]:
                values["m_DiffPairDimensionsList"] = [DIFF_PAIR_DIMENSION(*pair) for pair in legacy["pairs"]]
        for attribute, value in values.items():
            object.__setattr__(self, attribute, value)
            self._original[attribute] = value

    def GetAuxOrigin(self):
        return VECTOR2I(self._aux_origin.x, self._aux_origin.y)

    def GetGridOrigin(self):
        return VECTOR2I(self._grid_origin.x, self._grid_origin.y)

    def GetCopperLayerCount(self):
        return self._board.GetCopperLayerCount()

    def GetEnabledLayers(self):
        return self._board.GetEnabledLayers()

    def IsLayerEnabled(self, layer):
        return self._board.IsLayerEnabled(layer)

    def GetBoardThickness(self):
        return self.m_BoardThickness

    def GetHolePlatingThickness(self):
        return 20000

    def GetUserDefinedLayerCount(self):
        return self._board.GetUserDefinedLayerCount()

    def GetCurrentNetClassName(self):
        return ""

    def GetSmallestClearanceValue(self):
        settings = self.m_NetSettings
        clearance = settings.GetDefaultNetclass().GetClearance()
        for net_class in settings.GetNetclasses().values():
            clearance = min(clearance, net_class.GetClearance())
        return clearance

    def GetCurrentDiffPairViaGap(self):
        if self._use_custom_diff_pair:
            return self._custom_values()["pair"][2]
        if self._diff_pair_index <= 0 or self._diff_pair_index >= len(self.m_DiffPairDimensionsList):
            default = self._default_class()
            return default.GetDiffPairViaGap() if default.HasDiffPairViaGap() else self.GetCurrentDiffPairGap()
        return self.m_DiffPairDimensionsList[self._diff_pair_index].m_ViaGap

    def GetDRCEpsilon(self):
        return 500

    def GetLayerClass(self, layer):
        from ._layer_ids import IsCopperLayer
        from ._constants import B_CrtYd, B_Fab, B_SilkS, Edge_Cuts, F_CrtYd, F_Fab, F_SilkS

        layer = _swig_int(layer, "BOARD_DESIGN_SETTINGS_GetLayerClass", 2, "PCB_LAYER_ID")
        if layer in (F_SilkS, B_SilkS):
            return 0
        if IsCopperLayer(layer):
            return 1
        if layer == Edge_Cuts:
            return 2
        if layer in (F_CrtYd, B_CrtYd):
            return 3
        if layer in (F_Fab, B_Fab):
            return 4
        return 5

    def _class_of(self, layer):
        return self._classes[("silk", "copper", "edges", "courtyard", "fab", "other")[self.GetLayerClass(layer)]]

    def GetLineThickness(self, layer):
        return self._class_of(layer)["line"]

    def GetTextSize(self, layer):
        width, height = self._class_of(layer)["size"]
        return VECTOR2I(width, height)

    def GetTextThickness(self, layer):
        return self._class_of(layer)["thickness"]

    def GetTextItalic(self, layer):
        return self._class_of(layer)["italic"]

    def GetTextUpright(self, layer):
        return self._class_of(layer)["upright"]

    def UseNetClassTrack(self):
        return self._track_width_index <= 0 and not self._use_custom_track_via

    def UseNetClassVia(self):
        return self._via_size_index <= 0 and not self._use_custom_track_via

    def UseNetClassDiffPair(self):
        return self._diff_pair_index == 0 and not self._use_custom_diff_pair

    def GetTrackWidthIndex(self):
        return self._track_width_index

    def SetTrackWidthIndex(self, index):
        self._track_width_index = min(index, len(self.m_TrackWidthList) - 1)
        self._use_custom_track_via = False

    def GetViaSizeIndex(self):
        return self._via_size_index

    def SetViaSizeIndex(self, index):
        self._via_size_index = min(index, len(self.m_ViasDimensionsList) - 1)
        self._use_custom_track_via = False

    def GetDiffPairIndex(self):
        return self._diff_pair_index

    def SetDiffPairIndex(self, index):
        if self.m_DiffPairDimensionsList:
            self._diff_pair_index = min(index, len(self.m_DiffPairDimensionsList) - 1)
        self._use_custom_diff_pair = False

    def _custom_values(self):
        if self._custom is None:
            default = self._default_class()
            object.__setattr__(
                self,
                "_custom",
                {
                    "track": default.GetTrackWidth(),
                    "via": default.GetViaDiameter(),
                    "drill": default.GetViaDrill(),
                    "pair": [default.GetDiffPairWidth(), default.GetDiffPairGap(), default.GetDiffPairViaGap()],
                },
            )
        return self._custom

    def SetCustomTrackWidth(self, width):
        self._custom_values()["track"] = width

    def GetCustomTrackWidth(self):
        return self._custom_values()["track"]

    def SetCustomViaSize(self, size):
        self._custom_values()["via"] = size

    def GetCustomViaSize(self):
        return self._custom_values()["via"]

    def SetCustomViaDrill(self, drill):
        self._custom_values()["drill"] = drill

    def GetCustomViaDrill(self):
        return self._custom_values()["drill"]

    def UseCustomTrackViaSize(self, enabled=None):
        if enabled is None:
            return self._use_custom_track_via
        self._use_custom_track_via = enabled

    def UseCustomDiffPairDimensions(self, enabled=None):
        if enabled is None:
            return self._use_custom_diff_pair
        self._use_custom_diff_pair = enabled

    def SetCustomDiffPairWidth(self, width):
        self._custom_values()["pair"][0] = width

    def GetCustomDiffPairWidth(self):
        return self._custom_values()["pair"][0]

    def SetCustomDiffPairGap(self, gap):
        self._custom_values()["pair"][1] = gap

    def GetCustomDiffPairGap(self):
        return self._custom_values()["pair"][1]

    def SetCustomDiffPairViaGap(self, gap):
        self._custom_values()["pair"][2] = gap

    def GetCustomDiffPairViaGap(self):
        pair = self._custom_values()["pair"]
        return pair[2] if pair[2] > 0 else pair[1]

    def _default_class(self):
        return self.m_NetSettings.GetDefaultNetclass()

    def GetCurrentTrackWidth(self):
        if self._use_custom_track_via:
            return self._custom_values()["track"]
        if self._track_width_index <= 0 or self._track_width_index >= len(self.m_TrackWidthList):
            return self._default_class().GetTrackWidth()
        return self.m_TrackWidthList[self._track_width_index]

    def GetCurrentViaSize(self):
        if self._use_custom_track_via:
            return self._custom_values()["via"]
        if self._via_size_index <= 0 or self._via_size_index >= len(self.m_ViasDimensionsList):
            return self._default_class().GetViaDiameter()
        return self.m_ViasDimensionsList[self._via_size_index].m_Diameter

    def GetCurrentViaDrill(self):
        if self._use_custom_track_via:
            drill = self._custom_values()["drill"]
        elif self._via_size_index <= 0 or self._via_size_index >= len(self.m_ViasDimensionsList):
            drill = self._default_class().GetViaDrill()
        else:
            drill = self.m_ViasDimensionsList[self._via_size_index].m_Drill
        return drill if drill > 0 else -1

    def GetCurrentDiffPairWidth(self):
        if self._use_custom_diff_pair:
            return self._custom_values()["pair"][0]
        if self._diff_pair_index <= 0 or self._diff_pair_index >= len(self.m_DiffPairDimensionsList):
            default = self._default_class()
            return default.GetDiffPairWidth() if default.HasDiffPairWidth() else default.GetTrackWidth()
        return self.m_DiffPairDimensionsList[self._diff_pair_index].m_Width

    def GetCurrentDiffPairGap(self):
        if self._use_custom_diff_pair:
            return self._custom_values()["pair"][1]
        if self._diff_pair_index <= 0 or self._diff_pair_index >= len(self.m_DiffPairDimensionsList):
            default = self._default_class()
            return default.GetDiffPairGap() if default.HasDiffPairGap() else default.GetClearance()
        return self.m_DiffPairDimensionsList[self._diff_pair_index].m_Gap

    def _changes(self):
        return {name: getattr(self, name) for name, original in self._original.items() if getattr(self, name) != original}

    def _send_board_file_settings(self, session):
        sent = self._sent_settings
        changes = {name: getattr(self, name) for name in MASK_PASTE_ARGUMENTS if name in self._original and getattr(self, name) != sent.get(name, self._original[name])}
        if changes:
            session.command("mask_paste.set", **{MASK_PASTE_ARGUMENTS[name]: value for name, value in changes.items()})
            sent.update(changes)
        for kind, name in (("drill", "_aux_origin"), ("grid", "_grid_origin")):
            point = getattr(self, name)
            if point != self._file_origins[name]:
                session.command("board.set_origin", type=kind, point=[point.x, point.y])
                self._file_origins[name] = VECTOR2I(point.x, point.y)

    def _patch_file(self, text):
        changes = self._changes()
        keys = dict(FILE_KEYS)
        for attribute, value in changes.items():
            if attribute not in keys:
                continue
            key = keys[attribute]
            line = f"({key} {_millimetres(value)})"
            if re.search(r"\(" + key + r"\s+-?[0-9.]+\)", text):
                text = re.sub(r"\(" + key + r"\s+-?[0-9.]+\)", line, text, count=1)
            else:
                text = text.replace("(setup", "(setup\n\t\t" + line, 1)
        return text

    def _patch_project(self, text):
        changes = self._changes()
        if "m_SolderMaskToCopperClearance" not in changes:
            return text
        document = json.loads(text) if text.strip() else {}
        rules = document.setdefault("board", {}).setdefault("design_settings", {}).setdefault("rules", {})
        rules["solder_mask_to_copper_clearance"] = changes["m_SolderMaskToCopperClearance"] / 1e6
        return json.dumps(document, indent=2)


for _name in (
    *(attribute for attribute, *_rest in SCALED_RULES.values()),
    *FILE_KEYS,
    "m_SolderPasteMarginRatio",
    "m_MinResolvedSpokes",
    "m_UseHeightForLengthCalcs",
    "m_TrackWidthList",
    "m_ViasDimensionsList",
    "m_DiffPairDimensionsList",
    "m_TentViasFront",
    "m_TentViasBack",
    "m_CoverViasFront",
    "m_CoverViasBack",
    "m_PlugViasFront",
    "m_PlugViasBack",
    "m_CapVias",
    "m_FillVias",
    "m_AllowSoldermaskBridgesInFPs",
    "m_HasStackup",
    "m_UseConnectedTrackWidth",
    "m_TempOverrideTrackWidth",
    "m_CurrentViaType",
    "m_NetSettings",
    *(item[0] for item in DEFAULT_FLAGS),
    *(item[0] for item in DEFAULT_INTEGERS),
):
    setattr(BOARD_DESIGN_SETTINGS, _name, None)
