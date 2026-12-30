board = pcbnew.LoadBoard(BOARD_PATH)
p2_pads = sorted(board.GetPads(), key=uuid_of)
p2_vias = sorted((t for t in board.GetTracks() if t.GetClass() == "PCB_VIA"), key=uuid_of)
p2_footprints = sorted(board.GetFootprints(), key=uuid_of)
p2_layers = [pcbnew.F_Cu, pcbnew.B_Cu, pcbnew.In1_Cu, pcbnew.F_Mask, pcbnew.B_Mask, pcbnew.Edge_Cuts]
PS_READS = ("Mode", "UnconnectedLayerMode", "Name", "StartLayer", "EndLayer", "DrillShape", "GetOrientation", "GetBackdrillMode", "CustomShapeInZoneMode", "UniqueLayers", "LayerSet")
PS_OPAQUE = ("CustomName", "IsCapped", "IsFilled", "Drill", "SecondaryDrill", "TertiaryDrill", "FrontPostMachining", "BackPostMachining", "FrontOuterLayers", "BackOuterLayers")
PS_LAYER_READS = ("Shape", "AnchorShape", "Size", "Offset", "TrapezoidDeltaSize", "RoundRectRadiusRatio", "RoundRectRadius", "ChamferRatio", "ThermalSpokeAngle", "DefaultThermalSpokeAngleForShape", "EffectiveLayerFor", "HasExplicitDefinitionForLayer")
PS_LAYER_OPAQUE = ("ChamferPositions", "Clearance", "SolderMaskMargin", "SolderPasteMargin", "SolderPasteMarginRatio", "ZoneConnection", "ThermalSpokeWidth", "ThermalGap", "IsTented", "IsCovered", "IsPlugged", "CopperLayer", "Primitives")


def ps_state(stack):
    state = [getattr(stack, name)() for name in PS_READS]
    for layer in p2_layers:
        state += [getattr(stack, name)(layer) for name in PS_LAYER_READS]
    state += [stack.GetBackdrillSize(True) is not None, stack.GetBackdrillSize(False) is not None, stack.GetBackdrillEndLayer(True), stack.GetBackdrillEndLayer(False)]
    return state


for owner_label, owners in (("pad", p2_pads), ("via", p2_vias)):
    for item in sample(owners, uuid_of):
        label = f"padstack.{owner_label}[{uuid_of(item)}]"
        stack = item.Padstack()
        call(f"{label}.type", lambda: type(stack).__name__)
        call(f"{label}.state", lambda: ps_state(stack))
        for name in PS_OPAQUE:
            call(f"{label}.{name}", lambda: type(getattr(stack, name)()).__name__)
        for name in PS_LAYER_OPAQUE:
            call(f"{label}.{name}", lambda: type(getattr(stack, name)(pcbnew.F_Cu)).__name__)
        call(f"{label}.Similarity", lambda: [stack.Similarity(stack), stack.Similarity(p2_pads[0].Padstack())])
        call(f"{label}.Compare", lambda: [pcbnew.PADSTACK.Compare(stack, stack), pcbnew.PADSTACK.Compare(stack, p2_pads[-1].Padstack()) > 0, pcbnew.PADSTACK.Compare(p2_pads[-1].Padstack(), stack) > 0])
        call(f"{label}.eq", lambda: [stack == stack, stack != stack, stack == item.Padstack()])
        call(f"{label}.RelevantShapeLayers", lambda: stack.RelevantShapeLayers(p2_pads[0].Padstack()))


def ps_mutations(stack, tag):
    steps = [
        ("SetMode.1", lambda: stack.SetMode(pcbnew.PADSTACK.MODE_FRONT_INNER_BACK)),
        ("Mode", lambda: stack.Mode()),
        ("SetSize.F", lambda: stack.SetSize(pcbnew.VECTOR2I(1100000, 900000), pcbnew.F_Cu)),
        ("SetSize.B", lambda: stack.SetSize(pcbnew.VECTOR2I(-5, 700000), pcbnew.B_Cu)),
        ("SetSize.In1", lambda: stack.SetSize(pcbnew.VECTOR2I(500000, 500000), pcbnew.In1_Cu)),
        ("Size", lambda: [stack.Size(layer) for layer in (pcbnew.F_Cu, pcbnew.B_Cu, pcbnew.In1_Cu, pcbnew.In2_Cu, pcbnew.F_Mask)]),
        ("SetShape", lambda: [stack.SetShape(pcbnew.PAD_SHAPE_OVAL, pcbnew.F_Cu), stack.SetShape(pcbnew.PAD_SHAPE_ROUNDRECT, pcbnew.B_Cu), stack.SetShape(pcbnew.PAD_SHAPE_CHAMFERED_RECT, pcbnew.In1_Cu)]),
        ("Shape", lambda: [stack.Shape(layer) for layer in (pcbnew.F_Cu, pcbnew.B_Cu, pcbnew.In1_Cu, pcbnew.In5_Cu)]),
        ("SetAnchorShape", lambda: [stack.SetAnchorShape(pcbnew.PAD_SHAPE_CIRCLE, pcbnew.F_Cu), stack.AnchorShape(pcbnew.F_Cu)]),
        ("SetRoundRectRadiusRatio", lambda: [stack.SetRoundRectRadiusRatio(0.3, pcbnew.B_Cu), stack.RoundRectRadiusRatio(pcbnew.B_Cu), stack.RoundRectRadius(pcbnew.B_Cu)]),
        ("SetRoundRectRadius", lambda: [stack.SetRoundRectRadius(100000, pcbnew.B_Cu), stack.RoundRectRadiusRatio(pcbnew.B_Cu), stack.RoundRectRadius(pcbnew.B_Cu)]),
        ("SetChamferRatio", lambda: [stack.SetChamferRatio(0.25, pcbnew.F_Cu), stack.ChamferRatio(pcbnew.F_Cu)]),
        ("SetChamferPositions", lambda: [stack.SetChamferPositions(5, pcbnew.F_Cu), type(stack.ChamferPositions(pcbnew.F_Cu)).__name__]),
        ("SetThermalSpokeAngle", lambda: [stack.SetThermalSpokeAngle(pcbnew.EDA_ANGLE(33, pcbnew.DEGREES_T), pcbnew.F_Cu), stack.ThermalSpokeAngle(pcbnew.F_Cu), stack.ThermalSpokeAngle(pcbnew.B_Cu)]),
        ("SetDrillShape", lambda: [stack.SetDrillShape(pcbnew.PAD_DRILL_SHAPE_OBLONG), stack.DrillShape()]),
        ("SetOrientation", lambda: [stack.SetOrientation(pcbnew.EDA_ANGLE(-90, pcbnew.DEGREES_T)), stack.GetOrientation()]),
        ("SetUnconnectedLayerMode", lambda: [stack.SetUnconnectedLayerMode(pcbnew.UNCONNECTED_LAYER_MODE_REMOVE_ALL), stack.UnconnectedLayerMode()]),
        ("SetCustomShapeInZoneMode", lambda: [stack.SetCustomShapeInZoneMode(pcbnew.CUSTOM_SHAPE_ZONE_MODE_CONVEXHULL), stack.CustomShapeInZoneMode()]),
        ("SetCustomName", lambda: [stack.SetCustomName("custom"), stack.Name(), str(stack.Name())]),
        ("SetLayerSet", lambda: [stack.SetLayerSet(pcbnew.LSET.AllCuMask()), stack.LayerSet()]),
        ("SetBackdrillMode.top", lambda: [stack.SetBackdrillMode(pcbnew.BACKDRILL_MODE_BACKDRILL_TOP), stack.GetBackdrillMode(), stack.GetBackdrillEndLayer(True)]),
        ("SetBackdrillSize", lambda: [stack.SetBackdrillSize(False, 300000), stack.SetBackdrillEndLayer(False, pcbnew.In2_Cu), stack.GetBackdrillMode(), stack.GetBackdrillEndLayer(False), stack.GetBackdrillEndLayer(True)]),
        ("SetBackdrillSize.none", lambda: [stack.SetBackdrillSize(True, None), stack.GetBackdrillMode()]),
        ("SetBackdrillEndLayer.undef", lambda: [stack.SetBackdrillEndLayer(False, pcbnew.UNDEFINED_LAYER), stack.GetBackdrillMode()]),
        ("SetBackdrillMode.both", lambda: [stack.SetBackdrillMode(pcbnew.BACKDRILL_MODE_BACKDRILL_BOTH), stack.GetBackdrillMode()]),
        ("SetBackdrillMode.none", lambda: [stack.SetBackdrillMode(pcbnew.BACKDRILL_MODE_NO_BACKDRILL), stack.GetBackdrillMode()]),
        ("state", lambda: ps_state(stack)),
        ("SetMode.2", lambda: [stack.SetMode(pcbnew.PADSTACK.MODE_CUSTOM), stack.Mode(), stack.EffectiveLayerFor(pcbnew.In3_Cu), stack.EffectiveLayerFor(pcbnew.B_Cu), stack.HasExplicitDefinitionForLayer(pcbnew.In1_Cu)]),
        ("SetMode.0", lambda: [stack.SetMode(pcbnew.PADSTACK.MODE_NORMAL), stack.Mode(), stack.EffectiveLayerFor(pcbnew.B_Cu), stack.UniqueLayers()]),
        ("SetMode.1.layers", lambda: [stack.SetMode(pcbnew.PADSTACK.MODE_FRONT_INNER_BACK), stack.UniqueLayers(), stack.EffectiveLayerFor(pcbnew.In7_Cu), stack.EffectiveLayerFor(pcbnew.B_Mask)]),
        ("RelevantShapeLayers", lambda: [stack.RelevantShapeLayers(pcbnew.PADSTACK(None)), pcbnew.PADSTACK(None).RelevantShapeLayers(pcbnew.PADSTACK(None))]),
        ("Primitives.clear", lambda: stack.ClearPrimitives(pcbnew.F_Cu)),
        ("Primitives.add.bad", lambda: stack.AddPrimitive(5, pcbnew.F_Cu)),
        ("Primitives.append.list", lambda: stack.AppendPrimitives([pcbnew.PCB_SHAPE()], pcbnew.F_Cu)),
        ("Primitives.append.vec", lambda: stack.AppendPrimitives(pcbnew.VECTOR_SHAPEPTR(), pcbnew.F_Cu)),
        ("Primitives.replace.vec", lambda: stack.ReplacePrimitives(pcbnew.VECTOR_SHAPEPTR(), pcbnew.B_Cu)),
        ("Primitives.get", lambda: type(stack.Primitives(pcbnew.F_Cu)).__name__),
        ("copy", lambda: [(lambda c: [c.Mode(), c.Size(pcbnew.F_Cu), c.Shape(pcbnew.F_Cu)])(pcbnew.PADSTACK(stack))]),
        ("bad.layer", lambda: stack.Size("a")),
        ("bad.layer.float", lambda: stack.Shape(1.5)),
        ("bad.size", lambda: stack.SetSize(5, pcbnew.F_Cu)),
        ("bad.angle", lambda: stack.SetOrientation(5)),
        ("bad.new", lambda: pcbnew.PADSTACK()),
        ("bad.new.int", lambda: pcbnew.PADSTACK(5)),
        ("Serialize", lambda: stack.Serialize(5)),
        ("Deserialize", lambda: stack.Deserialize(5)),
        ("ForEachUniqueLayer", lambda: stack.ForEachUniqueLayer(lambda layer: None)),
    ]
    for step, action in steps:
        call(f"padstack.mut.{tag}.{step}", action)


ps_mutations(pcbnew.PADSTACK(None), "standalone")
if p2_pads:
    p2_clone = p2_pads[0].ClonePad()
    ps_mutations(p2_clone.Padstack(), "pad0")
call("padstack.constants", lambda: [pcbnew.PADSTACK.ALL_LAYERS, pcbnew.PADSTACK.INNER_LAYERS, pcbnew.PADSTACK.TYPE_NORMAL, pcbnew.PADSTACK.TYPE_VIA, pcbnew.PADSTACK.TYPE_MOUNTING])


def via_mutations(via, tag):
    steps = [
        ("SetViaType.blind", lambda: [via.SetViaType(pcbnew.VIATYPE_BLIND), via.GetViaType(), via.TopLayer(), via.BottomLayer()]),
        ("SetLayerPair", lambda: [via.SetLayerPair(pcbnew.F_Cu, pcbnew.In1_Cu), via.TopLayer(), via.BottomLayer(), via.GetLayerSet(), via.IsOnLayer(pcbnew.F_Cu), via.IsOnLayer(pcbnew.B_Cu), via.IsOnLayer(pcbnew.F_Mask)]),
        ("SetLayerPair.swap", lambda: [via.SetLayerPair(pcbnew.B_Cu, pcbnew.F_Cu), via.TopLayer(), via.BottomLayer()]),
        ("SetTopLayer", lambda: [via.SetTopLayer(pcbnew.In1_Cu), via.TopLayer(), via.BottomLayer(), via.SetTopLayer(via.BottomLayer()), via.TopLayer()]),
        ("SetBottomLayer", lambda: [via.SetBottomLayer(pcbnew.B_Cu), via.TopLayer(), via.BottomLayer(), via.SetBottomLayer(via.TopLayer()), via.BottomLayer()]),
        ("SetLayer", lambda: [via.SetLayer(pcbnew.F_Cu), via.GetLayer(), via.TopLayer()]),
        ("HasValidLayerPair", lambda: [via.HasValidLayerPair(2), via.HasValidLayerPair(4), via.HasValidLayerPair(8)]),
        ("SetViaType.through", lambda: [via.SetViaType(pcbnew.VIATYPE_THROUGH), via.TopLayer(), via.BottomLayer(), via.GetLayerSet()]),
        ("SetViaType.micro", lambda: [via.SetViaType(pcbnew.VIATYPE_MICROVIA), via.IsMicroVia(), via.TopLayer(), via.BottomLayer()]),
        ("SetKeepStartEnd", lambda: [via.SetKeepStartEnd(True), via.GetKeepStartEnd(), via.GetRemoveUnconnected(), via.SetKeepStartEnd(False), via.GetKeepStartEnd(), via.GetRemoveUnconnected()]),
        ("SetKeepStartEnd.flash", lambda: [via.SetKeepStartEnd(True), [via.FlashLayer(layer) for layer in p2_layers], via.FlashLayer(pcbnew.LSET.AllCuMask()), via.FlashLayer(pcbnew.LSET())]),
        ("SetRemoveUnconnected.flash", lambda: [via.SetRemoveUnconnected(True), [via.FlashLayer(layer) for layer in p2_layers], via.ConditionallyFlashed(pcbnew.F_Cu), via.ConditionallyFlashed(pcbnew.In1_Cu)]),
        ("SetFrontWidth", lambda: [via.SetFrontWidth(1234000), via.GetFrontWidth(), via.GetWidth(pcbnew.F_Cu)]),
        ("Tenting", lambda: [via.SetFrontTentingMode(pcbnew.TENTING_MODE_NOT_TENTED), via.GetFrontTentingMode(), via.IsOnLayer(pcbnew.F_Mask), via.GetLayerSet(), via.SetBackTentingMode(pcbnew.TENTING_MODE_TENTED), via.GetBackTentingMode(), via.IsTented(pcbnew.B_Cu), via.SetFrontTentingMode(pcbnew.TENTING_MODE_FROM_BOARD), via.GetFrontTentingMode()]),
        ("Covering", lambda: [via.SetFrontCoveringMode(pcbnew.COVERING_MODE_COVERED), via.GetFrontCoveringMode(), via.SetBackCoveringMode(pcbnew.COVERING_MODE_NOT_COVERED), via.GetBackCoveringMode(), via.SetFrontCoveringMode(pcbnew.COVERING_MODE_FROM_BOARD), via.GetFrontCoveringMode()]),
        ("Plugging", lambda: [via.SetFrontPluggingMode(pcbnew.PLUGGING_MODE_PLUGGED), via.GetFrontPluggingMode(), via.SetBackPluggingMode(pcbnew.PLUGGING_MODE_NOT_PLUGGED), via.GetBackPluggingMode(), via.SetFrontPluggingMode(pcbnew.PLUGGING_MODE_FROM_BOARD), via.GetFrontPluggingMode()]),
        ("CappingFilling", lambda: [via.SetCappingMode(pcbnew.CAPPING_MODE_CAPPED), via.GetCappingMode(), via.GetPrimaryDrillCappedFlag(), via.SetFillingMode(pcbnew.FILLING_MODE_NOT_FILLED), via.GetFillingMode(), via.GetPrimaryDrillFilledFlag(), via.SetCappingMode(pcbnew.CAPPING_MODE_FROM_BOARD), via.GetCappingMode()]),
        ("SetDrillDefault", lambda: [via.SetDrillDefault(), via.GetDrill()]),
        ("IsFree", lambda: [via.SetIsFree(True), via.GetIsFree(), via.GetIsNotFree(), via.SetIsNotFree(True), via.GetIsFree(), via.SetIsFree(), via.GetIsFree()]),
        ("SolderMask", lambda: [via.SetHasSolderMask(True), via.HasSolderMask(), via.SetLocalSolderMaskMargin(7), via.GetLocalSolderMaskMargin(), via.SetLocalSolderMaskMargin(None), via.GetLocalSolderMaskMargin()]),
        ("Backdrill.sanitize", lambda: [via.SetBackdrillMode(pcbnew.BACKDRILL_MODE_BACKDRILL_BOTTOM), via.SetBottomBackdrillLayer(pcbnew.In1_Cu), via.SetBottomBackdrillSize(300000), via.GetBottomBackdrillSize(), via.SanitizeLayers(), via.GetBottomBackdrillSize(), via.GetBottomBackdrillLayer()]),
        ("SecondaryDrill", lambda: [via.SetSecondaryDrillStartLayer(pcbnew.F_Cu), via.SetSecondaryDrillEndLayer(pcbnew.In1_Cu), via.SetSecondaryDrillSizeX(100000), via.SetSecondaryDrillSizeY(100000), via.GetSecondaryDrillStartLayer(), via.GetSecondaryDrillEndLayer(), via.GetSecondaryDrillSize(), via.ClearSecondaryDrillSize(), via.GetSecondaryDrillSize()]),
        ("TertiaryDrill", lambda: [via.SetTertiaryDrillStartLayer(pcbnew.B_Cu), via.SetTertiaryDrillEndLayer(pcbnew.In1_Cu), via.SetTertiaryDrillSizeX(100000), via.GetTertiaryDrillStartLayer(), via.GetTertiaryDrillEndLayer(), via.ClearTertiaryDrillSize(), via.GetTertiaryDrillSize()]),
        ("PostMachining", lambda: [via.SetFrontPostMachiningMode(2), via.SetFrontPostMachiningSize(10), via.SetFrontPostMachiningDepth(20), via.SetFrontPostMachiningAngle(30), via.SetBackPostMachiningMode(3), via.SetBackPostMachiningSize(40), via.SetBackPostMachiningDepth(50), via.SetBackPostMachiningAngle(60), via.GetFrontPostMachiningMode(), via.GetFrontPostMachiningSize(), via.GetFrontPostMachiningDepth(), via.GetFrontPostMachiningAngle(), via.GetBackPostMachiningMode(), via.GetBackPostMachiningSize(), via.GetBackPostMachiningDepth(), via.GetBackPostMachiningAngle()]),
        ("PostMachining.optional", lambda: via.SetFrontPostMachining(None)),
        ("PostMachining.flags", lambda: [type(via.GetFrontPostMachining()).__name__, type(via.GetBackPostMachining()).__name__, type(via.GetPrimaryDrillCapped()).__name__, via.SetPrimaryDrillCappedFlag(True), via.GetPrimaryDrillCappedFlag(), via.SetPrimaryDrillFilledFlag(True), via.GetPrimaryDrillFilledFlag()]),
        ("PrimaryDrillOptional", lambda: via.SetPrimaryDrillCapped(True)),
        ("ZoneLayerOverride", lambda: [via.SetZoneLayerOverride(pcbnew.F_Cu, pcbnew.ZLO_FORCE_FLASHED), via.GetZoneLayerOverride(pcbnew.F_Cu), via.GetZoneLayerOverride(pcbnew.B_Cu), via.ClearZoneLayerOverrides(), via.GetZoneLayerOverride(pcbnew.F_Cu)]),
        ("SetPadstack", lambda: [via.SetPadstack(pcbnew.PADSTACK(None)), via.Padstack().Mode(), via.TopLayer(), via.BottomLayer()]),
        ("SetPadstack.bad", lambda: via.SetPadstack(5)),
        ("LayerPair.args", lambda: via.LayerPair(1, 2)),
        ("GetOutermostConnectedLayers.args", lambda: via.GetOutermostConnectedLayers(1, 2)),
        ("GetMinAnnulus.args", lambda: via.GetMinAnnulus(pcbnew.F_Cu)),
        ("GetMinAnnulus", lambda: [via.GetMinAnnulus(layer, None) for layer in p2_layers]),
        ("ApproxCollinear", lambda: via.ApproxCollinear(via)),
        ("bad.layer", lambda: via.SetTopLayer("a")),
        ("bad.mode", lambda: via.SetFrontTentingMode(9)),
        ("bad.bool", lambda: via.SetKeepStartEnd(5)),
    ]
    for step, action in steps:
        call(f"via2.mut.{tag}.{step}", action)


p2_fresh = pcbnew.PCB_VIA(board)
via_mutations(p2_fresh, "fresh")
if p2_vias:
    p2_fresh_copy = pcbnew.PCB_VIA(board)
    p2_fresh_copy.SetPadstack(p2_vias[0].Padstack())
    via_mutations(p2_fresh_copy, "copy")

p2_tracks = sorted((t for t in board.GetTracks() if t.GetClass() == "PCB_TRACK"), key=uuid_of)
p2_arcs = sorted((t for t in board.GetTracks() if t.GetClass() == "PCB_ARC"), key=uuid_of)
for item in sample(p2_tracks, uuid_of):
    label = f"track2[{uuid_of(item)}]"
    call(f"{label}.ApproxCollinear", lambda: [item.ApproxCollinear(item), item.ApproxCollinear(p2_tracks[0])])
    call(f"{label}.GetEndPoint", lambda: item.GetEndPoint(0))
    call(f"{label}.solder_mask", lambda: [item.HasSolderMask(), item.GetLocalSolderMaskMargin()])
    call(f"{label}.width_constraint", lambda: type(item.GetWidthConstraint()).__name__)
    call(f"{label}.serialize", lambda: item.Serialize(5))
    call(f"{label}.deserialize", lambda: item.Deserialize(5))
    call(f"{label}.lod", lambda: item.ViewGetLOD(0, 0))
for item in sample(p2_arcs, uuid_of):
    label = f"arc2[{uuid_of(item)}]"
    call(f"{label}.IsCCW", lambda: item.IsCCW())
    call(f"{label}.IsDegenerated", lambda: [item.IsDegenerated(), item.IsDegenerated(1), item.IsDegenerated(10000000)])
    call(f"{label}.ApproxCollinear", lambda: item.ApproxCollinear(item))
p2_track_new = pcbnew.PCB_TRACK(board)
p2_track_new.SetStart(pcbnew.VECTOR2I(0, 0))
p2_track_new.SetEnd(pcbnew.VECTOR2I(1000000, 0))
call("track2.mut.mask", lambda: [p2_track_new.SetHasSolderMask(True), p2_track_new.HasSolderMask(), p2_track_new.GetLayerSet(), p2_track_new.SetLocalSolderMaskMargin(5), p2_track_new.GetLocalSolderMaskMargin(), p2_track_new.GetSolderMaskExpansion(), p2_track_new.SetLocalSolderMaskMargin(None), p2_track_new.GetLocalSolderMaskMargin()])
call("track2.mut.mask.bad", lambda: p2_track_new.SetHasSolderMask(5))
call("track2.mut.collinear", lambda: [p2_track_new.ApproxCollinear(p2_track_new), p2_track_new.ApproxCollinear(p2_tracks[0])])
p2_arc_new = pcbnew.PCB_ARC(board)
p2_arc_new.SetStart(pcbnew.VECTOR2I(0, 0))
p2_arc_new.SetMid(pcbnew.VECTOR2I(1000000, 1000000))
p2_arc_new.SetEnd(pcbnew.VECTOR2I(2000000, 0))
call("arc2.new.IsCCW", lambda: [p2_arc_new.IsCCW(), p2_arc_new.IsDegenerated(), p2_arc_new.SetMid(pcbnew.VECTOR2I(1000000, -1000000)), p2_arc_new.IsCCW(), p2_arc_new.SetMid(pcbnew.VECTOR2I(1, 1)), p2_arc_new.IsDegenerated(), p2_arc_new.IsDegenerated(100000000)])


p2_fp_all = sorted(board.GetFootprints(), key=uuid_of)


def p2_poly(ps):
    count = ps.OutlineCount()
    first = (lambda point: (point.x, point.y))(ps.Outline(0).CPoint(0)) if count and ps.Outline(0).PointCount() else None
    return [count, [ps.Outline(i).PointCount() for i in range(count)], [ps.HoleCount(i) for i in range(count)], first]


def p2_transform(item, method, *arguments):
    ps = pcbnew.SHAPE_POLY_SET()
    getattr(item, method)(ps, *arguments)
    return p2_poly(ps)


def p2_merge(item, layer, *rest):
    ps = pcbnew.SHAPE_POLY_SET()
    item.MergePrimitivesAsPolygon(layer, ps, *rest)
    return p2_poly(ps)


P2_PAD_EXPRS = [
    "item.GetBoundingRadius()",
    "item.GetBoundingBox()",
    "item.HitTest(item.GetPosition())",
    "item.HitTest(item.GetPosition(), 100)",
    "item.HitTest(pcbnew.VECTOR2I(0, 0))",
    "item.HitTest(pcbnew.BOX2I(item.GetPosition(), pcbnew.VECTOR2I(10, 10)), False)",
    "item.HitTest(pcbnew.BOX2I(item.GetPosition(), pcbnew.VECTOR2I(10, 10)), True)",
    "item.HitTest(item.GetBoundingBox(), True)",
    "item.HitTest(item.GetBoundingBox(), False, 100)",
    "item.HitTest(pcbnew.SHAPE_LINE_CHAIN(), False)",
    "item.HitTest(5)",
    "item.HitTest()",
    "type(item.GetEffectiveShape()).__name__",
    "type(item.GetEffectiveShape(pcbnew.F_Cu)).__name__",
    "p2_poly(item.GetEffectivePolygon(pcbnew.F_Cu))",
    "p2_poly(item.GetEffectivePolygon(pcbnew.F_Cu, pcbnew.ERROR_OUTSIDE))",
    "p2_poly(item.GetEffectivePolygon(pcbnew.B_Cu))",
    "item.BuildEffectivePolygon()",
    "item.BuildEffectiveShapes()",
    "p2_transform(item, 'TransformShapeToPolygon', pcbnew.F_Cu, 0, 5000, pcbnew.ERROR_INSIDE)",
    "p2_transform(item, 'TransformShapeToPolygon', pcbnew.F_Cu, 100000, 10000, pcbnew.ERROR_OUTSIDE)",
    "p2_transform(item, 'TransformHoleToPolygon', 0, 5000)",
    "p2_transform(item, 'TransformHoleToPolygon', 0, 5000, pcbnew.ERROR_INSIDE)",
    "p2_transform(item, 'TransformHoleToPolygon', 50000, 10000, pcbnew.ERROR_OUTSIDE)",
    "p2_poly(item.GetCustomShapeAsPolygon(pcbnew.F_Cu))",
    "p2_merge(item, pcbnew.F_Cu)",
    "item.GetOwnClearance(pcbnew.F_Cu)",
    "item.GetOwnClearance(pcbnew.B_Cu)",
    "item.GetOwnClearance(pcbnew.F_Mask)",
    "item.GetOwnClearance(pcbnew.F_Cu, None)",
    "item.GetOwnClearance('x')",
    "item.ShapePos(pcbnew.F_Cu)",
    "item.ViewGetLOD(0, 0)",
    "type(item.GetPrimitives(pcbnew.F_Cu)).__name__",
    "item.GetPrimitives()",
    "item.CheckPad(pcbnew.EDA_UNITS_MM, True, None)",
    "item.CheckPad()",
]

for item in sample(p2_pads, uuid_of):
    label = f"pad3[{uuid_of(item)}]"
    for index, text in enumerate(P2_PAD_EXPRS):
        call(f"{label}.{index}.{text[:48]}", lambda text=text: eval(text, globals(), {"item": item}))

P2_FP_EXPRS = [
    "item.GetPad(item.Pads()[0].GetPosition())",
    "item.GetPad(item.Pads()[0].GetPosition(), pcbnew.LSET.AllCuMask()).GetNumber()",
    "item.GetPad(pcbnew.VECTOR2I(0, 0))",
    "item.GetPad(item.Pads()[0].GetPosition(), pcbnew.LSET())",
    "item.GetPad(5)",
    "item.HitTest(item.GetPosition())",
    "item.HitTest(item.GetPosition(), 100)",
    "item.HitTest(item.GetBoundingBox(), False)",
    "item.HitTest(item.GetBoundingBox(), True)",
    "item.HitTest(pcbnew.SHAPE_LINE_CHAIN(), False)",
    "item.HitTestAccurate(item.GetPosition())",
    "item.HitTestAccurate(pcbnew.VECTOR2I(0, 0), 5)",
    "item.HitTestOnLayer(item.GetPosition(), pcbnew.F_Cu)",
    "item.HitTestOnLayer(item.GetBoundingBox(), False, pcbnew.F_Cu)",
    "type(item.GetEffectiveShape()).__name__",
    "type(item.GetBoundingHull()).__name__",
    "item.GetBoundingHull().OutlineCount()",
    "item.GetBoundingHull(pcbnew.F_Cu).OutlineCount()",
    "p2_poly(item.GetBoundingHull())",
    "type(item.GetCourtyard(pcbnew.F_CrtYd)).__name__",
    "p2_poly(item.GetCourtyard(pcbnew.F_CrtYd))",
    "p2_poly(item.GetCourtyard(pcbnew.B_CrtYd))",
    "p2_poly(item.GetCourtyard(pcbnew.F_Cu))",
    "p2_poly(item.GetCachedCourtyard(pcbnew.F_CrtYd))",
    "item.BuildCourtyardCaches()",
    "item.GetLayerBoundingBox(pcbnew.LSET.AllCuMask())",
    "item.GetLayerBoundingBox(pcbnew.LSET())",
    "item.GetFpPadsLocalBbox()",
    "item.GetFpPadsLocalBbox(1)",
    "item.GetBoundingBox(False)",
    "item.GetBoundingBox(True)",
    "item.InvalidateGeometryCaches()",
    "item.CoverageRatio(5)",
    "item.ViewGetLOD(0, 0)",
    "item.FootprintNeedsUpdate(item)",
    "item.FootprintNeedsUpdate(item, 0)",
    "item.FootprintNeedsUpdate(item, 1)",
    "item.FootprintNeedsUpdate(item, 2)",
    "item.FootprintNeedsUpdate(pcbnew.FOOTPRINT(board))",
    "item.FootprintNeedsUpdate(pcbnew.FOOTPRINT(item), 2)",
    "item.FootprintNeedsUpdate(1)",
    "item.FootprintNeedsUpdate()",
    "item.ResolveTextVar('REFERENCE')",
    "item.ResolveTextVar('VALUE', 1)",
    "item.ResolveTextVar('LAYER')",
    "item.ResolveTextVar('FOOTPRINT_NAME')",
    "item.ResolveTextVar('FOOTPRINT_LIBRARY')",
    "item.ResolveTextVar('NET_NAME(1)')",
    "item.ResolveTextVar('PIN_NAME(1)')",
    "item.ResolveTextVar('NET_CLASS(zz)')",
    "item.ResolveTextVar('Datasheet')",
    "item.ResolveTextVar('NOPE')",
    "item.ResolveTextVar('')",
    "item.ResolveTextVar()",
    "item.GetContextualTextVars([])",
    "item.GetContextualTextVars('x')",
    "item.GetContextualTextVars()",
    "item.AutoPositionFields(1)",
    "item.ApplyDefaultSettings(board)",
    "item.ApplyDefaultSettings(1, True, True, True, True, True)",
    "item.FixUpPadsForBoard(1)",
    "item.FixUpPadsForBoard()",
    "item.RemoveNative(1)",
    "item.DuplicateItem(True)",
    "p2_transform(item, 'TransformPadsToPolySet', pcbnew.F_Cu, 0, 5000, pcbnew.ERROR_INSIDE)",
    "p2_transform(item, 'TransformPadsToPolySet', pcbnew.F_Cu, 100000, 10000, pcbnew.ERROR_OUTSIDE)",
    "p2_transform(item, 'TransformFPShapesToPolySet', pcbnew.F_SilkS, 0, 5000, pcbnew.ERROR_INSIDE)",
    "p2_transform(item, 'TransformFPShapesToPolySet', pcbnew.F_SilkS, 0, 5000, pcbnew.ERROR_INSIDE, False, True, False)",
    "p2_transform(item, 'TransformFPShapesToPolySet', pcbnew.F_SilkS, 0, 5000, pcbnew.ERROR_INSIDE, True, False, False)",
    "p2_transform(item, 'TransformFPShapesToPolySet', pcbnew.F_Fab, 20000, 5000, pcbnew.ERROR_OUTSIDE, True, True, True)",
    "p2_transform(item, 'TransformFPShapesToPolySet', pcbnew.UNDEFINED_LAYER, 0, 5000, pcbnew.ERROR_INSIDE, True, True, True)",
]

for item in sample(p2_fp_all, uuid_of):
    label = f"fp3[{uuid_of(item)}]"
    for index, text in enumerate(P2_FP_EXPRS):
        call(f"{label}.{index}.{text[:48]}", lambda text=text: eval(text, globals(), {"item": item}))

P2_FP_MUTATIONS = [
    ("local_bbox", "copy.GetFpPadsLocalBbox()"),
    ("auto_position.before", "[copy.Reference().GetPosition(), copy.Value().GetPosition()]"),
    ("auto_position", "[copy.Reference().SetPosition(pcbnew.VECTOR2I(0, 0)), copy.Value().SetPosition(pcbnew.VECTOR2I(0, 0)), copy.AutoPositionFields(), copy.Reference().GetPosition(), copy.Value().GetPosition(), copy.Reference().GetTextAngle()]"),
    ("apply_defaults", "[copy.ApplyDefaultSettings(board, True, True, True, True, True), copy.Reference().GetTextSize(), copy.Reference().GetTextThickness(), copy.Value().GetTextSize(), [shape.GetWidth() for shape in copy.GraphicalItems() if shape.GetClass() == 'PCB_SHAPE'][:6]]"),
    ("apply_defaults.none", "[copy.ApplyDefaultSettings(board, False, False, False, False, False), copy.Reference().GetTextSize()]"),
    ("fixup", "[copy.FixUpPadsForBoard(board), copy.FixUpPadsForBoard(None), [pad.GetLayerSet().Seq() for pad in copy.Pads()][:2]]"),
    ("duplicate.pad", "[copy.DuplicateItem(True, None, copy.Pads()[0]).GetClass(), len(copy.Pads())]"),
    ("duplicate.pad.add", "[copy.DuplicateItem(True, None, copy.Pads()[0], True).GetClass(), len(copy.Pads())]"),
    ("duplicate.graphic", "[copy.DuplicateItem(True, None, copy.GraphicalItems()[0]).GetClass(), len(copy.GraphicalItems())]"),
    ("duplicate.field", "[copy.DuplicateItem(True, None, copy.Reference()).GetClass()]"),
    ("duplicate.self", "copy.DuplicateItem(True, None, copy)"),
    ("duplicate.type", "type(copy.DuplicateItem(True, None, copy.Pads()[0])).__name__"),
    ("remove.pad", "[copy.RemoveNative(copy.Pads()[0]), len(copy.Pads()), copy.GetFpPadsLocalBbox()]"),
    ("remove.pad.mode", "[copy.RemoveNative(copy.Pads()[0], pcbnew.REMOVE_MODE_BULK), len(copy.Pads())]"),
    ("remove.graphic", "[copy.RemoveNative(copy.GraphicalItems()[0]), len(copy.GraphicalItems())]"),
    ("remove.foreign", "[copy.RemoveNative(p2_pads[0]), len(copy.Pads())]"),
    ("remove.container.bad", "copy.Remove(5)"),
    ("remove.container.args", "copy.Remove(copy.GraphicalItems()[0], 5)"),
    ("delete.container.bad", "copy.Delete(5)"),
    ("delete.native.bad", "copy.DeleteNative(5)"),
]

for item in sample(p2_fp_all, uuid_of):
    for name, text in P2_FP_MUTATIONS:
        copy = pcbnew.FOOTPRINT(item)
        call(f"fp3.mut[{uuid_of(item)}].{name}", lambda text=text, copy=copy: eval(text, globals(), {"copy": copy}))

P2_TRACK_EXPRS = [
    "item.HitTest(item.GetStart())",
    "item.HitTest(item.GetEnd(), 100)",
    "item.HitTest(pcbnew.VECTOR2I(0, 0))",
    "item.HitTest(pcbnew.BOX2I(item.GetStart(), pcbnew.VECTOR2I(10, 10)), False)",
    "item.HitTest(pcbnew.BOX2I(item.GetStart(), pcbnew.VECTOR2I(10, 10)), True)",
    "item.HitTest(item.GetBoundingBox(), True)",
    "item.HitTest(item.GetBoundingBox(), False, 1000)",
    "item.HitTest(pcbnew.SHAPE_LINE_CHAIN(), False)",
    "item.HitTest(5)",
    "item.HitTest()",
    "p2_transform(item, 'TransformShapeToPolygon', pcbnew.F_Cu, 0, 5000, pcbnew.ERROR_INSIDE)",
    "p2_transform(item, 'TransformShapeToPolygon', pcbnew.F_Cu, 100000, 10000, pcbnew.ERROR_OUTSIDE)",
    "p2_transform(item, 'TransformShapeToPolygon', pcbnew.F_Mask, 0, 5000, pcbnew.ERROR_INSIDE)",
    "item.GetOwnClearance(pcbnew.F_Cu)",
    "item.GetOwnClearance(pcbnew.B_Cu)",
]

for kind, owners in (("track3", p2_tracks), ("arc3", p2_arcs), ("via3", p2_vias)):
    for item in sample(owners, uuid_of):
        label = f"{kind}[{uuid_of(item)}]"
        for index, text in enumerate(P2_TRACK_EXPRS):
            call(f"{label}.{index}.{text[:48]}", lambda text=text: eval(text, globals(), {"item": item}))

def p2_child_shapes(footprint, rotate):
    origin = footprint.GetPosition()
    at = lambda x, y: origin + pcbnew.VECTOR2I(x, y)
    made = []
    for kind in (pcbnew.SHAPE_T_SEGMENT, pcbnew.SHAPE_T_RECT, pcbnew.SHAPE_T_CIRCLE, pcbnew.SHAPE_T_ARC, pcbnew.SHAPE_T_POLY, pcbnew.SHAPE_T_BEZIER):
        for width, filled in ((0, False), (200000, False), (200000, True)):
            shape = pcbnew.PCB_SHAPE()
            shape.SetShape(kind)
            shape.SetLayer(pcbnew.F_SilkS)
            shape.SetWidth(width)
            if kind == pcbnew.SHAPE_T_ARC:
                shape.SetArcGeometry(at(1000000, 0), at(0, 1000000), at(-1000000, 0))
            elif kind == pcbnew.SHAPE_T_POLY:
                shape.SetPolyPoints([at(0, 0), at(2000000, 300000), at(900000, 1700000)])
            elif kind == pcbnew.SHAPE_T_BEZIER:
                shape.SetStart(at(0, 0))
                shape.SetBezierC1(at(500000, 1500000))
                shape.SetBezierC2(at(1500000, -1500000))
                shape.SetEnd(at(2000000, 0))
                shape.RebuildBezierToSegmentsPointsList(5000)
            else:
                shape.SetStart(at(100000, 200000))
                shape.SetEnd(at(1900000, 1300000))
            shape.SetFilled(filled and kind != pcbnew.SHAPE_T_SEGMENT)
            made.append(shape)
    rounded = pcbnew.PCB_SHAPE()
    rounded.SetShape(pcbnew.SHAPE_T_RECT)
    rounded.SetLayer(pcbnew.F_SilkS)
    rounded.SetStart(at(0, 0))
    rounded.SetEnd(at(3000000, 2000000))
    rounded.SetCornerRadius(500000)
    rounded.SetFilled(True)
    made.append(rounded)
    rows = []
    for shape in made:
        footprint.Add(shape)
        if rotate:
            shape.Rotate(origin, pcbnew.EDA_ANGLE(30, pcbnew.DEGREES_T))
        box = shape.GetBoundingBox()
        rows.append([shape.GetShape(), box.GetLeft(), box.GetTop(), box.GetRight(), box.GetBottom(), shape.GetBoundingBox().GetCenter().x, shape.GetBoundingBox().GetCenter().y])
    footprint_box = footprint.GetBoundingBox(False)
    return [rows, all(footprint_box.GetLeft() <= row[1] and footprint_box.GetTop() <= row[2] and row[3] <= footprint_box.GetRight() and row[4] <= footprint_box.GetBottom() for row in rows)]


def p2_detached_rotate(angle):
    rows = []
    for corner in (0, 400000):
        shape = pcbnew.PCB_SHAPE()
        shape.SetShape(pcbnew.SHAPE_T_RECT)
        shape.SetStart(pcbnew.VECTOR2I(1000000, 2000000))
        shape.SetEnd(pcbnew.VECTOR2I(4000000, 3500000))
        shape.SetCornerRadius(corner)
        shape.SetFilled(True)
        shape.Rotate(pcbnew.VECTOR2I(500000, 700000), pcbnew.EDA_ANGLE(angle, pcbnew.DEGREES_T))
        polygon = shape.GetPolyShape()
        box = shape.GetBoundingBox()
        rows.append([shape.GetShape(), polygon.OutlineCount(), polygon.TotalVertices(), [(polygon.CVertex(index).x, polygon.CVertex(index).y) for index in range(polygon.TotalVertices())], [box.GetLeft(), box.GetTop(), box.GetRight(), box.GetBottom()]])
    return rows


P2_PAD_MUTATIONS = [
    ("primitives.poly", "[clone.SetShape(pcbnew.PAD_SHAPE_CUSTOM), clone.AddPrimitivePoly(pcbnew.F_Cu, [pcbnew.VECTOR2I(0, 0), pcbnew.VECTOR2I(100000, 0), pcbnew.VECTOR2I(0, 100000)], 10000, True), p2_merge(clone, pcbnew.F_Cu), type(clone.GetPrimitives(pcbnew.F_Cu)).__name__]"),
    ("primitives.poly.unfilled", "[clone.SetShape(pcbnew.PAD_SHAPE_CUSTOM), clone.AddPrimitivePoly(pcbnew.F_Cu, [pcbnew.VECTOR2I(0, 0), pcbnew.VECTOR2I(200000, 0), pcbnew.VECTOR2I(0, 200000)], 20000, False), p2_merge(clone, pcbnew.F_Cu)]"),
    ("primitives.merge.outside", "[clone.SetShape(pcbnew.PAD_SHAPE_CUSTOM), clone.AddPrimitivePoly(pcbnew.F_Cu, [pcbnew.VECTOR2I(0, 0), pcbnew.VECTOR2I(100000, 0), pcbnew.VECTOR2I(0, 100000)], 10000, True), p2_merge(clone, pcbnew.F_Cu, pcbnew.ERROR_OUTSIDE)]"),
    ("primitives.flip.lr", "[clone.SetShape(pcbnew.PAD_SHAPE_CUSTOM), clone.AddPrimitivePoly(pcbnew.F_Cu, [pcbnew.VECTOR2I(0, 0), pcbnew.VECTOR2I(100000, 0), pcbnew.VECTOR2I(0, 100000)], 10000, True), clone.FlipPrimitives(pcbnew.FLIP_DIRECTION_LEFT_RIGHT), p2_merge(clone, pcbnew.F_Cu)]"),
    ("primitives.flip.tb", "[clone.SetShape(pcbnew.PAD_SHAPE_CUSTOM), clone.AddPrimitivePoly(pcbnew.F_Cu, [pcbnew.VECTOR2I(0, 0), pcbnew.VECTOR2I(100000, 0), pcbnew.VECTOR2I(0, 100000)], 10000, True), clone.FlipPrimitives(pcbnew.FLIP_DIRECTION_TOP_BOTTOM), p2_merge(clone, pcbnew.F_Cu)]"),
    ("primitives.delete", "[clone.SetShape(pcbnew.PAD_SHAPE_CUSTOM), clone.AddPrimitivePoly(pcbnew.F_Cu, [pcbnew.VECTOR2I(0, 0), pcbnew.VECTOR2I(100000, 0), pcbnew.VECTOR2I(0, 100000)], 10000, True), clone.DeletePrimitivesList(), p2_merge(clone, pcbnew.F_Cu)]"),
    ("primitives.delete.layer", "[clone.SetShape(pcbnew.PAD_SHAPE_CUSTOM), clone.AddPrimitivePoly(pcbnew.F_Cu, [pcbnew.VECTOR2I(0, 0), pcbnew.VECTOR2I(100000, 0), pcbnew.VECTOR2I(0, 100000)], 10000, True), clone.DeletePrimitivesList(pcbnew.F_Cu), p2_merge(clone, pcbnew.F_Cu)]"),
    ("primitives.add2", "[clone.SetShape(pcbnew.PAD_SHAPE_CUSTOM), clone.AddPrimitive([pcbnew.VECTOR2I(0, 0), pcbnew.VECTOR2I(100000, 0), pcbnew.VECTOR2I(0, 100000)], 10000), p2_merge(clone, pcbnew.F_Cu)]"),
    ("primitives.add3", "clone.AddPrimitive(pcbnew.VECTOR2I(0, 0), pcbnew.VECTOR2I(100000, 0), 10000)"),
    ("primitives.add1", "clone.AddPrimitive(1)"),
    ("primitives.add_shape.bad", "clone.AddPrimitiveShape(pcbnew.F_Cu, 5)"),
    ("primitives.add_shape.layer", "clone.AddPrimitiveShape(5, 5)"),
    ("primitives.poly.bad", "clone.AddPrimitivePoly(pcbnew.F_Cu, 5, 0, True)"),
    ("primitives.poly.chain", "clone.AddPrimitivePoly(pcbnew.F_Cu, pcbnew.SHAPE_LINE_CHAIN(), 0, True)"),
    ("primitives.append", "clone.AppendPrimitives(pcbnew.F_Cu, [])"),
    ("primitives.append.layer", "clone.AppendPrimitives([], pcbnew.F_Cu)"),
    ("primitives.replace", "clone.ReplacePrimitives(pcbnew.F_Cu, [])"),
    ("primitives.recombine.args", "clone.Recombine()"),
    ("primitives.poly.holes", "[clone.SetShape(pcbnew.PAD_SHAPE_CUSTOM), clone.AddPrimitivePoly(pcbnew.F_Cu, p2_holed(), 10000, True), p2_merge(clone, pcbnew.F_Cu)]"),
    ("import", "[clone.ImportSettingsFrom(other), clone.GetShape(), clone.GetSize(), clone.GetLayerSet().Seq(), clone.GetOrientation(), clone.GetDrillSize(), clone.GetAttribute(), clone.GetNumber()]"),
    ("import.none", "clone.ImportSettingsFrom(None)"),
    ("import.bad", "clone.ImportSettingsFrom(1)"),
    ("bbox.moved", "[clone.SetPosition(pcbnew.VECTOR2I(1000000, 2000000)), clone.GetBoundingBox(), clone.SetSize(pcbnew.VECTOR2I(3000000, 1000000)), clone.GetBoundingBox(), clone.GetBoundingRadius()]"),
]

for item in sample(p2_footprints, uuid_of):
    for rotate in (False, True):
        copy = pcbnew.FOOTPRINT(item)
        call(f"fp3.children[{uuid_of(item)}].{rotate}", lambda copy=copy, rotate=rotate: p2_child_shapes(copy, rotate))

for angle in (30, 45, 90, 137.5):
    call(f"shape3.rotate.detached.{angle}", lambda angle=angle: p2_detached_rotate(angle))

for item in sample(p2_pads, uuid_of):
    for name, text in P2_PAD_MUTATIONS:
        clone = item.ClonePad()
        other = p2_pads[-1]
        call(f"pad3.mut[{uuid_of(item)}].{name}", lambda text=text, clone=clone, other=other: eval(text, globals(), {"clone": clone, "other": other}))

p2_zones = sorted(board.Zones(), key=uuid_of)
P2_ZONE_READS = [
    "item.GetNumCorners()",
    "item.GetTeardropAreaType()",
    "item.NeedRefill()",
    "item.CalculateOutlineArea()",
    "item.CalculateFilledArea()",
    "item.Outline().OutlineCount()",
    "p2_poly(item.Outline())",
    "[item.GetFillFlag(layer) for layer in item.GetLayerSet().Seq()]",
    "[item.IsIsland(layer, 0) for layer in item.GetLayerSet().Seq()]",
    "[item.GetFill(layer) is None for layer in item.GetLayerSet().Seq()]",
    "[p2_poly(item.GetFill(layer)) for layer in item.GetLayerSet().Seq() if item.GetFill(layer) is not None]",
    "item.GetFill(pcbnew.B_SilkS)",
    "item.GetFillFlag('x')",
    "item.HitTest(item.GetCornerPosition(0))",
    "item.HitTest(item.GetCornerPosition(0), 100)",
    "item.HitTest(pcbnew.VECTOR2I(0, 0))",
    "item.HitTest(item.GetBoundingBox(), False)",
    "item.HitTest(item.GetBoundingBox())",
    "item.HitTest(item.GetBoundingBox(), True, 5)",
    "item.HitTest(pcbnew.BOX2I(item.GetCornerPosition(0), pcbnew.VECTOR2I(10, 10)), False)",
    "item.HitTest(pcbnew.BOX2I(item.GetCornerPosition(0), pcbnew.VECTOR2I(10, 10)), True)",
    "item.HitTest(item.Outline().Outline(0), True)",
    "item.HitTest(item.Outline().Outline(0), False)",
    "item.HitTest(1)",
    "item.HitTest()",
    "item.HitTestForCorner(item.GetCornerPosition(0), 10)",
    "item.HitTestForCorner(item.GetCornerPosition(0), 0)",
    "item.HitTestForCorner(pcbnew.VECTOR2I(1, 1), 10)",
    "item.HitTestForCorner(item.GetCornerPosition(0), 10, None)",
    "item.HitTestForEdge(item.GetCornerPosition(0), 10)",
    "item.HitTestForEdge(pcbnew.VECTOR2I(1, 1), 10)",
    "item.HitTestCutout(item.GetCornerPosition(0))",
    "item.HitTestCutout(item.GetBoundingBox().GetCenter())",
    "item.HitTestCutout(item.GetCornerPosition(0), 1)",
    "item.HitTestFilledArea(item.GetFirstLayer(), item.GetCornerPosition(0))",
    "item.HitTestFilledArea(item.GetFirstLayer(), item.GetBoundingBox().GetCenter(), 100)",
    "item.HitTestFilledArea(pcbnew.B_SilkS, item.GetCornerPosition(0))",
    "type(item.GetHashValue(item.GetFirstLayer())).__name__",
    "item.BuildHashValue(item.GetFirstLayer())",
    "type(item.GetHatchLines()).__name__",
    "[item.HatchBorder(), item.UnHatchBorder()]",
    "type(item.LayerProperties()).__name__",
    "type(item.LayerProperties(pcbnew.F_Cu)).__name__",
    "[type(item.Iterate()).__name__, type(item.IterateWithHoles()).__name__, type(item.CIterateWithHoles()).__name__]",
    "type(item.GetEffectiveShape()).__name__",
    "type(item.GetEffectiveShape(item.GetFirstLayer())).__name__",
    "p2_transform(item, 'TransformShapeToPolygon', item.GetFirstLayer(), 0, 5000, pcbnew.ERROR_INSIDE)",
    "p2_transform(item, 'TransformShapeToPolygon', item.GetFirstLayer(), 200000, 5000, pcbnew.ERROR_OUTSIDE)",
    "p2_transform(item, 'TransformShapeToPolygon', item.GetFirstLayer(), -100000, 5000, pcbnew.ERROR_INSIDE)",
    "p2_transform(item, 'TransformShapeToPolygon', pcbnew.B_SilkS, 0, 5000, pcbnew.ERROR_INSIDE)",
    "p2_transform(item, 'TransformShapeToPolygon', 'x', 0, 5000, pcbnew.ERROR_INSIDE)",
    "p2_solid(item, item.GetFirstLayer())",
    "p2_transform(item, 'TransformSmoothedOutlineToPolygon', 0, 5000, pcbnew.ERROR_INSIDE, None)",
    "p2_transform(item, 'TransformSmoothedOutlineToPolygon', 100000, 5000, pcbnew.ERROR_OUTSIDE, None)",
    "p2_smoothed(item, item.GetFirstLayer(), False)",
    "p2_smoothed(item, item.GetFirstLayer(), True)",
    "p2_interacting(item, item.GetFirstLayer())",
    "item.CalculateFilledArea() == item.GetFilledArea()",
]


def p2_solid(item, layer):
    ps = pcbnew.SHAPE_POLY_SET()
    item.TransformSolidAreasShapesToPolygon(layer, ps)
    return p2_poly(ps)


def p2_smoothed(item, layer, apron):
    plain, edge = pcbnew.SHAPE_POLY_SET(), pcbnew.SHAPE_POLY_SET()
    ok = item.BuildSmoothedPoly(plain, layer, pcbnew.SHAPE_POLY_SET(), edge) if apron else item.BuildSmoothedPoly(plain, layer, pcbnew.SHAPE_POLY_SET())
    return [ok, p2_poly(plain), p2_poly(edge)]


def p2_interacting(item, layer):
    same, other = pcbnew.ZONES(), pcbnew.ZONES()
    item.GetInteractingZones(layer, same, other)
    return [same.size(), other.size(), sorted(zone.m_Uuid.AsString() for zone in same), sorted(zone.m_Uuid.AsString() for zone in other)]


for item in sample(p2_zones, uuid_of):
    label = f"zone3[{uuid_of(item)}]"
    for index, text in enumerate(P2_ZONE_READS):
        call(f"{label}.{index}.{text[:56]}", lambda text=text, item=item: eval(text, globals(), {"item": item}))


def p2_xy(point):
    return (point.x, point.y)


def p2_holed():
    poly = pcbnew.SHAPE_POLY_SET()
    poly.AddOutline(p2_square_chain(0, 300000))
    poly.AddHole(p2_square_chain(100000, 200000))
    return poly


def p2_square_chain(low, high):
    chain = pcbnew.SHAPE_LINE_CHAIN()
    for x, y in ((low, low), (high, low), (high, high), (low, high)):
        chain.Append(x, y)
    chain.SetClosed(True)
    return chain


def p2_square(low, high):
    return pcbnew.SHAPE_LINE_CHAIN([pcbnew.VECTOR2I(low, low), pcbnew.VECTOR2I(high, low), pcbnew.VECTOR2I(high, high), pcbnew.VECTOR2I(low, high)], True)


def p2_outline():
    ps = pcbnew.SHAPE_POLY_SET()
    ps.NewOutline()
    for x, y in ((0, 0), (1000, 0), (1000, 1000), (0, 1000)):
        ps.Append(x, y)
    return ps


P2_ZONE_MUTATIONS = [
    ("fill_mode", "[clone.SetFillMode(pcbnew.ZONE_FILL_MODE_HATCH_PATTERN), clone.GetFillMode(), clone.SetFillMode('x')]"),
    ("min_thickness", "[clone.SetMinThickness(300000), clone.GetMinThickness(), clone.GetHatchThickness(), clone.GetHatchGap(), clone.NeedRefill()]"),
    ("min_thickness.type", "clone.SetMinThickness(1.5)"),
    ("clearance", "[clone.SetLocalClearance(123000), clone.GetLocalClearance(), clone.SetLocalClearance(None), clone.GetLocalClearance()]"),
    ("clearance.type", "clone.SetLocalClearance('x')"),
    ("thermal", "[clone.SetThermalReliefGap(10), clone.GetThermalReliefGap(), clone.SetThermalReliefSpokeWidth(20), clone.GetThermalReliefSpokeWidth(), clone.NeedRefill()]"),
    ("corner", "[clone.SetCornerRadius(100), clone.GetCornerRadius(), clone.SetCornerSmoothingType(2), clone.GetCornerSmoothingType()]"),
    ("corner.negative", "clone.SetCornerRadius(-1)"),
    ("hatch", "[clone.SetHatchOrientation(pcbnew.EDA_ANGLE(45, pcbnew.DEGREES_T)), clone.GetHatchOrientation(), clone.SetHatchSmoothingValue(0.5), clone.GetHatchSmoothingValue(), clone.SetHatchHoleMinArea(0.3), clone.GetHatchHoleMinArea(), clone.SetHatchBorderAlgorithm(0), clone.GetHatchBorderAlgorithm(), clone.SetHatchThickness(1000), clone.SetHatchGap(2000), clone.GetHatchThickness(), clone.GetHatchGap(), clone.SetHatchSmoothingLevel(2), clone.GetHatchSmoothingLevel()]"),
    ("border", "[clone.SetBorderDisplayStyle(pcbnew.ZONE_BORDER_DISPLAY_STYLE_DIAGONAL_FULL, 600000, True), clone.GetHatchStyle(), clone.GetBorderHatchPitch(), clone.SetBorderHatchPitch(700000), clone.GetBorderHatchPitch(), clone.SetHatchStyle(pcbnew.ZONE_BORDER_DISPLAY_STYLE_NO_HATCH), clone.GetHatchStyle()]"),
    ("border.args", "clone.SetBorderDisplayStyle(3, 200)"),
    ("island", "[clone.SetIslandRemovalMode(pcbnew.ISLAND_REMOVAL_MODE_NEVER), clone.GetIslandRemovalMode(), clone.SetMinIslandArea(55), clone.GetMinIslandArea()]"),
    ("pad_connection", "[clone.SetPadConnection(pcbnew.ZONE_CONNECTION_FULL), clone.GetPadConnection()]"),
    ("rule_area", "[clone.SetIsRuleArea(True), clone.GetIsRuleArea(), clone.SetDoNotAllowVias(False), clone.GetDoNotAllowVias(), clone.SetDoNotAllowTracks(False), clone.SetDoNotAllowPads(False), clone.SetDoNotAllowFootprints(True), clone.GetDoNotAllowFootprints(), clone.SetDoNotAllowZoneFills(True), clone.GetDoNotAllowZoneFills(), clone.HasKeepoutParametersSet()]"),
    ("rule_area.type", "clone.SetIsRuleArea(1)"),
    ("placement", "[clone.SetPlacementAreaEnabled(True), clone.GetPlacementAreaEnabled(), clone.SetPlacementAreaSource('abc'), clone.GetPlacementAreaSource(), clone.SetPlacementAreaSourceType(1), clone.GetPlacementAreaSourceType()]"),
    ("filled", "[clone.SetIsFilled(True), clone.IsFilled(), clone.SetLocalFlags(5), clone.GetLocalFlags(), clone.SetNeedRefill(True), clone.NeedRefill()]"),
    ("fill_flag", "[clone.SetFillFlag(pcbnew.F_Cu, True), clone.GetFillFlag(pcbnew.F_Cu), clone.SetFillFlag(pcbnew.F_Cu, False), clone.GetFillFlag(pcbnew.F_Cu)]"),
    ("fill_flag.type", "clone.SetFillFlag(pcbnew.F_Cu, 1)"),
    ("island_flag", "[clone.SetIsIsland(pcbnew.F_Cu, 2), clone.IsIsland(pcbnew.F_Cu, 2), clone.IsIsland(pcbnew.F_Cu, 1), clone.IsIsland(pcbnew.B_Cu, 2)]"),
    ("teardrop", "clone.SetTeardropAreaType(1)"),
    ("teardrop.none", "clone.SetTeardropAreaType(None)"),
    ("teardrop.roundtrip", "clone.SetTeardropAreaType(clone.GetTeardropAreaType())"),
    ("same_net", "[clone.SameNet(item), clone.HigherPriority(clone)]"),
    ("same_net.type", "clone.SameNet(1)"),
    ("unfill", "[clone.UnFill(), clone.GetFill(clone.GetFirstLayer()) is None, clone.CalculateFilledArea()]"),
    ("layer_set", "[clone.SetLayerSetAndRemoveUnusedFills(pcbnew.LSET(pcbnew.F_Cu)), clone.GetLayerSet().Seq()]"),
    ("layer_set.type", "clone.SetLayerSetAndRemoveUnusedFills(5)"),
    ("layer_properties", "[clone.SetLayerProperties(clone.LayerProperties()), clone.SetLayerProperties(5)]"),
    ("serialize", "clone.Serialize(5)"),
    ("deserialize", "clone.Deserialize(5)"),
    ("lod", "clone.ViewGetLOD(0, None)"),
    ("copy", "[clone.InitDataFromSrcInCopyCtor(item), clone.GetNumCorners(), clone.GetLayerSet().Seq()]"),
    ("cache", "[clone.CacheBoundingBox(), clone.CacheTriangulation(), clone.CacheTriangulation(pcbnew.F_Cu)]"),
    ("append_corner", "[clone.AppendCorner(pcbnew.VECTOR2I(1, 2), -1), clone.AppendCorner(pcbnew.VECTOR2I(1, 2), -1), clone.AppendCorner(pcbnew.VECTOR2I(1, 2), -1, True), clone.AppendCorner(pcbnew.VECTOR2I(1, 2), 99), clone.GetNumCorners(), clone.NeedRefill()]"),
    ("append_corner.type", "clone.AppendCorner(5, -1)"),
    ("add_polygon", "[clone.AddPolygon(p2_square(0, 100000)), clone.GetNumCorners(), clone.AddPolygon(p2_square(10000, 20000)), clone.GetNumCorners(), clone.Outline().HoleCount(0), clone.HitTestCutout(pcbnew.VECTOR2I(15000, 15000)), clone.CalculateOutlineArea()]"),
    ("add_polygon.type", "clone.AddPolygon(5)"),
    ("remove_cutout", "[clone.AddPolygon(p2_square(0, 100000)), clone.AddPolygon(p2_square(10000, 20000)), clone.RemoveCutout(0, 0), clone.Outline().HoleCount(0), clone.GetNumCorners(), clone.RemoveCutout(0, 7)]"),
    ("new_hole", "[clone.AddPolygon(p2_square(0, 100000)), clone.NewHole(), clone.Outline().HoleCount(0), clone.AppendCorner(pcbnew.VECTOR2I(1, 1), 0), clone.AppendCorner(pcbnew.VECTOR2I(5, 1), 0), clone.AppendCorner(pcbnew.VECTOR2I(5, 5), 0), clone.GetNumCorners()]"),
    ("move_edge", "[clone.AddPolygon(p2_square(0, 100000)), clone.MoveEdge(pcbnew.VECTOR2I(1000, 2000), 0), p2_xy(clone.GetCornerPosition(0)), p2_xy(clone.GetCornerPosition(1)), p2_xy(clone.GetCornerPosition(3)), clone.MoveEdge(pcbnew.VECTOR2I(1000, 2000), 3), p2_xy(clone.GetCornerPosition(3)), p2_xy(clone.GetCornerPosition(0)), clone.MoveEdge(pcbnew.VECTOR2I(5, 5), 99)]"),
    ("remove_all", "[clone.AddPolygon(p2_square(0, 100000)), clone.RemoveAllContours(), clone.GetNumCorners(), clone.Outline().OutlineCount(), clone.CalculateOutlineArea()]"),
    ("set_outline.type", "clone.SetOutline(5)"),
    ("outline_edit", "[clone.Outline().NewOutline(), clone.Outline().Append(1, 2), clone.GetNumCorners()]"),
    ("filled_polys", "[clone.SetFilledPolysList(pcbnew.F_Cu, p2_outline()), clone.GetFill(pcbnew.F_Cu).OutlineCount(), clone.CalculateFilledArea(), clone.GetFill(pcbnew.B_Cu)]"),
    ("filled_polys.type", "clone.SetFilledPolysList(pcbnew.F_Cu, 5)"),
]

for item in sample(p2_zones, uuid_of)[:3]:
    for name, text in P2_ZONE_MUTATIONS:
        clone = pcbnew.ZONE(board)
        call(f"zone3.mut[{uuid_of(item)}].{name}", lambda text=text, clone=clone, item=item: eval(text, globals(), {"clone": clone, "item": item}))


def p2_zone_net(track, layer):
    zone = pcbnew.ZONE(board)
    zone.SetLayer(layer)
    zone.SetNetCode(track.GetNetCode())
    return [zone.GetLayer(), zone.GetLayerName(), zone.GetNetCode(), zone.GetNetname()]


p2_connected = next((track for track in p2_tracks if track.GetNetCode() > 0), None)
if p2_connected is not None:
    call("zone3.before_add.net", lambda: p2_zone_net(p2_connected, pcbnew.B_Cu))
    call("zone3.before_add.silk", lambda: p2_zone_net(p2_connected, pcbnew.F_SilkS))
    call("track2.clearance.source", lambda: p2_connected.GetLocalClearance(p2_connected.GetClass()))
call("zone3.clearance.source", lambda: pcbnew.ZONE(board).GetLocalClearance("ZONE"))


def p2_export(settings, full):
    zone = pcbnew.ZONE(board)
    settings.m_Name = "exported"
    settings.m_ZonePriority = 7
    settings.m_Layers = pcbnew.LSET(pcbnew.B_Cu)
    settings.m_FillMode = pcbnew.ZONE_FILL_MODE_HATCH_PATTERN
    settings.m_ZoneMinThickness = 300000
    settings.m_ZoneClearance = 1000
    settings.m_HatchThickness = 1100000
    settings.m_ZoneBorderDisplayStyle = pcbnew.ZONE_BORDER_DISPLAY_STYLE_DIAGONAL_FULL
    settings.m_BorderHatchPitch = 800000
    settings.ExportSetting(zone, full)
    return [zone.GetZoneName(), zone.GetAssignedPriority(), zone.GetLayerSet().Seq(), zone.GetFillMode(), zone.GetMinThickness(), zone.GetLocalClearance(), zone.GetHatchThickness(), zone.GetHatchStyle(), zone.GetBorderHatchPitch(), zone.GetPadConnection(), zone.GetCornerRadius(), zone.GetIsRuleArea(), zone.NeedRefill()]


P2_ZONE_SETTINGS = [
    "type(pcbnew.ZONE_SETTINGS.m_Layers).__name__",
    "[settings.m_ZonePriority, settings.m_Name, settings.m_Netcode, settings.m_Locked, settings.m_FillMode, settings.m_ZoneClearance, settings.m_ZoneMinThickness, settings.m_ThermalReliefGap, settings.m_ThermalReliefSpokeWidth, settings.m_HatchThickness, settings.m_HatchGap, settings.m_HatchOrientation, settings.m_HatchSmoothingLevel, settings.m_HatchSmoothingValue, settings.m_HatchHoleMinArea, settings.m_HatchBorderAlgorithm, settings.m_ZoneBorderDisplayStyle, settings.m_BorderHatchPitch, settings.m_Layers.Seq()]",
    "[type(settings.m_TeardropType).__name__, type(settings.m_LayerProperties).__name__]",
    "[setattr(settings, 'm_Name', 'abc'), settings.m_Name, setattr(settings, 'm_Name', 5), settings.m_Name]",
    "setattr(settings, 'm_ZonePriority', 'x')",
    "setattr(settings, 'm_ZonePriority', -1)",
    "setattr(settings, 'm_Layers', 5)",
    "setattr(settings, 'm_Locked', 1)",
    "setattr(settings, 'm_HatchSmoothingValue', 'x')",
    "setattr(settings, 'm_HatchOrientation', 5)",
    "setattr(settings, 'm_TeardropType', 5)",
    "type(settings.ExportSetting).__name__",
    "type(settings.SetupLayersList).__name__",
    "settings.SetupLayersList(5, 5, 5)",
    "[settings.SetPadConnection(pcbnew.ZONE_CONNECTION_FULL), settings.SetCornerRadius(-4), settings.GetCornerRadius(), settings.SetIsRuleArea(True), p2_export(settings, True), p2_export(settings, False)]",
    "settings.ExportSetting(5)",
    "settings.ExportSetting(pcbnew.ZONE(board), 1)",
]

for index, text in enumerate(P2_ZONE_SETTINGS):
    settings = pcbnew.ZONE_SETTINGS()
    call(f"zone_settings3.{index}.{text[:56]}", lambda text=text, settings=settings: eval(text, globals(), {"settings": settings}))

call("zf.new", lambda: [type(pcbnew.ZONE_FILLER(board)).__name__, pcbnew.ZONE_FILLER(board).IsDebug(), pcbnew.ZONE_FILLER(board).SetProgressReporter(None), pcbnew.ZONE_FILLER(board).GetProgressReporter()])
call("zf.new.none", lambda: pcbnew.ZONE_FILLER())
call("zf.new.bad", lambda: pcbnew.ZONE_FILLER(5))
call("zf.reporter.bad", lambda: pcbnew.ZONE_FILLER(board).SetProgressReporter(5))
call("zf.fill.bad", lambda: pcbnew.ZONE_FILLER(board).Fill(5))
call("zlp.new", lambda: [type(pcbnew.ZONE_LAYER_PROPERTIES()).__name__, type(pcbnew.ZONE_LAYER_PROPERTIES().hatching_offset).__name__])
