import uuid

from . import _constants as C
from ._color import COLOR4D
from ._containers import BOARD_ITEM_CONTAINER
from ._geometry import BOX2I, VECTOR2I
from ._structs import SwigPyObject
from ._table_proto import Table, TableStrokeMode

_CELL_VECTOR = "std::vector< PCB_TABLECELL *,std::allocator< PCB_TABLECELL * > > *"


def _wrong(method, position, kind):
    return TypeError(f"in method 'PCB_TABLE_{method}', argument {position} of type '{kind}'")


def _integer(value, method, position):
    if isinstance(value, bool) or not isinstance(value, int):
        raise _wrong(method, position, "int")
    return value


def give_copied_tables_ids_of_their_own(board, item):
    incoming = [child for child in (item._graphics if hasattr(item, "_graphics") else [item]) if isinstance(child, PCB_TABLE)]
    if not incoming:
        return
    others = [*board._drawings(), *(child for footprint in board._footprints() if footprint is not item for child in footprint._graphics)]
    held = {
        holder.id.value
        for table in others
        if isinstance(table, PCB_TABLE) and table is not item
        for holder in (table._proto, *(cell.text_box for cell in table._proto.cells))
    }
    for table in incoming:
        for holder in (table._proto, *(cell.text_box for cell in table._proto.cells)):
            if holder.id.value in held:
                holder.id.value = str(uuid.uuid4())
            held.add(holder.id.value)


class PCB_TABLE(BOARD_ITEM_CONTAINER):
    _class_name = "PCB_TABLE"
    _type = C.PCB_TABLE_T

    def __init__(self, aParent=None, aLineWidth=None):
        if isinstance(aParent, Table):
            super().__init__(aParent, aLineWidth)
            return
        if isinstance(aParent, PCB_TABLE):
            message = Table()
            message.CopyFrom(aParent._proto)
            super().__init__(message, None)
            return
        super().__init__(None, None)
        self._proto.layer = 0
        width = 100000 if aLineWidth is None else _integer(aLineWidth, "new_PCB_TABLE", 2)
        self._proto.border_stroke.width.value_nm = width
        self._proto.separators_stroke.width.value_nm = width
        self._proto.external_border = TableStrokeMode.TSM_ENABLED
        self._proto.header_separator = TableStrokeMode.TSM_ENABLED
        self._proto.row_separators = TableStrokeMode.TSM_ENABLED
        self._proto.column_separators = TableStrokeMode.TSM_ENABLED

    @classmethod
    def _new_message(cls):
        return Table()

    def GetColCount(self):
        return self._proto.column_count

    def GetRowCount(self):
        return len(self._proto.cells) // self._proto.column_count if self._proto.column_count else 0

    def SetColCount(self, aCount):
        self._proto.column_count = _integer(aCount, "SetColCount", 2)
        self._touch()

    def GetColWidth(self, aCol):
        _integer(aCol, "GetColWidth", 2)
        widths = self._proto.column_widths
        return widths[aCol] if 0 <= aCol < len(widths) else 0

    def SetColWidth(self, aCol, aWidth):
        _integer(aCol, "SetColWidth", 2)
        _integer(aWidth, "SetColWidth", 3)
        widths = self._proto.column_widths
        while len(widths) <= aCol:
            widths.append(0)
        widths[aCol] = aWidth
        self._touch()

    def GetRowHeight(self, aRow):
        _integer(aRow, "GetRowHeight", 2)
        heights = self._proto.row_heights
        return heights[aRow] if 0 <= aRow < len(heights) else 0

    def SetRowHeight(self, aRow, aHeight):
        _integer(aRow, "SetRowHeight", 2)
        _integer(aHeight, "SetRowHeight", 3)
        heights = self._proto.row_heights
        while len(heights) <= aRow:
            heights.append(0)
        heights[aRow] = aHeight
        self._touch()

    def GetCell(self, aRow, aCol):
        _integer(aRow, "GetCell", 2)
        _integer(aCol, "GetCell", 3)
        index = aRow * self._proto.column_count + aCol
        if aRow < 0 or aCol < 0 or aCol >= self._proto.column_count or index >= len(self._proto.cells):
            return None
        return SwigPyObject("PCB_TABLECELL *")

    def GetCells(self):
        return SwigPyObject(_CELL_VECTOR)

    def GetPosition(self):
        if not self._proto.cells:
            return VECTOR2I(0, 0)
        corner = self._proto.cells[0].text_box.textbox.top_left
        return VECTOR2I(corner.x_nm, corner.y_nm)

    def GetPositionX(self):
        return self.GetPosition().x

    def GetPositionY(self):
        return self.GetPosition().y

    def SetPosition(self, aPos):
        current = self.GetPosition()
        self._shift(aPos.x - current.x, aPos.y - current.y)

    SetPos = SetPosition

    def SetPositionX(self, x):
        self._shift(_integer(x, "SetPositionX", 2) - self.GetPosition().x, 0)

    def SetPositionY(self, y):
        self._shift(0, _integer(y, "SetPositionY", 2) - self.GetPosition().y)

    def _shift(self, dx, dy):
        if not dx and not dy:
            return
        for cell in self._proto.cells:
            box = cell.text_box.textbox
            box.top_left.x_nm += dx
            box.top_left.y_nm += dy
            box.bottom_right.x_nm += dx
            box.bottom_right.y_nm += dy
        self._touch()

    def Move(self, offset):
        self._shift(offset.x, offset.y)

    def GetEnd(self):
        position = self.GetPosition()
        width = sum(self.GetColWidth(column) for column in range(self.GetColCount()))
        height = sum(self.GetRowHeight(row) for row in range(self.GetRowCount()))
        return VECTOR2I(position.x + width, position.y + height)

    def GetCenter(self):
        return self.GetBoundingBox().GetCenter()

    def _table_box(self):
        box = self.GetBoundingBox()
        return BOX2I(box.GetPosition(), box.GetSize())

    def HitTest(self, aPosition, *arguments):
        box = self._table_box()
        if isinstance(aPosition, BOX2I):
            contained = bool(arguments[0]) if arguments else False
            accuracy = arguments[1] if len(arguments) > 1 else 0
            area = BOX2I(aPosition.GetPosition(), aPosition.GetSize())
            area.Inflate(accuracy)
            return area.Contains(box) if contained else area.Intersects(box)
        box.Inflate(arguments[0] if arguments else 0)
        return box.Contains(aPosition)

    def GetBorderWidth(self):
        return self._proto.border_stroke.width.value_nm

    def SetBorderWidth(self, aWidth):
        self._proto.border_stroke.width.value_nm = _integer(aWidth, "SetBorderWidth", 2)
        self._touch()

    def GetSeparatorsWidth(self):
        return self._proto.separators_stroke.width.value_nm

    def SetSeparatorsWidth(self, aWidth):
        self._proto.separators_stroke.width.value_nm = _integer(aWidth, "SetSeparatorsWidth", 2)
        self._touch()

    def GetBorderColor(self):
        return self._color("border_stroke")

    def GetSeparatorsColor(self):
        return self._color("separators_stroke")

    def _color(self, field):
        stroke = getattr(self._proto, field)
        if not stroke.HasField("color"):
            return COLOR4D.UNSPECIFIED
        return COLOR4D(stroke.color.r, stroke.color.g, stroke.color.b, stroke.color.a)

    def SetBorderColor(self, aColor):
        self._set_color("border_stroke", aColor)

    def SetSeparatorsColor(self, aColor):
        self._set_color("separators_stroke", aColor)

    def _set_color(self, field, color):
        if not isinstance(color, COLOR4D):
            raise _wrong("SetBorderColor" if field == "border_stroke" else "SetSeparatorsColor", 2, "KIGFX::COLOR4D const &")
        stroke = getattr(self._proto, field)
        stroke.color.r, stroke.color.g, stroke.color.b, stroke.color.a = color.r, color.g, color.b, color.a
        self._touch()

    def GetBorderStyle(self):
        return SwigPyObject("LINE_STYLE *")

    def GetSeparatorsStyle(self):
        return SwigPyObject("LINE_STYLE *")

    def SetBorderStyle(self, aStyle):
        raise _wrong("SetBorderStyle", 2, "LINE_STYLE const")

    def SetSeparatorsStyle(self, aStyle):
        raise _wrong("SetSeparatorsStyle", 2, "LINE_STYLE const")

    def GetBorderStroke(self):
        return SwigPyObject("STROKE_PARAMS *")

    def GetSeparatorsStroke(self):
        return SwigPyObject("STROKE_PARAMS *")

    def SetBorderStroke(self, aStroke):
        raise _wrong("SetBorderStroke", 2, "STROKE_PARAMS const &")

    def SetSeparatorsStroke(self, aStroke):
        raise _wrong("SetSeparatorsStroke", 2, "STROKE_PARAMS const &")

    def StrokeExternal(self):
        return self._proto.external_border == TableStrokeMode.TSM_ENABLED

    def StrokeHeaderSeparator(self):
        return self._proto.header_separator == TableStrokeMode.TSM_ENABLED

    def StrokeColumns(self):
        return self._proto.column_separators == TableStrokeMode.TSM_ENABLED

    def StrokeRows(self):
        return self._proto.row_separators == TableStrokeMode.TSM_ENABLED

    def _set_mode(self, field, value):
        setattr(self._proto, field, TableStrokeMode.TSM_ENABLED if value else TableStrokeMode.TSM_DISABLED)
        self._touch()

    def SetStrokeExternal(self, aDoStroke):
        self._set_mode("external_border", aDoStroke)

    def SetStrokeHeaderSeparator(self, aDoStroke):
        self._set_mode("header_separator", aDoStroke)

    def SetStrokeColumns(self, aDoStroke):
        self._set_mode("column_separators", aDoStroke)

    def SetStrokeRows(self, aDoStroke):
        self._set_mode("row_separators", aDoStroke)

    def AddCell(self, aCell):
        raise NotImplementedError("PCB_TABLE.AddCell needs PCB_TABLECELL: not provided")

    InsertCell = AddCell

    def ClearCells(self):
        raise NotImplementedError("PCB_TABLE.ClearCells is not provided")

    def DeleteMarkedCells(self):
        raise NotImplementedError("PCB_TABLE.DeleteMarkedCells is not provided")

    def Autosize(self, *arguments):
        raise NotImplementedError("PCB_TABLE.Autosize needs the text polygons of each cell: not provided")

    def DrawBorders(self, *arguments):
        raise NotImplementedError("PCB_TABLE.DrawBorders needs a drawing callback: not provided")

    def Compare(self, aOther):
        raise NotImplementedError("PCB_TABLE.Compare is not provided")

    def Serialize(self, aContainer):
        raise NotImplementedError("PCB_TABLE.Serialize is not provided")

    def Deserialize(self, aContainer):
        raise NotImplementedError("PCB_TABLE.Deserialize is not provided")

    def ViewGetLOD(self, aLayer, aView):
        layer = _integer(aLayer, "ViewGetLOD", 2)
        if aView is not None or layer == C.LAYER_LOCKED_ITEM_SHADOW:
            raise _wrong("ViewGetLOD", 3, "KIGFX::VIEW const *")
        return 0.0

    def TransformGraphicItemsToPolySet(self, *arguments):
        raise NotImplementedError("PCB_TABLE.TransformGraphicItemsToPolySet is not provided")
