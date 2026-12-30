import re
from . import _constants as C
from ._geometry import BOX2I, VECTOR2I
from ._layer_ids import IsBackLayer, IsCopperLayer, IsExternalCopperLayer
from ._pad_extra import _flag, _int, _layer
from ._structs import SwigPyObject

ERROR_LOC_NUMBER = {C.ERROR_INSIDE: C.ERROR_INSIDE, C.ERROR_OUTSIDE: C.ERROR_OUTSIDE}
UUID_PATTERN = re.compile(rb"[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}")
NON_ZONE_TYPES = [C.PCB_TRACE_T, C.PCB_ARC_T, C.PCB_VIA_T, C.PCB_PAD_T]


def ask(item, name, **arguments):
    board = item.GetBoard()
    if board is None or getattr(board, "_session", None) is None:
        raise NotImplementedError(f"{name} needs a board that is loaded from a file")
    board._flush()
    footprint = item if item.GetClass() == "FOOTPRINT" else (item.GetParentFootprint() if hasattr(item, "GetParentFootprint") else None)
    if footprint is not None and footprint._proto.id.value:
        arguments["footprint"] = footprint._proto.id.value
    data = item._proto.SerializeToString()
    arguments["data"] = data.hex()
    if item.GetClass() == "FOOTPRINT":
        centers = board._arc_centers()
        arguments["arc_centers"] = {kiid: list(centers[kiid]) for kiid in {match.decode() for match in UUID_PATTERN.findall(data)} if kiid in centers}
        arguments["bezier_points"] = {
            child.m_Uuid.AsString(): [[point.x, point.y] for point in state["bezier_points"]]
            for child in item._graphics
            if (state := getattr(child, "_ks_peek", lambda: None)()) is not None and state["kind"] == C.SHAPE_T_BEZIER
        }
    return board._session.query(name, **arguments)


def poly_set_from(answer, target=None):
    from ._shape import SHAPE_LINE_CHAIN, SHAPE_POLY_SET

    def chain(points):
        return SHAPE_LINE_CHAIN([VECTOR2I(x, y) for x, y in points], True)

    outlines = [(chain(polygon["outline"]), [chain(hole) for hole in polygon["holes"]]) for polygon in answer["polygons"]]
    if target is None:
        return SHAPE_POLY_SET(outlines)
    target._outlines.extend(outlines)
    return target


def _error_loc(value, method, position):
    value = _int(value)
    if value not in ERROR_LOC_NUMBER:
        raise TypeError(f"in method '{method}', argument {position} of type 'ERROR_LOC'")
    return ERROR_LOC_NUMBER[value]


def _poly_set(value, method, position):
    from ._shape import SHAPE_POLY_SET

    if not isinstance(value, SHAPE_POLY_SET):
        raise TypeError(f"in method '{method}', argument {position} of type 'SHAPE_POLY_SET &'")
    return value


def _vector(value, method, position):
    if type(value) is not VECTOR2I:
        raise TypeError(f"in method '{method}', argument {position} of type 'VECTOR2I const &'")
    return value


def _box(value, method, position):
    if not isinstance(value, BOX2I):
        raise TypeError(f"in method '{method}', argument {position} of type 'BOX2I const &'")
    return value


def _chain(value, method, position):
    from ._shape import SHAPE_LINE_CHAIN

    if not isinstance(value, SHAPE_LINE_CHAIN):
        raise TypeError(f"in method '{method}', argument {position} of type 'SHAPE_LINE_CHAIN const &'")
    return value


def _points(chain):
    return [[chain.CPoint(index).x, chain.CPoint(index).y] for index in range(chain.PointCount())]


def _overload_error(method):
    return TypeError(f"Wrong number or type of arguments for overloaded function '{method}'.")


def hit_arguments(method, arguments, allow_default_contained):
    count = len(arguments)
    if count and type(arguments[0]) is VECTOR2I and count <= 2:
        accuracy = _int(arguments[1]) if count == 2 else 0
        return {"kind": "point", "x": arguments[0].x, "y": arguments[0].y, "accuracy": accuracy}
    if count and isinstance(arguments[0], BOX2I) and 2 <= count <= 3:
        box = arguments[0]
        return {"kind": "rect", "x": box.GetX(), "y": box.GetY(), "width": box.GetWidth(), "height": box.GetHeight(), "contained": _flag(arguments[1]), "accuracy": _int(arguments[2]) if count == 3 else 0}
    if count and hasattr(arguments[0], "PointCount") and count == 2:
        return {"kind": "poly", "points": _points(arguments[0]), "contained": _flag(arguments[1])}
    if count == 0 or count > 3:
        raise _overload_error(method)
    first = arguments[0]
    if type(first) is not VECTOR2I and not isinstance(first, BOX2I) and not hasattr(first, "PointCount"):
        raise _overload_error(method)
    raise _overload_error(method)


class EngineShape:
    pass


def make_shape(polygon):
    from ._shape import SHAPE

    cls = type("SHAPE", (SHAPE,), {"_kind": C.SH_COMPOUND, "__init__": lambda self: None, "_polygon": polygon})
    shape = cls()
    shape._polygon = polygon
    return shape


def track_kind(item):
    return {"PCB_VIA": "via", "PCB_ARC": "arc"}.get(item.GetClass(), "track")


class TRACK_GEOMETRY:
    def HitTest(self, *arguments):
        from ._shape import SHAPE_LINE_CHAIN

        if self.GetClass() in ("PCB_VIA", "PCB_ARC") and arguments and isinstance(arguments[0], SHAPE_LINE_CHAIN):
            raise TypeError("Wrong number or type of arguments for overloaded function 'PCB_VIA_HitTest'.")
        spec = hit_arguments(f"{self.GetClass()}_HitTest", arguments, False)
        kind = spec.pop("kind")
        return ask(self, f"track.hit_{kind}", kind=track_kind(self), **spec)["value"]

    def TransformShapeToPolygon(self, buffer, layer, clearance, error, error_loc, ignore_line_width=False):
        _poly_set(buffer, f"{self.GetClass()}_TransformShapeToPolygon", 2)
        poly_set_from(ask(self, "track.shape_polygon", kind=track_kind(self), layer=_layer(layer), clearance=_int(clearance), error=_int(error), error_loc=_error_loc(error_loc, f"{self.GetClass()}_TransformShapeToPolygon", 6)), buffer)


class PAD_GEOMETRY:
    def HitTest(self, *arguments):
        spec = hit_arguments("PAD_HitTest", arguments, False)
        kind = spec.pop("kind")
        return ask(self, f"pad.hit_{kind}", **spec)["value"]

    def GetBoundingBox(self):
        answer = ask(self, "pad.bbox")
        return BOX2I(VECTOR2I(answer["x"], answer["y"]), VECTOR2I(answer["width"], answer["height"]))

    def GetBoundingRadius(self):
        return ask(self, "pad.bounding_radius")["value"]

    def GetSolderMaskExpansion(self, layer):
        return ask(self, "pad.mask_expansion", layer=_layer(layer))["value"]

    def GetSolderPasteMargin(self, layer):
        answer = ask(self, "pad.paste_margin", layer=_layer(layer))
        return VECTOR2I(answer["x"], answer["y"])

    def GetEffectivePolygon(self, layer, error_loc=C.ERROR_INSIDE):
        return poly_set_from(ask(self, "pad.effective_polygon", layer=_layer(layer), error_loc=_error_loc(error_loc, "PAD_GetEffectivePolygon", 3)))

    def BuildEffectivePolygon(self, error_loc=C.ERROR_INSIDE):
        _error_loc(error_loc, "PAD_BuildEffectivePolygon", 2)

    def BuildEffectiveShapes(self):
        return None

    def GetEffectiveShape(self, layer, flash=0):
        return make_shape(self.GetEffectivePolygon(layer))

    def TransformShapeToPolygon(self, buffer, layer, clearance, error, error_loc, ignore_line_width=False):
        _poly_set(buffer, "PAD_TransformShapeToPolygon", 2)
        answer = ask(self, "pad.shape_polygon", layer=_layer(layer), clearance=_int(clearance), error=_int(error), error_loc=_error_loc(error_loc, "PAD_TransformShapeToPolygon", 6))
        poly_set_from(answer, buffer)

    def TransformHoleToPolygon(self, buffer, clearance, error, error_loc=C.ERROR_INSIDE):
        _poly_set(buffer, "PAD_TransformHoleToPolygon", 2)
        answer = ask(self, "pad.hole_polygon", clearance=_int(clearance), error=_int(error), error_loc=_error_loc(error_loc, "PAD_TransformHoleToPolygon", 5))
        poly_set_from(answer, buffer)
        return bool(answer["polygons"])

    def GetCustomShapeAsPolygon(self, layer=C.UNDEFINED_LAYER):
        return poly_set_from(ask(self, "pad.custom_polygon", layer=_layer(layer), error_loc=C.ERROR_INSIDE))

    def FlashLayer(self, layer, only_check_if_permitted=False):
        layer = _int(layer)
        _flag(only_check_if_permitted)
        if layer == C.UNDEFINED_LAYER or layer > C.PCB_LAYER_ID_COUNT:
            return True
        if not self.IsOnLayer(layer):
            return False
        shape = self.GetShape(layer)
        drill = self.GetDrillSize()
        size = self.GetSize(layer)
        if self.GetAttribute() == C.PAD_ATTRIB_NPTH and IsCopperLayer(layer):
            offset = self.GetOffset(layer)
            if shape == C.PAD_SHAPE_CIRCLE and self.GetDrillShape() == C.PAD_DRILL_SHAPE_CIRCLE:
                if offset.x == 0 and offset.y == 0 and drill.x >= size.x:
                    return False
            elif shape == C.PAD_SHAPE_OVAL and self.GetDrillShape() == C.PAD_DRILL_SHAPE_OBLONG:
                if offset.x == 0 and offset.y == 0 and drill.x >= size.x and drill.y >= size.y:
                    return False
        if self.GetAttribute() == C.PAD_ATTRIB_PTH and layer in (C.F_Mask, C.B_Mask):
            return True
        original = layer
        if layer in FRONT_TECH_LAYERS:
            layer = C.F_Cu
        elif layer in BACK_TECH_LAYERS:
            layer = C.B_Cu
        if self.GetAttribute() == C.PAD_ATTRIB_PTH and IsCopperLayer(layer):
            from ._padstack import PADSTACK

            model = PADSTACK._bound(self)._model()
            mode = model.unconnected
            if mode == C.UNCONNECTED_LAYER_MODE_KEEP_ALL:
                return True
            if mode == C.UNCONNECTED_LAYER_MODE_START_END_ONLY:
                return layer == model.drill.start or layer == model.drill.end
            if mode == C.UNCONNECTED_LAYER_MODE_REMOVE_EXCEPT_START_AND_END and IsExternalCopperLayer(layer):
                return True
            board = self.GetBoard()
            if board is not None:
                if self.GetZoneLayerOverride(original) == C.ZLO_FORCE_FLASHED:
                    return True
                if only_check_if_permitted:
                    return True
                return connected_on_layer(self, layer)
        return True

    def CanFlashLayer(self, layer):
        return self.FlashLayer(layer, True)


FRONT_TECH_LAYERS = {C.F_Adhes, C.F_Paste, C.F_SilkS, C.F_Mask, C.F_CrtYd, C.F_Fab}
BACK_TECH_LAYERS = {C.B_Adhes, C.B_Paste, C.B_SilkS, C.B_Mask, C.B_CrtYd, C.B_Fab}


def connected_on_layer(item, layer):
    board = item.GetBoard()
    connectivity = board.GetConnectivity()
    return connectivity._ask("connectivity.is_connected_on_layer", item=item.m_Uuid.AsString(), layer=int(layer), types=NON_ZONE_TYPES)["value"]


class FOOTPRINT_GEOMETRY:
    def _mask_layers(self, layers):
        from ._lset import LSET

        if not isinstance(layers, LSET):
            raise TypeError("in method 'FOOTPRINT_GetPad', argument 3 of type 'LSET'")
        return [int(layer) for layer in layers.Seq()]

    def GetPad(self, position, layers=None):
        from ._lset import LSET

        _vector(position, "FOOTPRINT_GetPad", 2)
        mask = self._mask_layers(layers if layers is not None else LSET.AllLayersMask())
        answer = ask(self, "footprint.get_pad", x=position.x, y=position.y, layers=mask)
        identity = answer["pad"]
        return next((pad for pad in self._pads if pad.m_Uuid.AsString() == identity), None) if identity else None

    def HitTest(self, *arguments):
        spec = hit_arguments("FOOTPRINT_HitTest", arguments, False)
        kind = spec.pop("kind")
        return ask(self, f"footprint.hit_{kind}", **spec)["value"]

    def HitTestAccurate(self, position, accuracy=0):
        _vector(position, "FOOTPRINT_HitTestAccurate", 2)
        return ask(self, "footprint.hit_accurate", x=position.x, y=position.y, accuracy=_int(accuracy))["value"]

    def HitTestOnLayer(self, *arguments):
        if arguments and type(arguments[0]) is VECTOR2I and 2 <= len(arguments) <= 3:
            position, layer = arguments[0], _layer(arguments[1])
            return ask(self, "footprint.hit_on_layer", x=position.x, y=position.y, layer=layer, accuracy=_int(arguments[2]) if len(arguments) == 3 else 0)["value"]
        if arguments and isinstance(arguments[0], BOX2I) and 3 <= len(arguments) <= 4:
            box = arguments[0]
            _flag(arguments[1])
            return ask(self, "footprint.hit_rect_on_layer", x=box.GetX(), y=box.GetY(), width=box.GetWidth(), height=box.GetHeight(), layer=_layer(arguments[2]))["value"]
        raise _overload_error("FOOTPRINT_HitTestOnLayer")

    def GetEffectiveShape(self, layer=C.UNDEFINED_LAYER, flash=0):
        return make_shape(self.GetBoundingHull())

    def GetBoundingHull(self, layer=None):
        if layer is not None:
            _layer(layer)
        return poly_set_from(ask(self, "footprint.hull"))

    def GetCourtyard(self, layer):
        side = C.B_CrtYd if IsBackLayer(_layer(layer)) else C.F_CrtYd
        return poly_set_from(ask(self, "footprint.courtyard", layer=side))

    def GetCachedCourtyard(self, layer):
        return self.GetCourtyard(layer)

    def BuildCourtyardCaches(self, handler=None):
        return None

    def InvalidateGeometryCaches(self):
        return None

    def GetLayerBoundingBox(self, layers):
        answer = ask(self, "footprint.layer_bbox", layers=self._mask_layers(layers))
        if not answer["valid"]:
            return BOX2I()
        return BOX2I(VECTOR2I(answer["x"], answer["y"]), VECTOR2I(answer["width"], answer["height"]))

    def TransformPadsToPolySet(self, buffer, layer, clearance, max_error, error_loc):
        _poly_set(buffer, "FOOTPRINT_TransformPadsToPolySet", 2)
        layer = _layer(layer)
        flashed = [int(bool(pad.FlashLayer(layer))) for pad in self.Pads()]
        poly_set_from(ask(self, "footprint.transform_pads", layer=layer, clearance=_int(clearance), error=_int(max_error), error_loc=_error_loc(error_loc, "FOOTPRINT_TransformPadsToPolySet", 6), flashed=flashed), buffer)

    def TransformFPShapesToPolySet(self, buffer, layer, clearance, error, error_loc, include_text=True, include_shapes=True, include_private_items=False):
        _poly_set(buffer, "FOOTPRINT_TransformFPShapesToPolySet", 2)
        poly_set_from(
            ask(
                self,
                "footprint.transform_shapes",
                layer=_layer(layer),
                clearance=_int(clearance),
                error=_int(error),
                error_loc=_error_loc(error_loc, "FOOTPRINT_TransformFPShapesToPolySet", 6),
                include_text=_flag(include_text),
                include_shapes=_flag(include_shapes),
                include_private=_flag(include_private_items),
            ),
            buffer,
        )

    def FootprintNeedsUpdate(self, library, flags=0, reporter=None):
        if reporter is not None:
            raise TypeError("in method 'FOOTPRINT_FootprintNeedsUpdate', argument 4 of type 'REPORTER *'")
        if not isinstance(library, type(self)):
            raise TypeError("in method 'FOOTPRINT_FootprintNeedsUpdate', argument 2 of type 'FOOTPRINT const *'")
        return ask(self, "footprint.needs_update", library=library._proto.SerializeToString().hex(), flags=_int(flags))["value"]

    def TransformFPTextToPolySet(self, buffer, layer, clearance, error, error_loc):
        _poly_set(buffer, "FOOTPRINT_TransformFPTextToPolySet", 2)
        poly_set_from(ask(self, "footprint.transform_text", layer=_layer(layer), clearance=_int(clearance), error=_int(error), error_loc=_error_loc(error_loc, "FOOTPRINT_TransformFPTextToPolySet", 6)), buffer)

    def CoverageRatio(self, collector):
        raise TypeError("in method 'FOOTPRINT_CoverageRatio', argument 2 of type 'GENERAL_COLLECTOR const &'")

    @staticmethod
    def GetCoverageArea(item, collector):
        raise TypeError("in method 'FOOTPRINT_GetCoverageArea', argument 2 of type 'GENERAL_COLLECTOR const &'")
