import gc
import os
import re
import shutil
import tempfile
import time
import uuid
import weakref

from kipy.errors import ApiError
from kipy.proto.board import board_commands_pb2 as board_commands
from kipy.proto.common.commands import editor_commands_pb2 as editor_commands
from kipy.proto.common.types import KiCadObjectType as KOT

from . import _constants as C
from . import _files
from . import _items as items
from . import _layer_ids as layer_ids
from . import _session as _session_module
from ._board_more import BOARD_MORE
from ._board_extra import BOARD_EXTRA, legacy_project_overrides
from ._board_reads import BOARD_LAYER_WRITES, BOARD_READS
from ._connectivity import CONNECTIVITY_DATA
from ._containers import BOARD_ITEM_CONTAINER, PCB_TARGET
from ._design import BOARD_DESIGN_SETTINGS, DIFF_PAIR_DIMENSION, VIA_DIMENSION
from ._geometry import BOX2I, VECTOR2I
from ._layers import canonical_layer_name, layer_from_proto, layer_id_from_canonical_name
from ._lset import LSET
from ._netclass import NET_SETTINGS, NETCLASS
from ._maps import NETCODES_MAP, NETNAMES_MAP
from ._plot import PCB_PLOT_PARAMS
from ._session import Session
from ._shape_engine import _EMPTY_BOARD
from ._table import give_copied_tables_ids_of_their_own

__all__ = [
    "BOARD",
    "BOARD_DESIGN_SETTINGS",
    "DIFF_PAIR_DIMENSION",
    "VIA_DIMENSION",
    "TITLE_BLOCK",
    "NETNAMES_MAP",
    "NETINFO_LIST",
    "LoadBoard",
    "SaveBoard",
    "KelvinCheckedSave",
    "GetBoard",
    "NewBoard",
    "CreateEmptyBoard",
    "Refresh",
    "Version",
    "GetBuildVersion",
    "FullVersion",
    "GetMajorMinorVersion",
    "GetBaseVersion",
    "GetSemanticVersion",
    "GetMajorMinorPatchVersion",
    "GetMajorMinorPatchTuple",
    "IsNightlyVersion",
    "GetBuildDate",
    "GetCommitHash",
]

_current = {"board": None}

BOX_CHUNK_FIRST = 16
BOX_CHUNK_LAST = 4096
FOOTPRINT_KINDS = [KOT.KOT_PCB_FOOTPRINT]
TRACK_KINDS = [KOT.KOT_PCB_TRACE, KOT.KOT_PCB_ARC, KOT.KOT_PCB_VIA]
DRAWING_KINDS = [
    KOT.KOT_PCB_SHAPE,
    KOT.KOT_PCB_TEXT,
    KOT.KOT_PCB_TEXTBOX,
    KOT.KOT_PCB_DIMENSION,
    KOT.KOT_PCB_BARCODE,
    KOT.KOT_PCB_REFERENCE_IMAGE,
    KOT.KOT_PCB_TABLE,
]


_TITLE_IDX, _DATE_IDX, _REVISION_IDX, _COMPANY_IDX, _COMMENT1_IDX = 0, 1, 2, 3, 4


def _wx_text(value, method, position):
    if isinstance(value, bytes):
        return value.decode("utf-8")
    return str(value)


def _wire(item):
    return item._wire() if isinstance(item, PCB_TARGET) else item._proto


class TITLE_BLOCK:
    thisown = True

    def __init__(self, info=None, board=None):
        self._texts = []
        self._board = board
        if info is not None:
            for index, value in ((_TITLE_IDX, info.title), (_DATE_IDX, info.date), (_REVISION_IDX, info.revision), (_COMPANY_IDX, info.company)):
                if value:
                    self._set_text(index, value)
            for number in range(1, 10):
                value = getattr(info, f"comment{number}")
                if value:
                    self._set_text(_COMMENT1_IDX + number - 1, value)

    def _set_text(self, index, text):
        if index < -4:
            raise IndexError("a title block index below -4 is undefined behaviour in KiCad")
        if index < 0:
            index += 4
        while len(self._texts) <= index:
            self._texts.append("")
        self._texts[index] = text

    def _get_text(self, index):
        if index < -4:
            raise IndexError("a title block index below -4 is undefined behaviour in KiCad")
        if index < 0:
            index += 4
        return self._texts[index] if len(self._texts) > index else ""

    def GetTitle(self):
        return self._get_text(_TITLE_IDX)

    def GetDate(self):
        return self._get_text(_DATE_IDX)

    def GetRevision(self):
        return self._get_text(_REVISION_IDX)

    def GetCompany(self):
        return self._get_text(_COMPANY_IDX)

    def GetComment(self, aIdx):
        if isinstance(aIdx, bool) or not isinstance(aIdx, int):
            raise TypeError("in method 'TITLE_BLOCK_GetComment', argument 2 of type 'int'")
        return self._get_text(aIdx + _COMMENT1_IDX)

    def SetTitle(self, aTitle):
        self._set_text(_TITLE_IDX, _wx_text(aTitle, "SetTitle", 2))
        self._push()

    def SetDate(self, aDate):
        self._set_text(_DATE_IDX, _wx_text(aDate, "SetDate", 2))
        self._push()

    def SetRevision(self, aRevision):
        self._set_text(_REVISION_IDX, _wx_text(aRevision, "SetRevision", 2))
        self._push()

    def SetCompany(self, aCompany):
        self._set_text(_COMPANY_IDX, _wx_text(aCompany, "SetCompany", 2))
        self._push()

    def SetComment(self, aIdx, aComment):
        if isinstance(aIdx, bool) or not isinstance(aIdx, int):
            raise TypeError("in method 'TITLE_BLOCK_SetComment', argument 2 of type 'int'")
        self._set_text(aIdx + _COMMENT1_IDX, _wx_text(aComment, "SetComment", 3))
        self._push()

    def Clear(self):
        self._texts = []
        self._push()

    @staticmethod
    def GetCurrentDate():
        return time.strftime("%Y-%m-%d")

    @staticmethod
    def GetCurrentTimeHHMMSS():
        return time.strftime("%Hh%Mm%Ss")

    @staticmethod
    def GetCurrentTimeLocale():
        return time.strftime("%X")

    @staticmethod
    def GetContextualTextVars(aVars):
        raise TypeError("in method 'TITLE_BLOCK_GetContextualTextVars', argument 1 of type 'wxArrayString *'")

    def TextVarResolver(self, aToken, aProject, aFlags=0):
        from ._structs import SwigPyObject
        from ._textvars import title_block_resolve

        token = _wx_text(aToken, "TextVarResolver", 2)
        if aProject is not None and not (isinstance(aProject, SwigPyObject) and aProject.__type_name__ == "PROJECT *"):
            raise TypeError("in method 'TITLE_BLOCK_TextVarResolver', argument 3 of type 'PROJECT const *'")
        if isinstance(aFlags, bool) or not isinstance(aFlags, int):
            raise TypeError("in method 'TITLE_BLOCK_TextVarResolver', argument 4 of type 'int'")
        return title_block_resolve(self, token, aProject) is not None

    def Format(self, aFormatter):
        if all(text == "" for text in self._texts):
            return
        from ._formatter import OUTPUTFORMATTER

        if not isinstance(aFormatter, OUTPUTFORMATTER):
            raise TypeError("in method 'TITLE_BLOCK_Format', argument 2 of type 'OUTPUTFORMATTER *'")

        def emit(text):
            aFormatter.Print(text.replace("%", "%%"))

        emit("(title_block")
        for name, text in (("title", self.GetTitle()), ("date", self.GetDate()), ("rev", self.GetRevision()), ("company", self.GetCompany())):
            if text:
                emit(f"({name} {aFormatter.Quotew(text)})")
        for index in range(9):
            if self.GetComment(index):
                emit(f"(comment {index + 1} {aFormatter.Quotew(self.GetComment(index))})")
        emit(")")

    def _push(self):
        if self._board is not None:
            self._board._title_block_changed(self)


LAYER_TYPES = {"signal": C.LT_SIGNAL, "power": C.LT_POWER, "mixed": C.LT_MIXED, "jumper": C.LT_JUMPER, "auxiliary": C.LT_AUX, "front": C.LT_FRONT, "back": C.LT_BACK}


class BOARD(BOARD_MORE, BOARD_EXTRA, BOARD_READS, BOARD_LAYER_WRITES, BOARD_ITEM_CONTAINER):
    _class_name = "BOARD"
    _type = C.PCB_T

    def __init__(self, session=None):
        super().__init__(None, None)
        self._board = self
        self._session = session
        self._cache = {}
        self._added = []
        self._removed = []
        self._changed = {}
        self._title_block = None
        self._net_classes = None
        self._detached_footprints = []
        self._detached_tracks = []
        self._detached_drawings = []
        self._detached_zones = []

    @property
    def m_Uuid(self):
        if getattr(self, "_uuid", None) is None:
            self._uuid = str(uuid.uuid4())
        return items.KIID(self._uuid)

    def _mark_changed(self, item):
        if any(item is added for added in self._added):
            return
        if item.m_Uuid.AsString() and id(item) not in self._changed:
            self._changed[id(item)] = item

    def _title_block_changed(self, title_block):
        self._title_block = title_block
        self._title_block_dirty = True

    def _wrap_selected(self, message):
        item = items.wrap(message, self)
        if self._session.selection is None:
            self._session.selection = self._session.selected_ids()
        if item is not None and message.id.value in self._session.selection:
            item._flags |= C.SELECTED
        return item

    def _push_selection(self):
        session = self._session
        if session is None or session.process is not None:
            return
        pooled = [item for key in ("footprints", "tracks", "drawings", "zones") for item in self._cache.get(key, [])]
        known = {item.m_Uuid.AsString() for item in pooled}
        chosen = {item.m_Uuid.AsString() for item in pooled if item.IsSelected()}
        previous = session.selection if session.selection is not None else session.selected_ids()
        session.selection = previous
        session.change_selection(chosen - previous, (known & previous) - chosen)

    def _selected_items(self):
        pools = (self._footprints(), self._tracks(), self._drawings(), self._zones())
        return [item for pool in pools for item in pool if item.IsSelected()]

    def _load(self, name, kinds):
        if self._session is None:
            return None
        if name not in self._cache:
            self._cache[name] = [self._wrap_selected(message) for message in self._session.get_items(kinds)]
        return self._cache[name]

    def _footprints(self):
        if "footprints" not in self._cache:
            if self._session is None:
                self._cache["footprints"] = list(self._detached_footprints)
            else:
                footprints = self._load("footprints", FOOTPRINT_KINDS)
                by_id = {footprint.m_Uuid.AsString(): footprint for footprint in footprints}
                for pad in self._load("pads", [KOT.KOT_PCB_PAD]):
                    owner = by_id.get(pad._proto.parent.value)
                    if owner is not None:
                        pad._parent = owner
                        owner._pads.append(pad)
        return self._cache["footprints"]

    def _arc_centers(self):
        if "arc_centers" not in self._cache:
            try:
                self._cache["arc_centers"] = self._session.arc_centers()
            except ApiError:
                self._cache["arc_centers"] = {}
        return self._cache["arc_centers"]

    def _stored_arc_center(self, item):
        kiid = item.m_Uuid.AsString()
        if self._session is None or not kiid or id(item) in self._changed:
            return None
        parent = item._parent
        if parent is not None and id(parent) in self._changed:
            return None
        return self._arc_centers().get(kiid)

    def _all_pads(self):
        if self._session is None:
            return [pad for footprint in self._footprints() for pad in footprint._pads]
        self._footprints()
        return self._cache["pads"]

    def _tracks(self):
        loaded = self._load("tracks", TRACK_KINDS)
        return loaded if loaded is not None else self._detached_tracks

    def _drawings(self):
        loaded = self._load("drawings", DRAWING_KINDS)
        if loaded is not None and "targets" not in self._cache:
            self._cache["targets"] = True
            loaded.extend(PCB_TARGET._from_json(entry, self) for entry in self._session.query("board.targets")["targets"])
            self._sort_drawings(loaded)
        return loaded if loaded is not None else self._detached_drawings

    def _zones(self):
        loaded = self._load("zones", [KOT.KOT_PCB_ZONE])
        return loaded if loaded is not None else self._detached_zones

    def _nets(self):
        if "nets" not in self._cache:
            nets = {}
            if self._session is not None and not self.__dict__.get("_nets_removed"):
                command = board_commands.GetNets()
                command.board.CopyFrom(self._session.document)
                for net in self._session.client.send(command, board_commands.NetsResponse).nets:
                    nets[net.name] = items.NETINFO_ITEM(net.name, net.code.value, self)
            self._cache["nets"] = nets
        return self._cache["nets"]

    def _net_class_name(self, net_name):
        return self._effective_net_class(net_name).GetName()

    def _effective_net_class(self, net_name):
        return self.GetDesignSettings().m_NetSettings.GetEffectiveNetClass(net_name)

    def _net_class_objects(self):
        settings = self.GetDesignSettings().m_NetSettings
        settings._load()
        return dict(settings._classes)

    def GetAllNetClasses(self):
        classes = {name: net_class for name, net_class in self._net_class_objects().items() if name != "Default"}
        classes["Default"] = self.GetDesignSettings().m_NetSettings.GetDefaultNetclass()
        return classes

    def _bounding_box(self, item, mode):
        self._flush()
        key = ("boxes", mode)
        if key not in self._cache:
            self._cache[key] = {}
        boxes = self._cache[key]
        identity = item.m_Uuid.AsString()
        if identity not in boxes:
            from kipy.proto.common.types import base_types_pb2

            order_key = ("box_order", mode)
            if order_key not in self._cache:
                pools = {
                    editor_commands.BoundingBoxMode.BBM_ITEM_ONLY: (self._footprints(), self._all_pads(), self._tracks(), self._drawings(), self._zones()),
                    editor_commands.BoundingBoxMode.BBM_ITEM_AND_CHILD_TEXT: (self._footprints(),),
                }[mode]
                identities = [member.m_Uuid.AsString() for pool in pools for member in pool]
                positions = {}
                for index, value in enumerate(identities):
                    positions.setdefault(value, index)
                self._cache[order_key] = (identities, positions)
            identities, positions = self._cache[order_key]
            if identity not in positions:
                return None
            chunk_key = ("box_chunk", mode)
            size = self._cache.get(chunk_key, BOX_CHUNK_FIRST)
            self._cache[chunk_key] = min(size * 2, BOX_CHUNK_LAST)
            start = positions[identity]
            ids = []
            for value in identities[start:start + size]:
                if value not in boxes:
                    kiid = base_types_pb2.KIID()
                    kiid.value = value
                    ids.append(kiid)
            for value, box in self._session.bounding_boxes(ids, mode).items():
                boxes[value] = BOX2I(VECTOR2I(box.position.x_nm, box.position.y_nm), VECTOR2I(box.size.x_nm, box.size.y_nm))
        return boxes.get(identity)

    def GetFootprints(self):
        return list(self._footprints())

    def Footprints(self):
        return tuple(self._footprints())

    def GetFirstFootprint(self):
        footprints = self._footprints()
        return footprints[0] if footprints else None

    def GetPads(self):
        return tuple(self._all_pads())

    def GetTracks(self):
        return list(self._tracks())

    def Tracks(self):
        return items.live_deque(self, "tracks", items.TRACKS, self._tracks())

    def GetDrawings(self):
        return list(self._drawings())

    def Drawings(self):
        return items.live_deque(self, "drawings", items.DRAWINGS, self._drawings())

    def IsEmpty(self):
        return not (self._drawings() or self._footprints() or self._tracks() or self._zones())

    def TracksInNet(self, net_code):
        return tuple(track for track in self._tracks() if track.GetNetCode() == net_code)

    def HasItemsOnLayer(self, layer):
        for item in (*self._tracks(), *self._zones(), *self._drawings(), *self.Groups()):
            if not item.IsOnLayer(layer):
                continue
            if item.Type() == C.PCB_VIA_T:
                if item.GetViaType() == C.VIATYPE_THROUGH:
                    continue
                if layer not in (item.TopLayer(), item.BottomLayer()):
                    continue
            return True
        return False

    def Zones(self):
        return tuple(self._zones())

    def GetZoneList(self, include_zones_in_footprints=False):
        zones = list(self._zones())
        if include_zones_in_footprints:
            for footprint in self._footprints():
                zones.extend(footprint._zones)
        from ._board_extra import pointer

        return pointer("std::list< ZONE *,std::allocator< ZONE * > > *", zones)

    def GetAreaCount(self):
        return len(self._zones())

    def GetArea(self, index):
        zones = self._zones()
        return zones[index] if 0 <= index < len(zones) else None

    def Groups(self):
        return tuple(self._load("groups", [KOT.KOT_PCB_GROUP]) or [])

    def GetNetInfo(self):
        if getattr(self, "_net_info", None) is None:
            self._net_info = NETINFO_LIST(self)
        return self._net_info

    def GetPlotOptions(self):
        if getattr(self, "_plot_params", None) is None:
            filename = getattr(self._session, "filename", None) if self._session is not None else None
            self._plot_params = PCB_PLOT_PARAMS._from_board_file(filename) if filename else PCB_PLOT_PARAMS()
        return self._plot_params

    def SetPlotOptions(self, options):
        self._plot_params = options

    def GetNetsByName(self):
        return NETNAMES_MAP._from_pairs(sorted(self._nets().items(), key=lambda pair: pair[0]))

    def GetNetsByNetcode(self):
        return NETCODES_MAP._from_pairs(sorted(((net.GetNetCode(), net) for net in self._nets().values()), key=lambda pair: pair[0]))

    def GetNetCount(self):
        return len(self._nets())

    def FindNet(self, key):
        nets = self._nets()
        if isinstance(key, str):
            return nets.get(key)
        for net in nets.values():
            if net.GetNetCode() == key:
                return net
        return items.NETINFO_ITEM("", 0, self) if key == 0 else None

    def FindFootprintByReference(self, reference):
        for footprint in self._footprints():
            if footprint.GetReference() == reference:
                return footprint
        return None

    def FindFootprintByPath(self, path):
        return None

    def GetFileName(self):
        if self._session is None:
            return ""
        shown = getattr(self._session, "shown_filename", None)
        return self._session.filename if shown is None else shown

    def SetFileName(self, name):
        if self._session is None:
            return
        if getattr(self._session, "shown_filename", None) is None:
            self._session.filename = name
        else:
            self._session.shown_filename = name

    def GetTitleBlock(self):
        if self._title_block is None:
            info = None
            if self._session is not None:
                command = editor_commands.GetTitleBlockInfo()
                command.document.CopyFrom(self._session.document)
                from kipy.proto.common.types import base_types_pb2

                info = self._session.client.send(command, base_types_pb2.TitleBlockInfo)
            self._title_block = TITLE_BLOCK(info, self)
        return self._title_block

    def _enabled(self):
        if "enabled" not in self._cache:
            command = board_commands.GetBoardEnabledLayers()
            command.board.CopyFrom(self._session.document)
            self._cache["enabled"] = self._session.client.send(command, board_commands.BoardEnabledLayersResponse)
        return self._cache["enabled"]

    def GetCopperLayerCount(self):
        return self._enabled().copper_layer_count

    def GetUserDefinedLayerCount(self):
        return sum(1 for layer in self.GetEnabledLayers().Seq() if int(layer) >= C.User_1 and (int(layer) - C.User_1) % 2 == 0)

    def GetNodesCount(self, net=-1):
        return sum(1 for pad in self._all_pads() if (net == -1 and pad.GetNetCode() > 0) or net == pad.GetNetCode())

    def GetPadWithPressFitAttrCount(self):
        return sum(1 for pad in self._all_pads() if pad.GetProperty() == C.PAD_PROP_PRESSFIT)

    def GetPadWithCastellatedAttrCount(self):
        return sum(1 for pad in self._all_pads() if pad.GetProperty() == C.PAD_PROP_CASTELLATED)

    def GetTrackWidthList(self):
        return list(self.GetDesignSettings().m_TrackWidthList)

    def GetViasDimensionsList(self):
        return list(self.GetDesignSettings().m_ViasDimensionsList)

    def GetOutlinesChainingEpsilon(self):
        return getattr(self, "_outlines_chaining_epsilon", 10000)

    def SetOutlinesChainingEpsilon(self, value):
        self._outlines_chaining_epsilon = int(value)

    def GetUniqueZoneName(self, base_name, exclude=None):
        taken = {zone.GetZoneName() for zone in self._zones() if exclude is None or zone.m_Uuid.AsString() != exclude.m_Uuid.AsString()}
        return BOARD.MakeUniqueZoneName(base_name, lambda name: name in taken)

    @staticmethod
    def MakeUniqueZoneName(base_name, in_use):
        if not base_name or not in_use(base_name):
            return base_name
        root = base_name
        if "_" in base_name:
            suffix = base_name.rsplit("_", 1)[1]
            if suffix and all(character in "0123456789" for character in suffix):
                root = base_name.rsplit("_", 1)[0]
        index = 1
        while in_use(f"{root}_{index}"):
            index += 1
        return f"{root}_{index}"

    def GetEnabledLayers(self):
        return LSET._from(layer_from_proto(layer) for layer in self._enabled().layers)

    def GetVisibleLayers(self):
        return LSET._from(self._visible_layers if getattr(self, "_visible_layers", None) is not None else range(0, 128))

    def SetVisibleLayers(self, layers):
        self._visible_layers = {int(layer) for layer in layers.Seq()}

    def IsLayerVisible(self, layer):
        return self.IsLayerEnabled(layer) and int(layer) in {int(item) for item in self.GetVisibleLayers().Seq()}

    def IsFootprintLayerVisible(self, layer):
        if int(layer) == C.F_Cu:
            return self.IsElementVisible(C.LAYER_FOOTPRINTS_FR)
        if int(layer) == C.B_Cu:
            return self.IsElementVisible(C.LAYER_FOOTPRINTS_BK)
        return True

    def HighLightON(self):
        self._highlight_on = True

    def HighLightOFF(self):
        self._highlight_on = False

    def IsHighLightNetON(self):
        return bool(getattr(self, "_highlight_on", False))

    def SetHighLightNet(self, net_code, multi=False):
        codes = getattr(self, "_highlight_nets", None)
        if codes is None or not multi:
            codes = self._highlight_nets = set()
        codes.add(int(net_code))

    def GetHighLightNetCodes(self):
        from ._board_extra import pointer

        return pointer("std::set< int,std::less< int >,std::allocator< int > > *", set(getattr(self, "_highlight_nets", set())))

    def ResetNetHighLight(self):
        self._highlight_nets = set()
        self._highlight_on = False

    def GetUserUnits(self):
        return getattr(self, "_user_units", C.EDA_UNITS_MM)

    def SetUserUnits(self, units):
        self._user_units = int(units)

    def GetBoardUse(self):
        return getattr(self, "_board_use", C.BOARD_USE_NORMAL)

    def SetBoardUse(self, use):
        self._board_use = int(use)

    def GetCurrentNetClassName(self):
        return ""

    def IsFootprintHolder(self):
        return False

    def _marker_state_of_project(self):
        state = self.__dict__.get("_project_markers")
        if state is None:
            from ._markers import resolve_exclusions

            state = self._project_markers = resolve_exclusions(self)
        return state

    def Markers(self):
        return tuple(self._marker_state_of_project()[0])

    def _file_header(self, name):
        try:
            with open(self._session.filename, encoding="utf-8") as handle:
                head = handle.read(2000)
        except (OSError, AttributeError):
            return None
        found = re.search(r"\(" + name + r"\s+\"?([^\")\s]+)", head)
        return found.group(1) if found else None

    def GetLayerName(self, layer):
        named = self.__dict__.get("_layer_names", {})
        if int(layer) in named and self.IsLayerEnabled(layer):
            return named[int(layer)] or canonical_layer_name(layer)
        if self._session is None:
            return canonical_layer_name(layer)
        from ._layers import layer_to_proto

        command = board_commands.GetBoardLayerName()
        command.board.CopyFrom(self._session.document)
        command.layer = layer_to_proto(layer)
        return self._session.client.send(command, board_commands.BoardLayerNameResponse).name

    def GetLayerID(self, name):
        for layer in self.GetEnabledLayers().Seq():
            if canonical_layer_name(layer) == name or self.GetLayerName(layer) == name:
                return layer
        return layer_id_from_canonical_name(name)

    def GetBoardEdgesBoundingBox(self):
        return self.ComputeBoundingBox(True)

    def ComputeBoundingBox(self, board_edges_only=False, physical_layers_only=False):
        box = BOX2I()
        visible = set(self.GetVisibleLayers().Seq())
        if physical_layers_only:
            visible &= set(range(0, 64))
        if board_edges_only:
            visible.add(C.Edge_Cuts)
        for drawing in self._drawings():
            if board_edges_only and (drawing.GetLayer() != C.Edge_Cuts or drawing.Type() != C.PCB_SHAPE_T):
                continue
            if set(drawing.GetLayerSet().Seq()) & visible:
                box.Merge(drawing.GetBoundingBox())
        for footprint in self._footprints():
            if board_edges_only:
                for edge in footprint._graphics:
                    if edge.GetLayer() == C.Edge_Cuts and edge.Type() == C.PCB_SHAPE_T:
                        box.Merge(edge.GetBoundingBox())
            elif set(footprint.GetLayerSet().Seq()) & visible:
                box.Merge(footprint.GetBoundingBox(True))
        if not board_edges_only:
            for track in self._tracks():
                if set(track.GetLayerSet().Seq()) & visible:
                    box.Merge(track.GetBoundingBox())
            for zone in self._zones():
                if set(zone.GetLayerSet().Seq()) & visible:
                    box.Merge(zone.GetBoundingBox())
        return box

    def GetBoundingBox(self):
        return self.ComputeBoundingBox()

    def GetParent(self):
        return None

    def GetPosition(self):
        return VECTOR2I(0, 0)

    GetSortPosition = GetPosition

    def GetX(self):
        return 0

    def GetY(self):
        return 0

    def GetFPRelativePosition(self):
        return VECTOR2I(0, 0)

    def GetCenter(self):
        return self.GetBoundingBox().GetCenter()

    GetFocusPosition = GetCenter

    def GetLayer(self):
        return C.F_Cu

    def GetLayerSet(self):
        return self.GetEnabledLayers()

    def IsOnCopperLayer(self):
        return True

    def IsSideSpecific(self):
        return True

    def IsGroupableType(self):
        return False

    def IsIndexedInBoard(self):
        return False

    def GetTypeDesc(self):
        return "UNDEFINED"

    GetFriendlyName = GetTypeDesc

    def GetItemByUuid(self, uuid):
        text = uuid.AsString() if hasattr(uuid, "AsString") else uuid
        for pool in (self._footprints(), self._all_pads(), self._tracks(), self._drawings(), self._zones()):
            for item in pool:
                if item.m_Uuid.AsString() == text:
                    return item
        return None

    def GetPad(self, *arguments):
        position = arguments[0]
        for pad in self._all_pads():
            if pad.GetBoundingBox().Contains(position):
                return pad
        return None

    def _pool_for(self, item):
        if isinstance(item, items.FOOTPRINT):
            return self._footprints()
        if isinstance(item, items.PCB_TRACK):
            return self._tracks()
        if isinstance(item, items.ZONE):
            return self._zones()
        return self._drawings()

    def Add(self, item, *_mode):
        copied = getattr(item, "_unplaced_copy", False) or isinstance(item, items.FOOTPRINT)
        if copied and any(member is not item and member.m_Uuid.AsString() == item.m_Uuid.AsString() for member in self._pool_for(item)):
            item._proto.id.value = str(uuid.uuid4())
        give_copied_tables_ids_of_their_own(self, item)
        item._board = self
        if getattr(item, "_home", None) is not None or getattr(item, "_unplaced_copy", False):
            item._placed()
            item._parent = None
            if isinstance(item, items.ZONE):
                item._load_outline()
        if isinstance(item, items.NETINFO_ITEM):
            nets = self._nets()
            if item.GetNetname() not in nets:
                used = {net.GetNetCode() for net in nets.values()}
                if item._code <= 0 or item._code in used:
                    item._code = max(used, default=0) + 1
                nets[item.GetNetname()] = item
            return
        if hasattr(item._proto, "id") and not item._proto.id.value:
            item._proto.id.value = str(uuid.uuid4())
        if isinstance(item, items.FOOTPRINT):
            item._detached = False
            item._sync_user_fields()
            for zone in item._zones:
                zone._sync_outline()
            for child in (*item._pads, *item._graphics, *item._zones):
                item._sync_child(child)
                child._detached = False
                child._board = None
        self._pool_for(item).append(item)
        kept = [member for member in self._removed if member is not item]
        if len(kept) < len(self._removed):
            self._removed = kept
            self._changed[id(item)] = item
        else:
            self._added.append(item)

    def Remove(self, item, *_mode):
        pool = self._pool_for(item)
        pool[:] = [member for member in pool if member is not item]
        groups = self._cache.get("groups")
        if groups is not None:
            groups[:] = [member for member in groups if member is not item]
        if any(added is item for added in self._added):
            self._added = [added for added in self._added if added is not item]
        elif item.m_Uuid.AsString():
            self._removed.append(item)
        self._changed.pop(id(item), None)

    Delete = Remove

    def Refresh(self):
        self._flush()

    def _export_path(self):
        self._flush()
        filename = self._session.filename
        settings = getattr(self, "_design_settings", None)
        changes = settings._changes() if settings is not None else {}
        if not getattr(self, "_edited", False) and not changes:
            return filename
        folder = tempfile.mkdtemp(prefix="pcbnew-export-")
        _session_module._folders.append(folder)
        path = os.path.join(folder, os.path.basename(filename))
        if getattr(self, "_edited", False):
            self._session.save_as(path)
        else:
            shutil.copyfile(filename, path)
        stem = os.path.splitext(filename)[0]
        for extension in ("kicad_pro", "kicad_dru"):
            if os.path.isfile(f"{stem}.{extension}"):
                shutil.copyfile(f"{stem}.{extension}", os.path.join(folder, os.path.basename(stem) + "." + extension))
        if changes:
            with open(path, encoding="utf-8", newline="") as handle:
                text = handle.read()
            with open(path, "w", encoding="utf-8", newline="") as handle:
                handle.write(settings._patch_file(text))
            project = os.path.join(folder, os.path.basename(stem) + ".kicad_pro")
            existing = ""
            if os.path.isfile(project):
                with open(project, encoding="utf-8") as handle:
                    existing = handle.read()
            with open(project, "w", encoding="utf-8") as handle:
                handle.write(settings._patch_project(existing))
        return path

    def GetDesignSettings(self):
        if getattr(self, "_design_settings", None) is None:
            self._design_settings = BOARD_DESIGN_SETTINGS(self._session.filename if self._session is not None else None)
            self._design_settings.m_NetSettings = NET_SETTINGS(self)
            self._design_settings._board = self
        return self._design_settings

    def BuildConnectivity(self, *_arguments):
        return True

    def GetConnectivity(self):
        return CONNECTIVITY_DATA._for(self)

    def IsLayerEnabled(self, layer):
        if not isinstance(layer, int):
            raise TypeError("in method 'BOARD_IsLayerEnabled', argument 2 of type 'PCB_LAYER_ID'")
        return int(layer) in {int(item) for item in self.GetEnabledLayers().Seq()}

    def _layer_types(self):
        if "layer_types" not in self._cache:
            types = {}
            try:
                with open(self._session.filename, encoding="utf-8") as handle:
                    text = handle.read()
            except (OSError, AttributeError):
                text = ""
            start = text.find("(layers")
            end = start
            depth = 0
            while start >= 0 and end < len(text):
                depth += (text[end] == "(") - (text[end] == ")")
                end += 1
                if depth == 0:
                    break
            entries = re.findall(r'\((\d+)\s+("[^"]*"|\S+)\s+(\w+)', text[start + 1:end] if start >= 0 else "")
            legacy = any(int(number) == 31 and name.strip('"') == "B.Cu" for number, name, kind in entries)
            for number, name, kind in entries:
                from ._functions import BoardLayerFromLegacyId

                types[BoardLayerFromLegacyId(int(number)) if legacy else int(number)] = LAYER_TYPES.get(kind, C.LT_UNDEFINED)
            self._cache["layer_types"] = types
        return self._cache["layer_types"]

    def GetLayerType(self, layer):
        layer = int(layer)
        typed = self.__dict__.get("_layer_type_changes", {})
        if self.IsLayerEnabled(layer) and layer in typed:
            return typed[layer]
        if self.IsLayerEnabled(layer) and layer in self._layer_types():
            return self._layer_types()[layer]
        if layer >= C.User_1 and not layer_ids.IsCopperLayer(layer):
            return C.LT_AUX
        if layer_ids.IsCopperLayer(layer):
            return C.LT_SIGNAL
        return C.LT_UNDEFINED

    def IsFrontLayer(self, layer):
        return layer_ids.IsFrontLayer(layer) or self.GetLayerType(layer) == C.LT_FRONT

    def IsBackLayer(self, layer):
        return layer_ids.IsBackLayer(layer) or self.GetLayerType(layer) == C.LT_BACK

    def GetCopperLayerStackMaxId(self):
        count = self.GetCopperLayerCount()
        return C.B_Cu if count <= 2 else (count - 1) * 2

    def GetNetcodeFromNetname(self, netname):
        return self.GetNetsByName()[netname].GetNetCode()

    @staticmethod
    def GetStandardLayerName(layer):
        from ._functions import LayerName

        if not isinstance(layer, int):
            raise TypeError("in method 'BOARD_GetStandardLayerName', argument 1 of type 'PCB_LAYER_ID'")
        return LayerName(layer)

    def _flush(self):
        session = self._session
        if session is None:
            return
        for zone in list(self.__dict__.get("_live_zones", ())):
            zone._sync_outline()
        for footprint in (*self.__dict__.get("_live_models", ()), *(item for item in self._added if isinstance(item, items.FOOTPRINT))):
            if not any(footprint is gone for gone in self._removed):
                footprint._sync_models()
        created = list(self._added)
        removed = list(self._removed)
        changed = list(self._changed.values())
        title_block = self._title_block if getattr(self, "_title_block_dirty", False) else None
        if not (created or removed or changed or title_block):
            return
        self._added, self._removed, self._changed, self._title_block_dirty = [], [], {}, False
        try:
            if created or changed or removed:
                self._commit_edits(created, changed, removed)
        except BaseException:
            self._added[:0] = created
            self._removed[:0] = removed
            self._changed = {**{id(item): item for item in changed}, **self._changed}
            self._title_block_dirty = title_block is not None
            raise
        try:
            if title_block is not None:
                session.set_title_block(title_block)
                self._edited = True
        except BaseException:
            self._title_block_dirty = True
            raise
        finally:
            self._refresh()

    def _commit_edits(self, created, changed, removed):
        session = self._session
        response = None
        created = sorted(created, key=lambda item: isinstance(item, items.FOOTPRINT))
        with session.commit():
            created_ids = {id(item) for item in created}
            for item in changed + created:
                for owner in [item, *item._graphics] if isinstance(item, items.FOOTPRINT) else [item]:
                    settings = owner._take_settings(id(item) in created_ids) if hasattr(owner, "_take_settings") else None
                    if settings:
                        session.set_item_settings(owner._proto.id.value, **settings)
            for item in changed + created:
                if isinstance(item, items.FOOTPRINT):
                    item._sync_user_fields()
            if changed:
                changed_ids = {id(item) for item in changed}
                session.update_items([_wire(item) for item in changed if not (isinstance(getattr(item, "_parent", None), items.FOOTPRINT) and id(item._parent) in changed_ids)])
            if created:
                response = session.create_items([_wire(item) for item in created])
            if removed:
                from kipy.proto.common.types import base_types_pb2

                ids = []
                for item in removed:
                    kiid = base_types_pb2.KIID()
                    kiid.value = item.m_Uuid.AsString()
                    ids.append(kiid)
                session.delete_items(ids)
        self._edited = True
        if response is not None:
            for item, result in zip(created, response.created_items):
                message = Session.unpack(result.item)
                if message is not None and message.id.value:
                    if isinstance(item, PCB_TARGET):
                        item._proto.id.value = message.id.value
                    else:
                        item._proto.CopyFrom(message)
                        if isinstance(item, items.FOOTPRINT):
                            self._adopt_created_pads(item)

    def _adopt_created_pads(self, footprint):
        messages = [message for message in map(Session.unpack, footprint._proto.definition.items) if isinstance(message, items.proto.Pad)]
        if [message.number for message in messages] != [pad.GetNumber() for pad in footprint._pads]:
            return
        for pad, message in zip(footprint._pads, messages):
            pad._proto.CopyFrom(message)
            pad._board = self
        if "pads" in self._cache:
            self._cache["pads"].extend(footprint._pads)

    def _sync_pool(self, name, kinds, mapper=None):
        if name not in self._cache:
            return
        current = {item.m_Uuid.AsString(): item for item in self._cache[name]}
        fresh = []
        for message in self._session.get_items(kinds):
            known = current.get(message.id.value)
            if known is None:
                known = self._wrap_selected(message)
            else:
                known._proto.CopyFrom(message)
                if isinstance(known, items.FOOTPRINT):
                    known._load_children()
            fresh.append(known)
        if name == "drawings" and "targets" in self._cache:
            fresh.extend(self._synced_targets(current))
            self._sort_drawings(fresh)
        self._cache[name] = fresh

    def _sort_drawings(self, drawings):
        position = {identifier: index for index, identifier in enumerate(self._session.query("board.drawing_order")["ids"])}
        drawings.sort(key=lambda item: position.get(item.m_Uuid.AsString(), len(position)))

    def _synced_targets(self, current):
        targets = []
        for entry in self._session.query("board.targets")["targets"]:
            known = current.get(entry["id"])
            if isinstance(known, PCB_TARGET):
                known._adopt(entry)
            else:
                known = PCB_TARGET._from_json(entry, self)
            targets.append(known)
        return targets

    def _refresh(self):
        self._sync_pool("footprints", FOOTPRINT_KINDS)
        if "footprints" in self._cache:
            self._sync_pool("pads", [KOT.KOT_PCB_PAD])
            by_id = {footprint.m_Uuid.AsString(): footprint for footprint in self._cache["footprints"]}
            kept = {identifier: [pad.m_Uuid.AsString() for pad in footprint._pads] for identifier, footprint in by_id.items()}
            for footprint in self._cache["footprints"]:
                footprint._pads = []
            for pad in self._cache["pads"]:
                owner = by_id.get(pad._proto.parent.value)
                if owner is not None:
                    pad._parent = owner
                    owner._pads.append(pad)
            for identifier, footprint in by_id.items():
                footprint._pads = items.in_kept_order(footprint._pads, kept[identifier])
        self._sync_pool("tracks", TRACK_KINDS)
        self._sync_pool("drawings", DRAWING_KINDS)
        self._sync_pool("zones", [KOT.KOT_PCB_ZONE])
        self._sync_pool("groups", [KOT.KOT_PCB_GROUP])
        self._drop_derived()

    def _refresh_after(self, item):
        own = self._session.process is not None
        if not own or not any(footprint is item for footprint in self._cache.get("footprints", ())):
            self._refresh()
            return
        messages = [message for message in map(Session.unpack, item._proto.definition.items) if isinstance(message, items.proto.Pad)]
        by_id = {message.id.value: message for message in messages}
        for pad in item._pads:
            pad._proto.CopyFrom(by_id[pad.m_Uuid.AsString()])
        self._drop_derived()

    def _drop_derived(self):
        for key in [key for key in self._cache if isinstance(key, tuple) or key in ("net_classes", "arc_centers")]:
            del self._cache[key]


class NETINFO_LIST:
    thisown = True
    UNCONNECTED = 0
    ORPHANED = -1

    def __init__(self, board):
        self._board = board
        self._display_dirty = True

    @property
    def m_DisplayNetnamesDirty(self):
        return self._display_dirty

    @m_DisplayNetnamesDirty.setter
    def m_DisplayNetnamesDirty(self, value):
        if not isinstance(value, bool):
            raise TypeError("in method 'NETINFO_LIST_m_DisplayNetnamesDirty_set', argument 2 of type 'bool'")
        self._display_dirty = value

    def GetParent(self):
        return self._board

    @staticmethod
    def OrphanedItem():
        return items.NETINFO_ITEM("", 0)

    def RebuildDisplayNetnames(self):
        self._display_dirty = False

    def GetNetCount(self):
        return self._board.GetNetCount()

    def NetsByName(self):
        return self._board.GetNetsByName()

    def NetsByNetcode(self):
        return self._board.GetNetsByNetcode()

    def GetNetItem(self, key):
        return self._board.FindNet(key)


def _serve_board(path):
    gc.collect()
    session = Session.serve(path)
    board = BOARD(session)
    weakref.finalize(board, session.close)
    session.filename = path
    return board


def LoadBoard(filename, *_format):
    """Load once, edit, save once: board = pcbnew.LoadBoard(path); [f.GetReference() for f in board.GetFootprints()]; pcbnew.SaveBoard(path, board)"""
    board = _serve_board(os.path.abspath(filename))
    board._visible_items()
    _current["board"] = board
    return board


def GetBoard():
    """The board of the running editor, or the last LoadBoard result. Without an editor: board = pcbnew.LoadBoard(path)"""
    if _current["board"] is None:
        try:
            session = Session.attach()
        except Exception as error:
            if not os.environ.get("KICAD_API_SOCKET"):
                error.kelvin_hint = "no editor runs and KICAD_API_SOCKET is not set: use pcbnew.LoadBoard(path) for a board file; in a `kelvin plugin run` script, `kelvin` reads and changes the board of the run"
                if hasattr(error, "add_note"):
                    error.add_note(error.kelvin_hint)
            raise
        _current["board"] = BOARD(session)
    return _current["board"]


def _new_board(filename):
    folder = tempfile.mkdtemp(prefix="pcbnew-new-")
    _session_module._folders.append(folder)
    stem = os.path.splitext(filename)[0]
    name = os.path.basename(stem) or "board"
    path = os.path.join(folder, name + ".kicad_pcb")
    with open(path, "w", encoding="utf-8") as handle:
        handle.write(_EMPTY_BOARD)
    for extension in ("kicad_pro", "kicad_prl", "kicad_dru"):
        if filename and os.path.isfile(f"{stem}.{extension}"):
            shutil.copyfile(f"{stem}.{extension}", os.path.join(folder, f"{name}.{extension}"))
    board = _serve_board(path)
    with tempfile.TemporaryDirectory(dir=folder) as side:
        complete = os.path.join(side, name + ".kicad_pcb")
        board._session.save_as(complete)
        os.replace(complete, path)
    board._session.shown_filename = filename
    board._edited = True
    board._visible_items()
    return board


def NewBoard(filename):
    """board = pcbnew.NewBoard(path); board.Add(item); pcbnew.SaveBoard(path, board)"""
    return _new_board(os.path.abspath(str(filename)))


def CreateEmptyBoard():
    return _new_board("")


def KelvinCheckedSave(board, *, expected_rules=None, refill=False):
    """Save the open design after checks. Inspect ApiError.gate for holds. pcbnew.KelvinCheckedSave(board, refill=True) updates stale pours in memory before checking."""
    import json

    from google.protobuf.empty_pb2 import Empty

    from ._kelvin import KelvinCheckedSave as Request

    session = board._session
    if session is None or session.shown_filename is not None:
        raise ValueError("KelvinCheckedSave needs a board opened by LoadBoard or GetBoard")
    target = os.path.abspath(os.path.join(session.document.project.path, session.document.board_filename))
    if os.path.normcase(target) != os.path.normcase(os.path.abspath(session.filename)) or not os.path.isfile(target):
        raise ValueError("KelvinCheckedSave only writes the original open board. The file was renamed or is missing.")
    if not isinstance(refill, bool):
        raise TypeError("refill must be True or False")
    request = Request(document=session.document, refill=refill)
    if expected_rules is not None:
        if not isinstance(expected_rules, list) or not expected_rules:
            raise ValueError("expected_rules needs the complete list of reviewed {path, before, after} changes")
        request.expected_rules = json.dumps(expected_rules, allow_nan=False)
    stem = os.path.splitext(target)[0]
    with _files.tracking(target, *(f"{stem}.{ext}" for ext in ("kicad_pro", "kicad_prl", "kicad_dru", "kicad_sch"))):
        board._flush()
        if "_properties" in vars(board):
            session.command("board.set_properties", properties=dict(board.GetProperties().asdict()))
        if "_variants" in vars(board):
            variants, current = board._variant_list()
            session.command("board.set_variants", variants=variants, current=current)
        try:
            session.send(request, Empty)
        except ApiError as error:
            _, _, detail = str(error).partition("nothing was written: ")
            if detail.startswith("{"):
                try:
                    error.gate = json.loads(detail)
                except json.JSONDecodeError:
                    error.gate = None
            raise
    return True


def SaveBoard(filename, board, *_arguments):
    """Writes the pending edits and the board file: pcbnew.SaveBoard(board.GetFileName(), board)"""
    board._flush()
    if board._session is None:
        raise NotImplementedError("SaveBoard of a board that is not loaded from a file")
    board.SynchronizeProperties()
    board._session.command("board.set_properties", properties={str(name): str(value) for name, value in board.GetProperties().asdict().items()})
    if "_variants" in board.__dict__:
        variants, current = board._variant_list()
        board._session.command("board.set_variants", variants=variants, current=current)
    settings = getattr(board, "_design_settings", None)
    if settings is not None:
        settings._send_board_file_settings(board._session)
    target = os.path.abspath(filename)
    stem = os.path.splitext(target)[0]
    with _files.tracking(target, *(f"{stem}.{extension}" for extension in ("kicad_pro", "kicad_prl", "kicad_dru"))):
        board._session.save_as(target)
    if not (_arguments and _arguments[-1] is True):
        _save_project_files(board, os.path.splitext(os.path.abspath(filename))[0])
        board._rename_project(filename)
    return True


def _save_project_files(board, stem):
    layers, forced = board._visible_layers_hex()
    files = board._session.query("board.project_files", stem=os.path.basename(stem), visible_layers=layers, visible_layers_forced=forced, visible_items=board._changed_visible_items(), design_overrides=legacy_project_overrides(board))
    if files is not None:
        _files.write(f"{stem}.kicad_pro", files["project"], newline="")
        board._session.query("board.project_written", text=files["project"])
        _files.write(f"{stem}.kicad_prl", files["local_settings"], newline="")


def Refresh():
    board = _current["board"]
    if board is not None:
        board.Refresh()


def Version():
    return "10.0.8"


def GetBuildVersion():
    return "10.0.8"


def FullVersion():
    return "10.0.8"


def GetMajorMinorVersion():
    return "10.0"


def GetBaseVersion():
    return "10.0.8"


def GetSemanticVersion():
    return "10.0.8"


def GetMajorMinorPatchVersion():
    return "10.0.8"


def GetMajorMinorPatchTuple():
    return (10, 0, 8)


def IsNightlyVersion():
    return False


def GetBuildDate():
    return ""


def GetCommitHash():
    return ""
