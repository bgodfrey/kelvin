import math
import re
from ._color import COLOR4D
from ._items import *
from ._eda_shape import EDA_SHAPE
from ._eda_text_set import EDA_TEXT_SET
from ._eda_text_set import levenshtein as _levenshtein
from ._textbox_set import TEXTBOX_SET
from ._dimension_set import ALIGNED_SET, DIMENSION_SET, LEADER_SET, ORTHOGONAL_SET, RADIAL_SET, new_dimension_message
from ._item_reads import SHAPE_FRIENDLY_NAMES


SHAPE_NAMES = {"segment": "Line", "rectangle": "Rect", "arc": "Arc", "circle": "Circle", "bezier": "Bezier Curve", "polygon": "Polygon"}


class PCB_SHAPE(SHAPE_VIEW, EDA_SHAPE, BOARD_CONNECTED_ITEM, SOLDER_MASK_READS):
    _class_name = "PCB_SHAPE"
    _type = C.PCB_SHAPE_T
    _mask_field = 7
    IsOnLayer = SOLDER_MASK_READS._is_on_layer
    Serialize = BOARD_CONNECTED_ITEM.Serialize
    Deserialize = BOARD_CONNECTED_ITEM.Deserialize

    def TransformShapeToPolygon(self, aBuffer, aLayer, aClearance, aError, aErrorLoc, ignoreLineWidth=False):
        if not ignoreLineWidth:
            return BOARD_CONNECTED_ITEM.TransformShapeToPolygon(self, aBuffer, aLayer, aClearance, aError, aErrorLoc)
        return EDA_SHAPE.TransformShapeToPolygon(self, aBuffer, aClearance, aError, aErrorLoc, True, False)

    def _unpooled_bounding_box(self):
        from ._shape_engine import session

        state = self._ks_peek()
        if state is not None and state["kind"] == C.SHAPE_T_BEZIER:
            half = max(0, self.GetWidth()) // 2
            points = state["bezier_points"]
            low = VECTOR2I(min((point.x for point in points), default=0) - half, min((point.y for point in points), default=0) - half)
            high = VECTOR2I(max((point.x for point in points), default=0) + half, max((point.y for point in points), default=0) + half)
            return BOX2I(low, VECTOR2I(high.x - low.x, high.y - low.y))
        arguments = {"data": self._proto.SerializeToString().hex()}
        if state is not None and state["kind"] == C.SHAPE_T_ARC:
            arguments["arc_center"] = [state["center"].x, state["center"].y]
        answer = session().query("shape.bounding_box", **arguments)
        return BOX2I(VECTOR2I(answer["x"], answer["y"]), VECTOR2I(answer["width"], answer["height"]))

    def HasLineStroke(self):
        return True

    def IsConnected(self):
        from ._layer_ids import IsCopperLayer

        return IsCopperLayer(self.GetLayer())

    def GetFriendlyName(self):
        return SHAPE_FRIENDLY_NAMES.get(self._proto.shape.WhichOneof("geometry"), "Unrecognized")

    def GetFocusPosition(self):
        return self.GetCenter()

    def GetShapeStr(self):
        return SHAPE_NAMES.get(self._proto.shape.WhichOneof("geometry"), "??")

    def GetConnectionPoints(self):
        if self.IsSolidFill():
            return (self.GetCenter(),)
        which = self._proto.shape.WhichOneof("geometry")
        if which == "circle":
            center, radius = self.GetCenter(), self.GetRadius()
            return tuple(VECTOR2I(center.x + dx, center.y + dy) for dx, dy in ((0, radius), (radius, 0), (0, -radius), (-radius, 0)))
        if which == "arc":
            return (self.GetArcMid(), self.GetStart(), self.GetEnd())
        if which == "polygon":
            return tuple(point for outline, _ in self.GetPolyShape()._outlines for point in outline._points)
        if which == "rectangle":
            return tuple(self.GetRectCorners())
        return (self.GetStart(), self.GetEnd())

    def __init__(self, message=None, board=None, shape_type=None):
        parent = None
        if message is not None and not hasattr(message, "DESCRIPTOR"):
            shape_type = board if shape_type is None else shape_type
            board, message = message, None
        from ._items import FOOTPRINT

        if isinstance(board, FOOTPRINT):
            parent, board = board, None
        super().__init__(message, board)
        if parent is not None:
            self._parent = parent
        if shape_type is not None:
            self.SetShape(shape_type)

    @classmethod
    def _new_message(cls):
        message = proto.BoardGraphicShape()
        message.layer = layer_to_proto(C.F_Cu)
        message.shape.segment.SetInParent()
        message.shape.attributes.stroke.width.value_nm = 100000
        return message

    def GetParentFootprint(self):
        parent = getattr(self, "_parent", None)
        from ._items import FOOTPRINT

        return parent if isinstance(parent, FOOTPRINT) else None


HORIZONTAL_TO_KICAD = {0: C.GR_TEXT_H_ALIGN_CENTER, 1: C.GR_TEXT_H_ALIGN_LEFT, 2: C.GR_TEXT_H_ALIGN_CENTER, 3: C.GR_TEXT_H_ALIGN_RIGHT, 4: C.GR_TEXT_H_ALIGN_INDETERMINATE}
VERTICAL_TO_KICAD = {0: C.GR_TEXT_V_ALIGN_CENTER, 1: C.GR_TEXT_V_ALIGN_TOP, 2: C.GR_TEXT_V_ALIGN_CENTER, 3: C.GR_TEXT_V_ALIGN_BOTTOM, 4: C.GR_TEXT_V_ALIGN_INDETERMINATE}
HORIZONTAL_FROM_KICAD = {value: key for key, value in HORIZONTAL_TO_KICAD.items() if key != 0}
VERTICAL_FROM_KICAD = {value: key for key, value in VERTICAL_TO_KICAD.items() if key != 0}


class TEXT_ATTRIBUTES:
    def __init__(self, aFont=None):
        if aFont is not None:
            raise TypeError("in method 'new_TEXT_ATTRIBUTES', argument 1 of type 'KIFONT::FONT *'")
        self._proto = base.TextAttributes()
        self._proto.line_spacing = 1.0
        self._extra = {"color": None, "hover": False, "stored": 0}

    @classmethod
    def _wrap(cls, message, extra=None):
        attributes = cls()
        attributes._proto.CopyFrom(message)
        if extra is not None:
            attributes._extra = dict(extra)
        return attributes

    @property
    def m_Color(self):
        from ._color import COLOR4D

        color = self._extra["color"]
        return COLOR4D(color.r, color.g, color.b, color.a) if color is not None else COLOR4D()

    @m_Color.setter
    def m_Color(self, value):
        self._extra["color"] = value

    @property
    def m_Font(self):
        return None

    @property
    def m_Hover(self):
        return self._extra["hover"]

    @m_Hover.setter
    def m_Hover(self, value):
        self._extra["hover"] = bool(value)

    @property
    def m_LineSpacing(self):
        return self._proto.line_spacing

    @m_LineSpacing.setter
    def m_LineSpacing(self, value):
        self._proto.line_spacing = float(value)

    @property
    def m_StoredStrokeWidth(self):
        return self._extra["stored"]

    @m_StoredStrokeWidth.setter
    def m_StoredStrokeWidth(self, value):
        self._extra["stored"] = int(value)

    def Compare(self, aRhs):
        if not isinstance(aRhs, TEXT_ATTRIBUTES):
            raise TypeError("in method 'TEXT_ATTRIBUTES_Compare', argument 2 of type 'TEXT_ATTRIBUTES const &'")
        for left, right in (
            (self._proto.font_name, aRhs._proto.font_name),
            (self._proto.size.x_nm, aRhs._proto.size.x_nm),
            (self._proto.size.y_nm, aRhs._proto.size.y_nm),
            (self._proto.stroke_width.value_nm, aRhs._proto.stroke_width.value_nm),
        ):
            if left != right:
                return (-1 if left < right else 1) if isinstance(left, str) else left - right
        for left, right in ((self._proto.angle.value_degrees, aRhs._proto.angle.value_degrees), (self._proto.line_spacing, aRhs._proto.line_spacing)):
            if left != right:
                return -1 if left < right else 1
        for left, right in (
            (self.m_Halign, aRhs.m_Halign),
            (self.m_Valign, aRhs.m_Valign),
            (int(self.m_Italic), int(aRhs.m_Italic)),
            (int(self.m_Bold), int(aRhs.m_Bold)),
            (int(self.m_Underlined), int(aRhs.m_Underlined)),
        ):
            if left != right:
                return left - right
        result = self.m_Color.Compare(aRhs.m_Color)
        if result:
            return result
        for left, right in ((int(self.m_Mirrored), int(aRhs.m_Mirrored)), (int(self.m_Multiline), int(aRhs.m_Multiline)), (int(self.m_KeepUpright), int(aRhs.m_KeepUpright))):
            if left != right:
                return left - right
        return 0

    @property
    def m_Angle(self):
        return EDA_ANGLE(self._proto.angle.value_degrees)

    @m_Angle.setter
    def m_Angle(self, value):
        self._proto.angle.value_degrees = value.AsDegrees()

    @property
    def m_Size(self):
        return vector(self._proto.size)

    @m_Size.setter
    def m_Size(self, value):
        self._proto.size.x_nm, self._proto.size.y_nm = value.x, value.y

    @property
    def m_StrokeWidth(self):
        return self._proto.stroke_width.value_nm

    @m_StrokeWidth.setter
    def m_StrokeWidth(self, value):
        self._proto.stroke_width.value_nm = value

    @property
    def m_Halign(self):
        return HORIZONTAL_TO_KICAD[self._proto.horizontal_alignment]

    @m_Halign.setter
    def m_Halign(self, value):
        self._proto.horizontal_alignment = HORIZONTAL_FROM_KICAD[int(value)]

    @property
    def m_Valign(self):
        return VERTICAL_TO_KICAD[self._proto.vertical_alignment]

    @m_Valign.setter
    def m_Valign(self, value):
        self._proto.vertical_alignment = VERTICAL_FROM_KICAD[int(value)]

    @property
    def m_Italic(self):
        return self._proto.italic

    @m_Italic.setter
    def m_Italic(self, value):
        self._proto.italic = bool(value)

    @property
    def m_Bold(self):
        return self._proto.bold

    @m_Bold.setter
    def m_Bold(self, value):
        self._proto.bold = bool(value)

    @property
    def m_Underlined(self):
        return self._proto.underlined

    @m_Underlined.setter
    def m_Underlined(self, value):
        self._proto.underlined = bool(value)

    @property
    def m_Mirrored(self):
        return self._proto.mirrored

    @m_Mirrored.setter
    def m_Mirrored(self, value):
        self._proto.mirrored = bool(value)

    @property
    def m_Multiline(self):
        return self._proto.multiline

    @m_Multiline.setter
    def m_Multiline(self, value):
        self._proto.multiline = bool(value)

    @property
    def m_KeepUpright(self):
        return self._proto.keep_upright

    @m_KeepUpright.setter
    def m_KeepUpright(self, value):
        self._proto.keep_upright = bool(value)


class EDA_TEXT(EDA_TEXT_SET):
    def GetText(self):
        return self._text_proto.text

    def GetShownText(self, allow_extra_text=True, depth=0):
        from ._textvars import shown_text

        return shown_text(self._board, self.GetParentFootprint(), self, depth)

    def GetDrawRotation(self):
        rotation = self._text_proto.attributes.angle.value_degrees
        if self.GetParentFootprint() is not None and self.IsKeepUpright():
            while rotation > 90:
                rotation -= 180
            while rotation <= -90:
                rotation += 180
        else:
            rotation = normalize_degrees(rotation)
        return EDA_ANGLE(rotation)

    def GetEffectiveTextShape(self, aTriangulate=True, aBBox=None, aAngle=None):
        from ._shape import SHAPE_COMPOUND, SHAPE_SEGMENT

        if not isinstance(aTriangulate, bool):
            raise TypeError("in method 'EDA_TEXT_GetEffectiveTextShape', argument 2 of type 'bool'")
        if aBBox is not None and not isinstance(aBBox, BOX2I):
            raise TypeError("in method 'EDA_TEXT_GetEffectiveTextShape', argument 3 of type 'BOX2I const &'")
        if aAngle is not None and not isinstance(aAngle, EDA_ANGLE):
            raise TypeError("in method 'EDA_TEXT_GetEffectiveTextShape', argument 4 of type 'EDA_ANGLE const &'")
        session = getattr(self._board, "_session", None)
        if session is None:
            raise RuntimeError("GetEffectiveTextShape needs a board session")
        text = self._text_message()
        if aBBox is not None and aBBox.GetWidth():
            centre = aBBox.GetCenter()
            text.position.x_nm, text.position.y_nm = centre.x, centre.y
            text.attributes.horizontal_alignment = HORIZONTAL_FROM_KICAD[C.GR_TEXT_H_ALIGN_CENTER]
            text.attributes.vertical_alignment = VERTICAL_FROM_KICAD[C.GR_TEXT_V_ALIGN_CENTER]
            text.attributes.angle.value_degrees = (aAngle if aAngle is not None else EDA_ANGLE(0)).AsDegrees()
        else:
            text.attributes.angle.value_degrees = self.GetDrawRotation().AsDegrees()
        text.text = self.GetShownText(True)
        shapes = []
        for shape in session.text_shapes(text).shapes:
            segment = shape.segment
            shapes.append(
                SHAPE_SEGMENT(
                    VECTOR2I(segment.start.x_nm, segment.start.y_nm),
                    VECTOR2I(segment.end.x_nm, segment.end.y_nm),
                    shape.attributes.stroke.width.value_nm,
                )
            )
        return SHAPE_COMPOUND._from(shapes)

    def SetText(self, text):
        self._text_proto.text = text
        self._touch()

    def GetTextAngle(self):
        return EDA_ANGLE(self._text_proto.attributes.angle.value_degrees)

    def GetTextAngleDegrees(self):
        return self._text_proto.attributes.angle.value_degrees

    def GetTextHeight(self):
        return self._text_proto.attributes.size.y_nm

    def GetTextWidth(self):
        return self._text_proto.attributes.size.x_nm

    def GetTextThickness(self):
        return self._text_proto.attributes.stroke_width.value_nm

    def IsVisible(self):
        return self._text_proto.attributes.visible

    def IsKeepUpright(self):
        return self._text_proto.attributes.keep_upright

    def SetKeepUpright(self, value):
        self._text_proto.attributes.keep_upright = bool(value)
        self._touch()

    def GetHorizJustify(self):
        return HORIZONTAL_TO_KICAD[self._text_proto.attributes.horizontal_alignment]

    def GetVertJustify(self):
        return VERTICAL_TO_KICAD[self._text_proto.attributes.vertical_alignment]

    def SetHorizJustify(self, value):
        self._text_proto.attributes.horizontal_alignment = HORIZONTAL_FROM_KICAD[int(value)]
        self._touch()

    def SetVertJustify(self, value):
        self._text_proto.attributes.vertical_alignment = VERTICAL_FROM_KICAD[int(value)]
        self._touch()

    def SetTextAngle(self, angle):
        self._text_proto.attributes.angle.value_degrees = angle.AsDegrees()
        self._touch()

    def SetTextAngleDegrees(self, degrees):
        self._text_proto.attributes.angle.value_degrees = float(degrees)
        self._touch()

    def GetAttributes(self):
        return TEXT_ATTRIBUTES._wrap(self._text_proto.attributes)

    def SetAttributes(self, source, set_position=True):
        if isinstance(source, TEXT_ATTRIBUTES):
            self._text_proto.attributes.CopyFrom(source._proto)
        else:
            self._text_proto.attributes.CopyFrom(source._text_proto.attributes)
            if set_position:
                self._text_proto.position.CopyFrom(source._text_proto.position)
        self._touch()

    def IsMirrored(self):
        return self._text_proto.attributes.mirrored

    def SetMirrored(self, value):
        self._text_proto.attributes.mirrored = bool(value)
        self._touch()

    def IsItalic(self):
        return self._text_proto.attributes.italic

    def IsBold(self):
        return self._text_proto.attributes.bold

    def GetTextSize(self):
        return VECTOR2I(self._text_proto.attributes.size.x_nm, self._text_proto.attributes.size.y_nm)

    def SetTextSize(self, size):
        self._text_proto.attributes.size.x_nm = int(size.x)
        self._text_proto.attributes.size.y_nm = int(size.y)
        self._touch()

    def SetTextWidth(self, width):
        self._text_proto.attributes.size.x_nm = int(width)
        self._touch()

    def SetTextHeight(self, height):
        self._text_proto.attributes.size.y_nm = int(height)
        self._touch()

    def SetTextThickness(self, thickness):
        self._text_proto.attributes.stroke_width.value_nm = int(thickness)
        self._touch()

    def GetTextPos(self):
        return self.GetPosition()

    def SetTextPos(self, position):
        self.SetPosition(position)

    def SetTextX(self, x):
        self._text_proto.position.x_nm = int(x)
        self._touch()

    def SetTextY(self, y):
        self._text_proto.position.y_nm = int(y)
        self._touch()

    def Offset(self, offset):
        self._text_proto.position.x_nm += int(offset.x)
        self._text_proto.position.y_nm += int(offset.y)
        self._touch()

    def SetItalic(self, value):
        self._text_proto.attributes.italic = bool(value)
        self._touch()

    def SetItalicFlag(self, value):
        self.SetItalic(value)

    def SetBold(self, value):
        attributes = self._text_proto.attributes
        value = bool(value)
        if attributes.bold != value and attributes.font_name in ("", "KiCad Font"):
            size = min(attributes.size.x_nm, attributes.size.y_nm)
            if value:
                self._stored_stroke = attributes.stroke_width.value_nm
                attributes.stroke_width.value_nm = int(size / 5.0 + 0.5)
            elif getattr(self, "_stored_stroke", 0):
                attributes.stroke_width.value_nm = self._stored_stroke
            else:
                attributes.stroke_width.value_nm = int(size / 8.0 + 0.5)
                self._stored_stroke = attributes.stroke_width.value_nm
        attributes.bold = value
        self._touch()

    def SetBoldFlag(self, value):
        self.SetBold(value)

    def SetVisible(self, value):
        self._text_proto.attributes.visible = bool(value)
        self._touch()

    def GetLineSpacing(self):
        return self._text_proto.attributes.line_spacing

    def SetLineSpacing(self, spacing):
        self._text_proto.attributes.line_spacing = float(spacing)
        self._touch()

    def IsMultilineAllowed(self):
        return self._text_proto.attributes.multiline

    def SetMultilineAllowed(self, value):
        self._text_proto.attributes.multiline = bool(value)
        self._touch()

    def HasTextVars(self):
        return "${" in self.GetText()

    def GetAutoThickness(self):
        return self.GetTextThickness() == 0

    def GetEffectiveTextPenWidth(self, aDefaultPenWidth=0):
        pen_width = self.GetTextThickness()
        if pen_width <= 1:
            pen_width = aDefaultPenWidth
            if self.IsBold():
                pen_width = KiROUND(self.GetTextWidth() / 5.0)
            elif pen_width <= 1:
                pen_width = KiROUND(self.GetTextWidth() / 8.0)
        size = self.GetTextSize()
        return min(pen_width, KiROUND(float(min(abs(size.x), abs(size.y))) * 0.25))

    def GetTextThicknessProperty(self):
        return self.GetEffectiveTextPenWidth() if self.GetAutoThickness() else self.GetTextThickness()

    def GetFontName(self):
        return self._text_proto.attributes.font_name

    def GetFontProp(self):
        return self._text_proto.attributes.font_name or "KiCad Font"

    def IsDefaultFormatting(self):
        return (
            not self.IsMirrored()
            and self.GetHorizJustify() == C.GR_TEXT_H_ALIGN_CENTER
            and self.GetVertJustify() == C.GR_TEXT_V_ALIGN_CENTER
            and self.GetAutoThickness()
            and not self.IsItalic()
            and not self.IsBold()
            and not self.IsMultilineAllowed()
            and not self.GetFontName()
        )

    def GetTextStyleName(self):
        return ("Normal", "Italic", "Bold", "Bold+Italic")[(1 if self.IsItalic() else 0) + (2 if self.IsBold() else 0)]

    def HasHyperlink(self):
        return bool(self._text_proto.hyperlink)

    def GetHyperlink(self):
        return self._text_proto.hyperlink

    def GetDrawPos(self):
        return self.GetTextPos()

    @staticmethod
    def MapHorizJustify(aHorizJustify):
        return max(C.GR_TEXT_H_ALIGN_LEFT, min(C.GR_TEXT_H_ALIGN_RIGHT, aHorizJustify))

    @staticmethod
    def MapVertJustify(aVertJustify):
        return max(C.GR_TEXT_V_ALIGN_TOP, min(C.GR_TEXT_V_ALIGN_BOTTOM, aVertJustify))

    @staticmethod
    def IsGotoPageHref(aHref, aDestination=None):
        return aHref.startswith("#")

    @staticmethod
    def GotoPageHref(aDestination):
        return "#" + aDestination

    def Levenshtein(self, other):
        return _levenshtein(self.GetText(), other.GetText())


class PCB_TEXT(TEXT_VIEW, EDA_TEXT, BOARD_ITEM):
    _class_name = "PCB_TEXT"
    _type = C.PCB_TEXT_T
    Serialize = BOARD_ITEM.Serialize
    Deserialize = BOARD_ITEM.Deserialize
    Replace = BOARD_ITEM.Replace

    def GetCenter(self):
        return self.GetBoundingBox().GetCenter()

    def HitTest(self, aPosition, *rest):
        if isinstance(aPosition, VECTOR2I) and not rest:
            raise TypeError("Wrong number or type of arguments for overloaded function 'PCB_TEXT_HitTest'.")
        return BOARD_ITEM.HitTest(self, aPosition, *rest)

    def GetTextTypeDescription(self):
        return "Text"

    def __init__(self, message=None, board=None):
        source = message if type(message) is PCB_TEXT and type(self) is PCB_TEXT else None
        if source is not None:
            message = proto.BoardText()
            message.CopyFrom(source._proto)
        elif message is not None and not hasattr(message, "DESCRIPTOR"):
            board, message = message, None
        super().__init__(message, board)
        if source is not None:
            self._copy_of(source)

    @classmethod
    def _new_message(cls):
        message = proto.BoardText()
        message.layer = layer_to_proto(C.F_Cu)
        attributes = message.text.attributes
        attributes.size.x_nm = attributes.size.y_nm = 1270000
        attributes.line_spacing = 1.0
        attributes.visible = True
        attributes.multiline = True
        return message

    def GetPosition(self):
        return vector(self._text_proto.position)

    def SetPosition(self, position):
        set_vector(self._text_proto.position, position)
        self._touch()


FIELD_IDS = {"Reference": C.FIELD_T_REFERENCE, "Value": C.FIELD_T_VALUE, "Datasheet": C.FIELD_T_DATASHEET, "Description": C.FIELD_T_DESCRIPTION}
MANDATORY_NAMES = {value: key for key, value in FIELD_IDS.items()}
FIRST_USER_ORDINAL = 42
URL_PATTERN = re.compile(r"(https?|ftp|file)://([-\w+&@#/%?=~|!:,.;]*[^.,:;<>\s¶])", re.IGNORECASE)


class PCB_FIELD(PCB_TEXT):
    _class_name = "PCB_FIELD"
    _type = C.PCB_FIELD_T

    def __init__(self, *arguments):
        if arguments and isinstance(arguments[0], proto.Field):
            message, footprint, board = arguments
            ordinal = None
        else:
            message, footprint, board, ordinal = self._build(arguments)
        super().__init__(message.text, board)
        if ordinal is not None:
            self.__dict__["_ordinal"] = ordinal
        self._field = message
        self._footprint = footprint
        self._parent = footprint

    @staticmethod
    def _build(arguments):
        from ._items_footprint import FOOTPRINT

        if len(arguments) not in (2, 3):
            raise TypeError("Wrong number or type of arguments for overloaded function 'new_PCB_FIELD'.")
        source = arguments[0]
        if not isinstance(source, (FOOTPRINT, PCB_TEXT)):
            raise TypeError("in method 'new_PCB_FIELD', argument 1 of type 'FOOTPRINT *'")
        if not isinstance(arguments[1], int) or isinstance(arguments[1], bool):
            raise TypeError("in method 'new_PCB_FIELD', argument 2 of type 'FIELD_T'")
        message = proto.Field()
        message.id.id = arguments[1]
        message.name = str(arguments[2]) if len(arguments) == 3 else ""
        message.visible = True
        if isinstance(source, FOOTPRINT):
            message.text.CopyFrom(PCB_TEXT._new_message())
            message.text.layer = layer_to_proto(C.F_SilkS)
            footprint, board = source, source._board
        else:
            message.text.CopyFrom(source._proto)
            footprint, board = getattr(source, "_parent", None), source._board
        message.text.id.value = str(uuid.uuid4())
        ordinal = 0
        if arguments[1] == C.FIELD_T_USER:
            others = footprint._all_fields() if footprint is not None else []
            ordinal = max([FIRST_USER_ORDINAL] + [other.GetOrdinal() + 1 for other in others])
        return message, footprint, board, ordinal

    def _touch(self):
        if self._board is not None and not self.__dict__.get("_detached") and not getattr(self._footprint, "_detached", False):
            self._board._mark_changed(self._footprint)

    def GetId(self):
        if "_id" in self.__dict__:
            return self.__dict__["_id"]
        return self._field.id.id or FIELD_IDS.get(self._field.name, C.FIELD_T_USER)

    def IsMandatory(self):
        return self.GetId() in MANDATORY_NAMES

    def GetOrdinal(self):
        if self.IsMandatory():
            return self.GetId()
        if "_ordinal" in self.__dict__:
            return self.__dict__["_ordinal"]
        users = getattr(self._footprint, "_user_fields", [])
        for index, message in enumerate(users):
            if message is self._field:
                return FIRST_USER_ORDINAL + index
        return FIRST_USER_ORDINAL + len(users)

    def SetOrdinal(self, aOrdinal):
        if not isinstance(aOrdinal, int) or isinstance(aOrdinal, bool):
            raise TypeError("in method 'PCB_FIELD_SetOrdinal', argument 2 of type 'int'")
        self.__dict__["_id"] = C.FIELD_T_USER
        self.__dict__["_ordinal"] = aOrdinal

    def SetVisible(self, value):
        self._field.visible = bool(value)
        super().SetVisible(value)

    def GetName(self, aUseDefaultName=True):
        if self.IsMandatory():
            return MANDATORY_NAMES[self.GetId()]
        name = self.__dict__["_name"] if "_name" in self.__dict__ else self._field.name
        if name == "" and aUseDefaultName:
            return f"Field{self.GetOrdinal()}"
        return name

    def GetCanonicalName(self):
        return self.GetName(True)

    def SetName(self, aName):
        self.__dict__["_name"] = str(aName)
        if not self.IsMandatory():
            self._field.name = str(aName)
            self._touch()

    def IsVisible(self):
        return self._field.visible

    def IsReference(self):
        return self.GetId() == C.FIELD_T_REFERENCE

    def IsValue(self):
        return self.GetId() == C.FIELD_T_VALUE

    def IsDatasheet(self):
        return self.GetId() == C.FIELD_T_DATASHEET

    def IsDescription(self):
        return self.GetId() == C.FIELD_T_DESCRIPTION

    def IsComponentClass(self):
        return self.GetName() == "Component Class"

    def HasHypertext(self):
        return URL_PATTERN.search(self.GetShownText(False)) is not None

    def CloneField(self):
        message = proto.Field()
        message.CopyFrom(self._field)
        clone = PCB_FIELD(message, self._footprint, self._board)
        for key in ("_id", "_ordinal", "_name"):
            if key in self.__dict__:
                clone.__dict__[key] = self.__dict__[key]
        if "_ordinal" not in clone.__dict__ and not self.IsMandatory():
            clone.__dict__["_ordinal"] = self.GetOrdinal()
        clone.__dict__["_detached"] = True
        return clone


class PCB_TEXTBOX(TEXTBOX_SET, PCB_TEXT, PCB_SHAPE):
    _class_name = "PCB_TEXTBOX"
    _type = C.PCB_TEXTBOX_T

    def GetShape(self):
        return C.SHAPE_T_RECT

    def __init__(self, message=None, board=None):
        fresh = message is None or not hasattr(message, "DESCRIPTOR")
        super().__init__(message, board)
        if fresh:
            self._fresh_slots()

    @classmethod
    def _new_message(cls):
        message = proto.BoardTextBox()
        message.layer = layer_to_proto(C.F_Cu)
        attributes = message.textbox.attributes
        attributes.size.x_nm = attributes.size.y_nm = 1270000
        attributes.line_spacing = 1.0
        attributes.visible = True
        attributes.horizontal_alignment = HORIZONTAL_FROM_KICAD[C.GR_TEXT_H_ALIGN_LEFT]
        attributes.vertical_alignment = VERTICAL_FROM_KICAD[C.GR_TEXT_V_ALIGN_CENTER]
        attributes.multiline = True
        message.textbox.top_left.SetInParent()
        message.textbox.bottom_right.SetInParent()
        return message

    def GetText(self):
        return self._proto.textbox.text

    GetShownText = GetText

    def GetStart(self):
        return vector(self._proto.textbox.top_left)

    def GetEnd(self):
        return vector(self._proto.textbox.bottom_right)

    def GetPosition(self):
        return self.GetStart()


class EDA_GROUP:
    def __init__(self, group=None):
        if group is None:
            raise AttributeError("No constructor defined - class is abstract")
        self._group = group

    def __eq__(self, other):
        return isinstance(other, EDA_GROUP) and other._group == self._group

    __hash__ = object.__hash__

    def AsEdaItem(self):
        if "_group" not in self.__dict__:
            import copy

            item = copy.copy(self)
            item.__class__ = EDA_ITEM
            return item
        return self._group

    def __getattr__(self, name):
        if name in ("AddItem", "ContainsItem", "GetDesignBlockLibId", "GetGroupMemberIds", "GetItems", "GetName", "HasDesignBlockLink", "RemoveAll", "RemoveItem", "SetDesignBlockLibId", "SetName") and "_group" in self.__dict__:
            return getattr(self.__dict__["_group"], name)
        raise AttributeError(name)


def _group_argument(value, method, position, kind):
    if isinstance(value, EDA_GROUP):
        return value._group
    if value is None or isinstance(value, PCB_GROUP):
        return value
    raise TypeError(f"in method 'PCB_GROUP_{method}', argument {position} of type '{kind}'")


def _closest_group(item, is_footprint_editor):
    parent = item.GetParent()
    if not is_footprint_editor and parent is not None and getattr(parent, "_type", None) == C.PCB_FOOTPRINT_T:
        return parent.GetParentGroup()
    return item.GetParentGroup()


def _nested_group(item, scope, is_footprint_editor):
    group = _closest_group(item, is_footprint_editor)
    if group == scope:
        return None
    while group is not None and group.GetParentGroup() is not None and group.GetParentGroup() != scope:
        group = group.GetParentGroup()
    return group


class PCB_GROUP(GROUP_VIEW, BOARD_ITEM, EDA_GROUP):
    def GetGroupMemberIds(self):
        return tuple(KIID(member.value) for member in self._proto.items)

    def GetDesignBlockLibId(self):
        from ._lib_id import LIB_ID

        return self.__dict__.get("_design_block_lib_id") or LIB_ID()

    def SetDesignBlockLibId(self, aLibId):
        from ._lib_id import LIB_ID

        if not isinstance(aLibId, LIB_ID):
            raise TypeError("in method 'EDA_GROUP_SetDesignBlockLibId', argument 2 of type 'LIB_ID const &'")
        self.__dict__["_design_block_lib_id"] = aLibId

    def GetLayer(self):
        return C.F_Cu

    _class_name = "PCB_GROUP"
    _type = C.PCB_GROUP_T

    def __init__(self, message=None, board=None):
        if message is not None and not hasattr(message, "DESCRIPTOR"):
            board, message = (getattr(message, "_board", None), None) if hasattr(message, "_all_fields") else (message, None)
        super().__init__(message, board)

    @classmethod
    def _new_message(cls):
        return proto.Group()

    @staticmethod
    def TopLevelGroup(aItem, aScope, isFootprintEditor):
        if not isinstance(aItem, BOARD_ITEM):
            raise TypeError("in method 'PCB_GROUP_TopLevelGroup', argument 1 of type 'BOARD_ITEM *'")
        scope = _group_argument(aScope, "TopLevelGroup", 2, "EDA_GROUP *")
        group = _nested_group(aItem, scope, bool(isFootprintEditor))
        return None if group is None else EDA_GROUP(group)

    @staticmethod
    def WithinScope(aItem, aScope, isFootprintEditor):
        if not isinstance(aItem, BOARD_ITEM):
            raise TypeError("in method 'PCB_GROUP_WithinScope', argument 1 of type 'BOARD_ITEM *'")
        if aScope is not None and not isinstance(aScope, PCB_GROUP):
            raise TypeError("in method 'PCB_GROUP_WithinScope', argument 2 of type 'PCB_GROUP *'")
        group = _closest_group(aItem, bool(isFootprintEditor))
        if group is not None and group == aScope:
            return True
        nested = _nested_group(aItem, aScope, bool(isFootprintEditor))
        return nested is not None and nested.GetParentGroup() is not None and nested.GetParentGroup() == aScope

    def _own_members(self, members):
        self.__dict__["_deep"] = list(members)
        del self._proto.items[:]
        for member in members:
            self._proto.items.add().value = member.m_Uuid.AsString()

    def DeepClone(self):
        clone = self.Clone()
        clone._own_members([member.DeepClone() if isinstance(member, PCB_GROUP) else member.Clone() for member in self.GetItems()])
        return clone

    def DeepDuplicate(self, addToParentGroup, aCommit=None):
        if not isinstance(addToParentGroup, bool):
            raise TypeError("in method 'PCB_GROUP_DeepDuplicate', argument 2 of type 'bool'")
        if aCommit is not None:
            raise TypeError("in method 'PCB_GROUP_DeepDuplicate', argument 3 of type 'BOARD_COMMIT *'")
        if addToParentGroup:
            raise RuntimeError("Must supply a commit to update parent group")
        duplicate = self.Duplicate(False)
        duplicate._own_members([member.DeepDuplicate(False) if isinstance(member, PCB_GROUP) else member.Duplicate(False) for member in self.GetItems()])
        return duplicate

    def GetName(self):
        return self._proto.name

    def SetName(self, aName):
        self._proto.name = aName
        self._touch()

    def GetItems(self):
        if "_deep" in self.__dict__:
            return ItemList(self.__dict__["_deep"])
        board = self._board
        wanted = {item.value for item in self._proto.items}
        found = []
        if board is not None:
            for pool in (board.GetFootprints(), board.GetTracks(), board.GetDrawings(), board.Zones(), board.Groups()):
                found.extend(item for item in pool if item.m_Uuid.AsString() in wanted)
        return ItemList(found)

    GetItemsDeque = GetItems
    GetBoardItems = GetItems

    def IsOnLayer(self, layer):
        return any(member.IsOnLayer(layer) for member in self.GetItems())

    def ContainsItem(self, item):
        return any(member.value == item.m_Uuid.AsString() for member in self._proto.items)

    def AddItem(self, aItem):
        item = aItem
        if not self.ContainsItem(item):
            self._proto.items.add().value = item.m_Uuid.AsString()
            if "_deep" in self.__dict__:
                self.__dict__["_deep"].append(item)
            self._touch()

    def RemoveItem(self, aItem):
        item = aItem
        kept = [member.value for member in self._proto.items if member.value != item.m_Uuid.AsString()]
        if len(kept) != len(self._proto.items):
            del self._proto.items[:]
            for identity in kept:
                self._proto.items.add().value = identity
            if "_deep" in self.__dict__:
                self.__dict__["_deep"] = [member for member in self.__dict__["_deep"] if member.m_Uuid.AsString() != item.m_Uuid.AsString()]
            self._touch()

    def RemoveAll(self):
        if self._proto.items:
            del self._proto.items[:]
            self.__dict__.pop("_deep", None)
            self._touch()

    def HasDesignBlockLink(self):
        return False


DIMENSION_POINTS = {
    "aligned": ("start", "end"),
    "orthogonal": ("start", "end"),
    "leader": ("start", "end"),
    "radial": ("center", "radius_point"),
    "center": ("center", "end"),
}


class PCB_DIMENSION_BASE(DIMENSION_SET, PCB_TEXT):
    _class_name = "PCB_DIMENSION_BASE"
    _type = C.PCB_DIM_ALIGNED_T

    _style_name = "aligned"

    def __init__(self, message=None, board=None):
        fresh = message is None or not hasattr(message, "DESCRIPTOR") or (board is None and not message.id.value)
        super().__init__(message, board)
        if fresh:
            self._fresh_slots()
            self._shown = ""
        else:
            self._shown = self._full_text()

    def Clone(self):
        copy = super().Clone()
        copy.__dict__["_slots"] = dict(self._dim_slots())
        copy.__dict__["_units"] = list(self._units_state())
        copy._shown = self._shown
        return copy

    @classmethod
    def _new_message(cls):
        return new_dimension_message(cls._style_name)

    def Clone(self):
        copy = self.__class__(None, None)
        copy._proto.CopyFrom(self._proto)
        try:
            slots = self._dim_slots()
        except NotImplementedError:
            slots = self.__dict__["_slots"]
        copy.__dict__["_slots"] = dict(slots)
        copy._shown = self._shown
        return copy

    def SetText(self, text):
        self._shown = str(text)
        self._text_proto.text = self._shown
        self._touch()

    def _style(self):
        kind = self._proto.WhichOneof("dimension_style")
        return None if kind is None else getattr(self._proto, kind)

    def _point(self, index):
        style = self._style()
        if style is None:
            return VECTOR2I(0, 0)
        point = getattr(style, DIMENSION_POINTS[self._proto.WhichOneof("dimension_style")][index])
        return VECTOR2I(point.x_nm, point.y_nm)

    def _set_point(self, index, value):
        style = self._style()
        if style is not None:
            point = getattr(style, DIMENSION_POINTS[self._proto.WhichOneof("dimension_style")][index])
            point.x_nm = int(value.x)
            point.y_nm = int(value.y)
            self._touch()

    def GetStart(self):
        return self._point(0)

    def GetEnd(self):
        return self._point(1)

    def SetStart(self, value):
        self._set_point(0, value)

    def SetEnd(self, value):
        self._set_point(1, value)

    def GetPosition(self):
        return self.GetStart()

    def GetTextPos(self):
        return VECTOR2I(self._text_proto.position.x_nm, self._text_proto.position.y_nm)

    def SetTextPos(self, position):
        self._text_proto.position.x_nm = int(position.x)
        self._text_proto.position.y_nm = int(position.y)
        self._touch()

    def GetValueText(self):
        units = self.GetUnits()
        precision = self.GetPrecision()
        if precision >= 6:
            if units == C.EDA_UNITS_MILS:
                precision = max(0, precision - 7)
            elif units == C.EDA_UNITS_MM:
                precision -= 5
            else:
                precision -= 4
        scale = {C.EDA_UNITS_MM: 1e6, C.EDA_UNITS_MILS: 25400.0}.get(units, 25400000.0)
        text = f"{self.GetMeasuredValue() / scale:.{precision}f}"
        if self.GetSuppressZeroes():
            while text.endswith("0"):
                text = text[:-1]
                if text.endswith("."):
                    text = text[:-1]
                    break
        return text

    def GetText(self):
        return self._shown

    def _full_text(self):
        text = self.GetOverrideText() if self.GetOverrideTextEnabled() else self.GetValueText()
        suffix = {C.EDA_UNITS_MM: " mm", C.EDA_UNITS_MILS: " mils", C.EDA_UNITS_INCH: " in"}[self.GetUnits()]
        format_ = self.GetUnitsFormat()
        if format_ == C.DIM_UNITS_FORMAT_BARE_SUFFIX:
            text += suffix
        elif format_ == C.DIM_UNITS_FORMAT_PAREN_SUFFIX:
            text += " (" + suffix.lstrip(" ") + ")"
        return self.GetPrefix() + text + self.GetSuffix()

    def GetPrefix(self):
        return self._proto.prefix

    def SetPrefix(self, value):
        self._proto.prefix = str(value)
        self._touch()

    def GetSuffix(self):
        return self._proto.suffix

    def SetSuffix(self, value):
        self._proto.suffix = str(value)
        self._touch()

    def GetOverrideText(self):
        return self._proto.override_text

    def SetOverrideText(self, value):
        self._proto.override_text = str(value)
        self._touch()

    def GetOverrideTextEnabled(self):
        return self._proto.override_text_enabled

    def SetOverrideTextEnabled(self, value):
        self._proto.override_text_enabled = bool(value)
        self._touch()

    def GetPrecision(self):
        return self._proto.precision - 1 if self._proto.precision else C.DIM_PRECISION_V_VV

    def SetPrecision(self, value):
        self._proto.precision = int(value) + 1
        self._touch()

    def GetUnitsFormat(self):
        return max(self._proto.unit_format - 1, 0)

    def SetUnitsFormat(self, value):
        self._proto.unit_format = int(value) + 1
        self._touch()

    def GetSuppressZeroes(self):
        return self._proto.suppress_trailing_zeroes

    def SetSuppressZeroes(self, value):
        self._proto.suppress_trailing_zeroes = bool(value)
        self._touch()

    def GetArrowLength(self):
        return self._proto.arrow_length.value_nm

    def SetArrowLength(self, value):
        self._proto.arrow_length.value_nm = int(value)
        self._touch()

    def GetLineThickness(self):
        return self._proto.line_thickness.value_nm

    def SetLineThickness(self, value):
        self._proto.line_thickness.value_nm = int(value)
        self._touch()

    def GetExtensionOffset(self):
        return self._proto.extension_offset.value_nm

    def SetExtensionOffset(self, value):
        self._proto.extension_offset.value_nm = int(value)
        self._touch()

    def GetKeepTextAligned(self):
        return self._proto.keep_text_aligned

    def SetKeepTextAligned(self, value):
        self._proto.keep_text_aligned = bool(value)
        self._touch()

    def GetTextPositionMode(self):
        return max(self._proto.text_position - 1, 0)

    def SetTextPositionMode(self, value):
        self._proto.text_position = int(value) + 1
        self._touch()

    def GetArrowDirection(self):
        return max(self._proto.arrow_direction - 1, 0)

    def SetArrowDirection(self, value):
        self._proto.arrow_direction = int(value) + 1
        self._touch()

    def ChangeOverrideText(self, value):
        self.SetOverrideText(value)
        self.Update()

    def ChangePrefix(self, value):
        self.SetPrefix(value)
        self.Update()

    def ChangeSuffix(self, value):
        self.SetSuffix(value)
        self.Update()

    def ChangePrecision(self, value):
        self.SetPrecision(value)
        self.Update()

    def ChangeUnitsMode(self, value):
        self.SetUnitsMode(value)
        self.Update()

    def ChangeUnitsFormat(self, value):
        self.SetUnitsFormat(value)
        self.Update()

    def ChangeSuppressZeroes(self, value):
        self.SetSuppressZeroes(value)
        self.Update()

    def ChangeArrowLength(self, value):
        self.SetArrowLength(value)
        self.Update()

    def ChangeLineThickness(self, value):
        self.SetLineThickness(value)
        self.Update()

    def ChangeExtensionOffset(self, value):
        self.SetExtensionOffset(value)
        self.Update()

    def ChangeKeepTextAligned(self, value):
        self.SetKeepTextAligned(value)
        self.Update()

    def ChangeTextPositionMode(self, value):
        self.SetTextPositionMode(value)
        self.Update()

    def ChangeArrowDirection(self, value):
        self.SetArrowDirection(value)
        self.Update()

class PCB_DIM_ALIGNED(ALIGNED_SET, PCB_DIMENSION_BASE):
    _class_name = "PCB_DIM_ALIGNED"
    _type = C.PCB_DIM_ALIGNED_T

    def GetHeight(self):
        return self._style().height.value_nm

    def SetHeight(self, value):
        self._style().height.value_nm = int(value)
        self._touch()

    def GetExtensionHeight(self):
        return self._style().extension_height.value_nm

    def SetExtensionHeight(self, value):
        self._style().extension_height.value_nm = int(value)
        self._touch()


class PCB_DIM_ORTHOGONAL(ORTHOGONAL_SET, PCB_DIM_ALIGNED):
    _style_name = "orthogonal"
    _class_name = "PCB_DIM_ORTHOGONAL"
    _type = C.PCB_DIM_ORTHOGONAL_T


class PCB_DIM_RADIAL(RADIAL_SET, PCB_DIMENSION_BASE):
    _style_name = "radial"
    _class_name = "PCB_DIM_RADIAL"
    _type = C.PCB_DIM_RADIAL_T


class PCB_DIM_LEADER(LEADER_SET, PCB_DIMENSION_BASE):
    _style_name = "leader"
    _class_name = "PCB_DIM_LEADER"
    _type = C.PCB_DIM_LEADER_T


class PCB_DIM_CENTER(PCB_DIMENSION_BASE):
    _style_name = "center"
    _class_name = "PCB_DIM_CENTER"
    _type = C.PCB_DIM_CENTER_T


class PCB_REFERENCE_IMAGE(IMAGE_VIEW, BOARD_ITEM):
    _class_name = "PCB_REFERENCE_IMAGE"

    def __init__(self, message=None, board=None):
        if message is not None and not hasattr(message, "DESCRIPTOR"):
            board, message = (getattr(message, "_board", None), None) if hasattr(message, "_all_fields") else (message, None)
        super().__init__(message, board)

    def GetReferenceImage(self, *arguments):
        from ._board_extra import pointer

        if arguments:
            raise TypeError("Wrong number or type of arguments for overloaded function 'PCB_REFERENCE_IMAGE_GetReferenceImage'.")
        return pointer("REFERENCE_IMAGE *")

    def GetLayer(self):
        return C.F_Cu
    _type = C.PCB_REFERENCE_IMAGE_T


from ._barcode import PCB_BARCODE  # noqa: E402,F401
