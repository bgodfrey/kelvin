import re

from . import _constants as C
from ._layer_ids import IsCopperLayer
from ._lib_id import LIB_ID
from ._utf8 import UTF8
from ._pad_extra import _flag, _int, _replace_unknown, _unknown_entries
from ._structs import FP_3DMODEL, SwigPyObject
from ._variant import FOOTPRINT_VARIANT
from ._vector import GROUPS, KIID_PATH, PADS_VEC, PCB_POINTS, VECTOR_FP_3DMODEL

DEFAULT_VARIANT_NAME = "< Default >"
VARIANTS_FIELD = 20
UNIT_INFO_FIELD = 21
INVALID_LIB_NAME_CHARS = '%$<>\t\n\r"\\/:'


def _wx_string(value):
    return value.decode("utf-8") if isinstance(value, bytes) else str(value)


def _text(value, method, position=2):
    if isinstance(value, bytes):
        return value.decode("utf-8")
    if not isinstance(value, str):
        raise TypeError(f"in method '{method}', argument {position} of type 'wxString const &'")
    return value


def ref_des_prefix(text):
    end = len(text)
    while end > 0 and (text[end - 1] == "?" or text[end - 1].isdigit()):
        end -= 1
    return text[:end]


def trailing_int(text):
    number, base, index = 0, 1, len(text) - 1
    while index >= 0 and "0" <= text[index] <= "9":
        number += (ord(text[index]) - 48) * base
        base *= 10
        index -= 1
    return number


def _variant_entry(name, dnp, bom, pos, fields):
    payload = bytearray()

    def varint(number, value):
        item = (number << 3) | 0
        for part in (item, value):
            while part > 0x7F:
                payload.append((part & 0x7F) | 0x80)
                part >>= 7
            payload.append(part)

    def text(number, value):
        data = value.encode("utf-8")
        payload.append((number << 3) | 2)
        size = len(data)
        while size > 0x7F:
            payload.append((size & 0x7F) | 0x80)
            size >>= 7
        payload.append(size)
        payload.extend(data)

    text(1, name)
    if dnp:
        varint(2, 1)
    if bom:
        varint(3, 1)
    if pos:
        varint(4, 1)
    for key, value in fields.items():
        entry = bytearray()
        for number, part in ((1, key), (2, value)):
            data = part.encode("utf-8")
            entry.append((number << 3) | 2)
            size = len(data)
            while size > 0x7F:
                entry.append((size & 0x7F) | 0x80)
                size >>= 7
            entry.append(size)
            entry.extend(data)
        payload.append((6 << 3) | 2)
        size = len(entry)
        while size > 0x7F:
            payload.append((size & 0x7F) | 0x80)
            size >>= 7
        payload.append(size)
        payload.extend(entry)
    return bytes(payload)


def _read_varints_and_strings(payload):
    from ._items import _varint

    position = 0
    while position < len(payload):
        tag, position = _varint(payload, position)
        kind = tag & 7
        if kind == 0:
            value, position = _varint(payload, position)
            yield tag >> 3, value
        elif kind == 2:
            size, position = _varint(payload, position)
            yield tag >> 3, payload[position : position + size]
            position += size
        elif kind == 1:
            position += 8
        elif kind == 5:
            position += 4
        else:
            return


def _parse_variant(payload):
    variant = FOOTPRINT_VARIANT()
    for number, value in _read_varints_and_strings(payload):
        if number == 1:
            variant._name = value.decode("utf-8")
        elif number == 2:
            variant._dnp = bool(value)
        elif number == 3:
            variant._exclude_from_bom = bool(value)
        elif number == 4:
            variant._exclude_from_pos_files = bool(value)
        elif number == 6:
            key, text = "", ""
            for entry_number, entry_value in _read_varints_and_strings(value):
                if entry_number == 1:
                    key = entry_value.decode("utf-8")
                elif entry_number == 2:
                    text = entry_value.decode("utf-8")
            variant._fields[key] = text
    return variant


def _split_group(group):
    pads, escaped, current = [], False, ""
    for character in group:
        if escaped:
            escaped = False
            current += character
        elif character == "\\":
            escaped = True
        elif character == ",":
            pads.append(current)
            current = ""
        else:
            current += character
    pads.append(current)
    return [pad.strip() for pad in pads if pad.strip()]


class FOOTPRINT_EXTRA:
    def _variant_table(self):
        table = self.__dict__.get("_variant_state")
        if table is None:
            table = self.__dict__["_variant_state"] = {}
            for payload in _unknown_entries(self._proto, VARIANTS_FIELD):
                variant = _parse_variant(payload)
                variant._owner = self
                table[variant._name.lower()] = variant
        return table

    def _store_variants(self):
        payloads = [_variant_entry(variant._name, variant._dnp, variant._exclude_from_bom, variant._exclude_from_pos_files, variant._fields) for variant in self._variant_table().values()]
        _replace_unknown(self._proto, VARIANTS_FIELD, payloads)
        self._touch()

    def _variant_changed(self):
        self._store_variants()

    @staticmethod
    def _is_default_variant(name):
        return not name or name.lower() == DEFAULT_VARIANT_NAME.lower()

    def GetVariants(self):
        return SwigPyObject("CASE_INSENSITIVE_MAP< FOOTPRINT_VARIANT > *")

    def GetVariant(self, name):
        return self._variant_table().get(_wx_string(name).lower())

    def HasVariant(self, name):
        return _wx_string(name).lower() in self._variant_table()

    def SetVariant(self, variant):
        if not isinstance(variant, FOOTPRINT_VARIANT):
            raise TypeError("in method 'FOOTPRINT_SetVariant', argument 2 of type 'FOOTPRINT_VARIANT const &'")
        if self._is_default_variant(variant.GetName()):
            return
        table = self._variant_table()
        key = variant.GetName().lower()
        stored = FOOTPRINT_VARIANT(variant.GetName())
        stored.__dict__.update({name: (dict(value) if isinstance(value, dict) else value) for name, value in vars(variant).items() if name != "_owner"})
        if key in table:
            stored._name = table[key]._name
        stored._owner = self
        table[key] = stored
        self._store_variants()

    def AddVariant(self, name):
        name = _text(name, "FOOTPRINT_AddVariant")
        if self._is_default_variant(name):
            return None
        table = self._variant_table()
        if name.lower() in table:
            return table[name.lower()]
        variant = FOOTPRINT_VARIANT(name)
        variant._dnp = self.IsDNP()
        variant._exclude_from_bom = self.IsExcludedFromBOM()
        variant._exclude_from_pos_files = self.IsExcludedFromPosFiles()
        variant._owner = self
        table[name.lower()] = variant
        self._store_variants()
        return variant

    def DeleteVariant(self, name):
        if self._variant_table().pop(_text(name, "FOOTPRINT_DeleteVariant").lower(), None) is not None:
            self._store_variants()

    def RenameVariant(self, old_name, new_name):
        old_name, new_name = _text(old_name, "FOOTPRINT_RenameVariant"), _text(new_name, "FOOTPRINT_RenameVariant", 3)
        if self._is_default_variant(new_name):
            return
        table = self._variant_table()
        variant = table.get(old_name.lower())
        if variant is None:
            return
        existing = table.get(new_name.lower())
        if existing is not None and existing is not variant:
            return
        if variant._name == new_name:
            return
        del table[old_name.lower()]
        variant._name = new_name
        table[new_name.lower()] = variant
        self._store_variants()

    def GetDNPForVariant(self, name):
        name = _wx_string(name)
        variant = None if self._is_default_variant(name) else self.GetVariant(name)
        return variant.GetDNP() if variant is not None else self.IsDNP()

    def GetExcludedFromBOMForVariant(self, name):
        name = _wx_string(name)
        variant = None if self._is_default_variant(name) else self.GetVariant(name)
        return variant.GetExcludedFromBOM() if variant is not None else self.IsExcludedFromBOM()

    def GetExcludedFromPosFilesForVariant(self, name):
        name = _wx_string(name)
        variant = None if self._is_default_variant(name) else self.GetVariant(name)
        return variant.GetExcludedFromPosFiles() if variant is not None else self.IsExcludedFromPosFiles()

    def GetFieldValueForVariant(self, variant_name, field_name):
        variant_name, field_name = _wx_string(variant_name), _wx_string(field_name)
        if not self._is_default_variant(variant_name):
            variant = self.GetVariant(variant_name)
            if variant is not None and variant.HasFieldValue(field_name):
                return variant.GetFieldValue(field_name)
        field = self.GetField(field_name)
        return field.GetText() if field is not None else ""

    def SetAllowMissingCourtyard(self, allow):
        self._proto.attributes.exempt_from_courtyard_requirement = _flag(allow)
        self._touch()

    def SetAllowSolderMaskBridges(self, allow):
        self._proto.attributes.allow_soldermask_bridges = _flag(allow)
        self._touch()

    def SetDuplicatePadNumbersAreJumpers(self, enabled):
        self._proto.definition.jumpers.duplicate_names_are_jumpered = _flag(enabled)
        self._touch()

    def SetFPID(self, identifier):
        if not isinstance(identifier, LIB_ID):
            raise TypeError("in method 'FOOTPRINT_SetFPID', argument 2 of type 'LIB_ID const &'")
        message = self._proto.definition.id
        message.library_nickname = identifier._library._text
        message.entry_name = identifier._item._text
        self._touch()

    def SetFPIDAsString(self, text):
        identifier = LIB_ID()
        identifier.Parse(UTF8(_text(text, "FOOTPRINT_SetFPIDAsString")))
        self.SetFPID(identifier)

    def SetPath(self, path):
        if not isinstance(path, KIID_PATH):
            raise TypeError("in method 'FOOTPRINT_SetPath', argument 2 of type 'KIID_PATH const &'")
        del self._proto.symbol_path.path[:]
        for step in path:
            self._proto.symbol_path.path.add().value = step.AsString()
        self._touch()

    def SetSheetfile(self, name):
        self._proto.symbol_sheet_filename = _text(name, "FOOTPRINT_SetSheetfile")
        self._touch()

    def SetSheetname(self, name):
        self._proto.symbol_sheet_name = _text(name, "FOOTPRINT_SetSheetname")
        self._touch()

    def SetFilters(self, filters):
        self._proto.symbol_footprint_filters = _text(filters, "FOOTPRINT_SetFilters")
        self._touch()

    def SetPrivateLayers(self, layers):
        from ._layers import layer_to_proto
        from ._lset import LSET

        if not isinstance(layers, LSET):
            raise TypeError("in method 'FOOTPRINT_SetPrivateLayers', argument 2 of type 'LSET'")
        del self._proto.definition.private_layers[:]
        self._proto.definition.private_layers.extend(layer_to_proto(layer) for layer in layers.Seq())
        self._touch()

    def SetIsPlaced(self, placed):
        self.__dict__["_is_placed"] = _flag(placed)

    def IsPlaced(self):
        return self.__dict__.get("_is_placed", False)

    def SetNeedsPlaced(self, needs):
        self.__dict__["_needs_placed"] = _flag(needs)

    def NeedsPlaced(self):
        return self.__dict__.get("_needs_placed", False)

    def SetLink(self, link):
        from ._kiid import KIID

        if not isinstance(link, KIID):
            raise TypeError("in method 'FOOTPRINT_SetLink', argument 2 of type 'KIID'")
        self.__dict__["_link"] = KIID(link.AsString())

    def GetLink(self):
        from ._kiid import KIID

        return self.__dict__.get("_link") or KIID("00000000-0000-0000-0000-000000000000")

    def SetStackupMode(self, mode):
        self.__dict__["_stackup_mode"] = _int(mode)

    def _engine_stackup(self):
        with self._present() as present:
            if present:
                return self._board._session.query("footprint.stackup", footprint=self._proto.id.value)
        return {"mode": 0, "layers": [C.F_Cu, C.In1_Cu, C.B_Cu]}

    def GetStackupMode(self):
        if "_stackup_mode" in self.__dict__:
            return self.__dict__["_stackup_mode"]
        return self._engine_stackup()["mode"]

    def SetStackupLayers(self, layers):
        from ._lset import LSET

        if not isinstance(layers, LSET):
            raise TypeError("in method 'FOOTPRINT_SetStackupLayers', argument 2 of type 'LSET'")
        self.__dict__["_stackup_layers"] = LSET(layers)

    def GetStackupLayers(self):
        from ._lset import LSET

        return self.__dict__.get("_stackup_layers") or LSET._from(self._engine_stackup()["layers"])

    def SetFileFormatVersionAtLoad(self, version):
        self.__dict__["_file_format_version"] = _int(version)

    def GetFileFormatVersionAtLoad(self):
        return self.__dict__.get("_file_format_version", 0)

    def SetInitialComments(self, comments):
        raise TypeError("in method 'FOOTPRINT_SetInitialComments', argument 2 of type 'wxArrayString *'")

    def GetNextFieldOrdinal(self):
        return max([42] + [field.GetOrdinal() + 1 for field in self._all_fields()])

    def GetNextPadNumber(self, last):
        last = _wx_string(last)
        used = {pad.GetNumber() for pad in self._pads}
        prefix, number = ref_des_prefix(last), trailing_int(last)
        while f"{prefix}{number}" in used:
            number += 1
        return f"{prefix}{number}"

    def IncrementReference(self, delta):
        delta = _int(delta)
        reference = self.GetReference()
        self.SetReference(f"{ref_des_prefix(reference)}{trailing_int(reference) + delta}")

    @staticmethod
    def IsLibNameValid(name):
        name = _wx_string(name)
        return not any(character in INVALID_LIB_NAME_CHARS for character in name)

    @staticmethod
    def StringLibNameInvalidChars(user_readable):
        _flag(user_readable)
        return SwigPyObject("wxChar const *")

    def FixUuids(self):
        return False

    def Models(self):
        models = self.__dict__.get("_models")
        if models is None:
            models = self.__dict__["_models"] = VECTOR_FP_3DMODEL()
            self._read_models()
        if self._board is not None:
            live = self._board.__dict__.setdefault("_live_models", [])
            if not any(footprint is self for footprint in live):
                live.append(self)
        return models

    def _packed_models(self):
        from kipy.proto.board import board_types_pb2

        return [packed for packed in self._proto.definition.items if packed.Is(board_types_pb2.Footprint3DModel.DESCRIPTOR)]

    def _read_models(self):
        from kipy.proto.board import board_types_pb2

        models = self.__dict__["_models"]
        del models[:]
        for packed in self._packed_models():
            message = board_types_pb2.Footprint3DModel()
            packed.Unpack(message)
            model = FP_3DMODEL()
            model.m_Filename, model.m_Opacity, model.m_Show = message.filename, message.opacity, message.visible
            for vector, stored in ((model.m_Scale, message.scale), (model.m_Rotation, message.rotation), (model.m_Offset, message.offset)):
                vector.Set(stored.x_nm, stored.y_nm, stored.z_nm)
            models.append(model)
        self.__dict__["_stored_models"] = [model._state() for model in models]

    def _sync_models(self):
        from kipy.proto.board import board_types_pb2

        models = self.__dict__.get("_models")
        if models is None or [model._state() for model in models] == self.__dict__["_stored_models"]:
            return
        for packed in self._packed_models():
            self._proto.definition.items.remove(packed)
        for model in models:
            message = board_types_pb2.Footprint3DModel(filename=model.m_Filename, opacity=model.m_Opacity, visible=model.m_Show)
            for stored, vector in ((message.scale, model.m_Scale), (message.rotation, model.m_Rotation), (message.offset, model.m_Offset)):
                stored.x_nm, stored.y_nm, stored.z_nm = vector.Get()
            self._proto.definition.items.add().Pack(message)
        self.__dict__["_stored_models"] = [model._state() for model in models]
        self._touch()

    def _models_from_server(self):
        if self.__dict__.get("_models") is None:
            return
        shown = [model._state() for model in self.__dict__["_models"]]
        if shown == self.__dict__["_stored_models"]:
            kept = list(self.__dict__["_models"])
            self._read_models()
            if self.__dict__["_stored_models"] == shown:
                self.__dict__["_models"][:] = kept

    def Add3DModel(self, model):
        if model is None:
            return
        if not isinstance(model, FP_3DMODEL):
            raise TypeError("in method 'FOOTPRINT_Add3DModel', argument 2 of type 'FP_3DMODEL *'")
        if model.m_Filename:
            copy = FP_3DMODEL()
            copy.m_Filename, copy.m_Opacity, copy.m_Show = model.m_Filename, model.m_Opacity, model.m_Show
            copy.m_Scale, copy.m_Rotation, copy.m_Offset = model.m_Scale, model.m_Rotation, model.m_Offset
            self.Models().append(copy)

    def Groups(self):
        return GROUPS()

    def Points(self):
        return PCB_POINTS()

    def _net_tie_groups(self):
        return [", ".join(group.pad_number) for group in self._proto.definition.net_ties]

    def AddNetTiePadGroup(self, group):
        group = _text(group, "FOOTPRINT_AddNetTiePadGroup")
        entry = self._proto.definition.net_ties.add()
        entry.pad_number.extend(_split_group(group))
        self._touch()

    def ClearNetTiePadGroups(self):
        del self._proto.definition.net_ties[:]
        self._touch()

    def _net_tie_map(self):
        mapping = {pad.GetNumber(): -1 for pad in self._pads}
        for index, group in enumerate(self._proto.definition.net_ties):
            for pad in group.pad_number:
                if pad.strip():
                    mapping[pad.strip()] = index
        return mapping

    def MapPadNumbersToNetTieGroups(self):
        return SwigPyObject("std::map< wxString,int,std::less< wxString >,std::allocator< std::pair< wxString const,int > > > *")

    def BuildNetTieCache(self):
        return None

    def GetNetTieCache(self, item):
        if not hasattr(item, "_proto") or not hasattr(item, "GetClass"):
            raise TypeError("in method 'FOOTPRINT_GetNetTieCache', argument 2 of type 'BOARD_ITEM const *'")
        return SwigPyObject("std::set< int,std::less< int >,std::allocator< int > > *")

    def GetNetTiePads(self, pad):
        from ._items import PAD

        if not isinstance(pad, PAD):
            raise TypeError("in method 'FOOTPRINT_GetNetTiePads', argument 2 of type 'PAD *'")
        mapping = self._net_tie_map()
        group = mapping.get(pad.GetNumber(), -1)
        result = PADS_VEC()
        if group >= 0:
            for other in self._pads:
                if mapping.get(other.GetNumber(), -1) == group:
                    result.append(other)
        return result

    def JumperPadGroups(self):
        return SwigPyObject("std::vector< std::set< wxString,std::less< wxString >,std::allocator< wxString > >,std::allocator< std::set< wxString,std::less< wxString >,std::allocator< wxString > > > > *")

    def GetJumperPadGroup(self, number):
        _text(number, "FOOTPRINT_GetJumperPadGroup")
        return SwigPyObject("std::optional< std::set< wxString,std::less< wxString >,std::allocator< wxString > > const > *")

    def GetUnitInfo(self):
        return SwigPyObject("std::vector< FOOTPRINT::FP_UNIT_INFO,std::allocator< FOOTPRINT::FP_UNIT_INFO > > *")

    def SetUnitInfo(self, units):
        raise TypeError("in method 'FOOTPRINT_SetUnitInfo', argument 2 of type 'std::vector< FOOTPRINT::FP_UNIT_INFO,std::allocator< FOOTPRINT::FP_UNIT_INFO > > const &'")

    def GetEmbeddedFiles(self):
        return SwigPyObject("EMBEDDED_FILES *")

    def GetFonts(self):
        return SwigPyObject("std::set< KIFONT::OUTLINE_FONT *,std::less< KIFONT::OUTLINE_FONT * >,std::allocator< KIFONT::OUTLINE_FONT * > > *")

    def EmbedFonts(self):
        return None

    def GetComponentClass(self):
        return SwigPyObject("COMPONENT_CLASS *")

    def GetStaticComponentClass(self):
        return SwigPyObject("COMPONENT_CLASS *")

    def SetStaticComponentClass(self, component_class):
        if component_class is not None:
            raise TypeError("in method 'FOOTPRINT_SetStaticComponentClass', argument 2 of type 'COMPONENT_CLASS const *'")

    def GetTransientComponentClassNames(self):
        return SwigPyObject("std::unordered_set< wxString > *")

    def SetTransientComponentClassNames(self, names):
        raise TypeError("in method 'FOOTPRINT_SetTransientComponentClassNames', argument 2 of type 'std::unordered_set< wxString > const &'")

    def ClearTransientComponentClassNames(self):
        return None

    def InvalidateComponentClassCache(self):
        return None

    def RecomputeComponentClass(self):
        return None

    def ResolveComponentClassNames(self, board, names):
        raise TypeError("in method 'FOOTPRINT_ResolveComponentClassNames', argument 3 of type 'std::unordered_set< wxString > const &'")

    def GetSearchTerms(self):
        return SwigPyObject("std::vector< SEARCH_TERM,std::allocator< SEARCH_TERM > > *")

    def Serialize(self, *_arguments):
        raise TypeError("in method 'FOOTPRINT_Serialize', argument 2 of type 'google::protobuf::Any &'")

    def Deserialize(self, *_arguments):
        raise TypeError("in method 'FOOTPRINT_Deserialize', argument 2 of type 'google::protobuf::Any const &'")

    def ViewGetLOD(self, layer, view):
        raise TypeError("in method 'FOOTPRINT_ViewGetLOD', argument 3 of type 'KIGFX::VIEW const *'")

    def CheckClippedSilk(self, handler):
        raise TypeError("in method 'FOOTPRINT_CheckClippedSilk', argument 2 of type 'std::function< void (BOARD_ITEM *,BOARD_ITEM *,VECTOR2I const &) > const &'")

    def CheckFootprintAttributes(self, handler):
        raise TypeError("in method 'FOOTPRINT_CheckFootprintAttributes', argument 2 of type 'std::function< void (wxString const &) > const &'")

    def CheckNetTiePadGroups(self, handler):
        raise TypeError("in method 'FOOTPRINT_CheckNetTiePadGroups', argument 2 of type 'std::function< void (wxString const &) > const &'")

    def CheckNetTies(self, handler):
        raise TypeError("in method 'FOOTPRINT_CheckNetTies', argument 2 of type 'std::function< void (BOARD_ITEM const *,BOARD_ITEM const *,BOARD_ITEM const *,VECTOR2I const &) > const &'")

    def CheckPads(self, units, handler):
        raise TypeError("in method 'FOOTPRINT_CheckPads', argument 2 of type 'UNITS_PROVIDER'")

    def CheckShortingPads(self, handler):
        raise TypeError("in method 'FOOTPRINT_CheckShortingPads', argument 2 of type 'std::function< void (PAD const *,PAD const *,int,VECTOR2I const &) > const &'")

    def SetField(self, key, value):
        if self.HasField(key):
            self.GetField(key).SetText(value)
        else:
            self._add_user_field(key, value)

    def SetFields(self, fields):
        for key, value in fields.items():
            self.SetField(key, value)

    def GetFieldShownText(self, key):
        if self.HasField(key):
            return self.GetField(key).GetShownText(False)
        raise KeyError("Field not found: " + key)

    def GetFieldText(self, key):
        if self.HasField(key):
            return self.GetField(key).GetText()
        raise KeyError("Field not found: " + key)

    def ClearAllNets(self):
        for child in (*self._pads, *self._graphics, *self._zones):
            if hasattr(child, "SetNetCode"):
                child.SetNetCode(0)

    def GetContextualTextVars(self, variables):
        raise TypeError("in method 'FOOTPRINT_GetContextualTextVars', argument 2 of type 'wxArrayString *'")

    def ResolveTextVar(self, token, depth=0):
        text = token if isinstance(token, str) else str(token)
        if text in ("REFERENCE", "VALUE", "LAYER", "FOOTPRINT_LIBRARY", "FOOTPRINT_NAME"):
            return True
        for prefix in ("SHORT_NET_NAME(", "NET_NAME(", "NET_CLASS(", "PIN_NAME("):
            if text.startswith(prefix):
                number = text.split("(", 1)[1].rsplit(")", 1)[0]
                if any(pad.GetNumber() == number for pad in self._pads):
                    return True
                break
        else:
            if text and self.HasField(text):
                return True
        board = self.GetBoard()
        return board is not None and bool(board.ResolveTextVar(text, depth + 1))

    def RemoveNative(self, item, mode=0):
        from ._board_extra import unwrap_item
        from ._items import BOARD_ITEM

        item = unwrap_item(item)
        if not isinstance(item, BOARD_ITEM):
            raise TypeError("in method 'FOOTPRINT_RemoveNative', argument 2 of type 'BOARD_ITEM *'")
        for children in (self._pads, self._graphics, self._zones):
            for index, child in enumerate(children):
                if child is item:
                    del children[index]
                    self._sync_definition()
                    self._touch()
                    return

    def Remove(self, item):
        self.RemoveNative(item)

    def Delete(self, item):
        if not hasattr(item, "thisown"):
            raise AttributeError(f"'{type(item).__name__}' object has no attribute 'thisown'")
        self.DeleteNative(item)

    def DeleteNative(self, item):
        from ._board_extra import unwrap_item
        from ._items import BOARD_ITEM

        if not isinstance(unwrap_item(item), BOARD_ITEM):
            raise TypeError("in method 'BOARD_ITEM_CONTAINER_DeleteNative', argument 2 of type 'BOARD_ITEM *'")
        self.RemoveNative(item)

    def DuplicateItem(self, add_to_parent_group, commit, item, add_to_footprint=False):
        import uuid

        from ._board_extra import board_item_view, unwrap_item
        from ._items import BOARD_ITEM

        item = unwrap_item(item)
        if not isinstance(item, BOARD_ITEM):
            raise TypeError("in method 'FOOTPRINT_DuplicateItem', argument 4 of type 'BOARD_ITEM const *'")
        if item.GetClass() == "FOOTPRINT":
            return None
        if item.GetClass() == "PCB_FIELD":
            from ._items_text import PCB_FIELD

            field = type(item._field)()
            field.CopyFrom(item._field)
            copy = PCB_FIELD(field, self, self._board)
            copy._duplicated_field = True
        else:
            copy = item.Clone()
        if hasattr(copy._proto, "id"):
            copy._proto.id.value = str(uuid.uuid4())
        if item.GetClass() == "PCB_FIELD":
            name = item.GetName() if hasattr(item, "GetName") else ""
            if name in ("Reference", "Value", "Datasheet"):
                copy.SetText("${" + name.upper() + "}")
        copy._parent = self
        if add_to_footprint:
            self.Add(copy)
        return board_item_view(copy)

    def GetFpPadsLocalBbox(self):
        from ._geometry import BOX2I, VECTOR2I, KiROUND
        from ._transform import rotate_point

        bbox = BOX2I()
        origin = self.GetPosition()
        angle = self.GetOrientation()
        for pad in self._pads:
            local = pad.GetPosition() - origin
            rx, ry = rotate_point(local.x, local.y, 0, 0, -angle.AsDegrees())
            local = VECTOR2I(KiROUND(rx), KiROUND(ry))
            local_angle = pad.GetOrientation() - angle
            if self.IsFlipped():
                local = VECTOR2I(local.x, -local.y)
                local_angle = -local_angle
            clone = pad.ClonePad()
            clone.SetPosition(local)
            clone.SetOrientation(local_angle)
            bbox.Merge(clone.GetBoundingBox())
        return bbox

    def AutoPositionFields(self):
        from ._geometry import VECTOR2I
        from ._geometry import EDA_ANGLE

        bbox = self.GetBoundingBox(False)
        bbox.Inflate(200000)
        for field, vertical in ((self.Reference(), "top"), (self.Value(), "bottom")):
            if field.GetPosition() != VECTOR2I(0, 0):
                continue
            field.SetHorizJustify(C.GR_TEXT_H_ALIGN_CENTER)
            field.SetVertJustify(C.GR_TEXT_V_ALIGN_CENTER)
            field.SetTextAngle(EDA_ANGLE(0))
            field.SetX(bbox.GetCenter().x)
            half = int(field.GetTextSize().y / 2)
            field.SetY(bbox.GetTop() - half if vertical == "top" else bbox.GetBottom() + half)

    def FixUpPadsForBoard(self, board):
        from ._board import BOARD

        if board is None:
            return
        if not isinstance(board, BOARD):
            raise TypeError("in method 'FOOTPRINT_FixUpPadsForBoard', argument 2 of type 'BOARD *'")
        if self.GetStackupMode() != C.FOOTPRINT_STACKUP_EXPAND_INNER_LAYERS:
            return
        from ._lset import LSET

        copper = LSET.AllCuMask(board.GetCopperLayerCount())
        for pad in self._pads:
            if pad.GetAttribute() == C.PAD_ATTRIB_PTH:
                layers = pad.GetLayerSet()
                layers.AddLayerSet(copper)
                pad.SetLayerSet(layers)

    def ApplyDefaultSettings(self, board, style_fields, style_text, style_shapes, style_dimensions, style_barcodes):
        from ._board import BOARD

        if board is None:
            raise TypeError("invalid null reference in method 'FOOTPRINT_ApplyDefaultSettings', argument 2 of type 'BOARD const &'")
        if not isinstance(board, BOARD):
            raise TypeError("in method 'FOOTPRINT_ApplyDefaultSettings', argument 2 of type 'BOARD const &'")
        settings = board.GetDesignSettings()
        if style_fields:
            for field in self.GetFields():
                style_text_item(field, settings, board)
        for item in self._graphics:
            kind = item.GetClass()
            if kind in ("PCB_TEXT", "PCB_TEXTBOX"):
                if style_text:
                    style_text_item(item, settings, board)
            elif kind == "PCB_SHAPE":
                if style_shapes and not IsCopperLayer(item.GetLayer()):
                    item._proto.shape.attributes.stroke.width.value_nm = settings.GetLineThickness(item.GetLayer())
            elif kind.startswith("PCB_DIM_"):
                if style_dimensions:
                    style_text_item(item, settings, board)
                    item.SetLineThickness(settings.GetLineThickness(item.GetLayer()))
            elif kind == "PCB_BARCODE":
                if style_barcodes:
                    item.SetTextSize(settings.GetTextSize(item.GetLayer()).y)


def style_text_item(item, settings, board):
    layer = item.GetLayer()
    item.SetTextSize(settings.GetTextSize(layer))
    item.SetTextThickness(settings.GetTextThickness(layer))
    item.SetItalic(settings.GetTextItalic(layer))
    if item.GetParentFootprint() is not None:
        item.SetKeepUpright(settings.GetTextUpright(layer))
    item.SetMirrored(board.IsBackLayer(layer))
