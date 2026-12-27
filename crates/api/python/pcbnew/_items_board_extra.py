import contextlib
import uuid
from . import _constants as C
from . import _wire
from ._geometry import VECTOR2I
from ._items_extra import check_vector
from ._swig import _swig_int

CAST_CLASSES = (
    "PCB_TEXT", "PCB_TEXTBOX", "BOARD", "PCB_DIM_ALIGNED", "PCB_DIM_LEADER", "PCB_DIM_CENTER", "PCB_DIM_RADIAL", "PCB_DIM_ORTHOGONAL", "PCB_SHAPE",
    "FOOTPRINT", "PCB_GROUP", "PAD", "PCB_VIA", "PCB_TRACK", "PCB_ARC", "PCB_TARGET", "PCB_TABLE", "PCB_REFERENCE_IMAGE", "ZONE",
)


def mirror_point(point, centre, direction):
    if direction == C.FLIP_DIRECTION_TOP_BOTTOM:
        return VECTOR2I(point.x, 2 * centre.y - point.y)
    return VECTOR2I(2 * centre.x - point.x, point.y)


def layer_set_and(first, second):
    from ._lset import LSET

    result = LSET()
    second_ids = {int(layer) for layer in second.Seq()}
    for layer in first.Seq():
        if int(layer) in second_ids:
            result.AddLayer(layer)
    return result


class BOARD_ITEM_EXTRA:
    DRC = 1
    INSTANCE_TO_INSTANCE = 2
    _deleted = False

    def Cast(self):
        name = self.GetClass()
        if name == "BARCODE":
            name = "PCB_BARCODE"
        elif name not in CAST_CLASSES:
            raise TypeError("Unsupported drawing class: %s" % name)
        from . import _casts

        return getattr(_casts, "Cast_to_" + name)(self)

    def SetStartEnd(self, start, end):
        self.SetStart(start)
        self.SetEnd(end)

    def CopyFrom(self, aOther):
        if aOther is None:
            return None
        if not hasattr(aOther, "_proto"):
            raise TypeError("in method 'BOARD_ITEM_CopyFrom', argument 2 of type 'BOARD_ITEM const *'")
        if type(aOther) is not type(self):
            return None
        own_id = self.m_Uuid.AsString()
        self._proto.CopyFrom(aOther._proto)
        self._flags = aOther._flags
        if hasattr(self._proto, "id"):
            self._proto.id.value = own_id
        self._touch()
        return None

    def DeleteStructure(self):
        parent = self.GetParent()
        if parent is not None and hasattr(parent, "Remove"):
            parent.Remove(self)
        self._deleted = True

    def ResetUuid(self):
        import uuid

        self._set_uuid(str(uuid.uuid4()))

    ResetUuidDirect = ResetUuid

    def SetUuid(self, aUuid):
        self._set_uuid(aUuid.AsString())

    SetUuidDirect = SetUuid

    def _set_uuid(self, text):
        if hasattr(self._proto, "id"):
            previous = self._proto.id.value
            self._proto.id.value = text
            if not self._unplaced_copy and hasattr(self._parent, "_rename_child"):
                self._parent._rename_child(self, previous)
            self._touch()

    def SetFPRelativePosition(self, aPos):
        from ._transform import rotate_point

        check_vector(aPos, "BOARD_ITEM_SetFPRelativePosition", 2)
        footprint = self.GetParentFootprint()
        position = VECTOR2I(aPos.x, aPos.y)
        if footprint is not None:
            origin = footprint.GetPosition()
            x, y = rotate_point(position.x, position.y, 0, 0, footprint.GetOrientationDegrees())
            position = VECTOR2I(x + origin.x, y + origin.y)
        self.SetPosition(position)

    def SetStartEnd(self, start, end):
        self.SetStart(start)
        self.SetEnd(end)

    def SetIsKnockout(self, aKnockout):
        self._knockout = bool(aKnockout)

    def IsKnockout(self):
        return getattr(self, "_knockout", False)

    def SetLayerSet(self, aLayers):
        from ._lset import LSET

        if not isinstance(aLayers, LSET):
            raise TypeError("in method 'BOARD_ITEM_SetLayerSet', argument 2 of type 'LSET const &'")
        sequence = list(aLayers.Seq())
        if len(sequence) == 1:
            self.SetLayer(sequence[0])
            return None
        raise NotImplementedError(f"{self._class_name}.SetLayerSet needs exactly one layer")

    def IsTented(self, aLayer):
        return False

    def Normalize(self):
        return None

    def NormalizeForCompare(self):
        self.Normalize()

    def Mirror(self, aCentre, aFlipDirection):
        check_vector(aCentre, "BOARD_ITEM_Mirror", 2)
        return None

    def RunOnChildren(self, aFunction, aMode):
        if not callable(aFunction):
            raise TypeError("in method 'BOARD_ITEM_RunOnChildren', argument 2 of type 'std::function< void (BOARD_ITEM *) > const &'")
        return None

    def StyleFromSettings(self, settings, aCheckSide):
        return None

    def GetFontMetrics(self):
        from ._board_extra import pointer

        return pointer("KIFONT::METRICS const *")

    def GetStroke(self):
        raise NotImplementedError(f"GetStroke() not defined by {self._class_name}")

    def SetStroke(self, aStroke):
        raise NotImplementedError(f"SetStroke() not defined by {self._class_name}")

    def Similarity(self, aItem):
        if aItem is None or type(aItem) is not type(self):
            return 0.0
        return 1.0 if aItem._proto.SerializeToString(deterministic=True) == self._proto.SerializeToString(deterministic=True) else 0.0

    def LayerMaskDescribe(self):
        from ._lset import LSET

        board = self._board
        layers = self.GetLayerSet()
        if board is not None:
            layers = layer_set_and(layers, board.GetEnabledLayers())
        copper = layer_set_and(layers, LSET.AllCuMask())
        tech = layer_set_and(layers, LSET.AllTechMask())
        if board is not None and len(list(copper.Seq())) == board.GetCopperLayerCount():
            return "all copper layers"
        for test in (copper, tech, layers):
            members = sorted(int(layer) for layer in test.Seq())
            if members:
                name = board.GetLayerName(members[0]) if board is not None else str(members[0])
                return name + " and others" if len(members) > 1 else name
        return "no layers"

    def ViewGetLayers(self):
        layer = self.GetLayer()
        if self.IsLocked():
            return [layer, C.LAYER_LOCKED_ITEM_SHADOW]
        return [layer]

    def HitTest(self, aPosition, *rest):
        from ._geometry import BOX2I
        from ._shape import SHAPE_LINE_CHAIN

        bad = TypeError("Wrong number or type of arguments for overloaded function 'BOARD_ITEM_HitTest'.")
        if isinstance(aPosition, VECTOR2I):
            if len(rest) > 1:
                raise bad
            return self._hit_test("point", x=aPosition.x, y=aPosition.y, accuracy=_swig_int(rest[0], "BOARD_ITEM_HitTest", 3) if rest else 0)
        if not rest or len(rest) > 2:
            raise bad
        accuracy = _swig_int(rest[1], "BOARD_ITEM_HitTest", 4) if len(rest) > 1 else 0
        if isinstance(aPosition, BOX2I):
            rect = [aPosition.GetX(), aPosition.GetY(), aPosition.GetWidth(), aPosition.GetHeight()]
            return self._hit_test("area", rect=rect, contained=bool(rest[0]), accuracy=accuracy)
        if isinstance(aPosition, SHAPE_LINE_CHAIN):
            points = [value for index in range(aPosition.PointCount()) for value in (aPosition.CPoint(index).x, aPosition.CPoint(index).y)]
            return self._hit_test("poly", points=points, contained=bool(rest[0]), accuracy=accuracy)
        raise bad

    def _query_board(self):
        parent = getattr(self, "_parent", None)
        if getattr(self, "_unplaced_copy", False):
            return self.GetBoard()
        if self._board is not None or parent is None or getattr(parent, "_detached", False):
            return self._board
        return getattr(parent, "_board", None)

    @contextlib.contextmanager
    def _present(self):
        board = self._query_board()
        if board is None or board._session is None:
            yield False
        elif any(getattr(self, name, False) for name in ("_unplaced_copy", "_detached")) or getattr(getattr(self, "_parent", None), "_detached", False):
            with self._stand_in(board) as present:
                yield present
        elif self._proto.id.value:
            board._flush()
            yield True
        elif getattr(self, "_parent", None) is None and hasattr(self._proto, "id"):
            board._flush()
            board.Add(self)
            try:
                board._flush()
                yield True
            finally:
                board.Remove(self)
                try:
                    board._flush()
                finally:
                    self._proto.id.value = ""
        else:
            yield False

    @contextlib.contextmanager
    def _stand_in(self, board):
        from ._items import FOOTPRINT, PAD, ZONE

        placed, member = self, None
        if isinstance(self._parent, FOOTPRINT):
            placed = self._parent.Clone()
            pools = {name: getattr(self._parent, name) for name in ("_pads", "_graphics", "_zones")}
            member = next(((name, index) for name, pool in pools.items() for index, child in enumerate(pool) if child is self), None)
            field = self.GetClass() == "PCB_FIELD"
            if member is None and not self._unplaced_copy and not field:
                yield False
                return
            if member is None and not field:
                placed.Add(self.Clone())
                member = ("_pads" if isinstance(self, PAD) else "_zones" if isinstance(self, ZONE) else "_graphics", -1)
        else:
            placed = self.Clone()
        placed._proto.id.value = str(uuid.uuid4())
        board._flush()
        edited = getattr(board, "_edited", False)
        own = self._proto.id.value
        board.Add(placed)
        try:
            board._flush()
            if member:
                placed_self = getattr(placed, member[0])[member[1]]
            else:
                placed_self = placed.GetField(self.GetName()) if self.GetClass() == "PCB_FIELD" else placed
            self._proto.id.value = placed_self._proto.id.value
            yield True
        finally:
            self._proto.id.value = own
            board.Remove(placed)
            board._flush()
            board._edited = edited

    def _item_query(self, name, method, **arguments):
        with self._present() as present:
            if not present:
                raise NotImplementedError(f"{self._class_name}.{method} needs an item of a board")
            return self._query_board()._session.query(name, item=self._proto.id.value, **arguments)

    def _hit_test(self, mode, **arguments):
        answer = self._item_query("item.hit_test", "HitTest", mode=mode, **arguments)
        if answer["hit"] is None:
            raise NotImplementedError(f"{self._class_name}.HitTest is not ported for this call")
        return answer["hit"]

    def GetEffectiveShape(self, aLayer=C.UNDEFINED_LAYER, aFlash=C.FLASHING_DEFAULT):
        from ._shape_json import build_shape

        return build_shape(self._item_query("item.effective_shape", "GetEffectiveShape", layer=_swig_int(aLayer, f"{self._class_name}_GetEffectiveShape", 2, "PCB_LAYER_ID"))["shape"])

    def TransformShapeToPolygon(self, aBuffer, aLayer, aClearance, aError, aErrorLoc, ignoreLineWidth=False):
        from ._shape import SHAPE_POLY_SET
        from ._shape_json import polygons_to_outlines

        if not isinstance(aBuffer, SHAPE_POLY_SET):
            raise TypeError(f"in method '{self._class_name}_TransformShapeToPolygon', argument 2 of type 'SHAPE_POLY_SET &'")
        method = f"{self._class_name}_TransformShapeToPolygon"
        layer = _swig_int(aLayer, method, 3, "PCB_LAYER_ID")
        clearance = _swig_int(aClearance, method, 4)
        error = _swig_int(aError, method, 5)
        error_loc = _swig_int(aErrorLoc, method, 6, "ERROR_LOC")
        answer = self._item_query("item.polygon", "TransformShapeToPolygon", layer=layer, clearance=clearance, error=error, error_loc=error_loc)
        aBuffer._outlines.extend(polygons_to_outlines(answer["polygons"]))
        return None

    def TransformShapeToPolySet(self, aBuffer, aLayer, aClearance, aError, aErrorLoc, aRenderSettings=None):
        return self.TransformShapeToPolygon(aBuffer, aLayer, aClearance, aError, aErrorLoc)


class BOARD_CONNECTED_ITEM_EXTRA:
    def PackNet(self, aProto):
        raise TypeError("in method 'BOARD_CONNECTED_ITEM_PackNet', argument 2 of type 'kiapi::board::types::Net *'")

    def UnpackNet(self, aProto):
        raise TypeError("in method 'BOARD_CONNECTED_ITEM_UnpackNet', argument 2 of type 'kiapi::board::types::Net const &'")

    _local_ratsnest_visible = True

    def GetLocalRatsnestVisible(self):
        return self._local_ratsnest_visible

    def PackNet(self, aProto):
        raise TypeError("in method 'BOARD_CONNECTED_ITEM_PackNet', argument 2 of type 'kiapi::board::types::Net *'")

    def UnpackNet(self, aProto):
        raise TypeError("in method 'BOARD_CONNECTED_ITEM_UnpackNet', argument 2 of type 'kiapi::board::types::Net const &'")

    def SetLocalRatsnestVisible(self, aVisible):
        self._local_ratsnest_visible = bool(aVisible)

    def GetClearanceOverrides(self, aSource):
        return None

    def GetOwnClearance(self, aLayer, aSource=None):
        _swig_int(aLayer, "BOARD_CONNECTED_ITEM_GetOwnClearance", 2, "PCB_LAYER_ID")
        board = self.GetBoard()
        if board is None or board._session is None:
            return 0
        return self._item_query("item.own_clearance", "GetOwnClearance", layer=int(aLayer))["value"]

    def GetTeardropParams(self):
        from ._board_extra import pointer

        return pointer("TEARDROP_PARAMETERS *")

    def _set_teardrop(self, **changes):
        values = self._teardrop()
        values.update(changes)
        if not self._teardrop_field:
            self._local_teardrop = values
            return
        from ._kelvin import KelvinPadTeardropSettings

        message = KelvinPadTeardropSettings()
        message.mode = 2 if values["enabled"] else 1
        message.curved_edges = values["curved"]
        message.allow_multiple_track_segments = values["allow_two_tracks"]
        message.prefer_zone_connection = values["prefer_zone_connections"]
        message.max_length.value_nm = values["max_length"]
        message.max_width.value_nm = values["max_width"]
        message.best_length_ratio = values["best_length_ratio"]
        message.best_width_ratio = values["best_width_ratio"]
        message.max_track_width_ratio = values["max_track_width"]
        _wire.append_message(self._proto, self._teardrop_field, message)
        self._touch()

    def SetTeardropsEnabled(self, aEnable):
        self._set_teardrop(enabled=bool(aEnable))

    def SetTeardropCurved(self, aCurve):
        self._set_teardrop(curved=bool(aCurve))

    def SetTeardropAllowSpanTwoTracks(self, aAllow):
        self._set_teardrop(allow_two_tracks=bool(aAllow))

    def SetTeardropPreferZoneConnections(self, aPrefer):
        self._set_teardrop(prefer_zone_connections=bool(aPrefer))

    def SetTeardropMaxLength(self, aMaxLength):
        self._set_teardrop(max_length=_swig_int(aMaxLength, "BOARD_CONNECTED_ITEM_SetTeardropMaxLength"))

    def SetTeardropMaxWidth(self, aMaxWidth):
        self._set_teardrop(max_width=_swig_int(aMaxWidth, "BOARD_CONNECTED_ITEM_SetTeardropMaxWidth"))

    def SetTeardropBestLengthRatio(self, aRatio):
        self._set_teardrop(best_length_ratio=float(aRatio))

    def SetTeardropBestWidthRatio(self, aRatio):
        self._set_teardrop(best_width_ratio=float(aRatio))

    def SetTeardropMaxTrackWidth(self, aRatio):
        self._set_teardrop(max_track_width=float(aRatio))
