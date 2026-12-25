import copy

from . import _constants as C
from . import _wire
from ._geometry import EDA_ANGLE, VECTOR2I, KiROUND
from kipy.proto.board import board_types_pb2 as proto
from kipy.proto.common.types import base_types_pb2 as base
from kipy.proto.common.types import enums_pb2 as enums

from ._layer_ids import IsCopperLayer
from ._layers import layer_from_proto, layer_to_proto
from ._padstack import PADSTACK, _angle, _enum, _int, _layer, _real, _vector
from ._stackup import layer_distance
from ._structs import SwigPyObject

ZLO_TO_PROTO = {C.ZLO_NONE: 1, C.ZLO_FORCE_FLASHED: 2, C.ZLO_FORCE_NO_ZONE_CONNECTION: 3}
ZLO_FROM_PROTO = {value: key for key, value in ZLO_TO_PROTO.items()}


def _optional_int(value):
    if value is None:
        return None
    return _int(value)


def _flag(value):
    if not isinstance(value, bool):
        raise TypeError("in method, argument of type 'bool'")
    return value


def _optional_mode(_value):
    raise TypeError("in method, argument of type 'std::optional< PAD_DRILL_POST_MACHINING_MODE > const &'")


def _edit(owner, change):
    stack = PADSTACK._bound(owner)
    model = stack._model(True)
    result = change(model)
    stack._commit(model)
    return result


def polygon_primitive(points, thickness, filled):
    from ._items_text import PCB_SHAPE

    message = proto.BoardGraphicShape()
    polygon = message.shape.polygon.polygons.add()
    for point in points:
        node = polygon.outline.nodes.add()
        node.point.x_nm, node.point.y_nm = point.x, point.y
    polygon.outline.closed = True
    attributes = message.shape.attributes
    attributes.stroke.width.value_nm = thickness
    attributes.stroke.style = enums.StrokeLineStyle.SLS_SOLID
    attributes.fill.fill_type = base.GraphicFillType.GFT_FILLED if filled else base.GraphicFillType.GFT_UNFILLED
    message.layer = layer_to_proto(C.F_Cu)
    return PCB_SHAPE(message, None)


def _view(owner):
    return PADSTACK._bound(owner)._model()


class ZONE_LAYER_OVERRIDES:
    _overrides_field = 0

    def _overrides(self):
        result = {}
        for payload in _wire.unknown_entries(self._proto, self._overrides_field):
            entry = {number: value for number, _, value, _ in _wire.fields(payload)}
            result[layer_from_proto(entry.get(1, 0))] = ZLO_FROM_PROTO.get(entry.get(2, 0), C.ZLO_NONE)
        return result

    def _store_overrides(self, values):
        payloads = [_wire.varints(1 << 3, layer_to_proto(layer), 2 << 3, ZLO_TO_PROTO[value]) for layer, value in values.items()]
        _wire.replace_unknown(self._proto, self._overrides_field, payloads)
        self._touch()

    def GetZoneLayerOverride(self, layer):
        return self._overrides().get(_layer(layer), C.ZLO_NONE)

    def SetZoneLayerOverride(self, layer, override):
        values = self._overrides()
        values[_layer(layer)] = _enum(override)
        self._store_overrides(values)

    def ClearZoneLayerOverrides(self):
        board = self.GetBoard()
        count = board.GetCopperLayerCount() if board is not None else 0
        layers = [C.F_Cu] + [4 + 2 * index for index in range(max(count - 2, 0))] + [C.B_Cu] if count else [C.F_Cu, C.B_Cu]
        self._store_overrides({layer: C.ZLO_NONE for layer in layers})


class _Absent:
    def __get__(self, instance, owner):
        raise AttributeError("the name is not a member of the class in KiCad")


def hide_members(cls, names):
    for name in names:
        setattr(cls, name, _Absent())


class PADSTACK_FORWARD(ZONE_LAYER_OVERRIDES):
    def SetFrontPostMachiningMode(self, mode):
        mode = _enum(mode)
        _edit(self, lambda model: setattr(model.front_post, "mode", mode))

    def SetBackPostMachiningMode(self, mode):
        mode = _enum(mode)
        _edit(self, lambda model: setattr(model.back_post, "mode", mode))

    def SetFrontPostMachiningSize(self, size):
        size = _int(size)
        _edit(self, lambda model: setattr(model.front_post, "size", size))

    def SetBackPostMachiningSize(self, size):
        size = _int(size)
        _edit(self, lambda model: setattr(model.back_post, "size", size))

    def SetFrontPostMachiningDepth(self, depth):
        depth = _int(depth)
        _edit(self, lambda model: setattr(model.front_post, "depth", depth))

    def SetBackPostMachiningDepth(self, depth):
        depth = _int(depth)
        _edit(self, lambda model: setattr(model.back_post, "depth", depth))

    def SetFrontPostMachiningAngle(self, angle):
        angle = _int(angle)
        _edit(self, lambda model: setattr(model.front_post, "angle", angle))

    def SetBackPostMachiningAngle(self, angle):
        angle = _int(angle)
        _edit(self, lambda model: setattr(model.back_post, "angle", angle))

    def SetFrontPostMachining(self, mode):
        _optional_mode(mode)

    def SetBackPostMachining(self, mode):
        _optional_mode(mode)

    def GetFrontPostMachining(self):
        return SwigPyObject("std::optional< PAD_DRILL_POST_MACHINING_MODE > *")

    def GetBackPostMachining(self):
        return SwigPyObject("std::optional< PAD_DRILL_POST_MACHINING_MODE > *")

    def GetPrimaryDrillCapped(self):
        return SwigPyObject("std::optional< bool > *")

    def GetPrimaryDrillFilled(self):
        return SwigPyObject("std::optional< bool > *")

    def SetPrimaryDrillCapped(self, value):
        raise TypeError("in method 'SetPrimaryDrillCapped', argument 2 of type 'std::optional< bool > const &'")

    def SetPrimaryDrillFilled(self, value):
        raise TypeError("in method 'SetPrimaryDrillFilled', argument 2 of type 'std::optional< bool > const &'")

    def SetPrimaryDrillCappedFlag(self, value):
        value = _flag(value)
        _edit(self, lambda model: setattr(model.drill, "is_capped", value))

    def SetPrimaryDrillFilledFlag(self, value):
        value = _flag(value)
        _edit(self, lambda model: setattr(model.drill, "is_filled", value))

    def SetBackdrillMode(self, mode):
        PADSTACK._bound(self).SetBackdrillMode(mode)

    def SetBottomBackdrillSize(self, size):
        PADSTACK._bound(self).SetBackdrillSize(False, _optional_int(size))

    def SetTopBackdrillSize(self, size):
        PADSTACK._bound(self).SetBackdrillSize(True, _optional_int(size))

    def SetBottomBackdrillLayer(self, layer):
        PADSTACK._bound(self).SetBackdrillEndLayer(False, layer)

    def SetTopBackdrillLayer(self, layer):
        PADSTACK._bound(self).SetBackdrillEndLayer(True, layer)

    def _set_extra_drill(self, name, change):
        _edit(self, lambda model: change(getattr(model, name)))

    def _set_extra_size_x(self, name, value):
        value = _int(value)

        def change(drill):
            drill.size = VECTOR2I(value, value if drill.shape == C.PAD_DRILL_SHAPE_CIRCLE else drill.size.y)

        self._set_extra_drill(name, change)

    def _set_extra_size_y(self, name, value):
        value = _int(value)
        self._set_extra_drill(name, lambda drill: setattr(drill, "size", VECTOR2I(drill.size.x, value)))

    def _set_extra_layer(self, name, field, layer):
        layer = _layer(layer)
        self._set_extra_drill(name, lambda drill: setattr(drill, field, layer))

    def _clear_extra(self, name):
        self._set_extra_drill(name, lambda drill: setattr(drill, "size", VECTOR2I(0, 0)))

    def SetSecondaryDrillSizeX(self, value):
        self._set_extra_size_x("secondary", value)

    def SetSecondaryDrillSizeY(self, value):
        self._set_extra_size_y("secondary", value)

    def SetSecondaryDrillStartLayer(self, layer):
        self._set_extra_layer("secondary", "start", layer)

    def SetSecondaryDrillEndLayer(self, layer):
        self._set_extra_layer("secondary", "end", layer)

    def ClearSecondaryDrillSize(self):
        self._clear_extra("secondary")

    def SetTertiaryDrillSizeX(self, value):
        self._set_extra_size_x("tertiary", value)

    def SetTertiaryDrillSizeY(self, value):
        self._set_extra_size_y("tertiary", value)

    def SetTertiaryDrillStartLayer(self, layer):
        self._set_extra_layer("tertiary", "start", layer)

    def SetTertiaryDrillEndLayer(self, layer):
        self._set_extra_layer("tertiary", "end", layer)

    def ClearTertiaryDrillSize(self):
        self._clear_extra("tertiary")

    def SetRemoveUnconnected(self, value):
        value = _flag(value)
        mode = C.UNCONNECTED_LAYER_MODE_REMOVE_ALL if value else C.UNCONNECTED_LAYER_MODE_KEEP_ALL
        _edit(self, lambda model: setattr(model, "unconnected", mode))

    def ConditionallyFlashed(self, layer):
        layer = _layer(layer)
        model = _view(self)
        mode = model.unconnected
        if mode == C.UNCONNECTED_LAYER_MODE_KEEP_ALL:
            return False
        if mode == C.UNCONNECTED_LAYER_MODE_REMOVE_ALL:
            return True
        return layer != model.drill.start and layer != model.drill.end

    def SetPadstack(self, padstack):
        if not isinstance(padstack, PADSTACK):
            raise TypeError("in method 'SetPadstack', argument 2 of type 'PADSTACK const &'")
        model = padstack._model().copy()
        PADSTACK._bound(self)._commit(model)

    def Serialize(self, *_arguments):
        raise TypeError("in method 'Serialize', argument 2 of type 'google::protobuf::Any &'")

    def Deserialize(self, *_arguments):
        raise TypeError("in method 'Deserialize', argument 2 of type 'google::protobuf::Any const &'")

    def _ordinal(self, board, layer):
        if not board.IsLayerEnabled(layer):
            return -1
        if board.IsLayerEnabled(C.F_Cu):
            if layer == C.F_Cu:
                return 0
            if layer == C.B_Cu:
                return board.GetCopperLayerCount() - 1
            return layer // 2 + 1
        return layer // 2

    def IsBackdrilledOrPostMachined(self, layer):
        layer = _layer(layer)
        if not IsCopperLayer(layer):
            return False
        board = self.GetBoard()
        if board is None:
            return False
        model = _view(self)
        for drill in (model.secondary, model.tertiary):
            if drill.size.x > 0 and drill.start != C.UNDEFINED_LAYER and drill.end != C.UNDEFINED_LAYER:
                start, end, ordinal = self._ordinal(board, drill.start), self._ordinal(board, drill.end), self._ordinal(board, layer)
                if ordinal >= 0 and start >= 0 and end >= 0:
                    if start > end:
                        start, end = end, start
                    if start <= ordinal <= end:
                        return True
        return self.GetPostMachiningKnockout(layer) > 0

    def GetPostMachiningKnockout(self, layer):
        import math

        layer = _layer(layer)
        if not IsCopperLayer(layer):
            return 0
        board = self.GetBoard()
        if board is None:
            return 0
        model = _view(self)
        for post, origin in ((model.front_post, C.F_Cu), (model.back_post, C.B_Cu)):
            if post.mode is None or post.mode in (C.PAD_DRILL_POST_MACHINING_MODE_NOT_POST_MACHINED, C.PAD_DRILL_POST_MACHINING_MODE_UNKNOWN) or post.size <= 0:
                continue
            depth = post.depth
            sink = post.mode == C.PAD_DRILL_POST_MACHINING_MODE_COUNTERSINK
            if depth <= 0 and sink and post.angle > 0:
                half = (post.angle / 10.0) * math.pi / 180.0 / 2.0
                depth = int((post.size / 2.0) / math.tan(half))
            if depth > 0:
                distance = layer_distance(board, origin, layer)
                if distance < depth:
                    if sink and post.angle > 0:
                        half = (post.angle / 10.0) * math.pi / 180.0 / 2.0
                        return max(0, post.size - int(2.0 * distance * math.tan(half)))
                    return post.size
        return 0


class PAD_EXTRA(PADSTACK_FORWARD):
    def SetLayerSet(self, layers):
        self.Padstack().SetLayerSet(layers)

    def GetPrimitives(self, layer):
        return self.Padstack().Primitives(layer)

    def AddPrimitiveShape(self, layer, shape):
        from ._items_text import PCB_SHAPE

        _layer(layer)
        if not isinstance(shape, PCB_SHAPE):
            raise TypeError("in method 'PAD_AddPrimitiveShape', argument 3 of type 'PCB_SHAPE *'")
        shape._parent = self
        self.Padstack().AddPrimitive(shape, layer)

    def AddPrimitive(self, *arguments):
        if len(arguments) == 2:
            return self.AddPrimitivePoly(C.F_Cu, *arguments, True)
        if 3 <= len(arguments) <= 5:
            raise TypeError("PAD.AddPrimitiveShape() missing 1 required positional argument: 'aPrimitive'")
        raise TypeError(f"Arguments not recognized; expected 2-5 args, got {len(arguments)}")

    def AddPrimitivePoly(self, layer, poly, thickness, filled):
        from ._items_text import PCB_SHAPE
        from ._geometry import VECTOR2I
        from ._shape import SHAPE_POLY_SET

        _layer(layer)
        if isinstance(poly, SHAPE_POLY_SET):
            outlines = []
            poly_no_hole = SHAPE_POLY_SET(copy.deepcopy(poly._outlines))
            if poly_no_hole.HasHoles():
                poly_no_hole.Fracture()
            for outline, _ in poly_no_hole._outlines:
                outlines.append([outline.CPoint(index) for index in range(outline.PointCount())])
        elif isinstance(poly, (list, tuple)) and all(type(point) is VECTOR2I for point in poly):
            outlines = [list(poly)]
        else:
            raise TypeError("in method 'PAD_AddPrimitivePoly', argument 3 of type 'std::vector< VECTOR2I,std::allocator< VECTOR2I > > const &'")
        for points in outlines:
            self.AddPrimitiveShape(layer, polygon_primitive(points, _int(thickness), _flag(filled)))

    def Recombine(self, dry_run, max_error):
        from ._geometry import EDA_ANGLE
        from ._item_geometry import ask
        from ._items_text import PCB_SHAPE
        from ._shape import SHAPE_POLY_SET

        if not isinstance(dry_run, bool):
            raise TypeError("in method 'PAD_Recombine', argument 2 of type 'bool'")
        if not isinstance(max_error, int):
            raise TypeError("in method 'PAD_Recombine', argument 3 of type 'int'")
        footprint = self.GetParentFootprint()
        if footprint is None:
            raise RuntimeError("PAD.Recombine needs a pad that is in a footprint")
        answer = ask(self, "pad.recombine", dry_run=dry_run, error=max_error)
        if not dry_run and answer["added"]:
            shapes = {shape.m_Uuid.AsString(): shape for shape in footprint.GraphicalItems() if isinstance(shape, PCB_SHAPE)}
            layer = C.F_Cu if self.IsOnLayer(C.F_Cu) else C.B_Cu if self.IsOnLayer(C.B_Cu) else self.GetLayerSet().UIOrder()[0]
            original = self.GetShape(layer)
            turn_back = lambda: EDA_ANGLE(-self.GetOrientation().AsDegrees())
            if original != C.PAD_SHAPE_CUSTOM:
                if original in (C.PAD_SHAPE_CIRCLE, C.PAD_SHAPE_RECTANGLE):
                    self.SetAnchorPadShape(layer, original)
                    self.SetShape(layer, C.PAD_SHAPE_CUSTOM)
                else:
                    existing = SHAPE_POLY_SET()
                    self.TransformShapeToPolygon(existing, layer, 0, max_error, C.ERROR_INSIDE)
                    size = self.GetSize(layer)
                    extent = min(size.x, size.y)
                    self.SetAnchorPadShape(layer, C.PAD_SHAPE_CIRCLE)
                    self.SetSize(layer, VECTOR2I(extent, extent))
                    self.SetShape(layer, C.PAD_SHAPE_CUSTOM)
                    first = existing._outlines[0][0]
                    primitive = polygon_primitive([first.CPoint(index) for index in range(first.PointCount())], 0, True)
                    primitive.SetPolyShape(existing)
                    primitive.Move(-self.ShapePos(layer))
                    primitive.Rotate(VECTOR2I(0, 0), turn_back())
                    self.AddPrimitiveShape(layer, primitive)
            for uuid in answer["added"]:
                found = shapes[uuid]
                group = found.GetParentGroup()
                if group is not None:
                    group.RemoveItem(found)
                primitive = found.Duplicate(False)
                if primitive.IsAnyFill():
                    primitive.SetFillMode(C.FILL_T_FILLED_SHAPE)
                primitive.Move(-self.ShapePos(layer))
                primitive.Rotate(VECTOR2I(0, 0), turn_back())
                self.AddPrimitiveShape(layer, primitive)
            self.ClearFlags(C.ENTERED)
        return SwigPyObject("std::vector< PCB_SHAPE *,std::allocator< PCB_SHAPE * > > *")

    def DeletePrimitivesList(self, layer=C.UNDEFINED_LAYER):
        _layer(layer)
        if layer == C.UNDEFINED_LAYER:
            for unique in self.Padstack().UniqueLayers():
                self.Padstack().ClearPrimitives(unique)
        else:
            self.Padstack().ClearPrimitives(layer)

    def AppendPrimitives(self, layer, shapes):
        _layer(layer)
        raise TypeError("in method 'PAD_AppendPrimitives', argument 3 of type 'std::vector< std::shared_ptr< PCB_SHAPE >,std::allocator< std::shared_ptr< PCB_SHAPE > > > const &'")

    def ReplacePrimitives(self, layer, shapes):
        _layer(layer)
        raise TypeError("in method 'PAD_ReplacePrimitives', argument 3 of type 'std::vector< std::shared_ptr< PCB_SHAPE >,std::allocator< std::shared_ptr< PCB_SHAPE > > > const &'")

    def FlipPrimitives(self, direction):
        self.Padstack()._flip_primitives(direction)

    def ImportSettingsFrom(self, master):
        if master is None:
            raise TypeError("invalid null reference in method 'PAD_ImportSettingsFrom', argument 2 of type 'PAD const &'")
        if getattr(master, "GetClass", lambda: "")() != "PAD":
            raise TypeError("in method 'PAD_ImportSettingsFrom', argument 2 of type 'PAD const &'")
        self.SetPadstack(master.Padstack())
        self.SetLayerSet(master.GetLayerSet())
        self.SetAttribute(master.GetAttribute())
        self.SetLayerSet(master.GetLayerSet())
        self.SetProperty(master.GetProperty())
        if not self.CanHaveNumber():
            self.SetNumber("")
        rotation = master.GetOrientation()
        if master.GetParentFootprint() is not None:
            rotation = rotation - master.GetParentFootprint().GetOrientation()
        if self.GetParentFootprint() is not None:
            rotation = rotation + self.GetParentFootprint().GetOrientation()
        self.SetOrientation(rotation)
        for layer in self.Padstack().UniqueLayers():
            if master.GetShape(layer) == C.PAD_SHAPE_CIRCLE:
                from ._geometry import VECTOR2I

                size = self.GetSize(layer)
                self.SetSize(layer, VECTOR2I(size.x, size.x))
        if master.GetAttribute() in (C.PAD_ATTRIB_SMD, C.PAD_ATTRIB_CONN):
            from ._geometry import VECTOR2I

            self.SetDrillSize(VECTOR2I(0, 0))
        self.SetLocalClearance(master.GetLocalClearance())
        self.SetLocalSolderMaskMargin(master.GetLocalSolderMaskMargin())
        self.SetLocalSolderPasteMargin(master.GetLocalSolderPasteMargin())
        self.SetLocalSolderPasteMarginRatio(master.GetLocalSolderPasteMarginRatio())
        self.SetLocalZoneConnection(master.GetLocalZoneConnection())
        self.SetLocalThermalSpokeWidthOverride(master.GetLocalThermalSpokeWidthOverride())
        self.SetThermalSpokeAngle(master.GetThermalSpokeAngle())
        self.SetLocalThermalGapOverride(master.GetLocalThermalGapOverride())
        self.SetCustomShapeInZoneOpt(master.GetCustomShapeInZoneOpt())
        _wire.replace_unknown(self._proto, self._teardrop_field, _wire.unknown_entries(master._proto, self._teardrop_field))

    def CheckPad(self, units, for_pad_properties, handler):
        raise TypeError("in method 'PAD_CheckPad', argument 4 of type 'std::function< void (int,wxString const &) > const &'")

    def ViewGetLOD(self, layer, view):
        raise TypeError("in method 'PAD_ViewGetLOD', argument 3 of type 'KIGFX::VIEW const *'")

    _overrides_field = 15

    def ClonePad(self):
        copy = self.__class__(self._proto.__class__(), self._board)
        copy._proto.CopyFrom(self._proto)
        _wire.replace_unknown(copy._proto, self._overrides_field, [])
        copy._parent = self._parent
        copy._detached = True
        return copy

    def Clone(self):
        copy = super().Clone()
        _wire.replace_unknown(copy._proto, self._overrides_field, [])
        return copy

    @staticmethod
    def PTHMask():
        from ._lset import LSET

        return LSET._from(set(LSET.AllCuMask()._layers) | {C.F_Mask, C.B_Mask})

    @staticmethod
    def SMDMask():
        from ._lset import LSET

        return LSET._from([C.F_Cu, C.F_Paste, C.F_Mask])

    @staticmethod
    def ConnSMDMask():
        from ._lset import LSET

        return LSET._from([C.F_Cu, C.F_Mask])

    @staticmethod
    def UnplatedHoleMask():
        from ._lset import LSET

        return LSET._from([C.F_Cu, C.B_Cu, C.F_Mask, C.B_Mask])

    @staticmethod
    def ApertureMask():
        from ._lset import LSET

        return LSET._from([C.F_Paste])

    @staticmethod
    def Compare(reference, other):
        if not isinstance(reference, PAD_EXTRA) or not isinstance(other, PAD_EXTRA):
            raise TypeError("in method 'PAD_Compare', argument 1 of type 'PAD const *'")
        diff = int(reference.GetAttribute()) - int(other.GetAttribute())
        if diff:
            return diff
        return PADSTACK.Compare(reference.Padstack(), other.Padstack())

    def _same_parent(self, other):
        left, right = self.GetParentFootprint(), other.GetParentFootprint()
        if left is None or right is None:
            return left is None and right is None
        return left == right

    def SameLogicalPadAs(self, other):
        if not isinstance(other, PAD_EXTRA):
            raise TypeError("in method 'PAD_SameLogicalPadAs', argument 2 of type 'PAD const *'")
        return self._same_parent(other) and bool(self.GetNumber()) and self.GetNumber() == other.GetNumber()

    def SharesNetTieGroup(self, other):
        if not isinstance(other, PAD_EXTRA):
            raise TypeError("in method 'PAD_SharesNetTieGroup', argument 2 of type 'PAD const *'")
        parent = self.GetParentFootprint()
        if parent is None or not parent.IsNetTie() or other.GetParentFootprint() != parent:
            return False
        groups = parent._net_tie_map()
        mine, theirs = groups.get(self.GetNumber(), 0), groups.get(other.GetNumber(), 0)
        return mine >= 0 and mine == theirs

    def SetDirty(self):
        return None

    def SetSubRatsnest(self, value):
        self._sub_ratsnest = _int(value)

    def SetFrontShape(self, shape):
        shape = _enum(shape)

        def change(model):
            def roundable():
                return model.copper_for(C.F_Cu).shape.shape in (C.PAD_SHAPE_ROUNDRECT, C.PAD_SHAPE_CHAMFERED_RECT)

            was = roundable()
            model.copper_for(C.F_Cu, True).shape.shape = shape
            if not was and roundable():
                size = model.copper_for(C.F_Cu).shape.size
                smallest = min(size.x, size.y)
                radius = min(250000.0, smallest * 0.25)
                model.copper_for(C.F_Cu, True).shape.round_rect_radius_ratio = radius / smallest

        _edit(self, change)

    def SetFrontRoundRectRadiusRatio(self, ratio):
        ratio = min(max(_real(ratio), 0.0), 0.5)
        _edit(self, lambda model: setattr(model.copper_for(C.F_Cu, True).shape, "round_rect_radius_ratio", ratio))

    def SetFrontRoundRectRadiusSize(self, radius):
        radius = _int(radius)
        size = _view(self).copper_for(C.F_Cu).shape.size
        self.SetFrontRoundRectRadiusRatio(radius / float(min(size.x, size.y)))

    def GetFrontRoundRectRadiusSize(self):
        size = _view(self).copper_for(C.F_Cu).shape.size
        return KiROUND(self.GetFrontRoundRectRadiusRatio() * min(size.x, size.y))

    def SetSizeX(self, value):
        value = _int(value)
        if value > 0:
            def change(model):
                shape = model.copper_for(C.F_Cu, True).shape
                shape.size = VECTOR2I(value, value if shape.shape == C.PAD_SHAPE_CIRCLE else shape.size.y)

            _edit(self, change)

    def SetSizeY(self, value):
        value = _int(value)
        if value > 0:
            def change(model):
                shape = model.copper_for(C.F_Cu, True).shape
                shape.size = VECTOR2I(value if shape.shape == C.PAD_SHAPE_CIRCLE else shape.size.x, value)

            _edit(self, change)

    def SetDelta(self, *arguments):
        layer, size = self._layer_and_value(arguments, _vector)
        _edit(self, lambda model: setattr(model.copper_for(layer, True).shape, "trapezoid_delta_size", size))

    def SetOffset(self, *arguments):
        layer, offset = self._layer_and_value(arguments, _vector)
        _edit(self, lambda model: setattr(model.copper_for(layer, True).shape, "offset", offset))

    @staticmethod
    def _layer_and_value(arguments, convert):
        if len(arguments) == 1:
            return C.F_Cu, convert(arguments[0])
        if len(arguments) == 2:
            return _layer(arguments[0]), convert(arguments[1])
        raise TypeError("Wrong number or type of arguments")

    def SetRoundRectCornerRadius(self, *arguments):
        layer, radius = self._layer_and_value(arguments, _real)
        PADSTACK._bound(self).SetRoundRectRadius(radius, layer)

    def SetRoundRectRadiusRatio(self, *arguments):
        layer, ratio = self._layer_and_value(arguments, _real)
        PADSTACK._bound(self).SetRoundRectRadiusRatio(min(max(ratio, 0.0), 0.5), layer)

    def SetChamferRectRatio(self, *arguments):
        layer, ratio = self._layer_and_value(arguments, _real)
        PADSTACK._bound(self).SetChamferRatio(ratio, layer)

    def SetChamferPositions(self, *arguments):
        layer, positions = self._layer_and_value(arguments, _int)
        PADSTACK._bound(self).SetChamferPositions(positions, layer)

    def GetAnchorPadShape(self, layer):
        return PADSTACK._bound(self).AnchorShape(layer)

    def SetAnchorPadShape(self, layer, shape):
        shape = _enum(shape)
        PADSTACK._bound(self).SetAnchorShape(C.PAD_SHAPE_RECT if shape == C.PAD_SHAPE_RECT else C.PAD_SHAPE_CIRCLE, layer)

    def GetCustomShapeInZoneOpt(self):
        return PADSTACK._bound(self).CustomShapeInZoneMode()

    def SetCustomShapeInZoneOpt(self, mode):
        PADSTACK._bound(self).SetCustomShapeInZoneMode(mode)

    def HasExplicitDefinitionForLayer(self, layer):
        return PADSTACK._bound(self).HasExplicitDefinitionForLayer(layer)

    def SetDrillSizeX(self, value):
        self.SetPrimaryDrillSizeX(value)

    def SetDrillSizeY(self, value):
        self.SetPrimaryDrillSizeY(value)

    def SetDrillShape(self, shape):
        self.SetPrimaryDrillShape(shape)

    def SetKeepTopBottom(self, value):
        value = _flag(value)
        mode = C.UNCONNECTED_LAYER_MODE_REMOVE_EXCEPT_START_AND_END if value else C.UNCONNECTED_LAYER_MODE_REMOVE_ALL
        _edit(self, lambda model: setattr(model, "unconnected", mode))

    def SetThermalGap(self, gap):
        gap = _int(gap)
        _edit(self, lambda model: setattr(model.copper_for(C.F_Cu, True), "thermal_gap", gap))

    def SetThermalSpokeAngle(self, angle):
        angle = _angle(angle)
        _edit(self, lambda model: setattr(model.copper_for(C.F_Cu, True), "thermal_spoke_angle", angle))

    def SetThermalSpokeAngleDegrees(self, degrees):
        degrees = _real(degrees)
        _edit(self, lambda model: setattr(model.copper_for(C.F_Cu, True), "thermal_spoke_angle", EDA_ANGLE(degrees)))

    def SetPadToDieLength(self, length):
        self._proto.pad_to_die_length.value_nm = _int(length)
        self._touch()

    def SetPadToDieDelay(self, delay):
        self._proto.pad_to_die_delay.value_as = _int(delay)
        self._touch()

    def SetFPRelativeOrientation(self, angle):
        angle = _angle(angle)
        parent = self.GetParentFootprint()
        self.SetOrientation(angle + parent.GetOrientation() if parent is not None else angle)

    def ShapePos(self, layer):
        layer = _layer(layer)
        offset = PADSTACK._bound(self).Offset(layer)
        position = self.GetPosition()
        if offset.x == 0 and offset.y == 0:
            return VECTOR2I(position.x, position.y)
        from ._transform import rotate_point

        x, y = rotate_point(offset.x, offset.y, 0, 0, self.GetOrientation().AsDegrees())
        return VECTOR2I(position.x + x, position.y + y)

    @staticmethod
    def SwapShapePositions(left, right):
        from ._transform import rotate_point

        if not isinstance(left, PAD_EXTRA) or not isinstance(right, PAD_EXTRA):
            raise TypeError("in method 'PAD_SwapShapePositions', argument 1 of type 'PAD *'")
        left_pos, right_pos = left.ShapePos(C.F_Cu), right.ShapePos(C.F_Cu)
        left_offset, right_offset = left.GetOffset(C.F_Cu), right.GetOffset(C.F_Cu)
        left_x, left_y = rotate_point(left_offset.x, left_offset.y, 0, 0, left.GetOrientation().AsDegrees())
        right_x, right_y = rotate_point(right_offset.x, right_offset.y, 0, 0, right.GetOrientation().AsDegrees())
        left.SetPosition(VECTOR2I(right_pos.x - left_x, right_pos.y - left_y))
        right.SetPosition(VECTOR2I(left_pos.x - right_x, left_pos.y - right_y))

    SHAPE_NAMES = {
        C.PAD_SHAPE_CIRCLE: "Circle",
        C.PAD_SHAPE_OVAL: "Oval",
        C.PAD_SHAPE_RECT: "Rectangle",
        C.PAD_SHAPE_TRAPEZOID: "Trapezoid",
        C.PAD_SHAPE_ROUNDRECT: "Rounded rectangle",
        C.PAD_SHAPE_CHAMFERED_RECT: "Chamfered rectangle",
        C.PAD_SHAPE_CUSTOM: "Custom shape",
    }
    LEGACY_SHAPE_NAMES = {
        C.PAD_SHAPE_CIRCLE: "Circle",
        C.PAD_SHAPE_OVAL: "Oval",
        C.PAD_SHAPE_RECT: "Rect",
        C.PAD_SHAPE_TRAPEZOID: "Trap",
        C.PAD_SHAPE_ROUNDRECT: "Roundrect",
        C.PAD_SHAPE_CHAMFERED_RECT: "Chamferedrect",
        C.PAD_SHAPE_CUSTOM: "CustomShape",
    }

    def ShowPadShape(self, layer):
        return self.SHAPE_NAMES.get(self.GetShape(_layer(layer)), "???")

    def ShowLegacyPadShape(self, layer):
        return self.LEGACY_SHAPE_NAMES.get(self.GetShape(_layer(layer)), "???")
