import uuid

from ._items import *
from ._containers import BOARD_ITEM_CONTAINER
from ._footprint_extra import FOOTPRINT_EXTRA
from ._item_geometry import FOOTPRINT_GEOMETRY
from ._lib_id import LIB_ID
from ._structs import SwigPyObject
from ._kelvin import KelvinReferencePointPosition
from ._swig import _swig_int, _swig_optional_int
from ._transform import rotate_point


ZONE_CONNECTION_FROM_PROTO = {
    0: C.ZONE_CONNECTION_INHERITED,
    1: C.ZONE_CONNECTION_INHERITED,
    2: C.ZONE_CONNECTION_NONE,
    3: C.ZONE_CONNECTION_THERMAL,
    4: C.ZONE_CONNECTION_FULL,
    5: C.ZONE_CONNECTION_THT_THERMAL,
}
ZONE_CONNECTION_TO_PROTO = {value: key for key, value in ZONE_CONNECTION_FROM_PROTO.items() if key}


def _pack(message):
    from google.protobuf.any_pb2 import Any

    packed = Any()
    packed.Pack(message)
    return packed


def in_kept_order(children, identifiers):
    rank = {identifier: index for index, identifier in enumerate(identifiers)}
    return sorted(children, key=lambda child: rank.get(child.m_Uuid.AsString(), len(rank)))


class FOOTPRINT(FOOTPRINT_VIEW, FOOTPRINT_GEOMETRY, FOOTPRINT_EXTRA, BOARD_ITEM_CONTAINER):
    _class_name = "FOOTPRINT"
    _type = C.PCB_FOOTPRINT_T
    _position_field = "position"

    def __init__(self, message=None, board=None):
        self._source = None
        self._origin = None
        if isinstance(message, FOOTPRINT):
            message._sync_models()
            self._source = message
            self._origin = message._origin
            copied = proto.FootprintInstance()
            copied.CopyFrom(message._proto)
            message, board = copied, message._board
        elif message is not None and not hasattr(message, "DESCRIPTOR"):
            board, message = message, None
        new = message is None and board is not None
        super().__init__(message, board)
        if new:
            self._detached = True
        self._pads = []
        self._load_children()
        if self._source is not None:
            self._detached = True
            for pad in self._source._pads:
                pad_copy = pad.Clone()
                pad_copy._parent = self
                pad_copy._board = self._board
                pad_copy._detached = True
                self._pads.append(pad_copy)

    def _load_children(self):
        board = self._board
        kept = {name: [child.m_Uuid.AsString() for child in getattr(self, name, ())] for name in ("_graphics", "_zones")}
        self._graphics = []
        self._zones = []
        self._user_fields = []
        self.__dict__.pop("_created_fields", None)
        for packed in self._proto.definition.items:
            child = Session.unpack(packed)
            if isinstance(child, proto.Field):
                self._user_fields.append(child)
                continue
            wrapped = wrap(child, board) if child is not None else None
            if wrapped is None or isinstance(wrapped, PAD):
                continue
            wrapped._parent = self
            (self._zones if isinstance(wrapped, ZONE) else self._graphics).append(wrapped)
        self._models_from_server()
        for name, identifiers in kept.items():
            setattr(self, name, in_kept_order(getattr(self, name), identifiers))

    @classmethod
    def _new_message(cls):
        message = proto.FootprintInstance()
        message.layer = layer_to_proto(C.F_Cu)
        for field, name, layer, visible in (
            (message.reference_field, "Reference", C.F_SilkS, True),
            (message.value_field, "Value", C.F_Fab, True),
            (message.datasheet_field, "Datasheet", C.F_Fab, False),
            (message.description_field, "Description", C.F_Fab, False),
        ):
            field.name = name
            field.visible = visible
            field.text.layer = layer_to_proto(layer)
            attributes = field.text.text.attributes
            attributes.size.x_nm = attributes.size.y_nm = 1270000
            attributes.line_spacing = 1.0
            attributes.keep_upright = True
        return message

    _include_text = True

    def _bounding_box_mode(self):
        if self._include_text:
            return editor_commands.BoundingBoxMode.BBM_ITEM_AND_CHILD_TEXT
        return editor_commands.BoundingBoxMode.BBM_ITEM_ONLY

    def Clone(self):
        copy = FOOTPRINT(self)
        copy._source = None
        copy._detached = False
        copy._board = None
        copy._home = self.GetBoard()
        for child in (*copy._pads, *copy._graphics, *copy._zones):
            child._board = None
        return copy

    def Duplicate(self, addToParentGroup=True, aCommit=None):
        copy = self.Clone()
        copy._proto.id.value = str(uuid.uuid4())
        for child in (*copy._pads, *copy._graphics, *copy._zones):
            if hasattr(child._proto, "id"):
                child._proto.id.value = str(uuid.uuid4())
        return copy

    def _swap_children(self, image):
        for name in ("_pads", "_graphics", "_zones"):
            mine, theirs = getattr(self, name), getattr(image, name)
            setattr(self, name, theirs[::-1])
            setattr(image, name, mine)
        self._user_fields, image._user_fields = image._user_fields, self._user_fields
        for owner in (self, image):
            for child in (*owner._pads, *owner._graphics, *owner._zones):
                child._parent = owner

    def Pads(self):
        return live_deque(self, "pads", PADS, self._pads)

    def GetPads(self):
        return list(self._pads)

    def GetPadCount(self, *_arguments):
        return len(self._pads)

    def GetUniquePadNumbers(self, include_npth=False):
        from ._layer_ids import IsCopperLayer

        numbers = set()
        for pad in self._pads:
            if not any(IsCopperLayer(int(layer)) for layer in pad.GetLayerSet().Seq()):
                continue
            if not pad.GetNumber():
                continue
            if not include_npth and pad.GetAttribute() == C.PAD_ATTRIB_NPTH:
                continue
            numbers.add(pad.GetNumber())
        from ._maps import wxString

        return tuple(wxString._of(number) for number in sorted(numbers))

    def GetUniquePadCount(self, include_npth=False):
        return len(self.GetUniquePadNumbers(include_npth))

    def GetPinCount(self):
        return self.GetUniquePadCount(False)

    def HasThroughHolePads(self):
        return any(pad.GetAttribute() != C.PAD_ATTRIB_SMD for pad in self._pads)

    def GetLikelyAttribute(self):
        from ._layer_ids import IsCopperLayer

        smd = through_hole = 0
        for pad in self._pads:
            if pad.GetProperty() in (C.PAD_PROP_FIDUCIAL_GLBL, C.PAD_PROP_FIDUCIAL_LOCAL, C.PAD_PROP_HEATSINK, C.PAD_PROP_CASTELLATED, C.PAD_PROP_MECHANICAL):
                continue
            if pad.GetAttribute() == C.PAD_ATTRIB_PTH:
                through_hole += 1
            elif pad.GetAttribute() == C.PAD_ATTRIB_SMD and any(IsCopperLayer(int(layer)) for layer in pad.GetLayerSet().Seq()):
                smd += 1
        if through_hole:
            return C.FP_THROUGH_HOLE
        return C.FP_SMD if smd else 0

    def GetTypeName(self):
        bits = self.GetAttributes()
        if bits & C.FP_SMD == C.FP_SMD:
            return "SMD"
        if bits & C.FP_THROUGH_HOLE == C.FP_THROUGH_HOLE:
            return "Through hole"
        return "Other"

    def GetArea(self, padding=0):
        box = self.GetBoundingBox(False)
        return (abs(float(box.GetWidth())) + padding) * (abs(float(box.GetHeight())) + padding)

    def GetFilters(self):
        return self._proto.symbol_footprint_filters

    def GetPrivateLayers(self):
        from ._layers import layer_from_proto
        from ._lset import LSET

        return LSET._from(layer_from_proto(layer) for layer in self._proto.definition.private_layers)

    def AllowMissingCourtyard(self):
        return bool(self._proto.attributes.exempt_from_courtyard_requirement)

    def AllowSolderMaskBridges(self):
        return bool(self._proto.attributes.allow_soldermask_bridges)

    def GetReferenceAsString(self):
        return self.GetReference()

    def GetValueAsString(self):
        return self.GetValue()

    def GetName(self):
        return str(self.GetFPID().GetLibItemName())

    def GetLibNickname(self):
        return str(self.GetFPID().GetLibNickname())

    def GetClearanceOverrides(self, *_source):
        return self.GetLocalClearance()

    def GetZoneConnectionOverrides(self, *_source):
        return self.GetLocalZoneConnection()

    def GetNetTiePadGroups(self):
        return SwigPyObject("std::vector< wxString,std::allocator< wxString > > *")

    def GetInitialComments(self):
        return None

    def IsNetTie(self):
        return any(group for group in self._net_tie_groups())

    def GetDuplicatePadNumbersAreJumpers(self):
        return bool(self._proto.definition.jumpers.duplicate_names_are_jumpered)

    def LegacyPadsLocked(self):
        return True

    def IsConflicting(self):
        return False

    def GetFlag(self):
        return getattr(self, "_flag", 0)

    def SetFlag(self, flag):
        self._flag = _swig_int(flag, "FOOTPRINT_SetFlag")

    def IncrementFlag(self):
        self._flag = self.GetFlag() + 1

    def TextOnly(self):
        private = {int(layer) for layer in self.GetPrivateLayers().Seq()}
        for item in self.GraphicalItems():
            if int(item.GetLayer()) in private:
                continue
            if item.GetClass() not in ("PCB_FIELD", "PCB_TEXT"):
                return False
        return True

    def FindPadByNumber(self, number, *_hint):
        for pad in self._pads:
            if pad.GetNumber() == number:
                return pad
        return None

    def GraphicalItems(self):
        return live_deque(self, "graphics", DRAWINGS, self._graphics)

    def _all_fields(self):
        messages = [self._proto.reference_field, self._proto.value_field, self._proto.datasheet_field, self._proto.description_field, *self._user_fields]
        created = self.__dict__.get("_created_fields", {})
        return [created.get(id(message)) or PCB_FIELD(message, self, self._board) for message in messages]

    def GetFields(self):
        from ._vector import PCB_FIELDS

        return PCB_FIELDS(self._all_fields())

    def HasField(self, name):
        return any(field.GetName() == name for field in self._all_fields())

    def GetField(self, key):
        fields = self._all_fields()
        if isinstance(key, str):
            return next((field for field in fields if field.GetName() == key), None)
        if isinstance(key, bytes):
            return next((field for field in fields if field.GetName() == key.decode("utf-8")), None)
        if isinstance(key, int):
            found = next((field for field in fields if field.GetId() == key), None)
            if found is None:
                found = PCB_FIELD(self, int(key))
                set_vector(found._field.text.text.position, VECTOR2I(self._proto.position.x_nm, self._proto.position.y_nm))
                found._field.text.text.attributes.keep_upright = True
                found._field.text.layer = layer_to_proto(C.B_SilkS if self.GetLayer() == C.B_Cu else C.F_SilkS)
                self._user_fields.append(found._field)
                self.__dict__.setdefault("_created_fields", {})[id(found._field)] = found
                board = self._board
                if board is not None and board._session is not None and not self.__dict__.get("_detached") and not any(item is self for item in board._added):
                    board._session.command("board.add_footprint_field", footprint=self._proto.id.value, field=found._field.text.id.value, id=int(key))
                else:
                    self._touch()
            return found
        raise TypeError("in method 'FOOTPRINT_GetField', argument 2 of type 'FIELD_T'")

    def GetFieldsText(self):
        fields = {
            "Reference": self.GetReference(),
            "Value": self.GetValue(),
            "Datasheet": self._proto.datasheet_field.text.text.text,
            "Description": self._proto.description_field.text.text.text,
        }
        for field in self._user_fields:
            fields[field.name] = field.text.text.text
        return fields

    def IsOnLayer(self, layer):
        if any(pad.IsOnLayer(layer) for pad in self._pads):
            return True
        if any(zone.IsOnLayer(layer) for zone in self._zones):
            return True
        fields = (self._proto.reference_field, self._proto.value_field, self._proto.datasheet_field, self._proto.description_field, *self._user_fields)
        if any(layer_from_proto(field.text.layer) == layer for field in fields):
            return True
        return any(item.IsOnLayer(layer) for item in self._graphics)

    def Zones(self):
        from ._vector import ZONES

        return ZONES(self._zones)

    def Add(self, item, *_mode):
        item._parent = self
        item._placed()
        if isinstance(item, ZONE):
            item._load_outline()
            item._sync_outline()
        if isinstance(item, PAD):
            item._detached = getattr(self, "_detached", False)
        taken = {child._proto.id.value for child in (*self._pads, *self._graphics, *self._zones) if child is not item and hasattr(child._proto, "id")}
        if hasattr(item._proto, "id") and (not item._proto.id.value or item._proto.id.value in taken):
            item._proto.id.value = str(uuid.uuid4())
        if self._board is not None:
            from ._table import give_copied_tables_ids_of_their_own

            give_copied_tables_ids_of_their_own(self._board, item)
        if isinstance(item, PAD):
            self._pads.append(item)
        elif isinstance(item, ZONE):
            self._zones.append(item)
        else:
            self._graphics.append(item)
        self._sync_definition()
        self._touch()

    def _sync_definition(self):
        children = (*self._pads, *self._graphics, *self._zones)
        wanted = {child._proto.id.value for child in children if hasattr(child._proto, "id")}
        kept, present = [], set()
        for packed in self._proto.definition.items:
            message = Session.unpack(packed)
            if message is None or isinstance(message, proto.Field):
                kept.append(packed)
            elif message.id.value in wanted:
                kept.append(packed)
                present.add(message.id.value)
        fresh = [child for child in children if hasattr(child._proto, "id") and child._proto.id.value not in present]
        if len(kept) == len(self._proto.definition.items) and not fresh:
            return
        stored = [type(packed).FromString(packed.SerializeToString()) for packed in kept]
        del self._proto.definition.items[:]
        for packed in stored:
            self._proto.definition.items.add().CopyFrom(packed)
        for child in fresh:
            self._proto.definition.items.add().Pack(child._proto)

    def _sync_user_fields(self):
        created = self.__dict__.get("_created_fields", {})

        def wire(message):
            made = created.get(id(message))
            if made is None:
                return _pack(message)
            copy = proto.Field()
            copy.CopyFrom(message)
            copy.name = made.GetName(False) or f"Field{made.GetOrdinal()}"
            copy.id.id = C.FIELD_T_USER
            return _pack(copy)

        remaining = iter(self._user_fields)
        stored = []
        for packed in self._proto.definition.items:
            if isinstance(Session.unpack(packed), proto.Field):
                message = next(remaining, None)
                if message is None:
                    continue
                packed = wire(message)
            stored.append(packed)
        stored.extend(wire(message) for message in remaining)
        del self._proto.definition.items[:]
        for packed in stored:
            self._proto.definition.items.add().CopyFrom(packed)

    def _add_user_field(self, key, value):
        from ._layers import layer_to_proto

        field = proto.Field()
        field.name = key
        field.visible = True
        field.text.CopyFrom(PCB_TEXT._new_message())
        field.text.id.value = str(uuid.uuid4())
        field.text.text.text = value
        field.text.text.attributes.keep_upright = True
        field.text.layer = layer_to_proto(C.F_SilkS)
        field.text.text.position.CopyFrom(self._proto.position)
        self._proto.definition.items.add().Pack(field)
        self._user_fields.append(field)
        self._touch()

    def MoveAnchorPosition(self, move_vector):
        if type(move_vector) is not VECTOR2I:
            raise TypeError("in method 'FOOTPRINT_MoveAnchorPosition', argument 2 of type 'VECTOR2I const &'")
        degrees = self.GetOrientationDegrees()
        turn = math.radians(-degrees)
        rotated = VECTOR2I(KiROUND(move_vector.x * math.cos(turn) - move_vector.y * math.sin(turn)), KiROUND(move_vector.x * math.sin(turn) + move_vector.y * math.cos(turn)))
        for child in (*self._pads, *self._graphics, *self._zones):
            child.Move(rotated)
        for model in self.Models():
            model.m_Offset.x += rotated.x / 1000000.0
            model.m_Offset.y -= rotated.y / 1000000.0

    def AddNative(self, item, mode=0, skip_connectivity=False):
        self.Add(item, mode)

    def GetReference(self):
        return self._proto.reference_field.text.text.text

    def SetReference(self, reference):
        self._proto.reference_field.text.text.text = reference
        self._touch()

    def GetValue(self):
        return self._proto.value_field.text.text.text

    def SetValue(self, value):
        self._proto.value_field.text.text.text = value
        self._touch()

    def Reference(self):
        return PCB_FIELD(self._proto.reference_field, self, self._board)

    def Value(self):
        return PCB_FIELD(self._proto.value_field, self, self._board)

    def GetFPIDAsString(self):
        identifier = self._proto.definition.id
        return f"{identifier.library_nickname}:{identifier.entry_name}" if identifier.library_nickname else identifier.entry_name

    def GetFPID(self):
        return LIB_ID._from_message(self._proto.definition.id)

    GetLIB_ID = GetFPID

    def GetCenter(self):
        return self.GetBoundingBox(False).GetCenter()

    def GetSide(self):
        return self.GetLayer()

    def GetComponentClassAsString(self):
        with self._present() as present:
            if present:
                return self._board._session.query("footprint.component_class", footprint=self._proto.id.value)["name"]
        return ""

    def GetFieldsShownText(self):
        return {field.GetName(): field.GetShownText() for field in self._all_fields()}

    def GetOrientation(self):
        return EDA_ANGLE(self._proto.orientation.value_degrees)

    def GetOrientationDegrees(self):
        return self._proto.orientation.value_degrees

    def _sync_child(self, child):
        self._rename_child(child, child._proto.id.value)

    def _rename_child(self, child, previous):
        for packed in self._proto.definition.items:
            message = Session.unpack(packed)
            if type(message) is type(child._proto) and message.id.value == previous:
                packed.Pack(child._proto)
                return

    def _transform_children(self, transform):
        for packed in self._proto.definition.items:
            message = Session.unpack(packed)
            if message is not None:
                transform(message)
                packed.Pack(message)
            elif packed.type_url.endswith("/kiapi.board.types.ReferencePoint"):
                point = KelvinReferencePointPosition.FromString(packed.value)
                transform(point)
                packed.value = point.SerializeToString()
        for field in (
            self._proto.reference_field,
            self._proto.value_field,
            self._proto.datasheet_field,
            self._proto.description_field,
        ):
            transform(field)
        for child in (*self._pads, *self._graphics, *self._zones):
            transform(child._proto)
        for field in self._user_fields:
            transform(field)

    def SetOrientation(self, angle):
        self.SetOrientationDegrees(angle.AsDegrees() if hasattr(angle, "AsDegrees") else angle * 0.1)

    def SetOrientationDegrees(self, degrees):
        requested = float(degrees)
        if self._on_server(lambda session, kiid: session.rotate_items([kiid], (0, 0), requested, True).moved_items[0].item):
            return
        old = self._proto.orientation.value_degrees
        new = normalize_degrees_180(requested)
        change = requested - old
        x, y = self._proto.position.x_nm, self._proto.position.y_nm
        self._transform_children(lambda message: rotate_message(message, x, y, change))
        self._proto.orientation.value_degrees = new
        self._touch()
        self._apply()

    def _adopt_server_state(self):
        self._load_children()

    def SetPosition(self, position):
        dx = position.x - self._proto.position.x_nm
        dy = position.y - self._proto.position.y_nm
        if self._on_server(lambda session, kiid: session.move_items([kiid], dx, dy).moved_items[0].item):
            return
        self._transform_children(lambda message: move_message(message, dx, dy))
        set_vector(self._proto.position, position)
        self._touch()
        self._apply()

    SetPos = SetPosition

    def Rotate(self, centre, angle):
        degrees = angle.AsDegrees()
        if degrees == 0:
            return
        if self._on_server(lambda session, kiid: session.rotate_items([kiid], (centre.x, centre.y), degrees).moved_items[0].item):
            return
        orientation = self._proto.orientation.value_degrees
        x, y = rotate_point(self._proto.position.x_nm, self._proto.position.y_nm, centre.x, centre.y, degrees)
        self.SetPosition(VECTOR2I(x, y))
        self.SetOrientationDegrees(orientation + degrees)

    def SetLayerAndFlip(self, layer):
        if layer != self.GetLayer():
            self.Flip(self.GetPosition(), C.FLIP_DIRECTION_LEFT_RIGHT)

    def _apply(self):
        if self._board is not None and not self.__dict__.get("_detached"):
            self._board._flush()

    def IsFlipped(self):
        return self.GetLayer() == C.B_Cu

    def GetLocalClearance(self, *_arguments):
        overrides = self._proto.overrides
        if not overrides.HasField("copper_clearance"):
            return None
        return overrides.copper_clearance.value_nm

    def SetLocalClearance(self, value):
        value = _swig_optional_int(value, "FOOTPRINT_SetLocalClearance")
        if value is None:
            self._proto.overrides.ClearField("copper_clearance")
        else:
            self._proto.overrides.copper_clearance.value_nm = value
        self._touch()

    def GetLocalSolderMaskMargin(self):
        overrides = self._proto.overrides.solder_mask
        if not overrides.HasField("solder_mask_margin"):
            return None
        return overrides.solder_mask_margin.value_nm

    def SetLocalSolderMaskMargin(self, value):
        value = _swig_optional_int(value, "FOOTPRINT_SetLocalSolderMaskMargin")
        if value is None:
            self._proto.overrides.solder_mask.ClearField("solder_mask_margin")
        else:
            self._proto.overrides.solder_mask.solder_mask_margin.value_nm = value
        self._touch()

    def GetLocalSolderPasteMargin(self):
        overrides = self._proto.overrides.solder_paste
        if not overrides.HasField("solder_paste_margin"):
            return None
        return overrides.solder_paste_margin.value_nm

    def SetLocalSolderPasteMargin(self, value):
        value = _swig_optional_int(value, "FOOTPRINT_SetLocalSolderPasteMargin")
        if value is None:
            self._proto.overrides.solder_paste.ClearField("solder_paste_margin")
        else:
            self._proto.overrides.solder_paste.solder_paste_margin.value_nm = value
        self._touch()

    def GetLocalSolderPasteMarginRatio(self):
        overrides = self._proto.overrides.solder_paste
        if not overrides.HasField("solder_paste_margin_ratio"):
            return None
        return overrides.solder_paste_margin_ratio.value

    def SetLocalSolderPasteMarginRatio(self, value):
        if value is None:
            self._proto.overrides.solder_paste.ClearField("solder_paste_margin_ratio")
        else:
            self._proto.overrides.solder_paste.solder_paste_margin_ratio.value = float(value)
        self._touch()

    def GetLocalZoneConnection(self):
        return ZONE_CONNECTION_FROM_PROTO.get(self._proto.overrides.zone_connection, C.ZONE_CONNECTION_INHERITED)

    def SetLocalZoneConnection(self, value):
        self._proto.overrides.zone_connection = ZONE_CONNECTION_TO_PROTO[_swig_int(value, "FOOTPRINT_SetLocalZoneConnection", 2, "ZONE_CONNECTION")]
        self._touch()

    def GetPath(self):
        from ._vector import KIID_PATH

        return KIID_PATH("".join("/" + kiid.value for kiid in self._proto.symbol_path.path))

    def GetSheetfile(self):
        return self._proto.symbol_sheet_filename

    def GetSheetname(self):
        return self._proto.symbol_sheet_name

    def GetLibDescription(self):
        return self._proto.definition.attributes.description

    GetDesc = GetLibDescription

    def SetLibDescription(self, text):
        self._proto.definition.attributes.description = text
        self._touch()

    def GetKeywords(self):
        return self._proto.definition.attributes.keywords

    def GetAttributes(self):
        return self._attribute_bits(self._proto.attributes)

    def IsDNP(self):
        return bool(self._proto.attributes.do_not_populate)

    def IsExcludedFromBOM(self):
        return bool(self._proto.attributes.exclude_from_bill_of_materials)

    def IsExcludedFromPosFiles(self):
        return bool(self._proto.attributes.exclude_from_position_files)

    def IsBoardOnly(self):
        return bool(self._proto.attributes.not_in_schematic)

    def _set_attribute(self, name, value):
        setattr(self._proto.attributes, name, bool(value))
        self._touch()

    def SetDNP(self, value=True):
        self._set_attribute("do_not_populate", value)

    def SetExcludedFromBOM(self, value=True):
        self._set_attribute("exclude_from_bill_of_materials", value)

    def SetExcludedFromPosFiles(self, value=True):
        self._set_attribute("exclude_from_position_files", value)

    def SetBoardOnly(self, value=True):
        self._set_attribute("not_in_schematic", value)

    def SetAttributes(self, bits):
        attributes = self._proto.attributes
        attributes.exclude_from_position_files = bool(bits & C.FP_EXCLUDE_FROM_POS_FILES)
        attributes.exclude_from_bill_of_materials = bool(bits & C.FP_EXCLUDE_FROM_BOM)
        attributes.do_not_populate = bool(bits & C.FP_DNP)
        attributes.not_in_schematic = bool(bits & C.FP_BOARD_ONLY)
        if bits & C.FP_THROUGH_HOLE:
            attributes.mounting_style = proto.FootprintMountingStyle.FMS_THROUGH_HOLE
        elif bits & C.FP_SMD:
            attributes.mounting_style = proto.FootprintMountingStyle.FMS_SMD
        else:
            attributes.mounting_style = proto.FootprintMountingStyle.FMS_UNSPECIFIED
        self._touch()

    def SetKeywords(self, text):
        self._proto.definition.attributes.keywords = text
        self._touch()

    @staticmethod
    def _attribute_bits(attributes):
        bits = 0
        if attributes.mounting_style == proto.FootprintMountingStyle.FMS_THROUGH_HOLE:
            bits |= C.FP_THROUGH_HOLE
        if attributes.mounting_style == proto.FootprintMountingStyle.FMS_SMD:
            bits |= C.FP_SMD
        if attributes.exclude_from_position_files:
            bits |= C.FP_EXCLUDE_FROM_POS_FILES
        if attributes.exclude_from_bill_of_materials:
            bits |= C.FP_EXCLUDE_FROM_BOM
        if attributes.do_not_populate:
            bits |= C.FP_DNP
        if attributes.not_in_schematic:
            bits |= C.FP_BOARD_ONLY
        return bits

    def GetBoundingBox(self, include_text=True, include_invisible_text=True):
        if self._source is not None:
            return self._copy_bounding_box(include_text, include_invisible_text)
        self._include_text = bool(include_text)
        try:
            return super().GetBoundingBox()
        finally:
            self._include_text = True

    def _copy_bounding_box(self, include_text, include_invisible_text):
        from ._item_geometry import ask

        answer = ask(self, "footprint.bbox", include_text=bool(include_text))
        return BOX2I(VECTOR2I(answer["x"], answer["y"]), VECTOR2I(answer["width"], answer["height"]))
