import ast
import pathlib
import unittest
from unittest import mock

import test_pcbnew_life  # noqa: F401
import pcbnew
from pcbnew import _board_extra, _board_more, _board_reads, _color, _connectivity, _containers, _design, _drill, _eda_shape_set, _geometry, _items, _items_board_extra, _items_footprint, _padstack_reads, _plot, _plotter, _plotter_object, _seg, _zone_extra


def item(class_name="PAD"):
    stand_in = mock.MagicMock()
    stand_in._class_name = class_name
    return stand_in


def on(owner, name, *before, after=(), class_name="PAD"):
    def call(value):
        stand_in = item(class_name)
        try:
            getattr(owner, name)(stand_in, *before, value, *after)
        except (TypeError, OverflowError, SystemError):
            touched = [entry[0] for entry in stand_in.mock_calls if entry[0] in ("_touch", "_item_query", "_ask", "_flush", "_set_teardrop", "_hit_test", "_set_enabled", "Add")]
            assert not touched, f"{name} reached {touched} before it refused {value!r}"
            raise

    return call


def free(name, *before, after=()):
    return lambda value: getattr(pcbnew, name)(*before, value, *after)


def layer_count(name):
    call = on(_board_reads.BOARD_LAYER_WRITES, name)

    def without_building_layers(value):
        with mock.patch.object(_board_reads, "user_layers", return_value=set()), mock.patch.object(pcbnew.LSET, "AllCuMask"):
            call(value)

    return without_building_layers


def plotter(name, *before, after=()):
    def call(value):
        controller = mock.MagicMock()
        controller._ops = []
        target = _plotter_object.PLOTTER(_plotter_object._INTERNAL, controller)
        try:
            getattr(target, name)(*before, value, *after)
        except (TypeError, OverflowError):
            assert controller._ops == [], controller._ops
            raise

    return call


def fresh(owner, name, *before, after=()):
    return lambda value: getattr(owner(), name)(*before, value, *after)


def cases():
    for name in "IsClearanceLayer IsCopperLayer IsDCodeLayer IsExternalCopperLayer IsHoleLayer IsNetnameLayer IsNonCopperLayer IsPadCopperLayer IsPcbLayer IsPointsLayer IsSolderMaskLayer IsValidLayer IsViaCopperLayer IsViaPadLayer IsZoneFillLayer LayerName GetNetnameLayer BoardLayerFromLegacyId Map3DLayerToPCBLayer".split():
        yield free(name), name, 1, "int"
    for name in "CopperLayerToOrdinal FlipLayer IsBackLayer IsFrontLayer IsUserLayer MapPCBLayerTo3DLayer".split():
        yield free(name), name, 1, "PCB_LAYER_ID"
    for name in "BaseType IsEeschemaType IsGerbviewType IsInstantiableType IsMiscType IsNullType IsPageLayoutEditorType IsPcbnewType".split():
        yield free(name), name, 1, "KICAD_T"
    yield free("SHAPE_TYPE_asString"), "SHAPE_TYPE_asString", 1, "SHAPE_TYPE"
    yield free("EDAItemFlagsToString"), "EDAItemFlagsToString", 1, "EDA_ITEM_FLAGS"
    yield free("FlipLayer", 0), "FlipLayer", 2, "int"
    yield free("IsCopperLayerLowerThan", after=(0,)), "IsCopperLayerLowerThan", 1, "PCB_LAYER_ID"
    yield free("IsCopperLayerLowerThan", 0), "IsCopperLayerLowerThan", 2, "PCB_LAYER_ID"

    for name in ("SetStartX", "SetStartY", "SetEndX", "SetEndY"):
        yield on(_items.PCB_TRACK, name), f"PCB_TRACK_{name}", 2, "int"
        yield on(_items.PCB_VIA, name), f"PCB_TRACK_{name}", 2, "int"
    yield on(_items.PCB_TRACK, "SetWidth"), "PCB_TRACK_SetWidth", 2, "int"
    yield on(_items.PCB_VIA, "SetWidth"), "PCB_VIA_SetWidth", 2, "int"
    yield on(_items.PCB_VIA, "SetWidth", 0), "PCB_VIA_SetWidth", 3, "int"
    yield on(_items.PCB_VIA, "SetWidth", after=(5,)), "PCB_VIA_SetWidth", 2, "PCB_LAYER_ID"
    yield on(_items.PCB_VIA, "SetDrill"), "PCB_VIA_SetDrill", 2, "int"
    yield on(_items.PCB_VIA, "IsTented"), "BOARD_ITEM_IsTented", 2, "PCB_LAYER_ID"
    yield on(_items.PAD, "SetLocalZoneConnection"), "PAD_SetLocalZoneConnection", 2, "ZONE_CONNECTION"
    yield on(_items.PAD, "SetUnconnectedLayerMode"), "PAD_SetUnconnectedLayerMode", 2, "UNCONNECTED_LAYER_MODE"
    yield on(_items.PAD, "SetProperty"), "PAD_SetProperty", 2, "PAD_PROP"
    yield on(_items.PAD, "MergePrimitivesAsPolygon", after=(mock.MagicMock(spec=["_outlines"]),)), "PAD_MergePrimitivesAsPolygon", 2, "PCB_LAYER_ID"
    yield on(_items.PAD, "MergePrimitivesAsPolygon", 0, mock.MagicMock(spec=["_outlines"])), "PAD_MergePrimitivesAsPolygon", 4, "ERROR_LOC"
    yield on(_items_footprint.FOOTPRINT, "SetFlag"), "FOOTPRINT_SetFlag", 2, "int"
    yield on(_items_footprint.FOOTPRINT, "SetLocalZoneConnection"), "FOOTPRINT_SetLocalZoneConnection", 2, "ZONE_CONNECTION"

    extra = _items_board_extra
    yield on(extra.BOARD_CONNECTED_ITEM_EXTRA, "SetTeardropMaxLength"), "BOARD_CONNECTED_ITEM_SetTeardropMaxLength", 2, "int"
    yield on(extra.BOARD_CONNECTED_ITEM_EXTRA, "SetTeardropMaxWidth"), "BOARD_CONNECTED_ITEM_SetTeardropMaxWidth", 2, "int"
    yield on(extra.BOARD_CONNECTED_ITEM_EXTRA, "GetOwnClearance"), "BOARD_CONNECTED_ITEM_GetOwnClearance", 2, "PCB_LAYER_ID"
    yield on(extra.BOARD_ITEM_EXTRA, "GetEffectiveShape"), "PAD_GetEffectiveShape", 2, "PCB_LAYER_ID"
    yield on(extra.BOARD_ITEM_EXTRA, "HitTest", pcbnew.VECTOR2I(0, 0)), "BOARD_ITEM_HitTest", 3, "int"
    yield on(extra.BOARD_ITEM_EXTRA, "HitTest", pcbnew.BOX2I(), True), "BOARD_ITEM_HitTest", 4, "int"
    buffer = pcbnew.SHAPE_POLY_SET()
    arguments = [0, 0, 1, 0]
    for index, kind in enumerate(("PCB_LAYER_ID", "int", "int", "ERROR_LOC")):
        yield on(extra.BOARD_ITEM_EXTRA, "TransformShapeToPolygon", buffer, *arguments[:index], after=arguments[index + 1 :]), "PAD_TransformShapeToPolygon", index + 3, kind
    for index, kind in enumerate(("int", "int", "ERROR_LOC")):
        yield on(_eda_shape_set.EDA_SHAPE_SET, "TransformShapeToPolygon", buffer, *arguments[1 : index + 1], after=arguments[index + 2 :]), "EDA_SHAPE_TransformShapeToPolygon", index + 3, kind

    params = _plot.PCB_PLOT_PARAMS
    for name, kind in (("SetTextMode", "PLOT_TEXT_MODE"), ("SetDXFPlotMode", "DXF_OUTLINE_MODE"), ("SetDXFPlotUnits", "DXF_UNITS"), ("SetDrillMarksType", "DRILL_MARKS"), ("SetFormat", "PLOT_FORMAT"), ("SetLayer", "PCB_LAYER_ID"), ("SetScaleSelection", "int"), ("SetWidthAdjust", "int"), ("SetSketchPadLineWidth", "int"), ("SetSvgPrecision", "unsigned int")):
        yield fresh(params, name), f"PCB_PLOT_PARAMS_{name}", 2, kind
    yield on(_plotter.PLOT_CONTROLLER, "SetLayer"), "PLOT_CONTROLLER_SetLayer", 2, "int"

    point = pcbnew.VECTOR2I(0, 0)
    yield plotter("Circle", point, after=(0, 1)), "PLOTTER_Circle", 3, "int"
    yield plotter("Circle", point, 5, after=(1,)), "PLOTTER_Circle", 4, "FILL_T"
    yield plotter("Circle", point, 5, 0), "PLOTTER_Circle", 5, "int"
    yield plotter("Rect", point, point, after=(1,)), "PLOTTER_Rect", 4, "FILL_T"
    yield plotter("Rect", point, point, 0), "PLOTTER_Rect", 5, "int"
    yield plotter("Rect", point, point, 0, 1), "PLOTTER_Rect", 6, "int"
    yield plotter("SetDash", after=(0,)), "PLOTTER_SetDash", 2, "int"
    yield plotter("SetDash", 1), "PLOTTER_SetDash", 3, "LINE_STYLE"
    yield plotter("SetGerberCoordinatesFormat"), "PLOTTER_SetGerberCoordinatesFormat", 2, "int"
    yield plotter("SetSvgCoordinatesFormat"), "PLOTTER_SetSvgCoordinatesFormat", 2, "unsigned int"
    yield plotter("SetTextMode"), "PLOTTER_SetTextMode", 2, "PLOT_TEXT_MODE"
    text = (point, None, "a", None, point)
    yield plotter("Text", *text, after=(0, 1, False, False, False)), "PLOTTER_Text", 7, "GR_TEXT_H_ALIGN_T"
    yield plotter("Text", *text, 0, after=(1, False, False, False)), "PLOTTER_Text", 8, "GR_TEXT_V_ALIGN_T"
    yield plotter("Text", *text, 0, 0, after=(False, False, False)), "PLOTTER_Text", 9, "int"

    yield on(_containers.PCB_TARGET, "SetLayer"), "BOARD_ITEM_SetLayer", 2, "PCB_LAYER_ID"
    for name in ("SetShape", "SetSize", "SetWidth"):
        yield on(_containers.PCB_TARGET, name), f"PCB_TARGET_{name}", 2, "int"
    yield on(_containers.MARKER_BASE, "SetMarkerScale"), "MARKER_BASE_SetMarkerScale", 2, "int"
    yield on(_containers.MARKER_BASE, "SetMarkerType"), "MARKER_BASE_SetMarkerType", 2, "MARKER_BASE::MARKER_T"

    reads = _padstack_reads.PADSTACK_READS
    yield on(reads, "_set_drill_shape", 0, class_name="PAD"), "PAD_SetPrimaryDrillShape", 2, "PAD_DRILL_SHAPE"
    yield on(reads, "_set_drill_shape", 1, class_name="PCB_VIA"), "PCB_VIA_SetSecondaryDrillShape", 2, "PAD_DRILL_SHAPE"
    yield on(reads, "_set_drill_layer", 0, "start_layer", class_name="PCB_VIA"), "PCB_VIA_SetPrimaryDrillStartLayer", 2, "PCB_LAYER_ID"
    yield on(reads, "_set_drill_layer", 1, "end_layer", class_name="PAD"), "PAD_SetSecondaryDrillEndLayer", 2, "PCB_LAYER_ID"
    yield on(reads, "SetPrimaryDrillSizeX"), "PAD_SetPrimaryDrillSizeX", 2, "int"
    yield on(reads, "SetPrimaryDrillSizeY"), "PAD_SetPrimaryDrillSizeY", 2, "int"

    yield fresh(lambda: pcbnew.VECTOR2I(3, 4), "Resize"), "VECTOR2I_Resize", 2, "int"
    yield fresh(lambda: pcbnew.VECTOR2I(0, 0), "Resize"), "VECTOR2I_Resize", 2, "int"
    yield fresh(lambda: pcbnew.VECTOR2I(3, 4), "Set", after=(0,)), "VECTOR2I_Set", 2, "long"
    yield fresh(lambda: pcbnew.VECTOR2I(3, 4), "Set", 0), "VECTOR2I_Set", 3, "long"
    yield fresh(lambda: pcbnew.VECTOR2I(3, 4), "__setitem__", 0), "VECTOR2I_x_set", 2, "int"
    yield fresh(lambda: pcbnew.VECTOR2I(3, 4), "__setitem__", 1), "VECTOR2I_y_set", 2, "int"
    yield lambda value: _seg.SEG.Square(value), "SEG_Square", 1, "int"
    yield lambda value: _seg.SEG(point, point, value), "new_SEG", 3, "int"
    yield on(_items.ZONE, "SetAssignedPriority"), "ZONE_SetAssignedPriority", 2, "unsigned int"
    for index, position in enumerate((2, 3, 4)):
        channels = [0, 0, 0]
        yield fresh(_color.COLOR4D, "FromCSSRGBA", *channels[:index], after=channels[index + 1 :]), "COLOR4D_FromCSSRGBA", position, "int"

    yield on(_connectivity.CONNECTIVITY_DATA, "IsConnectedOnLayer", item()), "CONNECTIVITY_DATA_IsConnectedOnLayer", 3, "int"
    yield on(_connectivity.CONNECTIVITY_DATA, "GetZoneIslandConnections", item(), after=([],)), "CONNECTIVITY_DATA_GetZoneIslandConnections", 3, "PCB_LAYER_ID"
    yield on(_design.BOARD_DESIGN_SETTINGS, "GetLayerClass"), "BOARD_DESIGN_SETTINGS_GetLayerClass", 2, "PCB_LAYER_ID"
    yield on(_drill.GENDRILL_WRITER_BASE, "SetMapFileFormat"), "GENDRILL_WRITER_BASE_SetMapFileFormat", 2, "PLOT_FORMAT"
    yield on(_drill.GERBER_WRITER, "SetFormat"), "GERBER_WRITER_SetFormat", 2, "int"
    yield on(_drill.EXCELLON_WRITER, "SetFormat", True), "EXCELLON_WRITER_SetFormat", 3, "GENDRILL_WRITER_BASE::ZEROS_FMT"
    yield on(_drill.EXCELLON_WRITER, "SetFormat", True, 0), "EXCELLON_WRITER_SetFormat", 4, "int"
    yield on(_drill.EXCELLON_WRITER, "SetFormat", True, 0, 0), "EXCELLON_WRITER_SetFormat", 5, "int"
    yield on(_zone_extra.ZONE_EXTRA, "SetFillFlag", after=(True,)), "ZONE_SetFillFlag", 2, "PCB_LAYER_ID"
    yield on(_board_extra.BOARD_EXTRA, "IsElementVisible"), "BOARD_IsElementVisible", 2, "GAL_LAYER_ID"
    yield on(_board_extra.BOARD_EXTRA, "SetElementVisibility", after=(True,)), "BOARD_SetElementVisibility", 2, "GAL_LAYER_ID"
    yield on(_board_more.BOARD_MORE, "AddArea", None, after=(0, point, 0)), "BOARD_AddArea", 3, "int"
    yield on(_board_more.BOARD_MORE, "AddArea", None, 0, after=(point, 0)), "BOARD_AddArea", 4, "PCB_LAYER_ID"
    yield on(_board_more.BOARD_MORE, "AddArea", None, 0, 0, point), "BOARD_AddArea", 6, "ZONE_BORDER_DISPLAY_STYLE"
    yield on(_board_more.BOARD_MORE, "ConvertBrdLayerToPolygonalContours", after=(buffer,)), "BOARD_ConvertBrdLayerToPolygonalContours", 2, "PCB_LAYER_ID"
    yield on(_board_reads.BOARD_READS, "LayerDepth", after=(0,)), "BOARD_LayerDepth", 2, "PCB_LAYER_ID"
    yield on(_board_reads.BOARD_READS, "LayerDepth", 0), "BOARD_LayerDepth", 3, "PCB_LAYER_ID"
    yield layer_count("SetCopperLayerCount"), "BOARD_SetCopperLayerCount", 2, "int"
    yield layer_count("SetUserDefinedLayerCount"), "BOARD_SetUserDefinedLayerCount", 2, "int"


OPTIONAL_INT = (
    (_items.PAD, "SetLocalClearance", "PAD"),
    (_items.PAD, "SetLocalSolderMaskMargin", "PAD"),
    (_items.PAD, "SetLocalSolderPasteMargin", "PAD"),
    (_items.PAD, "SetLocalThermalSpokeWidthOverride", "PAD"),
    (_items_footprint.FOOTPRINT, "SetLocalClearance", "FOOTPRINT"),
    (_items_footprint.FOOTPRINT, "SetLocalSolderMaskMargin", "FOOTPRINT"),
    (_items_footprint.FOOTPRINT, "SetLocalSolderPasteMargin", "FOOTPRINT"),
    (_padstack_reads.SOLDER_MASK_READS, "SetLocalSolderMaskMargin", "PCB_TRACK"),
)


class SwigIntegers(unittest.TestCase):
    def test_contract_a_value_kicad_refuses_raises_its_error_before_anything_changes(self):
        for call, method, position, kind in cases():
            message = f"in method '{method}', argument {position} of type '{kind}'"
            refused = [(1.5, TypeError), ("1", TypeError), (2**70, OverflowError)]
            if kind in ("unsigned int", "EDA_ITEM_FLAGS"):
                refused.append((-1, OverflowError))
            for value, error in refused:
                with self.subTest(method=method, position=position, value=value):
                    with self.assertRaises(error) as raised:
                        call(value)
                    self.assertEqual(str(raised.exception).split("\n")[0], message)

    def test_contract_a_bool_is_an_int_as_in_swig(self):
        for call, method, position, _ in cases():
            with self.subTest(method=method, position=position):
                try:
                    call(True)
                except (TypeError, OverflowError) as error:
                    self.assertNotIn(f"'{method}', argument {position} of type", str(error))
                except (KeyError, IndexError, AttributeError, ValueError):
                    pass

    def test_contract_optional_lengths_refuse_a_float_and_keep_none(self):
        for owner, name, class_name in OPTIONAL_INT:
            call = on(owner, name, class_name=class_name)
            with self.subTest(owner=owner.__name__, name=name):
                for value in (0.2e6, "1"):
                    with self.assertRaisesRegex(TypeError, "^Need an int or None$"):
                        call(value)
                with self.assertRaisesRegex(SystemError, f"{class_name}_{name}"):
                    call(2**31)
                with mock.patch("pcbnew._wire.append_message"):
                    call(None)

    def test_contract_the_thermal_gap_refuses_a_float(self):
        with self.assertRaisesRegex(TypeError, "PAD_SetLocalThermalGapOverride"):
            on(_items.PAD, "SetLocalThermalGapOverride")(0.5e6)
        with self.assertRaisesRegex(TypeError, "PLOTTER_PlotPoly"):
            plotter("PlotPoly", [pcbnew.VECTOR2I(0, 0)])(1.5)
        for before, position in (((), 3), ((0,), 4)):
            with self.assertRaisesRegex(OverflowError, f"'PLOTTER_PlotPoly', argument {position}"):
                plotter("PlotPoly", [pcbnew.VECTOR2I(0, 0)], *before)(2**70)

    def test_contract_the_guards_are_not_part_of_the_pcbnew_api(self):
        self.assertEqual([name for name in vars(pcbnew) if name.endswith(("int_argument", "optional_int", "_swig_int")) and not name.startswith("_")], [])

    def test_contract_an_integer_still_reaches_the_item_unchanged(self):
        track = item("PCB_TRACK")
        _items.PCB_TRACK.SetWidth(track, 250000)
        self.assertEqual(track._proto.width.value_nm, 250000)
        vector = pcbnew.VECTOR2I(1, 2)
        vector.Set(2**32 + 7, -3)
        self.assertEqual((vector.x, vector.y), (7, -3))
        point = pcbnew.wxPoint(0, 0)
        point.Set(1.5, 2)
        self.assertEqual((point.x, point.y), (1, 2))


def drops_errors(node):
    def broad(kind):
        return kind is None or getattr(kind, "id", None) in ("Exception", "BaseException")

    if isinstance(node, ast.ExceptHandler):
        return broad(node.type) and all(isinstance(line, (ast.Pass, ast.Continue)) or isinstance(line, ast.Return) and isinstance(line.value, (ast.Constant, type(None))) for line in node.body)
    return isinstance(node, ast.Call) and getattr(node.func, "attr", getattr(node.func, "id", None)) == "suppress" and any(broad(kind) for kind in node.args)


class DroppedErrors(unittest.TestCase):
    def test_contract_no_broad_handler_drops_an_error_outside_the_session_rollback(self):
        package = pathlib.Path(pcbnew.__file__).parent
        found = {path.name for path in package.glob("*.py") if any(drops_errors(node) for node in ast.walk(ast.parse(path.read_bytes())))}
        self.assertLessEqual(found, {"_session.py"})


if __name__ == "__main__":
    unittest.main()
