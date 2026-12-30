import re
import uuid
import math

from kipy.errors import ApiError
from kipy.proto.board import board_types_pb2 as proto
from kipy.proto.common.commands import editor_commands_pb2 as editor_commands
from kipy.proto.common.types import base_types_pb2 as base

from ._kiid import KIID
from ._session import Session
from ._vector import _SwigDeque

from . import _constants as C
from . import _wire
from ._geometry import BOX2I, EDA_ANGLE, VECTOR2I, KiROUND, euclidean_norm
from ._arc import arc_angle_degrees, arc_radius, calc_arc_center, vector_angle_degrees
from ._layers import canonical_layer_name, layer_from_proto, layer_to_proto
from ._item_reads import EDA_ITEM_READS, TEARDROP_READS
from ._items_board_extra import BOARD_CONNECTED_ITEM_EXTRA, BOARD_ITEM_EXTRA
from ._items_extra import EDA_ITEM_EXTRA
from ._items_view import FOOTPRINT_VIEW, GROUP_VIEW, IMAGE_VIEW, PAD_VIEW, SHAPE_VIEW, TEXT_VIEW, TRACK_VIEW, VIA_VIEW, ZONE_VIEW
from ._padstack import PADSTACK
from ._pad_extra import PAD_EXTRA, hide_members
from ._zone_extra import ZONE_EXTRA, install_overlays
from ._zone_geometry import ZONE_GEOMETRY, install_synced_readers
from ._item_geometry import PAD_GEOMETRY, TRACK_GEOMETRY, ask, poly_set_from
from ._via_extra import VIA_EXTRA
from ._track_extra import ARC_EXTRA, TRACK_EXTRA
from ._padstack_reads import PAD_READS, PADSTACK_READS, SOLDER_MASK_READS
from ._transform import move_message, normalize_degrees, normalize_degrees_180, rotate_message

PAD_SHAPES = {
    proto.PadStackShape.PSS_CIRCLE: C.PAD_SHAPE_CIRCLE,
    proto.PadStackShape.PSS_RECTANGLE: C.PAD_SHAPE_RECT,
    proto.PadStackShape.PSS_OVAL: C.PAD_SHAPE_OVAL,
    proto.PadStackShape.PSS_TRAPEZOID: C.PAD_SHAPE_TRAPEZOID,
    proto.PadStackShape.PSS_ROUNDRECT: C.PAD_SHAPE_ROUNDRECT,
    proto.PadStackShape.PSS_CHAMFEREDRECT: C.PAD_SHAPE_CHAMFERED_RECT,
    proto.PadStackShape.PSS_CUSTOM: C.PAD_SHAPE_CUSTOM,
}
PAD_SHAPES_TO_PROTO = {value: key for key, value in PAD_SHAPES.items()}
PAD_ATTRIBUTES = {
    proto.PadType.PT_PTH: C.PAD_ATTRIB_PTH,
    proto.PadType.PT_SMD: C.PAD_ATTRIB_SMD,
    proto.PadType.PT_EDGE_CONNECTOR: C.PAD_ATTRIB_CONN,
    proto.PadType.PT_NPTH: C.PAD_ATTRIB_NPTH,
}
PAD_ATTRIBUTES_TO_PROTO = {value: key for key, value in PAD_ATTRIBUTES.items()}
FAB_PROPERTY_FIELD = 16
PAD_PROPERTIES = {
    1: C.PAD_PROP_NONE,
    2: C.PAD_PROP_BGA,
    3: C.PAD_PROP_FIDUCIAL_GLBL,
    4: C.PAD_PROP_FIDUCIAL_LOCAL,
    5: C.PAD_PROP_TESTPOINT,
    6: C.PAD_PROP_HEATSINK,
    7: C.PAD_PROP_CASTELLATED,
    8: C.PAD_PROP_MECHANICAL,
    9: C.PAD_PROP_PRESSFIT,
}
PAD_PROPERTIES_TO_PROTO = {value: key for key, value in PAD_PROPERTIES.items()}
PIN_TYPES = {1: "input", 2: "output", 3: "bidirectional", 4: "tri_state", 5: "passive", 6: "free", 7: "unspecified", 8: "power_in", 9: "power_out", 10: "open_collector", 11: "open_emitter", 12: "no_connect"}
PIN_TYPES_TO_PROTO = {value: key for key, value in PIN_TYPES.items()}
ZONE_CONNECTIONS = {1: C.ZONE_CONNECTION_INHERITED, 2: C.ZONE_CONNECTION_NONE, 3: C.ZONE_CONNECTION_THERMAL, 4: C.ZONE_CONNECTION_FULL, 5: C.ZONE_CONNECTION_THT_THERMAL}
ZONE_CONNECTIONS_TO_PROTO = {value: key for key, value in ZONE_CONNECTIONS.items()}
UNCONNECTED_MODES = {1: C.UNCONNECTED_LAYER_MODE_KEEP_ALL, 2: C.UNCONNECTED_LAYER_MODE_REMOVE_ALL, 3: C.UNCONNECTED_LAYER_MODE_REMOVE_EXCEPT_START_AND_END, 4: C.UNCONNECTED_LAYER_MODE_START_END_ONLY}
UNCONNECTED_MODES_TO_PROTO = {value: key for key, value in UNCONNECTED_MODES.items()}


def _distance(value_nm):
    return base.Distance(value_nm=value_nm)


DEFAULT_COPPER_SETTINGS = proto.CopperZoneSettings(
    connection=proto.ZoneConnectionSettings(
        zone_connection=proto.ZoneConnectionStyle.ZCS_THERMAL,
        thermal_spokes=proto.ThermalSpokeSettings(width=_distance(500000), gap=_distance(500000)),
    ),
    min_island_area=10000000000000,
    hatch_settings=proto.HatchFillSettings(
        thickness=_distance(1000000),
        gap=_distance(1500000),
        hatch_smoothing_ratio=0.1,
        hatch_hole_min_area_ratio=0.15,
        border_mode=proto.ZoneHatchFillBorderMode.ZHFBM_USE_HATCH_THICKNESS,
    ),
)


def _chain_area(chain):
    points = [(node.point.x_nm, node.point.y_nm) for node in chain.nodes]
    area = 0.0
    previous = points[-1] if points else (0, 0)
    for point in points:
        area += (float(previous[0]) + point[0]) * (float(previous[1]) - point[1])
        previous = point
    return abs(area * 0.5)


VIA_TYPES = {
    proto.ViaType.VT_THROUGH: C.VIATYPE_THROUGH,
    proto.ViaType.VT_BLIND_BURIED: C.VIATYPE_BLIND,
    proto.ViaType.VT_MICRO: C.VIATYPE_MICROVIA,
    proto.ViaType.VT_BLIND: C.VIATYPE_BLIND,
    proto.ViaType.VT_BURIED: C.VIATYPE_BURIED,
}
VIA_TYPES_TO_PROTO = {
    C.VIATYPE_THROUGH: proto.ViaType.VT_THROUGH,
    C.VIATYPE_BLIND: proto.ViaType.VT_BLIND,
    C.VIATYPE_BURIED: proto.ViaType.VT_BURIED,
    C.VIATYPE_MICROVIA: proto.ViaType.VT_MICRO,
}


def _read_zone_file_values(path):
    try:
        with open(path, encoding="utf-8") as handle:
            text = handle.read()
    except OSError:
        return {}
    values = {}
    for match in re.finditer(r'\(zone\s.*?\((?:uuid|tstamp) "?([0-9a-fA-F-]+)"?\)(.*?)\(polygon', text, re.DOTALL):
        entry = values.setdefault(match.group(1), {})
        thickness = re.search(r"\(min_thickness\s+(-?[0-9.]+)\)", match.group(2))
        if thickness:
            entry["min_thickness"] = int(round(float(thickness.group(1)) * 1e6))
        level = re.search(r"\(hatch_smoothing_level\s+(-?[0-9]+)\)", match.group(2))
        if level:
            entry["hatch_smoothing_level"] = int(level.group(1))
    return values


class ItemList(list):
    def size(self):
        return len(self)

    def empty(self):
        return len(self) == 0

    def front(self):
        return self[0]

    def back(self):
        return self[-1]

    def push_back(self, item):
        self.append(item)


def live_deque(owner, key, kind, source):
    store = owner.__dict__.setdefault("_live_deques", {})
    entry = store.get(key)
    if entry is None or entry[0] is not source or len(entry[2]) != len(source) or any(a is not b for a, b in zip(entry[2], source)):
        entry = store[key] = (source, kind(source), list(source))
    return entry[1]


class TRACKS(_SwigDeque):
    def _stored(self, value):
        return value._target if isinstance(value, TRACK_STATIC_VIEW) else value

    def __getitem__(self, index):
        item = super().__getitem__(index)
        return item if isinstance(index, slice) else static_track(item)

    def front(self):
        return static_track(super().front())

    def back(self):
        return static_track(super().back())

    def _iterator(self, items, position):
        return super()._iterator([static_track(item) for item in items], position)


class DRAWINGS(_SwigDeque):
    pass


class PADS(_SwigDeque):
    pass


def vector(message):
    return VECTOR2I(message.x_nm, message.y_nm)


def set_vector(message, value):
    message.x_nm = int(value.x)
    message.y_nm = int(value.y)


class EDA_ITEM(EDA_ITEM_EXTRA, EDA_ITEM_READS):
    _type = C.NOT_USED
    _class_name = "EDA_ITEM"

    @classmethod
    def ClassOf(cls, item):
        return item is not None and item.Type() == cls._type

    thisown = False
    _unplaced_copy = False
    _home = None

    def __init__(self, message=None, board=None):
        self._proto = message if message is not None else self._new_message()
        self._board = board
        self._parent = None
        if isinstance(board, EDA_ITEM) and not hasattr(board, "_session"):
            self._board, self._parent, self._home = None, board, board.GetBoard()
        self._flags = 0

    @classmethod
    def _new_message(cls):
        return None

    def _copy_of(self, source):
        self._parent = source._parent
        self._home = source.GetBoard()
        self._unplaced_copy = True

    def _placed(self):
        self._home = None
        self._unplaced_copy = False

    def _touch(self):
        if self._unplaced_copy:
            return
        detached = getattr(self, "_detached", False) or getattr(self._parent, "_detached", False)
        if self._board is not None and not detached:
            self._board._mark_changed(self)
            if isinstance(self._parent, FOOTPRINT):
                self._parent._sync_child(self)
                self._board._mark_changed(self._parent)
        elif isinstance(self._parent, FOOTPRINT):
            self._parent._sync_child(self)
            self._parent._touch()

    @property
    def m_Uuid(self):
        return KIID(self._proto.id.value) if getattr(self._proto, "id", None) is not None and self._proto.id.value else KIID._unset()

    def GetUUID(self):
        return self.m_Uuid

    def Type(self):
        return self._type

    def GetClass(self):
        return self._class_name

    PyGetClass = GetClass

    def GetParent(self):
        return self._parent if self._parent is not None else self.GetBoard()

    def GetBoard(self):
        if self._board is None and isinstance(self._parent, FOOTPRINT):
            return self._parent.GetBoard()
        return self._board if self._board is not None else self._home

    def IsType(self, types):
        raise TypeError("in method 'EDA_ITEM_IsType', argument 2 of type 'std::vector< KICAD_T,std::allocator< KICAD_T > > const &'")

    def GetFlags(self):
        return self._flags

    def SetFlags(self, flags):
        self._flags |= flags

    def Clone(self):
        copy = self.__class__(self._proto.__class__(), None)
        copy._proto.CopyFrom(self._proto)
        copy._home = self.GetBoard()
        if hasattr(self._proto, "shape") and self._proto.shape.WhichOneof("geometry") == "arc":
            center = self.GetCenter()
            arc = self._proto.shape.arc
            copy.__dict__["_center_hint"] = ((arc.start.x_nm, arc.start.y_nm, arc.mid.x_nm, arc.mid.y_nm, arc.end.x_nm, arc.end.y_nm), (center.x, center.y))
        return copy

    def Duplicate(self, add_to_parent_group=True, commit=None):
        copy = self.Clone()
        if hasattr(copy._proto, "id"):
            copy._proto.id.value = str(uuid.uuid4())
        return copy

    def __eq__(self, other):
        return isinstance(other, EDA_ITEM) and other._proto.__class__ is self._proto.__class__ and other.m_Uuid == self.m_Uuid and self.m_Uuid.AsString() != ""

    def __hash__(self):
        return hash((self._class_name, self.m_Uuid.AsString(), id(self) if not self.m_Uuid.AsString() else 0))


class BOARD_ITEM(BOARD_ITEM_EXTRA, EDA_ITEM):
    _class_name = "BOARD_ITEM"
    _layer_field = "layer"
    _position_field = None

    def GetLayer(self):
        return layer_from_proto(getattr(self._proto, self._layer_field))

    def SetLayer(self, layer):
        setattr(self._proto, self._layer_field, layer_to_proto(layer))
        self._touch()

    def SwapItemData(self, image):
        if image is None:
            return
        if image._type != self._type:
            raise TypeError(f"SwapItemData needs an item of the class {self._class_name}")
        own = self._proto.__class__()
        own.CopyFrom(self._proto)
        own_id, image_id = self.m_Uuid.AsString(), image.m_Uuid.AsString()
        self._proto.CopyFrom(image._proto)
        image._proto.CopyFrom(own)
        if hasattr(self._proto, "id"):
            self._proto.id.value, image._proto.id.value = own_id, image_id
        self._swap_children(image)
        self._touch()
        image._touch()

    def _swap_children(self, image):
        pass

    def _on_server(self, send):
        board = self._board
        kiid = self.m_Uuid.AsString()
        if board is None or board._session is None or not kiid or isinstance(self._parent, FOOTPRINT) or getattr(self, "_detached", False):
            return False
        board._flush()
        try:
            packed = send(board._session, kiid)
        except ApiError:
            return False
        message = Session.unpack(packed)
        if message is None:
            return False
        board._edited = True
        self._proto.CopyFrom(message)
        self._adopt_server_state()
        board._refresh_after(self)
        return True

    def _adopt_server_state(self):
        pass

    def Rotate(self, centre, angle):
        degrees = angle.AsDegrees()
        if degrees == 0:
            return
        if not self._on_server(lambda session, kiid: session.rotate_items([kiid], (centre.x, centre.y), degrees).moved_items[0].item):
            raise NotImplementedError(f"{self._class_name}.Rotate needs an item of a board that is not inside a footprint")

    def Flip(self, centre, direction):
        left_right = direction == C.FLIP_DIRECTION_LEFT_RIGHT
        position = self.GetPosition()
        if not self._on_server(lambda session, kiid: session.flip_items([base.KIID(value=kiid)], left_right).flipped_items[0].item):
            raise NotImplementedError(f"{self._class_name}.Flip needs an item of a board that is not inside a footprint")
        if left_right:
            self.Move(VECTOR2I(2 * (centre.x - position.x), 0))
        else:
            self.Move(VECTOR2I(0, 2 * (centre.y - position.y)))

    def GetMaxError(self):
        board = self.GetBoard()
        if board is not None:
            return board.GetDesignSettings().m_MaxError
        return 5000

    def BoardLayerCount(self):
        board = self.GetBoard()
        return len(board.GetEnabledLayers().Seq()) if board is not None else 64

    def BoardCopperLayerCount(self):
        board = self.GetBoard()
        return board.GetCopperLayerCount() if board is not None else 32

    def BoardLayerSet(self):
        from ._lset import LSET

        board = self.GetBoard()
        return board.GetEnabledLayers() if board is not None else LSET.AllLayersMask()

    def GetFPRelativePosition(self):
        from ._transform import rotate_point

        position = self.GetPosition()
        footprint = self.GetParentFootprint()
        if footprint is None:
            return VECTOR2I(position.x, position.y)
        origin = footprint.GetPosition()
        x, y = rotate_point(position.x - origin.x, position.y - origin.y, 0, 0, -footprint.GetOrientationDegrees())
        return VECTOR2I(x, y)

    def GetParentAsString(self):
        parent = self.GetParent()
        if isinstance(parent, FOOTPRINT):
            return parent.GetReference()
        return parent.m_Uuid.AsString()

    def GetLayerName(self):
        layer = C.F_Cu if isinstance(self, (ZONE, PCB_VIA)) else self.GetLayer()
        if self.GetBoard() is not None:
            return self.GetBoard().GetLayerName(layer)
        return canonical_layer_name(layer)

    def GetLayerSet(self):
        from ._lset import LSET

        return LSET._from([self.GetLayer()])

    def IsOnLayer(self, layer):
        return self.GetLayer() == layer

    def IsOnCopperLayer(self):
        from ._layers import is_copper_layer

        return is_copper_layer(self.GetLayer())

    def IsLocked(self):
        return getattr(self._proto, "locked", base.LockedState.LS_UNLOCKED) == base.LockedState.LS_LOCKED

    def SetLocked(self, locked):
        self._proto.locked = base.LockedState.LS_LOCKED if locked else base.LockedState.LS_UNLOCKED
        self._touch()

    def GetPosition(self):
        return vector(getattr(self._proto, self._position_field))

    def SetPosition(self, position):
        set_vector(getattr(self._proto, self._position_field), position)
        self._touch()

    SetPos = SetPosition

    def GetX(self):
        return self.GetPosition().x

    def GetY(self):
        return self.GetPosition().y

    def SetX(self, value):
        position = self.GetPosition()
        self.SetPosition(VECTOR2I(value, position.y))

    def SetY(self, value):
        position = self.GetPosition()
        self.SetPosition(VECTOR2I(position.x, value))

    def GetCenter(self):
        return self.GetPosition()

    def Move(self, offset):
        if offset.x == 0 and offset.y == 0:
            return
        if self._on_server(lambda session, kiid: session.move_items([kiid], offset.x, offset.y).moved_items[0].item):
            return
        self._move_copy(offset)

    def _move_copy(self, offset):
        self.SetPosition(self.GetPosition() + offset)

    def GetParentFootprint(self):
        return self._parent if isinstance(self._parent, FOOTPRINT) else None

    def _bounding_box_mode(self):
        return editor_commands.BoundingBoxMode.BBM_ITEM_ONLY

    def GetBoundingBox(self):
        with self._present() as present:
            if present:
                box = self._query_board()._bounding_box(self, self._bounding_box_mode())
                if box is not None:
                    return box
        box = self._unpooled_bounding_box()
        if box is not None:
            return box
        return BOX2I(self.GetPosition(), VECTOR2I(0, 0))

    def _unpooled_bounding_box(self):
        return None


    def GetParentGroup(self):
        board = self._board
        if board is None or board._session is None:
            return None
        identity = self.m_Uuid.AsString()
        if not identity:
            return None
        for group in board.Groups():
            if any(item.value == identity for item in group._proto.items):
                return group
        return None


class BOARD_CONNECTED_ITEM(BOARD_CONNECTED_ITEM_EXTRA, BOARD_ITEM, TEARDROP_READS):
    def IsConnected(self):
        return True

    _class_name = "BOARD_CONNECTED_ITEM"

    @classmethod
    def ClassOf(cls, item):
        if cls is BOARD_CONNECTED_ITEM:
            return item is not None and item.Type() in (C.PCB_PAD_T, C.PCB_TRACE_T, C.PCB_ARC_T, C.PCB_VIA_T, C.PCB_ZONE_T, C.PCB_SHAPE_T)
        return item is not None and item.Type() == cls._type

    def _net_message(self):
        return self._proto.net

    def GetNetCode(self):
        message = self._net_message()
        if message.code.value == 0 and message.name and self.GetBoard() is not None:
            net = self.GetBoard().FindNet(message.name)
            return net.GetNetCode() if net is not None else 0
        return message.code.value

    def GetNetname(self):
        return self._net_message().name

    def GetShortNetname(self):
        name = self.GetNetname()
        return name.rsplit("/", 1)[-1]

    def GetNet(self):
        if self.GetBoard() is not None:
            net = self.GetBoard().FindNet(self.GetNetCode())
            if net is not None:
                return net
        return NETINFO_ITEM(self.GetNetname(), self.GetNetCode())

    def SetNetCode(self, code):
        if self.GetBoard() is not None:
            net = self.GetBoard().FindNet(code)
            self._net_message().code.value = code
            self._net_message().name = net.GetNetname() if net is not None else ""
        else:
            self._net_message().code.value = code
        self._touch()

    def SetNet(self, net):
        self._net_message().code.value = net.GetNetCode()
        self._net_message().name = net.GetNetname()
        self._touch()

    def GetNetClassName(self):
        if self.GetBoard() is not None:
            return self.GetBoard()._net_class_name(self.GetNetname())
        return "Default"

    def GetEffectiveNetClass(self):
        if self.GetBoard() is not None:
            return self.GetBoard()._effective_net_class(self.GetNetname())
        from ._netclass import NETCLASS

        return NETCLASS()


class NETINFO_ITEM(BOARD_ITEM):
    _class_name = "NETINFO_ITEM"
    _type = C.PCB_NETINFO_T

    _current = True

    def __init__(self, name="", code=0, board=None):
        if not isinstance(name, str):
            name, code, board = (code if isinstance(code, str) else ""), (board if isinstance(board, int) else 0), name
        super().__init__(None, board)
        self._name = name
        self._code = code

    def IsCurrent(self):
        return self._current

    def SetIsCurrent(self, isCurrent):
        if not isinstance(isCurrent, bool):
            raise TypeError("in method 'NETINFO_ITEM_SetIsCurrent', argument 2 of type 'bool'")
        self._current = isCurrent

    def Clear(self):
        return None

    def GetNetClass(self):
        from ._board_extra import pointer

        return pointer("std::shared_ptr< NETCLASS > const &")

    def GetNetClassSlow(self):
        if self._board is None:
            raise AttributeError("NETINFO_ITEM without a board has no net class")
        return self._board._effective_net_class(self._name)

    def SetNetClass(self, aNetClass):
        from ._netclass import NETCLASS

        if not isinstance(aNetClass, NETCLASS):
            raise TypeError("in method 'NETINFO_ITEM_SetNetClass', argument 2 of type 'std::shared_ptr< NETCLASS > const &'")
        self.__dict__["_class_name_override"] = aNetClass.GetName()
        return None

    def GetNetname(self):
        return self._name

    def GetNetCode(self):
        return self._code

    def GetShortNetname(self):
        return self._name.rsplit("/", 1)[-1]

    def GetDisplayNetname(self):
        return self._name

    def GetNetClassName(self):
        override = self.__dict__.get("_class_name_override")
        if override is not None:
            return override
        return self._board._net_class_name(self._name) if self._board is not None else "Default"

    def SetNetname(self, name):
        self._name = name

    def SetNetCode(self, code):
        self._code = code

    def HasAutoGeneratedNetname(self):
        return self._name.startswith("Net-(") or self._name.startswith("unconnected-(")

    @property
    def m_Uuid(self):
        return KIID._unset()


class PCB_TRACK(TRACK_VIEW, TRACK_GEOMETRY, TRACK_EXTRA, BOARD_CONNECTED_ITEM, SOLDER_MASK_READS):
    _class_name = "PCB_TRACK"
    _type = C.PCB_TRACE_T
    _mask_field = 9
    IsOnLayer = SOLDER_MASK_READS._is_on_layer

    def GetDelay(self):
        return 0.0

    def GetLayerSet(self):
        from ._lset import LSET

        layer = self.GetLayer()
        layers = {layer}
        if self.HasSolderMask():
            if layer == C.F_Cu:
                layers.add(C.F_Mask)
            elif layer == C.B_Cu:
                layers.add(C.B_Mask)
        return LSET._from(layers)

    def GetCenter(self):
        start, end = self.GetStart(), self.GetEnd()
        return VECTOR2I(KiROUND((start.x + end.x) / 2), KiROUND((start.y + end.y) / 2))

    def GetFriendlyName(self):
        return "Track"

    def GetFocusPosition(self):
        return self.GetCenter()

    def __init__(self, message=None, board=None):
        if message is not None and not hasattr(message, "DESCRIPTOR"):
            board, message = message, None
        super().__init__(message, board)

    @classmethod
    def _new_message(cls):
        message = proto.Track()
        message.layer = layer_to_proto(C.F_Cu)
        message.width.value_nm = 200000
        return message

    def GetStart(self):
        return vector(self._proto.start)

    def GetEnd(self):
        return vector(self._proto.end)

    def IsPointOnEnds(self, point, min_dist=0):
        if not isinstance(point, VECTOR2I):
            raise TypeError("in method 'PCB_TRACK_IsPointOnEnds', argument 2 of type 'VECTOR2I const &'")
        result = 0
        if min_dist < 0:
            min_dist = self.GetWidth() // 2
        start, end = self.GetStart(), self.GetEnd()
        if min_dist == 0:
            if start.x == point.x and start.y == point.y:
                result |= C.STARTPOINT
            if end.x == point.x and end.y == point.y:
                result |= C.ENDPOINT
        else:
            if min_dist >= math.hypot(start.x - point.x, start.y - point.y):
                result |= C.STARTPOINT
            if min_dist >= math.hypot(end.x - point.x, end.y - point.y):
                result |= C.ENDPOINT
        return result

    def GetStartX(self):
        return self._proto.start.x_nm

    def GetStartY(self):
        return self._proto.start.y_nm

    def GetEndX(self):
        return self._proto.end.x_nm

    def GetEndY(self):
        return self._proto.end.y_nm

    def SetStart(self, point):
        set_vector(self._proto.start, point)
        self._touch()

    def SetEnd(self, point):
        set_vector(self._proto.end, point)
        self._touch()

    def SetStartX(self, value):
        self._proto.start.x_nm = _swig_int(value, "PCB_TRACK_SetStartX")
        self._touch()

    def SetStartY(self, value):
        self._proto.start.y_nm = _swig_int(value, "PCB_TRACK_SetStartY")
        self._touch()

    def SetEndX(self, value):
        self._proto.end.x_nm = _swig_int(value, "PCB_TRACK_SetEndX")
        self._touch()

    def SetEndY(self, value):
        self._proto.end.y_nm = _swig_int(value, "PCB_TRACK_SetEndY")
        self._touch()

    def GetWidth(self):
        return self._proto.width.value_nm

    def SetWidth(self, width):
        self._proto.width.value_nm = _swig_int(width, "PCB_TRACK_SetWidth")
        self._touch()

    def GetPosition(self):
        return self.GetStart()

    def SetPosition(self, position):
        self.SetStart(position)

    def _move_copy(self, offset):
        move_message(self._proto, offset.x, offset.y)
        self._touch()

    def GetLength(self):
        start, end = self.GetStart(), self.GetEnd()
        return euclidean_norm(float(end.x - start.x), float(end.y - start.y), False)

    def IsNull(self):
        return self.GetStart() == self.GetEnd()



class PCB_ARC(ARC_EXTRA, PCB_TRACK):
    _class_name = "PCB_ARC"
    _type = C.PCB_ARC_T
    _mask_field = 10

    def GetFriendlyName(self):
        return "Track (arc)"

    @classmethod
    def _new_message(cls):
        message = proto.Arc()
        message.layer = layer_to_proto(C.F_Cu)
        message.width.value_nm = 200000
        return message

    def GetMid(self):
        return vector(self._proto.mid)

    def GetEffectiveShape(self, *_arguments):
        from ._shape_arc import SHAPE_ARC
        from ._shape_base import as_shape_view

        (sx, sy), (mx, my), (ex, ey) = self._points()
        return as_shape_view(SHAPE_ARC._from_state([sx, sy, mx, my, ex, ey, self.GetWidth()]))

    def SetMid(self, point):
        set_vector(self._proto.mid, point)
        self._touch()

    def _points(self):
        start, mid, end = self.GetStart(), self.GetMid(), self.GetEnd()
        return (start.x, start.y), (mid.x, mid.y), (end.x, end.y)

    def GetPosition(self):
        return VECTOR2I(*calc_arc_center(*self._points()))

    def GetCenter(self):
        return self.GetPosition()

    def GetRadius(self):
        return arc_radius(*self._points())

    def GetAngle(self):
        return EDA_ANGLE(arc_angle_degrees(*self._points()))

    def GetLength(self):
        return self.GetRadius() * abs(self.GetAngle().AsRadians())

    def GetArcAngleStart(self):
        center = self.GetPosition()
        start = self.GetStart()
        return EDA_ANGLE(normalize_degrees(vector_angle_degrees(start.x - center.x, start.y - center.y)))

    def GetArcAngleEnd(self):
        center = self.GetPosition()
        end = self.GetEnd()
        return EDA_ANGLE(normalize_degrees(vector_angle_degrees(end.x - center.x, end.y - center.y)))


class PCB_VIA(VIA_VIEW, VIA_EXTRA, PADSTACK_READS, PCB_TRACK):
    _class_name = "PCB_VIA"
    _type = C.PCB_VIA_T
    _mask_field = 0
    _teardrop_field = 8

    def __init__(self, message=None, board=None):
        source = message if isinstance(message, PCB_VIA) else None
        if source is not None:
            message = proto.Via()
            message.CopyFrom(source._proto)
        super().__init__(message, board)
        if source is not None:
            self._copy_of(source)
            self._set_end_offset(*source._end_offset())

    def GetStartX(self):
        return self._proto.position.x_nm

    def GetStartY(self):
        return self._proto.position.y_nm

    def GetEndX(self):
        return self._proto.position.x_nm + self._end_offset()[0]

    def GetEndY(self):
        return self._proto.position.y_nm + self._end_offset()[1]

    def _end_offset(self):
        return self.__dict__.get("_end_offset_nm", (0, 0))

    def _set_end_offset(self, x, y):
        self.__dict__["_end_offset_nm"] = (x, y)

    def _flip_end_offset(self, direction):
        x, y = self._end_offset()
        self._set_end_offset(*((-x, y) if direction == C.FLIP_DIRECTION_LEFT_RIGHT else (x, -y)))

    def Clone(self):
        copy = super().Clone()
        copy._set_end_offset(*self._end_offset())
        return copy

    def _move_copy(self, offset):
        self.SetPosition(self.GetPosition() + offset)

    def Move(self, offset):
        end_offset = self._end_offset()
        super().Move(offset)
        self._set_end_offset(*end_offset)

    def Rotate(self, centre, angle):
        end = self.GetEnd()
        super().Rotate(centre, angle)
        if self._end_offset() != (0, 0):
            from ._transform import rotate_point

            x, y = rotate_point(end.x, end.y, centre.x, centre.y, angle.AsDegrees())
            position = self._proto.position
            self._set_end_offset(x - position.x_nm, y - position.y_nm)

    def Flip(self, centre, direction):
        super().Flip(centre, direction)
        self._flip_end_offset(direction)

    def GetFriendlyName(self):
        return "Via"

    def HasHole(self):
        return True

    HasDrilledHole = HasHole

    def GetEffectiveHoleShape(self):
        from ._shape import SHAPE_SEGMENT

        return SHAPE_SEGMENT(self.GetPosition(), self.GetPosition(), self.GetDrill())
    _position_field = "position"

    @classmethod
    def _new_message(cls):
        message = proto.Via()
        message.type = proto.ViaType.VT_THROUGH
        message.pad_stack.type = proto.PadStackType.PST_NORMAL
        entry = message.pad_stack.copper_layers.add()
        entry.layer = layer_to_proto(C.F_Cu)
        entry.shape = proto.PadStackShape.PSS_CIRCLE
        message.pad_stack.drill.start_layer = layer_to_proto(C.F_Cu)
        message.pad_stack.drill.end_layer = layer_to_proto(C.B_Cu)
        return message

    def GetStart(self):
        return vector(self._proto.position)

    GetEnd = GetStart

    def GetEnd(self):
        return VECTOR2I(self.GetEndX(), self.GetEndY())

    def GetPosition(self):
        return vector(self._proto.position)

    def SetPosition(self, position):
        set_vector(self._proto.position, position)
        self.__dict__.pop("_end_offset_nm", None)
        self._touch()

    def SetStart(self, point):
        end = self.GetEnd()
        set_vector(self._proto.position, point)
        self._set_end_offset(end.x - self._proto.position.x_nm, end.y - self._proto.position.y_nm)
        self._touch()

    def SetEnd(self, point):
        self._set_end_offset(int(point.x) - self._proto.position.x_nm, int(point.y) - self._proto.position.y_nm)

    def SetStartX(self, value):
        self.SetStart(VECTOR2I(_swig_int(value, "PCB_TRACK_SetStartX"), self._proto.position.y_nm))

    def SetStartY(self, value):
        self.SetStart(VECTOR2I(self._proto.position.x_nm, _swig_int(value, "PCB_TRACK_SetStartY")))

    def SetEndX(self, value):
        self.SetEnd(VECTOR2I(_swig_int(value, "PCB_TRACK_SetEndX"), self.GetEndY()))

    def SetEndY(self, value):
        self.SetEnd(VECTOR2I(self.GetEndX(), _swig_int(value, "PCB_TRACK_SetEndY")))

    def GetWidth(self, *_layer):
        layers = self._proto.pad_stack.copper_layers
        return layers[0].size.x_nm if len(layers) else 0

    def SetWidth(self, *arguments):
        if len(arguments) > 1:
            _swig_int(arguments[0], "PCB_VIA_SetWidth", 2, "PCB_LAYER_ID")
        diameter = _swig_int(arguments[-1], "PCB_VIA_SetWidth", len(arguments) + 1)
        stack = self._proto.pad_stack
        if not len(stack.copper_layers):
            stack.copper_layers.add()
        for layer in stack.copper_layers:
            layer.size.x_nm = diameter
            layer.size.y_nm = diameter
        self._touch()

    def GetDrill(self):
        return self._proto.pad_stack.drill.diameter.x_nm

    def GetDrillValue(self):
        size = self._proto.pad_stack.drill.diameter.x_nm
        if size > 0:
            return size
        netclass = self.GetEffectiveNetClass()
        return netclass.GetuViaDrill() if self.GetViaType() == C.VIATYPE_MICROVIA else netclass.GetViaDrill()

    def SetDrill(self, drill):
        drill = _swig_int(drill, "PCB_VIA_SetDrill")
        self._proto.pad_stack.drill.diameter.x_nm = drill
        self._proto.pad_stack.drill.diameter.y_nm = drill
        self._touch()

    def IsTented(self, layer):
        front = _swig_int(layer, "BOARD_ITEM_IsTented", 2, "PCB_LAYER_ID") in (C.F_Mask, C.F_Cu)
        mode = self.GetFrontTentingMode() if front else self.GetBackTentingMode()
        if mode:
            return mode == 1
        if self.GetBoard() is not None:
            settings = self.GetBoard().GetDesignSettings()
            return settings.m_TentViasFront if front else settings.m_TentViasBack
        return True

    def GetSecondaryDrillSize(self):
        return self._drill_size(1) if self._drill(1).diameter.x_nm > 0 else None

    def GetTertiaryDrillSize(self):
        return self._drill_size(2) if self._drill(2).diameter.x_nm > 0 else None

    def GetSolderMaskExpansion(self):
        return self._outer(True).solder_mask_settings.solder_mask_margin.value_nm

    def GetIsFree(self):
        return bool(_wire.unknown_varint(self._proto, 10))

    def GetIsNotFree(self):
        return not self.GetIsFree()

    def GetViaType(self):
        return VIA_TYPES.get(self._proto.type, C.VIATYPE_NOT_DEFINED)

    def IsBlindVia(self):
        if self.GetViaType() not in (C.VIATYPE_BLIND, C.VIATYPE_BURIED):
            return False
        return (self.TopLayer() in (C.F_Cu, C.B_Cu)) != (self.BottomLayer() in (C.F_Cu, C.B_Cu))

    def IsBuriedVia(self):
        if self.GetViaType() not in (C.VIATYPE_BLIND, C.VIATYPE_BURIED):
            return False
        return self.TopLayer() not in (C.F_Cu, C.B_Cu) and self.BottomLayer() not in (C.F_Cu, C.B_Cu)

    def HasDrilledHole(self):
        return self.GetViaType() in (C.VIATYPE_THROUGH, C.VIATYPE_BLIND, C.VIATYPE_BURIED)

    def IsMicroVia(self):
        return self.GetViaType() == C.VIATYPE_MICROVIA

    def TopLayer(self):
        return layer_from_proto(self._proto.pad_stack.drill.start_layer)

    def BottomLayer(self):
        return layer_from_proto(self._proto.pad_stack.drill.end_layer)

    def GetLayer(self):
        return self.TopLayer()

    def GetLength(self):
        return 0.0

    def IsNull(self):
        return True



class TRACK_STATIC_VIEW(PCB_TRACK):
    def __init__(self, target):
        object.__setattr__(self, "_target", target)

    def __getattribute__(self, name):
        target = object.__getattribute__(self, "_target")
        if name == "_target":
            return target
        if name == "__class__":
            return object.__getattribute__(self, name)
        if not name.startswith("_") and not hasattr(PCB_TRACK, name) and name not in vars(target):
            raise AttributeError(f"'PCB_TRACK' object has no attribute '{name}'")
        return getattr(target, name)

    def __setattr__(self, name, value):
        setattr(object.__getattribute__(self, "_target"), name, value)

    def __delattr__(self, name):
        delattr(object.__getattribute__(self, "_target"), name)


TRACK_STATIC_VIEW.__name__ = TRACK_STATIC_VIEW.__qualname__ = "PCB_TRACK"


def static_track(item):
    return item if type(item) is PCB_TRACK or not isinstance(item, PCB_TRACK) else TRACK_STATIC_VIEW(item)


class PAD(PAD_VIEW, PAD_GEOMETRY, PAD_EXTRA, PAD_READS, PADSTACK_READS, BOARD_CONNECTED_ITEM):
    _teardrop_field = 14

    _class_name = "PAD"
    _type = C.PCB_PAD_T
    _position_field = "position"

    def __init__(self, message=None, board=None):
        source = message if isinstance(message, PAD) else None
        self._owner = None
        if source is not None:
            message = proto.Pad()
            message.CopyFrom(source._proto)
        elif message is not None and not hasattr(message, "DESCRIPTOR"):
            self._owner, message = message, None
        super().__init__(message, board)
        if source is not None:
            self._copy_of(source)
            self._detached = True

    @classmethod
    def _new_message(cls):
        from ._padstack import PAD_SHAPE_TO_PROTO

        message = proto.Pad()
        stack = message.pad_stack
        stack.type = proto.PadStackType.PST_NORMAL
        for layer in cls.PTHMask().Seq():
            stack.layers.append(layer_to_proto(layer))
        entry = stack.copper_layers.add()
        entry.layer = layer_to_proto(C.F_Cu)
        entry.shape = PAD_SHAPE_TO_PROTO[C.PAD_SHAPE_CIRCLE]
        entry.custom_anchor_shape = PAD_SHAPE_TO_PROTO[C.PAD_SHAPE_CIRCLE]
        entry.size.x_nm = entry.size.y_nm = 1524000
        entry.corner_rounding_ratio = 0.25
        stack.drill.shape = proto.DrillShape.DS_CIRCLE
        stack.drill.diameter.x_nm = stack.drill.diameter.y_nm = 762000
        return message

    def _first_layer(self):
        layers = self._proto.pad_stack.copper_layers
        return layers[0] if len(layers) else None

    def _entry(self, layer=None):
        layers = self._proto.pad_stack.copper_layers
        if not len(layers):
            return None
        if layer is None or self._proto.pad_stack.type != proto.PadStackType.PST_FRONT_INNER_BACK:
            return layers[0]
        wanted = C.B_Cu if layer == C.B_Cu else (C.F_Cu if layer == C.F_Cu else None)
        for entry in layers:
            from_proto = layer_from_proto(entry.layer)
            if (wanted is not None and from_proto == wanted) or (wanted is None and from_proto not in (C.F_Cu, C.B_Cu)):
                return entry
        return layers[0]

    def GetRoundRectCornerRadius(self, layer=None):
        entry = self._entry(layer)
        if entry is None:
            return 0 if layer is not None else 0.0
        radius = KiROUND(min(entry.size.x_nm, entry.size.y_nm) * entry.corner_rounding_ratio)
        return radius if layer is not None else float(radius)

    def GetChamferRectRatio(self, layer=None):
        entry = self._entry(layer)
        return entry.chamfer_ratio if entry is not None else 0.0

    def GetChamferPositions(self, layer=None):
        entry = self._entry(layer)
        if entry is None:
            return 0
        corners = entry.chamfered_corners
        return (1 if corners.top_left else 0) | (2 if corners.top_right else 0) | (4 if corners.bottom_left else 0) | (8 if corners.bottom_right else 0)

    def GetDelta(self, layer=None):
        entry = self._entry(layer)
        return vector(entry.trapezoid_delta) if entry is not None else VECTOR2I(0, 0)

    def GetDrillShape(self):
        return {proto.DrillShape.DS_CIRCLE: C.PAD_DRILL_SHAPE_CIRCLE, proto.DrillShape.DS_OBLONG: C.PAD_DRILL_SHAPE_OBLONG}.get(self._proto.pad_stack.drill.shape, C.PAD_DRILL_SHAPE_UNDEFINED)

    def MergePrimitivesAsPolygon(self, *arguments):
        target = next(argument for argument in arguments if hasattr(argument, "_outlines"))
        numbers = [argument for argument in arguments if not hasattr(argument, "_outlines")]
        layer = numbers[0] if numbers else C.F_Cu
        error_location = numbers[1] if len(numbers) > 1 else C.ERROR_INSIDE
        layer = _swig_int(layer, "PAD_MergePrimitivesAsPolygon", 2, "PCB_LAYER_ID")
        error_location = _swig_int(error_location, "PAD_MergePrimitivesAsPolygon", 4, "ERROR_LOC")
        answer = ask(self, "pad.custom_polygon", layer=layer, error_loc=error_location)
        target._outlines[:] = poly_set_from(answer)._outlines

    def GetNumber(self):
        return self._proto.number

    GetName = GetNumber

    def GetPadName(self):
        return self._proto.number

    def SetNumber(self, number):
        self._proto.number = number
        self._touch()

    SetName = SetNumber

    def SetPadName(self, number):
        self.SetNumber(number)

    def GetSize(self, *layer):
        entry = self._entry(layer[0] if layer else None)
        return vector(entry.size) if entry is not None else VECTOR2I(0, 0)

    def GetSizeX(self):
        return self.GetSize().x

    def GetSizeY(self):
        return self.GetSize().y

    def SetSize(self, *arguments):
        size = arguments[-1]
        stack = self._proto.pad_stack
        if not len(stack.copper_layers):
            stack.copper_layers.add().layer = layer_to_proto(C.F_Cu)
        for layer in stack.copper_layers:
            set_vector(layer.size, size)
        self._touch()

    def GetShape(self, *layer):
        entry = self._entry(layer[0] if layer else None)
        return PAD_SHAPES.get(entry.shape, C.PAD_SHAPE_CIRCLE) if entry is not None else C.PAD_SHAPE_CIRCLE

    def SetShape(self, *arguments):
        shape = arguments[-1]
        stack = self._proto.pad_stack
        if not len(stack.copper_layers):
            stack.copper_layers.add().layer = layer_to_proto(C.F_Cu)
        for layer in stack.copper_layers:
            layer.shape = PAD_SHAPES_TO_PROTO[shape]
        self._touch()

    def GetOffset(self, *layer):
        entry = self._entry(layer[0] if layer else None)
        return vector(entry.offset) if entry is not None else VECTOR2I(0, 0)

    def GetDrillSize(self):
        drill = self._proto.pad_stack.drill
        return VECTOR2I(drill.diameter.x_nm, drill.diameter.y_nm)

    def GetDrillSizeX(self):
        return self._proto.pad_stack.drill.diameter.x_nm

    def GetDrillSizeY(self):
        return self._proto.pad_stack.drill.diameter.y_nm

    def SetDrillSize(self, size):
        set_vector(self._proto.pad_stack.drill.diameter, size)
        self._touch()

    def GetLocalClearance(self, *_source):
        return self._proto.copper_clearance_override.value_nm if self._proto.HasField("copper_clearance_override") else None

    def SetLocalClearance(self, value):
        value = _swig_optional_int(value, "PAD_SetLocalClearance")
        if value is None:
            self._proto.ClearField("copper_clearance_override")
        else:
            self._proto.copper_clearance_override.value_nm = value
        self._touch()

    def GetLocalSolderMaskMargin(self):
        settings = self._proto.pad_stack.front_outer_layers.solder_mask_settings
        return settings.solder_mask_margin.value_nm if settings.HasField("solder_mask_margin") else None

    def SetLocalSolderMaskMargin(self, value):
        value = _swig_optional_int(value, "PAD_SetLocalSolderMaskMargin")
        for layers in (self._proto.pad_stack.front_outer_layers, self._proto.pad_stack.back_outer_layers):
            settings = layers.solder_mask_settings
            if value is None:
                settings.ClearField("solder_mask_margin")
            else:
                settings.solder_mask_margin.value_nm = value
        self._touch()

    def GetLocalSolderPasteMargin(self):
        settings = self._proto.pad_stack.front_outer_layers.solder_paste_settings
        return settings.solder_paste_margin.value_nm if settings.HasField("solder_paste_margin") else None

    def SetLocalSolderPasteMargin(self, value):
        value = _swig_optional_int(value, "PAD_SetLocalSolderPasteMargin")
        for layers in (self._proto.pad_stack.front_outer_layers, self._proto.pad_stack.back_outer_layers):
            settings = layers.solder_paste_settings
            if value is None:
                settings.ClearField("solder_paste_margin")
            else:
                settings.solder_paste_margin.value_nm = value
        self._touch()

    def GetLocalSolderPasteMarginRatio(self):
        settings = self._proto.pad_stack.front_outer_layers.solder_paste_settings
        return settings.solder_paste_margin_ratio.value if settings.HasField("solder_paste_margin_ratio") else None

    def SetLocalSolderPasteMarginRatio(self, value):
        for layers in (self._proto.pad_stack.front_outer_layers, self._proto.pad_stack.back_outer_layers):
            settings = layers.solder_paste_settings
            if value is None:
                settings.ClearField("solder_paste_margin_ratio")
            else:
                settings.solder_paste_margin_ratio.value = float(value)
        self._touch()

    def GetLocalZoneConnection(self):
        return ZONE_CONNECTIONS.get(self._proto.pad_stack.zone_settings.zone_connection, C.ZONE_CONNECTION_INHERITED)

    def SetLocalZoneConnection(self, value):
        self._proto.pad_stack.zone_settings.zone_connection = ZONE_CONNECTIONS_TO_PROTO[_swig_int(value, "PAD_SetLocalZoneConnection", 2, "ZONE_CONNECTION")]
        self._touch()

    def GetZoneConnectionOverrides(self, *_source):
        return self.GetLocalZoneConnection()

    def GetLocalThermalGapOverride(self, *_source):
        spokes = self._proto.pad_stack.zone_settings.thermal_spokes
        return spokes.gap.value_nm if spokes.HasField("gap") else None

    def SetLocalThermalGapOverride(self, value):
        spokes = self._proto.pad_stack.zone_settings.thermal_spokes
        if value is None:
            spokes.ClearField("gap")
        else:
            spokes.gap.value_nm = _swig_int(value, "PAD_SetLocalThermalGapOverride", 2, "std::optional< int > const &")
        self._touch()

    def GetLocalThermalSpokeWidthOverride(self):
        spokes = self._proto.pad_stack.zone_settings.thermal_spokes
        return spokes.width.value_nm if spokes.HasField("width") else None

    def SetLocalThermalSpokeWidthOverride(self, value):
        value = _swig_optional_int(value, "PAD_SetLocalThermalSpokeWidthOverride")
        spokes = self._proto.pad_stack.zone_settings.thermal_spokes
        if value is None:
            spokes.ClearField("width")
        else:
            spokes.width.value_nm = value
        self._touch()

    def GetPinFunction(self):
        return self._proto.symbol_pin.name

    def SetPinFunction(self, name):
        self._proto.symbol_pin.name = str(name)
        self._touch()

    def GetPinType(self):
        pin = self._proto.symbol_pin
        kind = PIN_TYPES.get(pin.type, "")
        return kind + "+no_connect" if kind and pin.no_connect else kind

    def SetPinType(self, kind):
        name, _, extra = str(kind).partition("+")
        self._proto.symbol_pin.type = PIN_TYPES_TO_PROTO.get(name, 0)
        self._proto.symbol_pin.no_connect = extra == "no_connect"
        self._touch()

    def GetUnconnectedLayerMode(self):
        return UNCONNECTED_MODES.get(self._proto.pad_stack.unconnected_layer_removal, C.UNCONNECTED_LAYER_MODE_KEEP_ALL)

    def SetUnconnectedLayerMode(self, mode):
        self._proto.pad_stack.unconnected_layer_removal = UNCONNECTED_MODES_TO_PROTO[_swig_int(mode, "PAD_SetUnconnectedLayerMode", 2, "UNCONNECTED_LAYER_MODE")]
        self._touch()

    def GetRemoveUnconnected(self):
        return self.GetUnconnectedLayerMode() in (C.UNCONNECTED_LAYER_MODE_REMOVE_ALL, C.UNCONNECTED_LAYER_MODE_REMOVE_EXCEPT_START_AND_END)

    def GetKeepTopBottom(self):
        return self.GetUnconnectedLayerMode() in (C.UNCONNECTED_LAYER_MODE_REMOVE_EXCEPT_START_AND_END, C.UNCONNECTED_LAYER_MODE_START_END_ONLY)

    def GetAttribute(self):
        return PAD_ATTRIBUTES.get(self._proto.type, C.PAD_ATTRIB_SMD)

    def SetAttribute(self, attribute):
        self._proto.type = PAD_ATTRIBUTES_TO_PROTO[attribute]
        self._touch()

    def GetProperty(self):
        return PAD_PROPERTIES.get(_wire.unknown_varint(self._proto, FAB_PROPERTY_FIELD), C.PAD_PROP_NONE)

    def SetProperty(self, value):
        _wire.append_varint(self._proto, FAB_PROPERTY_FIELD, PAD_PROPERTIES_TO_PROTO[_swig_int(value, "PAD_SetProperty", 2, "PAD_PROP")])
        self._touch()

    def GetOrientation(self):
        return EDA_ANGLE(self._proto.pad_stack.angle.value_degrees)

    def GetOrientationDegrees(self):
        return self._proto.pad_stack.angle.value_degrees

    def SetOrientation(self, angle):
        value = EDA_ANGLE(angle.AsDegrees())
        value.Normalize()
        self._proto.pad_stack.angle.value_degrees = value.AsDegrees()
        self._touch()

    def SetOrientationDegrees(self, degrees):
        value = EDA_ANGLE(float(degrees))
        value.Normalize()
        self._proto.pad_stack.angle.value_degrees = value.AsDegrees()
        self._touch()

    def GetRoundRectRadiusRatio(self, *layer):
        entry = self._entry(layer[0] if layer else None)
        return entry.corner_rounding_ratio if entry is not None else 0.0

    def GetPadToDieLength(self):
        return self._proto.pad_to_die_length.value_nm

    def GetLayerSet(self):
        from ._lset import LSET

        return LSET._from([layer_from_proto(layer) for layer in self._proto.pad_stack.layers])

    def GetLayer(self):
        return C.F_Cu

    def IsOnLayer(self, layer):
        return self.GetLayerSet().Contains(layer)



class ZONE(ZONE_VIEW, ZONE_GEOMETRY, ZONE_EXTRA, BOARD_CONNECTED_ITEM):
    _class_name = "ZONE"
    _type = C.PCB_ZONE_T

    def __init__(self, message=None, board=None):
        source = message if isinstance(message, ZONE) else None
        if source is not None:
            source._sync_outline()
            message = proto.Zone()
            message.CopyFrom(source._proto)
        elif message is not None and not hasattr(message, "DESCRIPTOR"):
            board, message = message, None
        super().__init__(message, board)
        if source is not None:
            self._copy_of(source)
            self._members = dict(source.__dict__.get("_members", {}))

    def _move_copy(self, offset):
        self._sync_outline()
        move_message(self._proto, offset.x, offset.y)
        self._load_outline()
        self._touch()

    @classmethod
    def _new_message(cls):
        message = proto.Zone()
        message.type = proto.ZoneType.ZT_COPPER
        message.layers.append(layer_to_proto(C.F_Cu))
        copper = message.copper_settings
        copper.CopyFrom(DEFAULT_COPPER_SETTINGS)
        copper.clearance.value_nm = 508000
        copper.min_thickness.value_nm = 250000
        copper.island_mode = proto.IslandRemovalMode.IRM_ALWAYS
        message.border.style = proto.ZoneBorderStyle.ZBS_DIAGONAL_EDGE
        message.border.pitch.value_nm = 500000
        return message

    def SetLayer(self, layer):
        from ._lset import LSET

        self.SetLayerSet(LSET._from([layer]))

    def _net_message(self):
        return self._proto.copper_settings.net

    def _start_area(self, aLayer, aPosition, aHatch):
        from ._layers import layer_to_proto

        del self._proto.layers[:]
        self._proto.layers.append(layer_to_proto(aLayer))
        point = self._proto.outline.polygons.add().outline.nodes.add().point
        point.x_nm, point.y_nm = aPosition.x, aPosition.y
        self._proto.border.style = int(aHatch) + 1
        self._touch()

    def GetZoneName(self):
        return self._proto.name

    def GetCenter(self):
        return self.GetBoundingBox().GetCenter()

    def IsOnCopperLayer(self):
        from ._layers import is_copper_layer

        return any(is_copper_layer(layer_from_proto(layer)) for layer in self._proto.layers)

    def IsConnected(self):
        return not self.GetIsRuleArea()

    def GetFriendlyName(self):
        if self._proto.type == proto.ZoneType.ZT_RULE_AREA:
            return "Rule Area"
        if self._proto.type == proto.ZoneType.ZT_TEARDROP:
            return "Teardrop Area"
        if self._proto.type == proto.ZoneType.ZT_COPPER:
            return "Copper Zone"
        return "Non-copper Zone"

    def SetZoneName(self, name):
        self._proto.name = name
        self._touch()

    def GetAssignedPriority(self):
        return self._proto.priority

    def SetAssignedPriority(self, priority):
        self._proto.priority = _swig_int(priority, "ZONE_SetAssignedPriority", 2, "unsigned int")
        self._touch()

    def GetLayer(self):
        layers = self._proto.layers
        return layer_from_proto(layers[0]) if len(layers) == 1 else C.UNDEFINED_LAYER

    def GetFirstLayer(self):
        layers = self.GetLayerSet()
        if not layers._layers:
            return C.UNDEFINED_LAYER
        ordered = layers.UIOrder()
        return ordered[0] if len(ordered) else layers.Seq()[0]

    def IsOnLayer(self, layer):
        return self.GetLayerSet().Contains(layer)

    def IsFilled(self):
        return self._proto.filled

    def GetIsRuleArea(self):
        return self._proto.type == proto.ZoneType.ZT_RULE_AREA

    def GetNumCorners(self):
        return sum(chain.PointCount() for main, holes in self._load_outline()._outlines for chain in [main, *holes])

    def GetPosition(self):
        outline = self._proto.outline.polygons
        if not len(outline) or not len(outline[0].outline.nodes):
            return VECTOR2I(0, 0)
        node = outline[0].outline.nodes[0]
        return vector(node.point)

    def GetLayerSet(self):
        from ._lset import LSET

        return LSET._from(layer_from_proto(layer) for layer in self._proto.layers)

    def GetMinThickness(self):
        if self._proto.WhichOneof("settings") == "rule_area_settings":
            return self._file_values().get("min_thickness", 0)
        return self._proto.copper_settings.min_thickness.value_nm

    def _file_values(self):
        session = getattr(self._board, "_session", None)
        if session is None or not session.filename:
            return {}
        values = self._board._cache.setdefault("zone_file_values", _read_zone_file_values(session.filename))
        return values.get(self.m_Uuid.AsString(), {})

    def GetLocalClearance(self, _source=""):
        return self._proto.copper_settings.clearance.value_nm

    def _copper(self):
        if self._proto.WhichOneof("settings") == "copper_settings":
            return self._proto.copper_settings
        return DEFAULT_COPPER_SETTINGS

    def _hatch(self):
        return self._copper().hatch_settings

    def _keepout(self, name, default):
        if self._proto.WhichOneof("settings") == "rule_area_settings":
            return getattr(self._proto.rule_area_settings, name)
        return default

    def _rule_area(self):
        return self._proto.rule_area_settings

    def GetBorderHatchPitch(self):
        return self._proto.border.pitch.value_nm

    def GetDefaultHatchPitch(self):
        return 500000

    def GetHatchStyle(self):
        return max(0, self._proto.border.style - 1)

    def GetFillMode(self):
        return 1 if self._copper().fill_mode == proto.ZoneFillMode.ZFM_HATCHED else 0

    def GetHatchThickness(self):
        return self._hatch().thickness.value_nm

    def GetHatchGap(self):
        return self._hatch().gap.value_nm

    def GetHatchOrientation(self):
        return EDA_ANGLE(self._hatch().orientation.value_degrees)

    def GetHatchSmoothingValue(self):
        return self._hatch().hatch_smoothing_ratio

    def GetHatchSmoothingLevel(self):
        return self._file_values().get("hatch_smoothing_level", 0)

    def GetHatchHoleMinArea(self):
        return self._hatch().hatch_hole_min_area_ratio

    def GetHatchBorderAlgorithm(self):
        return 1 if self._hatch().border_mode == proto.ZoneHatchFillBorderMode.ZHFBM_USE_HATCH_THICKNESS else 0

    def GetIslandRemovalMode(self):
        return max(0, self._copper().island_mode - 1)

    def GetMinIslandArea(self):
        return self._copper().min_island_area

    def GetPadConnection(self):
        return ZONE_CONNECTIONS.get(self._copper().connection.zone_connection, C.ZONE_CONNECTION_INHERITED)

    def GetThermalReliefGap(self):
        return self._copper().connection.thermal_spokes.gap.value_nm

    def GetThermalReliefSpokeWidth(self):
        return self._copper().connection.thermal_spokes.width.value_nm

    def GetCornerSmoothingType(self):
        return max(0, _wire.unknown_varint(self._copper(), 11) - 1)

    def GetCornerRadius(self):
        return _wire.unknown_message(self._copper(), 12, base.Distance).value_nm

    def GetDoNotAllowZoneFills(self):
        return self._keepout("keepout_copper", False)

    def GetDoNotAllowVias(self):
        return self._keepout("keepout_vias", True)

    def GetDoNotAllowTracks(self):
        return self._keepout("keepout_tracks", True)

    def GetDoNotAllowPads(self):
        return self._keepout("keepout_pads", True)

    def GetDoNotAllowFootprints(self):
        return self._keepout("keepout_footprints", False)

    def HasKeepoutParametersSet(self):
        return self.GetDoNotAllowZoneFills() or self.GetDoNotAllowVias() or self.GetDoNotAllowTracks() or self.GetDoNotAllowPads() or self.GetDoNotAllowFootprints()

    def GetPlacementAreaEnabled(self):
        return self._rule_area().placement_enabled

    def GetPlacementAreaSource(self):
        return self._rule_area().placement_source

    def GetPlacementAreaSourceType(self):
        return max(0, self._rule_area().placement_source_type - 1)

    def IsTeardropArea(self):
        return self._proto.type == proto.ZoneType.ZT_TEARDROP

    def IsConflicting(self):
        return False

    def GetLocalFlags(self):
        return 0

    def GetOutlineArea(self):
        return 0.0

    def GetFilledArea(self):
        total = 0.0
        for fill in sorted(self._proto.filled_polygons, key=lambda fill: layer_from_proto(fill.layer)):
            area = 0.0
            for polygon in fill.shapes.polygons:
                area += _chain_area(polygon.outline)
                for hole in polygon.holes:
                    area -= _chain_area(hole)
            total += area
        return total

    def GetFilledPolysList(self, layer):
        from ._shape import SHAPE_POLY_SET

        if not isinstance(layer, int):
            raise TypeError("in method 'ZONE_GetFilledPolysList', argument 2 of type 'PCB_LAYER_ID'")
        for fill in self._proto.filled_polygons:
            if layer_from_proto(fill.layer) == layer:
                return SHAPE_POLY_SET._from_message(fill.shapes.polygons)
        return SHAPE_POLY_SET()

    def HasFilledPolysForLayer(self, layer):
        if not isinstance(layer, int):
            raise TypeError("in method 'ZONE_HasFilledPolysForLayer', argument 2 of type 'PCB_LAYER_ID'")
        return any(layer_from_proto(fill.layer) == layer for fill in self._proto.filled_polygons)

    def GetCornerPosition(self, index):
        nodes = [node for polygon in self._proto.outline.polygons for node in polygon.outline.nodes]
        return vector(nodes[index].point)



install_overlays(ZONE)
install_synced_readers(ZONE)
hide_members(PAD, ("GetBackCoveringMode", "GetBackPluggingMode", "GetBackTentingMode", "GetCappingMode", "GetFillingMode", "GetFrontCoveringMode", "GetFrontPluggingMode", "GetFrontTentingMode", "GetFrontWidth", "GetKeepStartEnd"))
hide_members(PCB_VIA, tuple(f"{verb}{rank}DrillSize{axis}" for verb in ("Get", "Set") for rank in ("Primary", "Secondary", "Tertiary") for axis in ("X", "Y")))


def wrap(message, board):
    if isinstance(message, proto.Track):
        return PCB_TRACK(message, board)
    if isinstance(message, proto.Arc):
        return PCB_ARC(message, board)
    if isinstance(message, proto.Via):
        return PCB_VIA(message, board)
    if isinstance(message, proto.Pad):
        return PAD(message, board)
    if isinstance(message, proto.FootprintInstance):
        return FOOTPRINT(message, board)
    if isinstance(message, proto.BoardGraphicShape):
        return PCB_SHAPE(message, board)
    if isinstance(message, proto.BoardText):
        return PCB_TEXT(message, board)
    if isinstance(message, proto.BoardTextBox):
        return PCB_TEXTBOX(message, board)
    if isinstance(message, proto.Zone):
        return ZONE(message, board)
    if isinstance(message, proto.Group):
        return PCB_GROUP(message, board)
    if isinstance(message, proto.Dimension):
        kind = message.WhichOneof("dimension_style") or ""
        classes = {
            "aligned": PCB_DIM_ALIGNED,
            "orthogonal": PCB_DIM_ORTHOGONAL,
            "radial": PCB_DIM_RADIAL,
            "leader": PCB_DIM_LEADER,
            "center": PCB_DIM_CENTER,
        }
        return classes.get(kind, PCB_DIM_ALIGNED)(message, board)
    if isinstance(message, proto.Barcode):
        return PCB_BARCODE(message, board)
    if isinstance(message, proto.ReferenceImage):
        return PCB_REFERENCE_IMAGE(message, board)
    from ._table_proto import Table

    if isinstance(message, Table):
        from ._table import PCB_TABLE

        return PCB_TABLE(message, board)
    return None


from ._items_text import *  # noqa: E402,F401,F403
from ._items_footprint import *  # noqa: E402,F401,F403
from ._swig import _swig_int, _swig_optional_int
