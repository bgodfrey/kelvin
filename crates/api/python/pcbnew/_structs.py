from ._vector3 import VECTOR3D

_INT_MIN = -(2**31)
_INT_MAX = 2**31 - 1


def _text(value):
    return str(value)


def _bool(owner, field):
    def convert(value):
        if not isinstance(value, bool):
            raise TypeError(f"in method '{owner}_{field}_set', argument 2 of type 'bool'")
        return value

    return convert


def _int(owner, field, kind="int"):
    def convert(value):
        if not isinstance(value, int):
            raise TypeError(f"in method '{owner}_{field}_set', argument 2 of type '{kind}'")
        if not _INT_MIN <= value <= _INT_MAX:
            raise OverflowError(f"in method '{owner}_{field}_set', argument 2 of type '{kind}'")
        return int(value)

    return convert


def _float(owner, field):
    def convert(value):
        if isinstance(value, bool) or not isinstance(value, (int, float)):
            raise TypeError(f"in method '{owner}_{field}_set', argument 2 of type 'double'")
        return float(value)

    return convert


class _Field:
    def __init__(self, name, convert):
        self._slot = "_" + name
        self._convert = convert

    def __get__(self, instance, owner=None):
        if instance is None:
            return self
        return instance.__dict__[self._slot]

    def __set__(self, instance, value):
        instance.__dict__[self._slot] = self._convert(value)


class _StructMeta(type):
    def __dir__(cls):
        return [name for name in super().__dir__() if name.startswith("__") or not name.startswith("_")]


class _Struct(metaclass=_StructMeta):
    thisown = True
    _converters = {}

    def __init_subclass__(cls, **keywords):
        super().__init_subclass__(**keywords)
        for name, convert in cls._converters.items():
            setattr(cls, name, _Field(name, convert))


class TEXT_ITEM_INFO(_Struct):
    _converters = {
        "m_Text": _text,
        "m_Visible": _bool("TEXT_ITEM_INFO", "m_Visible"),
        "m_Layer": _int("TEXT_ITEM_INFO", "m_Layer", "PCB_LAYER_ID"),
    }

    def __init__(self, aText, aVisible, aLayer):
        self.m_Text = _text(aText)
        if not isinstance(aVisible, bool):
            raise TypeError("in method 'new_TEXT_ITEM_INFO', argument 2 of type 'bool'")
        self.m_Visible = aVisible
        if not isinstance(aLayer, int):
            raise TypeError("in method 'new_TEXT_ITEM_INFO', argument 3 of type 'PCB_LAYER_ID'")
        self.m_Layer = int(aLayer)

    def __eq__(self, other):
        if not isinstance(other, TEXT_ITEM_INFO):
            return NotImplemented
        return (self.m_Text, self.m_Visible, self.m_Layer) == (other.m_Text, other.m_Visible, other.m_Layer)

    def __ne__(self, other):
        result = self.__eq__(other)
        return result if result is NotImplemented else not result

    __hash__ = object.__hash__

    def __repr__(self):
        return f"<pcbnew.TEXT_ITEM_INFO; proxy of <Swig Object of type 'TEXT_ITEM_INFO *' at 0x{id(self):x}> >"


class TEMPLATE_FIELDNAME(_Struct):
    _converters = {
        "m_Name": _text,
        "m_Visible": _bool("TEMPLATE_FIELDNAME", "m_Visible"),
        "m_URL": _bool("TEMPLATE_FIELDNAME", "m_URL"),
    }
    _prototypes = "Additional information:\nWrong number or type of arguments for overloaded function 'new_TEMPLATE_FIELDNAME'.\n  Possible C/C++ prototypes are:\n    TEMPLATE_FIELDNAME::TEMPLATE_FIELDNAME()\n    TEMPLATE_FIELDNAME::TEMPLATE_FIELDNAME(wxString const &)\n    TEMPLATE_FIELDNAME::TEMPLATE_FIELDNAME(TEMPLATE_FIELDNAME const &)\n"

    def __init__(self, *arguments):
        if len(arguments) > 1:
            raise TypeError(f"new_TEMPLATE_FIELDNAME expected at most 1 arguments, got {len(arguments)}\n" + self._prototypes)
        self.m_Name = ""
        self.m_Visible = False
        self.m_URL = False
        if arguments:
            argument = arguments[0]
            if isinstance(argument, TEMPLATE_FIELDNAME):
                self.m_Name, self.m_Visible, self.m_URL = argument.m_Name, argument.m_Visible, argument.m_URL
            elif isinstance(argument, str):
                self.m_Name = argument
            else:
                raise TypeError("in method 'new_TEMPLATE_FIELDNAME', argument 1 of type 'TEMPLATE_FIELDNAME const &'\n" + self._prototypes)

    def Format(self, out):
        from ._formatter import OUTPUTFORMATTER

        if not isinstance(out, OUTPUTFORMATTER):
            raise TypeError("in method 'TEMPLATE_FIELDNAME_Format', argument 2 of type 'OUTPUTFORMATTER *'")
        text = f"(field (name {out.Quotew(self.m_Name)})"
        if self.m_Visible:
            text += " visible"
        if self.m_URL:
            text += " url"
        out.Print((text + ")").replace("%", "%%"))

    def Parse(self, aSpec):
        raise TypeError("in method 'TEMPLATE_FIELDNAME_Parse', argument 2 of type 'TEMPLATE_FIELDNAMES_LEXER *'")

    def __repr__(self):
        return f"<pcbnew.TEMPLATE_FIELDNAME; proxy of <Swig Object of type 'TEMPLATE_FIELDNAME *' at 0x{id(self):x}> >"


_LAYER_TYPE_NAMES = {0: "signal", 1: "power", 2: "mixed", 3: "jumper", 4: "auxiliary", 5: "front", 6: "back"}
_LAYER_TYPE_NUMBERS = {name: number for number, name in _LAYER_TYPE_NAMES.items()}


class LAYER(_Struct):
    _converters = {
        "m_name": _text,
        "m_userName": _text,
        "m_type": _int("LAYER", "m_type", "LAYER_T"),
        "m_visible": _bool("LAYER", "m_visible"),
        "m_number": _int("LAYER", "m_number"),
        "m_opposite": _int("LAYER", "m_opposite"),
    }

    def __init__(self):
        self.clear()

    def clear(self):
        self.m_name = ""
        self.m_userName = ""
        self.m_type = 0
        self.m_visible = True
        self.m_number = 0
        self.m_opposite = 0

    @staticmethod
    def ShowType(aType):
        if not isinstance(aType, int):
            raise TypeError("in method 'LAYER_ShowType', argument 1 of type 'LAYER_T'")
        return _LAYER_TYPE_NAMES.get(int(aType), "signal")

    @staticmethod
    def ParseType(aType):
        if not isinstance(aType, str):
            raise TypeError("in method 'LAYER_ParseType', argument 1 of type 'char const *'")
        return _LAYER_TYPE_NUMBERS.get(aType, -1)

    def __repr__(self):
        return f"<pcbnew.LAYER; proxy of <Swig Object of type 'LAYER *' at 0x{id(self):x}> >"


class _Vector3Field:
    def __init__(self, owner, field):
        self._owner = owner
        self._field = field

    def __set_name__(self, owner, name):
        self._slot = "_" + name

    def __get__(self, instance, owner=None):
        if instance is None:
            return self
        return instance.__dict__[self._slot]

    def __set__(self, instance, value):
        if not isinstance(value, VECTOR3D):
            raise TypeError(f"in method '{self._owner}_{self._field}_set', argument 2 of type 'VECTOR3D *'")
        target = instance.__dict__[self._slot]
        target.x, target.y, target.z = value.x, value.y, value.z


class FP_3DMODEL(_Struct):
    _converters = {
        "m_Filename": _text,
        "m_Opacity": _float("FP_3DMODEL", "m_Opacity"),
        "m_Show": _bool("FP_3DMODEL", "m_Show"),
    }
    m_Scale = _Vector3Field("FP_3DMODEL", "m_Scale")
    m_Rotation = _Vector3Field("FP_3DMODEL", "m_Rotation")
    m_Offset = _Vector3Field("FP_3DMODEL", "m_Offset")

    def __init__(self):
        self.__dict__["_m_Scale"] = VECTOR3D(1.0, 1.0, 1.0)
        self.__dict__["_m_Rotation"] = VECTOR3D(0.0, 0.0, 0.0)
        self.__dict__["_m_Offset"] = VECTOR3D(0.0, 0.0, 0.0)
        self.m_Opacity = 1.0
        self.m_Filename = ""
        self.m_Show = True

    def _state(self):
        return (self.m_Filename, self.m_Opacity, self.m_Show, self.m_Scale.Get(), self.m_Rotation.Get(), self.m_Offset.Get())

    def __eq__(self, other):
        if not isinstance(other, FP_3DMODEL):
            return NotImplemented
        return self._state() == other._state()

    def __ne__(self, other):
        result = self.__eq__(other)
        return result if result is NotImplemented else not result

    __hash__ = object.__hash__

    def __repr__(self):
        return f"<pcbnew.FP_3DMODEL; proxy of <Swig Object of type 'FP_3DMODEL *' at 0x{id(self):x}> >"


class UTILS_BOX3D:
    thisown = True

    def __init__(self):
        self._min = VECTOR3D()
        self._max = VECTOR3D()

    def Min(self):
        return self._min

    def Max(self):
        return self._max

    def GetCenter(self):
        return VECTOR3D((self._min.x + self._max.x) / 2, (self._min.y + self._max.y) / 2, (self._min.z + self._max.z) / 2)

    def GetSize(self):
        return VECTOR3D(self._max.x - self._min.x, self._max.y - self._min.y, self._max.z - self._min.z)

    def __repr__(self):
        return f"<pcbnew.UTILS_BOX3D; proxy of <Swig Object of type 'UTILS_BOX3D *' at 0x{id(self):x}> >"


def _optional_int(owner, field):
    def convert(value):
        if value is None:
            return None
        if isinstance(value, bool) or not isinstance(value, int):
            raise TypeError("Need an int or None")
        if not _INT_MIN <= value <= _INT_MAX:
            raise OverflowError(f"in method '{owner}_{field}_set', argument 2 of type 'int'")
        return int(value)

    return convert


class DRILL_PRECISION(_Struct):
    _converters = {
        "m_Lhs": _int("DRILL_PRECISION", "m_Lhs"),
        "m_Rhs": _int("DRILL_PRECISION", "m_Rhs"),
    }
    _prototypes = "Additional information:\nWrong number or type of arguments for overloaded function 'new_DRILL_PRECISION'.\n  Possible C/C++ prototypes are:\n    DRILL_PRECISION::DRILL_PRECISION(int,int)\n    DRILL_PRECISION::DRILL_PRECISION(int)\n    DRILL_PRECISION::DRILL_PRECISION()\n"

    def __init__(self, *arguments):
        if len(arguments) > 2:
            raise TypeError(f"new_DRILL_PRECISION expected at most 2 arguments, got {len(arguments)}\n" + self._prototypes)
        for position, argument in enumerate(arguments, 1):
            if not isinstance(argument, int):
                raise TypeError(f"in method 'new_DRILL_PRECISION', argument {position} of type 'int'\n" + self._prototypes)
        self.m_Lhs = arguments[0] if len(arguments) > 0 else 2
        self.m_Rhs = arguments[1] if len(arguments) > 1 else 4

    def GetPrecisionString(self):
        return f"{self.m_Lhs}:{self.m_Rhs}"

    def __repr__(self):
        return f"<pcbnew.DRILL_PRECISION; proxy of <Swig Object of type 'DRILL_PRECISION *' at 0x{id(self):x}> >"


class SwigPyObject:
    __slots__ = ("__type_name__", "_xy")

    def __init__(self, type_name):
        self.__type_name__ = type_name
        self._xy = None

    def __dir__(self):
        return [name for name in super().__dir__() if name != "_xy"]

    def acquire(self):
        return None

    def append(self, next_object):
        return None

    def disown(self):
        return None

    def next(self):
        return None

    def own(self):
        return False

    def __repr__(self):
        return f"<Swig Object of type '{self.__type_name__}' at 0x{id(self):x}>"


_B_CU = 2


def _copper_layer_lower_than(layer_a, layer_b):
    if layer_a == layer_b:
        return False
    if layer_a == _B_CU:
        return True
    if layer_b == _B_CU:
        return False
    return layer_a > layer_b


class DRILL_SPAN(_Struct):
    _converters = {
        "m_StartLayer": _int("DRILL_SPAN", "m_StartLayer", "PCB_LAYER_ID"),
        "m_EndLayer": _int("DRILL_SPAN", "m_EndLayer", "PCB_LAYER_ID"),
        "m_IsBackdrill": _bool("DRILL_SPAN", "m_IsBackdrill"),
        "m_IsNonPlatedFile": _bool("DRILL_SPAN", "m_IsNonPlatedFile"),
    }
    _prototypes = "Wrong number or type of arguments for overloaded function 'new_DRILL_SPAN'.\n  Possible C/C++ prototypes are:\n    DRILL_SPAN::DRILL_SPAN()\n    DRILL_SPAN::DRILL_SPAN(PCB_LAYER_ID,PCB_LAYER_ID,bool,bool)\n"

    def __init__(self, *arguments):
        if len(arguments) == 0:
            self.m_StartLayer, self.m_EndLayer, self.m_IsBackdrill, self.m_IsNonPlatedFile = 0, _B_CU, False, False
            return
        if len(arguments) != 4:
            raise TypeError(self._prototypes)
        start, end, backdrill, non_plated = arguments
        for position, layer in ((1, start), (2, end)):
            if not isinstance(layer, int):
                raise TypeError(f"in method 'new_DRILL_SPAN', argument {position} of type 'PCB_LAYER_ID'\nAdditional information:\n" + self._prototypes)
        for position, flag in ((3, backdrill), (4, non_plated)):
            if not isinstance(flag, bool):
                raise TypeError(f"in method 'new_DRILL_SPAN', argument {position} of type 'bool'\nAdditional information:\n" + self._prototypes)
        self.m_StartLayer, self.m_EndLayer, self.m_IsBackdrill, self.m_IsNonPlatedFile = int(start), int(end), backdrill, non_plated

    def TopLayer(self):
        return self.m_EndLayer if _copper_layer_lower_than(self.m_StartLayer, self.m_EndLayer) else self.m_StartLayer

    def BottomLayer(self):
        return self.m_StartLayer if _copper_layer_lower_than(self.m_StartLayer, self.m_EndLayer) else self.m_EndLayer

    def DrillStartLayer(self):
        return self.m_StartLayer

    def DrillEndLayer(self):
        return self.m_EndLayer

    def Pair(self):
        return SwigPyObject("std::pair< enum PCB_LAYER_ID,enum PCB_LAYER_ID > *")

    def __lt__(self, other):
        if not isinstance(other, DRILL_SPAN):
            return NotImplemented
        if self.TopLayer() != other.TopLayer():
            return self.TopLayer() < other.TopLayer()
        if self.BottomLayer() != other.BottomLayer():
            return self.BottomLayer() < other.BottomLayer()
        if self.m_IsBackdrill != other.m_IsBackdrill:
            return self.m_IsBackdrill and not other.m_IsBackdrill
        if self.m_IsNonPlatedFile != other.m_IsNonPlatedFile:
            return self.m_IsNonPlatedFile and not other.m_IsNonPlatedFile
        if self.m_StartLayer != other.m_StartLayer:
            return self.m_StartLayer < other.m_StartLayer
        return self.m_EndLayer < other.m_EndLayer

    def __repr__(self):
        return f"<pcbnew.DRILL_SPAN; proxy of <Swig Object of type 'DRILL_SPAN *' at 0x{id(self):x}> >"


class DRILL_TOOL(_Struct):
    _converters = {
        "m_Diameter": _int("DRILL_TOOL", "m_Diameter"),
        "m_TotalCount": _int("DRILL_TOOL", "m_TotalCount"),
        "m_OvalCount": _int("DRILL_TOOL", "m_OvalCount"),
        "m_Hole_NotPlated": _bool("DRILL_TOOL", "m_Hole_NotPlated"),
        "m_HoleAttribute": _int("DRILL_TOOL", "m_HoleAttribute", "HOLE_ATTRIBUTE"),
        "m_IsBackdrill": _bool("DRILL_TOOL", "m_IsBackdrill"),
        "m_HasPostMachining": _bool("DRILL_TOOL", "m_HasPostMachining"),
        "m_MinStubLength": _optional_int("DRILL_TOOL", "m_MinStubLength"),
        "m_MaxStubLength": _optional_int("DRILL_TOOL", "m_MaxStubLength"),
    }

    def __init__(self, aDiameter, a_NotPlated):
        if not isinstance(aDiameter, int):
            raise TypeError("in method 'new_DRILL_TOOL', argument 1 of type 'int'")
        if not isinstance(a_NotPlated, bool):
            raise TypeError("in method 'new_DRILL_TOOL', argument 2 of type 'bool'")
        self.m_TotalCount = 0
        self.m_OvalCount = 0
        self.m_Diameter = int(aDiameter)
        self.m_Hole_NotPlated = a_NotPlated
        self.m_HoleAttribute = 0
        self.m_IsBackdrill = False
        self.m_HasPostMachining = False
        self.m_MinStubLength = None
        self.m_MaxStubLength = None

    def __repr__(self):
        return f"<pcbnew.DRILL_TOOL; proxy of <Swig Object of type 'DRILL_TOOL *' at 0x{id(self):x}> >"


def _attach_extended_coordinates():
    from ._geometry import VECTOR2L

    VECTOR2L.ECOORD_MAX = SwigPyObject("VECTOR2_TRAITS< long long >::extended_type *")
    VECTOR2L.ECOORD_MIN = SwigPyObject("VECTOR2_TRAITS< long long >::extended_type *")
    VECTOR3D.ECOORD_MAX = SwigPyObject("VECTOR3_TRAITS< double >::extended_type *")
    VECTOR3D.ECOORD_MIN = SwigPyObject("VECTOR3_TRAITS< double >::extended_type *")


_attach_extended_coordinates()
