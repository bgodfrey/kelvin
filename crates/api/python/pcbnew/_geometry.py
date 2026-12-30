import math

from ._arc import vector_angle_degrees

from ._constants import DEGREES_T, RADIANS_T, TENTHS_OF_A_DEGREE_T
from ._swig import _swig_int

IU_PER_MM = 1000000
IU_PER_MILS = 25400


def _wrap(value, bits):
    value &= (1 << bits) - 1
    return value - (1 << bits) if value >> (bits - 1) else value


def KiROUND(value):
    magnitude = abs(float(value))
    whole = math.floor(magnitude)
    rounded = whole + 1 if magnitude - whole >= 0.5 else whole
    return int(rounded) if value >= 0 else -int(rounded)


def euclidean_norm(x, y, integral):
    if abs(x) == abs(y):
        value = abs(x) * 1.4142135623730951
    elif x == 0:
        value = abs(y)
    elif y == 0:
        value = abs(x)
    else:
        value = math.hypot(x, y)
    return KiROUND(value) if integral else float(value)


def _unit_type_error(name, value):
    return TypeError(f"{name}() expects int, float, wxPoint, wxSize, VECTOR2I or VECTOR2L, instead got type {type(value)}")


def ToMM(iu):
    if type(iu) in [int, float]:
        return float(iu) / float(IU_PER_MM)
    if type(iu) in [wxPoint, wxSize, VECTOR2I, VECTOR2L]:
        return tuple(map(ToMM, iu))
    raise _unit_type_error("ToMM", iu)


def FromMM(mm):
    if type(mm) in [int, float]:
        return int(float(mm) * float(IU_PER_MM))
    if type(mm) in [wxPoint, wxSize, VECTOR2I, VECTOR2L]:
        return tuple(map(FromMM, mm))
    raise _unit_type_error("FromMM", mm)


def ToMils(iu):
    if type(iu) in [int, float]:
        return float(iu) / float(IU_PER_MILS)
    if type(iu) in [wxPoint, wxSize, VECTOR2I, VECTOR2L]:
        return tuple(map(ToMils, iu))
    raise _unit_type_error("ToMils", iu)


def FromMils(mils):
    if type(mils) in [int, float]:
        return int(float(mils) * float(IU_PER_MILS))
    if type(mils) in [wxPoint, wxSize, VECTOR2I, VECTOR2L]:
        return tuple(map(FromMils, mils))
    raise _unit_type_error("FromMils", mils)


def PutOnGridMM(value, gridSizeMM):
    thresh = FromMM(gridSizeMM)
    return round(value / thresh) * thresh


def PutOnGridMils(value, gridSizeMils):
    thresh = FromMils(gridSizeMils)
    return round(value / thresh) * thresh


def _as_double(value):
    if isinstance(value, (int, float)):
        try:
            return float(value)
        except OverflowError:
            return None
    return None


def _llround(value):
    if not abs(value) <= 2**63:
        return 0
    if value == 2**63:
        return -(2**63)
    return KiROUND(value)


def _int32_round(value):
    return max(-(2**31), min(2**31 - 1, _llround(value)))


def _double_argument(value, method):
    number = _as_double(value)
    if number is None:
        error = OverflowError if isinstance(value, int) else TypeError
        raise error(f"in method '{method}', argument 1 of type 'double'")
    return number


def Mm2mils(aVal):
    """Mm2mils(double aVal) -> int"""
    return _int32_round(_double_argument(aVal, "Mm2mils") * 1000.0 / 25.4)


def Mils2mm(aVal):
    """Mils2mm(double aVal) -> int"""
    return _int32_round(_double_argument(aVal, "Mils2mm") * 25.4 / 1000.0)


def Mils2IU(aIuScale, mils):
    """Mils2IU(EDA_IU_SCALE aIuScale, int mils) -> int"""
    from ._units import EDA_IU_SCALE

    message = "in method 'Mils2IU', argument 1 of type 'EDA_IU_SCALE const &'"
    if aIuScale is None:
        raise ValueError(f"invalid null reference {message}")
    if not isinstance(aIuScale, EDA_IU_SCALE):
        raise TypeError(message)
    return aIuScale.MilsToIU(_swig_int(mils, "Mils2IU"))


def _swig_KiROUND(*args):
    """
    KiROUND(VECTOR2D const & vec) -> VECTOR2I
    KiROUND(double x, double y) -> VECTOR2I
    KiROUND(BOX2D const & aBoxD) -> BOX2I
    """
    if len(args) == 1:
        from ._structs import SwigPyObject

        point = args[0]
        if isinstance(point, SwigPyObject) and point.__type_name__ == "VECTOR2< double > *" and point._xy is not None:
            return VECTOR2I(*point._xy)
    numbers = [_as_double(value) for value in args]
    if len(numbers) != 2 or None in numbers:
        raise TypeError("Wrong number or type of arguments for overloaded function 'KiROUND'.")
    return VECTOR2I(*map(_int32_round, numbers))


_swig_KiROUND.__name__ = _swig_KiROUND.__qualname__ = "KiROUND"


def _coordinate(owner, axis, c_type, bits):
    field = "_" + axis
    low, high = -(1 << (bits - 1)), (1 << (bits - 1)) - 1
    name = f"{owner}_{axis}_set"

    def fget(self):
        return getattr(self, field)

    def fset(self, value):
        if isinstance(value, bool):
            value = int(value)
        if not isinstance(value, int):
            raise TypeError(f"in method '{name}', argument 2 of type '{c_type}'")
        if not low <= value <= high:
            raise OverflowError(f"in method '{name}', argument 2 of type '{c_type}'")
        setattr(self, field, value)

    return property(fget, fset)



class VECTOR2I:
    def __init__(self, *arguments):
        owner = f"new_{type(self).__name__}"
        if not arguments:
            self._x = self._y = 0
            return
        if len(arguments) == 1 and type(arguments[0]) is type(self):
            self._x, self._y = arguments[0].x, arguments[0].y
            return
        if len(arguments) != 2:
            raise TypeError(f"Wrong number or type of arguments for overloaded function '{owner}'.")
        low, high = -(1 << (self._BITS - 1)), (1 << (self._BITS - 1)) - 1
        values = []
        for position, value in enumerate(arguments, 1):
            if isinstance(value, bool):
                value = int(value)
            if not isinstance(value, int):
                raise TypeError(f"in method '{owner}', argument {position} of type '{self._C_TYPE}'")
            if not low <= value <= high:
                raise OverflowError(f"in method '{owner}', argument {position} of type '{self._C_TYPE}'")
            values.append(value)
        self._x, self._y = values

    def _make(self, x, y):
        return type(self)(x, y)

    def __eq__(self, other):
        return (self.x, self.y) == (other.x, other.y)

    def __ne__(self, other):
        return not self == other

    __hash__ = None

    def _squared(self):
        return self.x * self.x + self.y * self.y

    def __lt__(self, other):
        return self._squared() < other._squared()

    def __le__(self, other):
        return self._squared() <= other._squared()

    def __gt__(self, other):
        return self._squared() > other._squared()

    def __ge__(self, other):
        return self._squared() >= other._squared()

    def __len__(self):
        return 2

    def __getitem__(self, index):
        return (self.x, self.y)[index]

    def __setitem__(self, index, value):
        if not isinstance(self, _wxCoordinates):
            value = _swig_int(value, f"{type(self).__name__}_{'xy'[(0, 1)[index]]}_set", 2, self._C_TYPE)
        if (0, 1)[index] == 0:
            self._x = int(value)
        else:
            self._y = int(value)

    def __iter__(self):
        return iter((self.x, self.y))

    def __str__(self):
        return f"({self.x}, {self.y})"

    _BITS = 32
    _C_TYPE = "int"

    @classmethod
    def _checked(cls, x, y):
        low, high = -(1 << (cls._BITS - 1)), (1 << (cls._BITS - 1)) - 1
        for value in (x, y):
            if not low <= value <= high:
                raise OverflowError(f"in method 'new_{cls.__name__}', argument 1 of type '{cls._C_TYPE}'")
        return cls(x, y)

    @classmethod
    def _wrapped(cls, x, y):
        return cls(_wrap(x, cls._BITS), _wrap(y, cls._BITS))

    def __add__(self, other):
        return self._checked(self.x + other.x, self.y + other.y)

    def __sub__(self, other):
        return self._checked(self.x - other.x, self.y - other.y)

    def __neg__(self):
        return self._wrapped(-self.x, -self.y)

    def __truediv__(self, divisor):
        return self._make(KiROUND(self.x / divisor), KiROUND(self.y / divisor))

    __floordiv__ = None

    def __iadd__(self, other):
        self._x = _wrap(self._x + other.x, self._BITS)
        self._y = _wrap(self._y + other.y, self._BITS)
        return self

    def __isub__(self, other):
        self._x = _wrap(self._x - other.x, self._BITS)
        self._y = _wrap(self._y - other.y, self._BITS)
        return self

    def __repr__(self):
        return f"VECTOR2I({self.x}, {self.y})"

    def Get(self):
        return (self.x, self.y)

    def Set(self, x, y):
        if not isinstance(self, _wxCoordinates):
            method = f"{type(self).__name__}_Set"
            x = _wrap(_swig_int(x, method, 2, "long"), self._BITS)
            y = _wrap(_swig_int(y, method, 3, "long"), self._BITS)
        self._x, self._y = int(x), int(y)

    def Cross(self, other):
        return self.x * other.y - self.y * other.x

    def Dot(self, other):
        return self.x * other.x + self.y * other.y

    def SquaredEuclideanNorm(self):
        return self.x * self.x + self.y * self.y

    def EuclideanNorm(self):
        return euclidean_norm(self.x, self.y, True)

    def Distance(self, other):
        if type(other) is not VECTOR2L:
            raise TypeError("in method 'VECTOR2I_Distance', argument 2 of type 'VECTOR2< VECTOR2< int >::extended_type > const &'")
        return euclidean_norm(float(other.x - self.x), float(other.y - self.y), False)

    def SquaredDistance(self, other):
        return (self.x - other.x) ** 2 + (self.y - other.y) ** 2

    def Perpendicular(self):
        return self._make(-self.y, self.x)

    def Resize(self, length):
        if not isinstance(self, _wxCoordinates):
            length = _swig_int(length, f"{type(self).__name__}_Resize", 2, self._C_TYPE)
        if self.x == 0 and self.y == 0:
            return self._make(0, 0)
        length = int(length)
        if abs(self.x) == abs(self.y):
            new_x = new_y = abs(length) * math.sqrt(0.5)
        else:
            from ._seg import _rescale

            x_squared = self.x * self.x
            y_squared = self.y * self.y
            length_squared = x_squared + y_squared
            new_length_squared = length * length
            new_x = math.sqrt(_rescale(new_length_squared, x_squared, length_squared))
            new_y = math.sqrt(_rescale(new_length_squared, y_squared, length_squared))
        direction = (length > 0) - (length < 0)
        x = -KiROUND(new_x) if self.x < 0 else KiROUND(new_x)
        y = -KiROUND(new_y) if self.y < 0 else KiROUND(new_y)
        return self._make(x * direction, y * direction)

    def Format(self):
        return f"VECTOR2<int>({self.x}, {self.y})"

    def GetX(self):
        return self.x

    def GetY(self):
        return self.y

    def SetX(self, value):
        self._x = int(value)

    def SetY(self, value):
        self._y = int(value)


class VECTOR2L(VECTOR2I):
    _BITS = 64
    _C_TYPE = "long long"

    def __repr__(self):
        return f"VECTOR2L({self.x}, {self.y})"


def _wxint(value, owner, position):
    if isinstance(value, bool):
        return int(value)
    if isinstance(value, (int, float)):
        if isinstance(value, float) and not -(2.0**31) <= value < 2.0**31:
            return -(2**31)
        value = int(value)
        return value if -(2**31) <= value < 2**31 else -(2**31)
    raise TypeError(f"in method '{owner}', argument {position} of type 'int'")


class _wxCoordinates(VECTOR2I):
    def __init__(self, *arguments):
        if len(arguments) != 2:
            raise TypeError(f"Wrong number or type of arguments for overloaded function 'new_{type(self).__name__}'.")
        self._x = _wxint(arguments[0], f"new_{type(self).__name__}", 1)
        self._y = _wxint(arguments[1], f"new_{type(self).__name__}", 2)

    @classmethod
    def _checked(cls, x, y):
        return cls._wrapped(x, y)


class wxPoint(_wxCoordinates):
    def __add__(self, other):
        if not isinstance(other, wxPoint):
            return NotImplemented
        return self._wrapped(self.x + other.x, self.y + other.y)

    def __sub__(self, other):
        if not isinstance(other, wxPoint):
            return NotImplemented
        return self._wrapped(self.x - other.x, self.y - other.y)

    def __repr__(self):
        return f"wxPoint({self.x}, {self.y})"


class wxSize(_wxCoordinates):
    def __add__(self, other):
        return NotImplemented

    def __sub__(self, other):
        return NotImplemented

    def GetWidth(self):
        return self.x

    def GetHeight(self):
        return self.y

    def SetWidth(self, w):
        self.x = w

    def SetHeight(self, h):
        self.y = h

    def Scale(self, xscale, yscale):
        for position, value in ((2, xscale), (3, yscale)):
            if isinstance(value, bool) or not isinstance(value, (int, float)):
                raise TypeError(f"in method 'wxSize_Scale', argument {position} of type 'double'")
        return wxSize(int(self.x * xscale), int(self.y * yscale))

    def __repr__(self):
        return f"wxSize({self.x}, {self.y})"


for _owner, _class, _type, _bits in (("VECTOR2I", VECTOR2I, "int", 32), ("VECTOR2L", VECTOR2L, "long long", 64), ("wxPoint", wxPoint, "int", 32), ("wxSize", wxSize, "int", 32)):
    for _axis in "xy":
        setattr(_class, _axis, _coordinate(_owner, _axis, _type, _bits))


def VECTOR2I_MM(mmx, mmy):
    return VECTOR2I(FromMM(mmx), FromMM(mmy))


def VECTOR2I_Mils(mmx, mmy):
    return VECTOR2I(FromMils(mmx), FromMils(mmy))


def wxPointMM(mmx, mmy):
    return wxPoint(FromMM(mmx), FromMM(mmy))


def wxPointMils(mmx, mmy):
    return wxPoint(FromMils(mmx), FromMils(mmy))


def wxSizeMM(mmx, mmy):
    return wxSize(FromMM(mmx), FromMM(mmy))


def wxSizeMils(mmx, mmy):
    return wxSize(FromMils(mmx), FromMils(mmy))


_INT32_MAX = 2**31 - 1


class BOX2I:
    def __init__(self, origin=None, size=None):
        if origin is not None and isinstance(origin, (VECTOR2L, wxPoint, wxSize)):
            raise TypeError("in method 'new_BOX2I', argument 2 of type 'VECTOR2I const &'")
        self._origin = VECTOR2I(origin.x, origin.y) if origin is not None else VECTOR2I(0, 0)
        self._size = VECTOR2L(size.x, size.y) if size is not None else VECTOR2L(0, 0)
        self._valid = origin is not None
        if self._valid:
            self.Normalize()

    @staticmethod
    def ByCorners(corner_a, corner_b):
        box = BOX2I(corner_a, VECTOR2I(corner_b.x - corner_a.x, corner_b.y - corner_a.y))
        box.Normalize()
        return box

    @staticmethod
    def ByCenter(center, size):
        if not isinstance(size, VECTOR2L):
            raise TypeError("in method 'BOX2I_ByCenter', argument 2 of type 'BOX2< VECTOR2< int > >::SizeVec const &'")
        box = BOX2I(VECTOR2I(_wrap(center.x - size.x // 2, 32), _wrap(center.y - size.y // 2, 32)), size)
        box.Normalize()
        return box

    def _shift(self, dx, dy):
        self._origin._x = _wrap(self._origin._x + dx, 32)
        self._origin._y = _wrap(self._origin._y + dy, 32)

    def Normalize(self):
        if self._size.x < 0:
            self._shift(self._size.x, 0)
            self._size._x = -self._size.x
        if self._size.y < 0:
            self._shift(0, self._size.y)
            self._size._y = -self._size.y
        return self

    def IsValid(self):
        return self._valid

    def GetOrigin(self):
        return VECTOR2I(self._origin.x, self._origin.y)

    GetPosition = GetOrigin

    def GetSize(self):
        return VECTOR2L(self._size.x, self._size.y)

    def GetX(self):
        return self._origin.x

    def GetY(self):
        return self._origin.y

    def GetWidth(self):
        return self._size.x

    def GetHeight(self):
        return self._size.y

    def GetEnd(self):
        return VECTOR2I(self._origin.x + self._size.x, self._origin.y + self._size.y)

    def GetLeft(self):
        return self._origin.x

    def GetTop(self):
        return self._origin.y

    def GetRight(self):
        return self._origin.x + self._size.x

    def GetBottom(self):
        return self._origin.y + self._size.y

    def GetCenter(self):
        return VECTOR2I(self._origin.x + int(self._size.x / 2), self._origin.y + int(self._size.y / 2))

    Centre = GetCenter

    def GetArea(self):
        area = (self._size.x * self._size.y) & 0xFFFFFFFFFFFFFFFF
        return area - (1 << 64) if area >= (1 << 63) else area

    def GetSizeMax(self):
        return max(self._size.x, self._size.y)

    def SetOrigin(self, *args):
        self._origin = VECTOR2I(*args) if len(args) == 2 else VECTOR2I(args[0].x, args[0].y)
        self._valid = True

    def SetSize(self, *args):
        if len(args) == 1 and not isinstance(args[0], VECTOR2L):
            raise TypeError("in method 'BOX2I_SetSize', argument 2 of type 'BOX2< VECTOR2< int > >::SizeVec const &'")
        self._size = VECTOR2L(*args) if len(args) == 2 else VECTOR2L(args[0].x, args[0].y)
        self._valid = True

    def SetX(self, value):
        self._origin._x = BOX2I._int_argument(value, "SetX", 2)

    def SetY(self, value):
        self._origin._y = BOX2I._int_argument(value, "SetY", 2)

    def SetWidth(self, value):
        self._size._x = BOX2I._long_argument(value, "SetWidth", 2)
        self._valid = True

    def SetHeight(self, value):
        self._size._y = BOX2I._long_argument(value, "SetHeight", 2)
        self._valid = True

    def SetEnd(self, *args):
        end = VECTOR2I(*args) if len(args) == 2 else VECTOR2I(args[0].x, args[0].y)
        self._size = VECTOR2L(end.x - self._origin.x, end.y - self._origin.y)
        self._valid = True

    def Move(self, offset):
        self._shift(offset.x, offset.y)

    def Offset(self, *args):
        offset = VECTOR2I(*args) if len(args) == 2 else VECTOR2I(args[0].x, args[0].y)
        self._shift(offset.x, offset.y)

    def Contains(self, *args):
        if isinstance(args[0], BOX2I):
            other = args[0]
            return self.Contains(other.GetOrigin()) and self.Contains(other.GetEnd())
        point = VECTOR2I(*args) if len(args) == 2 else VECTOR2I(args[0].x, args[0].y)
        start, end = self.GetOrigin(), self.GetEnd()
        return min(start.x, end.x) <= point.x <= max(start.x, end.x) and min(start.y, end.y) <= point.y <= max(start.y, end.y)

    def Intersects(self, other, *_rest):
        a_start, a_end = self.GetOrigin(), self.GetEnd()
        b_start, b_end = other.GetOrigin(), other.GetEnd()
        return (
            max(min(a_start.x, a_end.x), min(b_start.x, b_end.x)) <= min(max(a_start.x, a_end.x), max(b_start.x, b_end.x))
            and max(min(a_start.y, a_end.y), min(b_start.y, b_end.y)) <= min(max(a_start.y, a_end.y), max(b_start.y, b_end.y))
        )

    def Inflate(self, dx, dy=None):
        dy = dx if dy is None else dy
        for axis, delta in (("_x", dx), ("_y", dy)):
            size = getattr(self._size, axis)
            position = getattr(self._origin, axis)
            twice = _wrap(2 * delta, 32)
            if size >= 0:
                if size < _wrap(-2 * delta, 32):
                    position = position + int(size / 2)
                    size = 0
                else:
                    position = _wrap(position - delta, 32)
                    size = _wrap(size + twice, 64)
            else:
                if size > twice:
                    position = position - int(size / 2)
                    size = 0
                else:
                    position = _wrap(position + delta, 32)
                    size = _wrap(size - twice, 64)
            if not -(2**31) <= position < 2**31:
                raise OverflowError("BOX2I.Inflate: the position leaves the range of int")
            setattr(self._origin, axis, position)
            setattr(self._size, axis, size)
        return self

    def GetInflated(self, dx, dy=None):
        box = BOX2I(self._origin, self._size)
        box._valid = self._valid
        return box.Inflate(dx, dy)

    def Merge(self, other):
        if isinstance(other, BOX2I):
            if not other._valid:
                return self
            if not self._valid:
                self._origin, self._size, self._valid = VECTOR2I(other._origin.x, other._origin.y), VECTOR2L(other._size.x, other._size.y), True
                return self
            self.Normalize()
            other = BOX2I(other._origin, other._size).Normalize()
            start_x, start_y = min(self._origin.x, other._origin.x), min(self._origin.y, other._origin.y)
            end_x, end_y = max(self.GetRight(), other.GetRight()), max(self.GetBottom(), other.GetBottom())
        else:
            if not self._valid:
                self._origin, self._size, self._valid = VECTOR2I(other.x, other.y), VECTOR2L(0, 0), True
                return self
            self.Normalize()
            start_x, start_y = min(self._origin.x, other.x), min(self._origin.y, other.y)
            end_x, end_y = max(self.GetRight(), other.x), max(self.GetBottom(), other.y)
        self._origin = VECTOR2I(_wrap(start_x, 32), _wrap(start_y, 32))
        self._size = VECTOR2L(end_x - start_x, end_y - start_y)
        return self

    def SetMaximum(self):
        self._origin = VECTOR2I(-_INT32_MAX, -_INT32_MAX)
        self._size = VECTOR2L(2 * _INT32_MAX, 2 * _INT32_MAX)
        self._valid = True

    def Diagonal(self):
        return self._size.EuclideanNorm()

    def SquaredDiagonal(self):
        return self._size.SquaredEuclideanNorm()

    def _squared_distance_to_point(self, point):
        x2 = self._origin.x + self._size.x
        y2 = self._origin.y + self._size.y
        xdiff = max(self._origin.x - point.x if point.x < self._origin.x else self._origin.x - x2, 0)
        ydiff = max(self._origin.y - point.y if point.y < self._origin.y else self._origin.y - y2, 0)
        return xdiff * xdiff + ydiff * ydiff

    def _squared_distance_to_box(self, box):
        total = 0
        if box._origin.x + box._size.x < self._origin.x:
            difference = box._origin.x + box._size.x - self._origin.x
            total += difference * difference
        elif box._origin.x > self._origin.x + self._size.x:
            difference = box._origin.x - self._size.x - self._origin.x
            total += difference * difference
        if box._origin.y + box._size.y < self._origin.y:
            difference = box._origin.y + box._size.y - self._origin.y
            total += difference * difference
        elif box._origin.y > self._origin.y + self._size.y:
            difference = box._origin.y - self._size.y - self._origin.y
            total += difference * difference
        return total

    def _distance_argument(self, method, arguments):
        if len(arguments) != 1:
            raise TypeError(f"Wrong number or type of arguments for overloaded function 'BOX2I_{method}'.")
        argument = arguments[0]
        if type(argument) is VECTOR2I:
            return self._squared_distance_to_point(argument)
        if isinstance(argument, BOX2I):
            return self._squared_distance_to_box(argument)
        if argument is None:
            raise TypeError(f"invalid null reference in method 'BOX2I_{method}', argument 2 of type 'BOX2< VECTOR2< int > > const &'")
        raise TypeError(f"in method 'BOX2I_{method}', argument 2 of type 'BOX2< VECTOR2< int > > const &'")

    def SquaredDistance(self, *arguments):
        return self._distance_argument("SquaredDistance", arguments)

    def Distance(self, *arguments):
        return int(math.sqrt(self._distance_argument("Distance", arguments)))

    def _copy(self):
        box = BOX2I(self._origin, self._size)
        box._valid = self._valid
        return box

    @staticmethod
    def _vector_argument(value, method, position):
        if type(value) is not VECTOR2I:
            raise TypeError(f"in method 'BOX2I_{method}', argument {position} of type 'VECTOR2< int > const &'")
        return value

    @staticmethod
    def _long_argument(value, method, position):
        if isinstance(value, bool):
            value = int(value)
        if not isinstance(value, int):
            raise TypeError(f"in method 'BOX2I_{method}', argument {position} of type 'BOX2< VECTOR2< int > >::size_type'")
        if not -(2**63) <= value < 2**63:
            raise OverflowError(f"in method 'BOX2I_{method}', argument {position} of type 'BOX2< VECTOR2< int > >::size_type'")
        return value

    @staticmethod
    def _int_argument(value, method, position):
        if not isinstance(value, int):
            raise TypeError(f"in method 'BOX2I_{method}', argument {position} of type 'int'")
        if not -(2**31) <= value < 2**31:
            raise OverflowError(f"in method 'BOX2I_{method}', argument {position} of type 'int'")
        return int(value)

    def NearestPoint(self, aPoint):
        BOX2I._vector_argument(aPoint, "NearestPoint", 2)
        me = self._copy().Normalize()
        return VECTOR2I(min(max(aPoint.x, me.GetLeft()), me.GetRight()), min(max(aPoint.y, me.GetTop()), me.GetBottom()))

    def FarthestPointTo(self, aPoint):
        BOX2I._vector_argument(aPoint, "FarthestPointTo", 2)
        me = self._copy().Normalize()
        center = me.GetCenter()
        farthest_x = me.GetRight() if aPoint.x < center.x else me.GetLeft()
        farthest_y = me.GetBottom() if aPoint.y < center.y else me.GetTop()
        return VECTOR2I(farthest_x, farthest_y)

    def IntersectsCircle(self, aCenter, aRadius):
        BOX2I._vector_argument(aCenter, "IntersectsCircle", 2)
        radius = BOX2I._int_argument(aRadius, "IntersectsCircle", 3)
        if not self._valid:
            return False
        closest = self.NearestPoint(aCenter)
        dx = float(aCenter.x) - closest.x
        dy = float(aCenter.y) - closest.y
        return dx * dx + dy * dy <= float(radius) * float(radius)

    def IntersectsCircleEdge(self, aCenter, aRadius, aWidth):
        BOX2I._vector_argument(aCenter, "IntersectsCircleEdge", 2)
        radius = BOX2I._int_argument(aRadius, "IntersectsCircleEdge", 3)
        width = BOX2I._int_argument(aWidth, "IntersectsCircleEdge", 4)
        if not self._valid:
            return False
        if not self.IntersectsCircle(aCenter, radius + math.trunc(width / 2)):
            return False
        farthest = self.FarthestPointTo(aCenter)
        fx = float(farthest.x) - aCenter.x
        fy = float(farthest.y) - aCenter.y
        inner = float(radius) - float(width) / 2
        return fx * fx + fy * fy > inner * inner

    def GetWithOffset(self, aMoveVector):
        BOX2I._vector_argument(aMoveVector, "GetWithOffset", 2)
        result = self._copy()
        result.Move(aMoveVector)
        return result

    def Intersect(self, aRect):
        if aRect is None:
            raise TypeError("invalid null reference in method 'BOX2I_Intersect', argument 2 of type 'BOX2< VECTOR2< int > > const &'")
        if not isinstance(aRect, BOX2I):
            raise TypeError("in method 'BOX2I_Intersect', argument 2 of type 'BOX2< VECTOR2< int > > const &'")
        me = self._copy().Normalize()
        rect = aRect._copy().Normalize()

        top_left_x = max(me._origin.x, rect._origin.x)
        top_left_y = max(me._origin.y, rect._origin.y)
        bottom_right_x = min(me._origin.x + me._size.x, rect._origin.x + rect._size.x)
        bottom_right_y = min(me._origin.y + me._size.y, rect._origin.y + rect._size.y)
        if top_left_x < bottom_right_x and top_left_y < bottom_right_y:
            return BOX2I(VECTOR2I(top_left_x, top_left_y), VECTOR2I(bottom_right_x - top_left_x, bottom_right_y - top_left_y))
        return BOX2I(VECTOR2I(0, 0), VECTOR2I(0, 0))

    def GetBoundingBoxRotated(self, aRotCenter, aAngle):
        BOX2I._vector_argument(aRotCenter, "GetBoundingBoxRotated", 2)
        if not isinstance(aAngle, EDA_ANGLE):
            raise TypeError("in method 'BOX2I_GetBoundingBoxRotated', argument 3 of type 'EDA_ANGLE const &'")
        from ._transform import rotate_point

        origin, end = self.GetOrigin(), self.GetEnd()
        corners = [(origin.x, origin.y), (origin.x, end.y), (end.x, end.y), (end.x, origin.y)]
        rotated = [rotate_point(x, y, aRotCenter.x, aRotCenter.y, aAngle.AsDegrees()) for x, y in corners]
        start = VECTOR2I(min(x for x, _ in rotated), min(y for _, y in rotated))
        finish = VECTOR2I(max(x for x, _ in rotated), max(y for _, y in rotated))
        return BOX2I(start, VECTOR2I(finish.x - start.x, finish.y - start.y))

    def Format(self):
        return f"origin: ({self._origin.x}, {self._origin.y}) size: ({self._size.x}, {self._size.y})"

    def __eq__(self, other):
        return isinstance(other, BOX2I) and (self._origin, self._size) == (other._origin, other._size)

    def __repr__(self):
        return f"BOX2I({self._origin.x}, {self._origin.y}, {self._size.x}, {self._size.y})"


class wxRect:
    def __init__(self, *arguments):
        if not arguments:
            values = (0, 0, 0, 0)
        elif len(arguments) == 4:
            values = tuple(_rect_int(value, "x") for value in arguments)
        elif len(arguments) == 1 and isinstance(arguments[0], wxSize):
            values = (0, 0, arguments[0].x, arguments[0].y)
        elif len(arguments) == 2 and isinstance(arguments[0], wxPoint) and isinstance(arguments[1], wxSize):
            values = (arguments[0].x, arguments[0].y, arguments[1].x, arguments[1].y)
        elif len(arguments) == 2 and isinstance(arguments[0], wxPoint) and isinstance(arguments[1], wxPoint):
            first, second = arguments
            values = (min(first.x, second.x), min(first.y, second.y), abs(second.x - first.x) + 1, abs(second.y - first.y) + 1)
        else:
            raise TypeError("Wrong number or type of arguments for overloaded function 'new_wxRect'.")
        self._x, self._y, self._width, self._height = values

    def GetX(self):
        return self.x

    def GetY(self):
        return self.y

    def GetWidth(self):
        return self.width

    def GetHeight(self):
        return self.height

    def Get(self):
        return (self.x, self.y, self.width, self.height)

    def GetPosition(self):
        return wxPoint(self.x, self.y)

    def SetPosition(self, p):
        if not isinstance(p, wxPoint):
            raise TypeError("in method 'wxRect_SetPosition', argument 2 of type 'wxPoint const &'")
        self._x, self._y = p.x, p.y

    def SetX(self, xx):
        self.x = xx

    def SetY(self, yy):
        self.y = yy

    def SetWidth(self, w):
        self.width = w

    def SetHeight(self, h):
        self.height = h


def _rect_int(value, field):
    if isinstance(value, bool):
        return int(value)
    if not isinstance(value, int):
        raise TypeError("in method 'new_wxRect', argument 1 of type 'int'")
    if not -(1 << 31) <= value < (1 << 31):
        raise OverflowError("in method 'new_wxRect', argument 1 of type 'int'")
    return value


for _field in ("x", "y", "width", "height"):
    setattr(wxRect, _field, _coordinate("wxRect", _field, "int", 32))


def wxRectMM(x, y, wx, wy):
    return wxRect(int(FromMM(x)), int(FromMM(y)), int(FromMM(wx)), int(FromMM(wy)))


def wxRectMils(x, y, wx, wy):
    return wxRect(int(FromMils(x)), int(FromMils(y)), int(FromMils(wx)), int(FromMils(wy)))


class EDA_ANGLE:
    DEGREES_TO_RADIANS = math.pi / 180.0

    def __init__(self, value=0, unit=DEGREES_T):
        if isinstance(value, EDA_ANGLE):
            self._degrees = value._degrees
            return
        if isinstance(value, VECTOR2I):
            self._degrees = vector_angle_degrees(value.x, value.y)
            return
        value = float(value)
        if unit == RADIANS_T:
            self._degrees = value / (math.pi / 180.0)
        elif unit == TENTHS_OF_A_DEGREE_T:
            self._degrees = value / 10.0
        else:
            self._degrees = value

    @staticmethod
    def _radians_argument(value, method, position):
        if not isinstance(value, (int, float)):
            raise TypeError(f"in method 'EDA_ANGLE_{method}', argument {position} of type 'double'")
        return float(value)

    @staticmethod
    def Arccos(x):
        x = EDA_ANGLE._radians_argument(x, "Arccos", 1)
        return EDA_ANGLE(math.acos(x) if -1.0 <= x <= 1.0 else math.nan, RADIANS_T)

    @staticmethod
    def Arcsin(x):
        x = EDA_ANGLE._radians_argument(x, "Arcsin", 1)
        return EDA_ANGLE(math.asin(x) if -1.0 <= x <= 1.0 else math.nan, RADIANS_T)

    @staticmethod
    def Arctan(x):
        return EDA_ANGLE(math.atan(EDA_ANGLE._radians_argument(x, "Arctan", 1)), RADIANS_T)

    @staticmethod
    def Arctan2(y, x):
        y = EDA_ANGLE._radians_argument(y, "Arctan2", 1)
        x = EDA_ANGLE._radians_argument(x, "Arctan2", 2)
        return EDA_ANGLE(math.atan2(y, x), RADIANS_T)

    def AsDegrees(self):
        return self._degrees

    def AsRadians(self):
        return math.radians(self._degrees)

    def AsTenthsOfADegree(self):
        return KiROUND(self._degrees * 10.0)

    def IsZero(self):
        return self._degrees == 0.0

    def IsCardinal(self):
        return self._degrees % 90.0 == 0.0

    def IsCardinal90(self):
        return self._degrees % 180.0 == 90.0

    def IsHorizontal(self):
        return self._degrees % 180.0 == 0.0

    def IsVertical(self):
        return self._degrees % 180.0 == 90.0

    def IsParallelTo(self, other):
        return (self._degrees - other._degrees) % 180.0 == 0.0

    def Sin(self):
        return math.sin(self.AsRadians())

    def Cos(self):
        return math.cos(self.AsRadians())

    def Tan(self):
        return math.tan(self.AsRadians())

    def Invert(self):
        self._degrees = -self._degrees
        return self

    def Normalize(self):
        while self._degrees < 0.0:
            self._degrees += 360.0
        while self._degrees >= 360.0:
            self._degrees -= 360.0
        return self

    def Normalized(self):
        return EDA_ANGLE(self._degrees).Normalize()

    def NormalizeNegative(self):
        while self._degrees <= -360.0:
            self._degrees += 360.0
        while self._degrees > 0.0:
            self._degrees -= 360.0
        return self

    def Normalize90(self):
        while self._degrees < -90.0:
            self._degrees += 180.0
        while self._degrees > 90.0:
            self._degrees -= 180.0
        return self

    def Normalize180(self):
        while self._degrees <= -180.0:
            self._degrees += 360.0
        while self._degrees > 180.0:
            self._degrees -= 360.0
        return self

    def Normalize720(self):
        while self._degrees < -360.0:
            self._degrees += 360.0
        while self._degrees >= 360.0:
            self._degrees -= 360.0
        return self

    def Round(self, digits):
        scale = 10.0 ** digits
        self._degrees = KiROUND(self._degrees * scale) / scale
        return self

    def KeepUpright(self):
        return self.Normalize().__class__(self._degrees if self._degrees <= 90.0 or self._degrees > 270.0 else self._degrees - 180.0)

    def __eq__(self, other):
        return isinstance(other, EDA_ANGLE) and self._degrees == other._degrees

    def __add__(self, other):
        return EDA_ANGLE(self._degrees + other._degrees)

    def __sub__(self, other):
        return EDA_ANGLE(self._degrees - other._degrees)

    def __neg__(self):
        return EDA_ANGLE(-self._degrees)

    def __mul__(self, factor):
        return EDA_ANGLE(self._degrees * factor)

    __rmul__ = __mul__

    def __truediv__(self, divisor):
        return EDA_ANGLE(self._degrees / divisor)

    def __abs__(self):
        return EDA_ANGLE(abs(self._degrees))

    def __lt__(self, other):
        return self._degrees < other._degrees

    def __le__(self, other):
        return self._degrees <= other._degrees

    def __gt__(self, other):
        return self._degrees > other._degrees

    def __ge__(self, other):
        return self._degrees >= other._degrees

    def __repr__(self):
        return f"EDA_ANGLE({self._degrees})"


ANGLE_0 = EDA_ANGLE(0)
ANGLE_90 = EDA_ANGLE(90)
ANGLE_180 = EDA_ANGLE(180)
ANGLE_270 = EDA_ANGLE(270)
ANGLE_360 = EDA_ANGLE(360)
ANGLE_45 = EDA_ANGLE(45)
ANGLE_135 = EDA_ANGLE(135)
ANGLE_HORIZONTAL = EDA_ANGLE(0)
ANGLE_VERTICAL = EDA_ANGLE(90)
FULL_CIRCLE = EDA_ANGLE(360)
