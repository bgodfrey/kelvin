from kipy.proto.board import board_types_pb2 as proto

from . import _constants as C
from ._geometry import BOX2I, VECTOR2I
from ._item_geometry import _error_loc, _poly_set, _vector, ask, make_shape, poly_set_from
from ._pad_extra import _flag, _int, _layer
from ._structs import SwigPyObject

MM = 1000000
SYNCED_READERS = ("GetNumCorners", "GetPosition", "GetCornerPosition", "GetBoundingBox", "GetOutlineArea", "GetCenter")


def _type_error(method, position, kind):
    return TypeError(f"in method '{method}', argument {position} of type '{kind}'")


def _points_of(chain):
    return [(point.x, point.y) for point in (chain.CPoint(index) for index in range(chain.PointCount()))]


def structure_of_set(poly_set):
    return [(_points_of(outline), [_points_of(hole) for hole in holes]) for outline, holes in poly_set._outlines]


def structure_of_message(outline):
    from ._shape import _chain

    return [(_points_of(_chain(polygon.outline)), [_points_of(_chain(hole)) for hole in polygon.holes]) for polygon in outline.polygons]


def _write_chain(chain, points):
    chain.closed = True
    del chain.nodes[:]
    for x, y in points:
        node = chain.nodes.add()
        node.point.x_nm = x
        node.point.y_nm = y


def _write_outline(outline, structure):
    del outline.polygons[:]
    for points, holes in structure:
        polygon = outline.polygons.add()
        _write_chain(polygon.outline, points)
        for hole in holes:
            _write_chain(polygon.holes.add(), hole)


def set_json(poly_set):
    return {"polygons": [{"outline": [list(point) for point in outline], "holes": [[list(point) for point in hole] for hole in holes]} for outline, holes in structure_of_set(poly_set)]}


def chain_of(points):
    from ._shape import SHAPE_LINE_CHAIN

    return SHAPE_LINE_CHAIN([VECTOR2I(x, y) for x, y in points], True)


def poly_set_of_answer(answer):
    return poly_set_from(answer)


def install_synced_readers(zone_class):
    for name in SYNCED_READERS:
        original = getattr(zone_class, name, None)
        if original is None:
            continue

        def reader(self, *arguments, original=original):
            self._sync_outline()
            return original(self, *arguments)

        reader.__name__ = name
        setattr(zone_class, name, reader)


class ZONE_GEOMETRY:
    def _members_get(self, key, default=None):
        return self.__dict__.get("_members", {}).get(key, default)

    def _load_outline(self):
        from ._shape import SHAPE_POLY_SET

        stored = self.__dict__.get("_outline_set")
        current = structure_of_message(self._proto.outline)
        if stored is None or (current != self._proto_state and self._outline_state is not None and structure_of_set(stored) == self._outline_state):
            self._outline_set = SHAPE_POLY_SET._from_message(self._proto.outline.polygons)
            self._outline_state = structure_of_set(self._outline_set)
            self._proto_state = current
        board = self.GetBoard()
        if board is not None:
            live = board.__dict__.setdefault("_live_zones", [])
            if not any(zone is self for zone in live):
                live.append(self)
        return self._outline_set

    def _sync_outline(self):
        stored = self.__dict__.get("_outline_set")
        if stored is None:
            return
        current = structure_of_set(stored)
        if current == self._outline_state:
            return
        _write_outline(self._proto.outline, current)
        self._outline_state = current
        self._proto_state = structure_of_message(self._proto.outline)
        self._touch()

    def _edited_outline(self):
        outline = self._load_outline()
        return outline

    def _finish_edit(self):
        self._sync_outline()
        self.SetNeedRefill(True)

    def _ask(self, name, **arguments):
        self._sync_outline()
        return ask(self, name, **arguments)

    def Outline(self):
        return self._load_outline()

    def SetOutline(self, outline):
        from ._shape import SHAPE_POLY_SET

        if not isinstance(outline, SHAPE_POLY_SET):
            raise _type_error("ZONE_SetOutline", 2, "SHAPE_POLY_SET *")
        self._load_outline()
        self._outline_set = outline
        self._outline_state = None
        self._sync_outline()

    def AddPolygon(self, polygon):
        from ._shape import SHAPE_LINE_CHAIN

        from ._vector import VECTOR_VECTOR2I

        if isinstance(polygon, SHAPE_LINE_CHAIN):
            chain = SHAPE_LINE_CHAIN(list(polygon._points), True)
        elif isinstance(polygon, VECTOR_VECTOR2I):
            if not len(polygon):
                return
            chain = SHAPE_LINE_CHAIN([], True)
            for point in polygon:
                chain.Append(point)
        else:
            raise TypeError("Wrong number or type of arguments for overloaded function 'ZONE_AddPolygon'.")
        outline = self._load_outline()
        if outline.OutlineCount() == 0:
            outline._outlines.append((chain, []))
        else:
            outline._outlines[0][1].append(chain)
        self._finish_edit()

    def AppendCorner(self, position, hole_index, allow_duplication=False):
        from ._shape import SHAPE_LINE_CHAIN

        _vector(position, "ZONE_AppendCorner", 2)
        hole_index = _int(hole_index)
        allow_duplication = _flag(allow_duplication)
        outline = self._load_outline()
        if outline.OutlineCount() == 0:
            outline._outlines.append((SHAPE_LINE_CHAIN([], True), []))
        if hole_index >= len(outline._outlines[0][1]):
            return False
        target = outline._outlines[0][0] if hole_index < 0 else outline._outlines[0][1][hole_index]
        target.Append(position, allow_duplication)
        self._finish_edit()
        return True

    def NewHole(self):
        from ._shape import SHAPE_LINE_CHAIN

        outline = self._load_outline()
        if outline.OutlineCount() == 0:
            raise IndexError("ZONE.NewHole needs an outline")
        outline._outlines[-1][1].append(SHAPE_LINE_CHAIN([], True))

    def RemoveAllContours(self):
        self._load_outline()._outlines.clear()
        self._sync_outline()

    def RemoveCutout(self, outline_index, hole_index):
        outline_index = _int(outline_index)
        hole_index = _int(hole_index)
        outline = self._load_outline()
        if outline.OutlineCount() < outline_index:
            return
        if outline_index >= outline.OutlineCount() or outline.HoleCount(outline_index) < hole_index:
            return
        if hole_index >= outline.HoleCount(outline_index):
            raise IndexError("ZONE.RemoveCutout index out of range")
        answer = self._ask("zone.remove_cutout", outline_index=outline_index, hole_index=hole_index)
        outline._outlines[:] = poly_set_from(answer)._outlines
        self._finish_edit()

    def MoveEdge(self, offset, edge):
        _vector(offset, "ZONE_MoveEdge", 2)
        edge = _int(edge)
        outline = self._load_outline()
        offset_x, offset_y = offset.x, offset.y
        first = 0
        for main, holes in outline._outlines:
            for chain in [main, *holes]:
                count = chain.PointCount()
                if first <= edge < first + count:
                    local = edge - first
                    following = (local + 1) % count
                    for index in (local, following):
                        point = chain._points[index]
                        chain._points[index] = VECTOR2I(point.x + offset_x, point.y + offset_y)
                    self._finish_edit()
                    return
                first += count

    def _empty(self, answer):
        return answer.get("empty", False)

    def HitTest(self, *arguments):
        from ._shape import SHAPE_LINE_CHAIN

        if arguments and type(arguments[0]) is VECTOR2I and 1 <= len(arguments) <= 2:
            accuracy = _int(arguments[1]) if len(arguments) == 2 else 0
            answer = self._ask("zone.hit_point", x=arguments[0].x, y=arguments[0].y, accuracy=accuracy)
        elif arguments and isinstance(arguments[0], BOX2I) and 1 <= len(arguments) <= 3:
            contained = _flag(arguments[1]) if len(arguments) >= 2 else True
            accuracy = _int(arguments[2]) if len(arguments) == 3 else 0
            rect = arguments[0]
            answer = self._ask("zone.hit_rect", x=rect.GetX(), y=rect.GetY(), width=rect.GetWidth(), height=rect.GetHeight(), contained=contained, accuracy=accuracy)
        elif len(arguments) == 2 and isinstance(arguments[0], SHAPE_LINE_CHAIN):
            answer = self._ask("zone.hit_poly", points=[list(point) for point in _points_of(arguments[0])], contained=_flag(arguments[1]))
        else:
            raise TypeError("Wrong number or type of arguments for overloaded function 'ZONE_HitTest'.")
        return False if self._empty(answer) else answer["value"]

    def _vertex_hit(self, name, method, position, accuracy, hit):
        _vector(position, method, 2)
        accuracy = _int(accuracy)
        if hit is not None:
            raise _type_error(method, 4, "SHAPE_POLY_SET::VERTEX_INDEX *")
        answer = self._ask(name, x=position.x, y=position.y, accuracy=accuracy)
        return False if self._empty(answer) else answer["value"]

    def HitTestForCorner(self, position, accuracy, corner_hit=None):
        return self._vertex_hit("zone.hit_corner", "ZONE_HitTestForCorner", position, accuracy, corner_hit)

    def HitTestForEdge(self, position, accuracy, corner_hit=None):
        return self._vertex_hit("zone.hit_edge", "ZONE_HitTestForEdge", position, accuracy, corner_hit)

    def HitTestCutout(self, position, outline_index=None, hole_index=None):
        _vector(position, "ZONE_HitTestCutout", 2)
        if outline_index is not None:
            raise _type_error("ZONE_HitTestCutout", 3, "int *")
        if hole_index is not None:
            raise _type_error("ZONE_HitTestCutout", 4, "int *")
        answer = self._ask("zone.hit_cutout", x=position.x, y=position.y)
        return False if self._empty(answer) else answer["value"]

    def HitTestFilledArea(self, layer, position, accuracy=0):
        layer = _layer(layer)
        _vector(position, "ZONE_HitTestFilledArea", 3)
        answer = self._ask("zone.hit_filled", layer=layer, x=position.x, y=position.y, accuracy=_int(accuracy))
        return False if self._empty(answer) else answer["value"]

    def CalculateOutlineArea(self):
        answer = self._ask("zone.outline_area")
        return 0.0 if self._empty(answer) else float(answer["value"])

    def CalculateFilledArea(self):
        return float(self.GetFilledArea())

    def GetFill(self, layer):
        from ._shape import SHAPE_POLY_SET
        from ._layers import layer_from_proto

        layer = _layer(layer)
        for fill in self._proto.filled_polygons:
            if layer_from_proto(fill.layer) == layer:
                return SHAPE_POLY_SET._from_message(fill.shapes.polygons)
        return None

    def SetFilledPolysList(self, layer, polys):
        from ._layers import layer_from_proto, layer_to_proto

        layer = _layer(layer)
        _poly_set(polys, "ZONE_SetFilledPolysList", 3)
        entry = next((fill for fill in self._proto.filled_polygons if layer_from_proto(fill.layer) == layer), None)
        if entry is None:
            entry = self._proto.filled_polygons.add()
            entry.layer = layer_to_proto(layer)
        _write_outline(entry.shapes, structure_of_set(polys))
        self._touch()

    def IsIsland(self, layer, polygon_index):
        layer = _layer(layer)
        polygon_index = _int(polygon_index)
        if self.GetNetCode() < 1:
            return True
        return polygon_index in self._members_get("islands", {}).get(layer, set())

    def SetIsIsland(self, layer, polygon_index):
        layer = _layer(layer)
        polygon_index = _int(polygon_index)
        islands = {key: set(value) for key, value in self._members_get("islands", {}).items()}
        islands.setdefault(layer, set()).add(polygon_index)
        self._member("islands", islands)

    def GetHashValue(self, layer):
        _layer(layer)
        return SwigPyObject("HASH_128 *")

    def BuildHashValue(self, layer):
        _layer(layer)

    def GetHatchLines(self):
        return SwigPyObject("std::vector< SEG,std::allocator< SEG > > *")

    def HatchBorder(self):
        return None

    def UnHatchBorder(self):
        return None

    def LayerProperties(self, *arguments):
        from ._data_structs import ZONE_LAYER_PROPERTIES

        if not arguments:
            return SwigPyObject("std::map< PCB_LAYER_ID,ZONE_LAYER_PROPERTIES,std::less< PCB_LAYER_ID >,std::allocator< std::pair< PCB_LAYER_ID const,ZONE_LAYER_PROPERTIES > > > *")
        if len(arguments) != 1:
            raise TypeError("Wrong number or type of arguments for overloaded function 'ZONE_LayerProperties'.")
        layer = _layer(arguments[0])
        properties = {key: value for key, value in self._members_get("layer_properties", {}).items()}
        if layer not in properties:
            properties[layer] = ZONE_LAYER_PROPERTIES()
            self._member("layer_properties", properties)
        return properties[layer]

    def SetLayerProperties(self, properties):
        if not isinstance(properties, SwigPyObject):
            raise _type_error("ZONE_SetLayerProperties", 2, "std::map< PCB_LAYER_ID,ZONE_LAYER_PROPERTIES,std::less< PCB_LAYER_ID >,std::allocator< std::pair< PCB_LAYER_ID const,ZONE_LAYER_PROPERTIES > > > const &")

    def Iterate(self):
        return SwigPyObject("SHAPE_POLY_SET::ITERATOR *")

    def IterateWithHoles(self):
        return SwigPyObject("SHAPE_POLY_SET::ITERATOR *")

    def CIterateWithHoles(self):
        return SwigPyObject("SHAPE_POLY_SET::CONST_ITERATOR *")

    def GetEffectiveShape(self, layer=C.UNDEFINED_LAYER, flash=C.FLASHING_DEFAULT):
        from ._shape import SHAPE_POLY_SET

        _layer(layer)
        _int(flash)
        return make_shape(SHAPE_POLY_SET())

    def TransformShapeToPolygon(self, buffer, layer, clearance, error, error_loc, ignore_line_width=False):
        _poly_set(buffer, "ZONE_TransformShapeToPolygon", 2)
        answer = self._ask(
            "zone.transform_shape",
            layer=_layer(layer),
            clearance=_int(clearance),
            error=_int(error),
            error_loc=_error_loc(error_loc, "ZONE_TransformShapeToPolygon", 6),
        )
        if not self._empty(answer):
            poly_set_from(answer, buffer)

    def TransformSolidAreasShapesToPolygon(self, layer, buffer):
        layer = _layer(layer)
        _poly_set(buffer, "ZONE_TransformSolidAreasShapesToPolygon", 3)
        answer = self._ask("zone.solid_areas", layer=layer)
        if not self._empty(answer):
            poly_set_from(answer, buffer)

    def TransformSmoothedOutlineToPolygon(self, buffer, clearance, error, error_loc, board_outline):
        _poly_set(buffer, "ZONE_TransformSmoothedOutlineToPolygon", 2)
        arguments = {"clearance": _int(clearance), "error": _int(error), "error_loc": _error_loc(error_loc, "ZONE_TransformSmoothedOutlineToPolygon", 5)}
        if board_outline is not None:
            arguments["board_outline"] = set_json(_poly_set(board_outline, "ZONE_TransformSmoothedOutlineToPolygon", 6))
        answer = self._ask("zone.smoothed_outline", **arguments)
        if not self._empty(answer):
            poly_set_from(answer, buffer)

    def BuildSmoothedPoly(self, smoothed, layer, board_outline, smoothed_with_apron=None):
        _poly_set(smoothed, "ZONE_BuildSmoothedPoly", 2)
        layer = _layer(layer)
        arguments = {"layer": layer, "apron": smoothed_with_apron is not None}
        if board_outline is not None:
            arguments["board_outline"] = set_json(_poly_set(board_outline, "ZONE_BuildSmoothedPoly", 4))
        if smoothed_with_apron is not None:
            _poly_set(smoothed_with_apron, "ZONE_BuildSmoothedPoly", 5)
        answer = self._ask("zone.smoothed", **arguments)
        if self._empty(answer) or not answer["success"]:
            return False
        smoothed._outlines[:] = poly_set_from(answer["set"])._outlines
        if smoothed_with_apron is not None and answer.get("apron") is not None:
            smoothed_with_apron._outlines[:] = poly_set_from(answer["apron"])._outlines
        return True

    def GetInteractingZones(self, layer, same_net, other_net):
        layer = _layer(layer)
        board = self.GetBoard()
        answer = self._ask("zone.interacting", layer=layer)
        if self._empty(answer):
            return
        by_uuid = {zone.m_Uuid.AsString(): zone for zone in board.Zones()}
        for target, key in ((same_net, "same_net"), (other_net, "other_net")):
            for uuid in answer[key]:
                target.append(by_uuid[uuid])
