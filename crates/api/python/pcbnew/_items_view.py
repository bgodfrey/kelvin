from . import _constants as C
from ._geometry import BOX2I, VECTOR2I
from ._items_board_extra import layer_set_and, mirror_point
from ._layers import copper_layers_in_order, layer_to_proto

SHAPE_IN_FOOTPRINT_BITMAP = 520 - 7
SHAPE_ON_BOARD_BITMAP = 21 - 7
STACK_ORDER = tuple(copper_layers_in_order(32))


def inflated(box, margin):
    return BOX2I(VECTOR2I(box.GetX() - margin, box.GetY() - margin), VECTOR2I(box.GetWidth() + 2 * margin, box.GetHeight() + 2 * margin))


def clearances(board):
    board._flush()
    return board._session.query("board.clearances")


def netname_layer(layer):
    from ._functions import GetNetnameLayer

    return GetNetnameLayer(layer)


def locked_item(item):
    footprint = item.GetParentFootprint()
    return item.IsLocked() or (footprint is not None and footprint.IsLocked())


class TRACK_VIEW:
    def ViewBBox(self):
        box = self.GetBoundingBox()
        board = self.GetBoard()
        if board is not None and board._session is not None:
            return inflated(box, 2 * clearances(board)["biggest"])
        return inflated(box, self.GetWidth() if not hasattr(self, "GetWidthFor") else self.GetWidth())

    def ViewGetLayers(self):
        layer = int(self.GetLayer())
        layers = [layer, netname_layer(layer), C.LAYER_CLEARANCE_START + layer]
        if self.HasSolderMask() if hasattr(self, "HasSolderMask") else False:
            if layer == C.F_Cu:
                layers.append(C.F_Mask)
            elif layer == C.B_Cu:
                layers.append(C.B_Mask)
        if self.IsLocked():
            layers.append(C.LAYER_LOCKED_ITEM_SHADOW)
        return layers


    def SetLayerSet(self, aLayerSet):
        from ._layers import is_copper_layer

        for layer in aLayerSet.Seq():
            if is_copper_layer(int(layer)):
                self.SetLayer(layer)
            elif int(layer) in (C.F_Mask, C.B_Mask):
                self.SetHasSolderMask(True)

    def Mirror(self, aCentre, aFlipDirection):
        self.SetStart(mirror_point(self.GetStart(), aCentre, aFlipDirection))
        self.SetEnd(mirror_point(self.GetEnd(), aCentre, aFlipDirection))
        if hasattr(self, "SetMid"):
            self.SetMid(mirror_point(self.GetMid(), aCentre, aFlipDirection))


class VIA_VIEW(TRACK_VIEW):
    def ViewBBox(self):
        box = self.GetBoundingBox()
        board = self.GetBoard()
        if board is not None and board._session is not None:
            return inflated(box, 2 * clearances(board)["biggest"])
        return inflated(box, self.GetWidth(C.F_Cu))

    def Mirror(self, aCentre, aFlipDirection):
        end_offset = self._end_offset()
        self.SetPosition(mirror_point(self.GetPosition(), aCentre, aFlipDirection))
        self._set_end_offset(*end_offset)
        self._flip_end_offset(aFlipDirection)

    def LayerMaskDescribe(self):
        board = self.GetBoard()
        return board.GetLayerName(self.TopLayer()) + " - " + board.GetLayerName(self.BottomLayer())

    def SetLayerSet(self, aLayerSet):
        from ._layers import is_copper_layer

        drill = self._proto.pad_stack.drill
        if self.GetViaType() == C.VIATYPE_THROUGH:
            drill.start_layer, drill.end_layer = layer_to_proto(C.F_Cu), layer_to_proto(C.B_Cu)
            self._touch()
            return
        top_found = bottom_found = False
        for layer in aLayerSet.Seq():
            layer = int(layer)
            if not is_copper_layer(layer):
                continue
            if not top_found and layer != C.B_Cu:
                drill.start_layer = layer_to_proto(layer)
                top_found = True
            if not bottom_found:
                drill.end_layer = layer_to_proto(layer)
            if layer == C.B_Cu:
                bottom_found = True
        self._touch()

    def ViewGetLayers(self):
        layers = [C.LAYER_VIA_HOLES, C.LAYER_VIA_HOLEWALLS, C.LAYER_VIA_NETNAMES]
        enabled = {int(layer) for layer in self.GetBoard().GetEnabledLayers().Seq()} if self.GetBoard() is not None else None
        covered = {int(layer) for layer in self.GetLayerSet().Seq()}
        for layer in copper_layers_in_order(self.GetBoard().GetCopperLayerCount() if self.GetBoard() is not None else 2):
            if layer in covered and (enabled is None or layer in enabled):
                layers.append(C.LAYER_VIA_COPPER_START + layer)
                layers.append(C.LAYER_CLEARANCE_START + layer)
        if self.IsLocked():
            layers.append(C.LAYER_LOCKED_ITEM_SHADOW)
        if self.IsOnLayer(C.F_Mask):
            layers.append(C.F_Mask)
        if self.IsOnLayer(C.B_Mask):
            layers.append(C.B_Mask)
        return layers


class PAD_VIEW:
    def SetLayerSet(self, aLayers):
        self.Padstack().SetLayerSet(aLayers)

    def GetEffectiveShape(self, aLayer, aFlash=C.FLASHING_DEFAULT):
        from ._items_board_extra import BOARD_ITEM_EXTRA

        return BOARD_ITEM_EXTRA.GetEffectiveShape(self, aLayer, aFlash)

    def ViewBBox(self):
        box = self.GetBoundingBox()
        board = self.GetBoard()
        if board is None or board._session is None:
            return box
        board._flush()
        margin = board._session.query("pad.view_margins", item=self.m_Uuid.AsString())
        return BOX2I(VECTOR2I(box.GetX() - margin["x"], box.GetY() - margin["y"]), VECTOR2I(box.GetWidth() + 2 * margin["x"], box.GetHeight() + 2 * margin["y"]))

    def ViewGetLayers(self):
        layers = []
        attribute = self.GetAttribute()
        if attribute == C.PAD_ATTRIB_PTH:
            layers += [C.LAYER_PAD_PLATEDHOLES, C.LAYER_PAD_HOLEWALLS]
        if attribute == C.PAD_ATTRIB_NPTH:
            layers.append(C.LAYER_NON_PLATEDHOLES)
        if locked_item(self):
            layers.append(C.LAYER_LOCKED_ITEM_SHADOW)
        board = self.GetBoard()
        covered = [int(layer) for layer in self.GetLayerSet().Seq() if int(layer) in STACK_ORDER]
        if board is not None:
            enabled = {int(layer) for layer in board.GetEnabledLayers().Seq()}
            covered = [layer for layer in covered if layer in enabled]
        ordered = covered
        if len(ordered) > 1:
            for layer in ordered:
                layers += [C.LAYER_PAD_COPPER_START + layer, C.LAYER_CLEARANCE_START + layer]
            layers.append(C.LAYER_PAD_NETNAMES)
        elif self.IsOnLayer(C.F_Cu):
            layers += [C.LAYER_PAD_COPPER_START, C.LAYER_CLEARANCE_START]
            layers.append(C.LAYER_PAD_NETNAMES if attribute == C.PAD_ATTRIB_PTH else C.LAYER_PAD_FR_NETNAMES)
        elif self.IsOnLayer(C.B_Cu):
            layers += [C.LAYER_PAD_COPPER_START + C.B_Cu, C.LAYER_CLEARANCE_START + C.B_Cu]
            layers.append(C.LAYER_PAD_NETNAMES if attribute == C.PAD_ATTRIB_PTH else C.LAYER_PAD_BK_NETNAMES)
        elif len(ordered) == 1:
            layers += [C.LAYER_PAD_COPPER_START + ordered[0], C.LAYER_CLEARANCE_START + ordered[0], C.LAYER_PAD_NETNAMES]
        for layer in (C.F_Mask, C.B_Mask, C.F_Paste, C.B_Paste, C.F_Adhes, C.B_Adhes, C.F_SilkS, C.B_SilkS, C.Dwgs_User, C.Eco1_User, C.Eco2_User):
            if self.IsOnLayer(layer):
                layers.append(layer)
        return layers


class FOOTPRINT_VIEW:
    def ViewBBox(self):
        box = self.GetBoundingBox(True)
        board = self.GetBoard()
        if board is not None and board._session is not None:
            return inflated(box, clearances(board)["max"])
        return box

    def ViewGetLayers(self):
        layers = [C.LAYER_ANCHOR]
        layers.append(C.LAYER_FOOTPRINTS_BK if self.GetLayer() == C.B_Cu else C.LAYER_FOOTPRINTS_FR)
        if self.IsConflicting():
            layers.append(C.LAYER_CONFLICTS_SHADOW)
        return layers

    def GetEmbeddedFiles(self):
        from ._board_extra import pointer

        return pointer("EMBEDDED_FILES *")


class SHAPE_VIEW:
    def SetLayerSet(self, aLayerSet):
        from ._layers import is_copper_layer

        for layer in aLayerSet.Seq():
            if is_copper_layer(int(layer)):
                self.SetLayer(layer)
            elif int(layer) in (C.F_Mask, C.B_Mask):
                self.SetHasSolderMask(True)

    def ViewBBox(self):
        return inflated(self.GetBoundingBox(), self.GetWidth())

    def ViewGetLayers(self):
        layer = int(self.GetLayer())
        layers = [layer]
        if self.IsOnCopperLayer():
            layers.append(netname_layer(layer))
            if self.HasSolderMask() if hasattr(self, "HasSolderMask") else False:
                if layer == C.F_Cu:
                    layers.append(C.F_Mask)
                elif layer == C.B_Cu:
                    layers.append(C.B_Mask)
        if locked_item(self):
            layers.append(C.LAYER_LOCKED_ITEM_SHADOW)
        return layers

    def GetMenuImage(self):
        return SHAPE_IN_FOOTPRINT_BITMAP if self.GetParentFootprint() is not None else SHAPE_ON_BOARD_BITMAP


class TEXT_VIEW:
    def Mirror(self, aCentre, aFlipDirection):
        position = self.GetTextPos()
        if aFlipDirection == C.FLIP_DIRECTION_TOP_BOTTOM:
            if self.GetTextAngle().AsDegrees() == 90.0:
                self.SetHorizJustify(-self.GetHorizJustify())
            self.SetTextY(2 * aCentre.y - position.y)
        else:
            if self.GetTextAngle().AsDegrees() == 0.0:
                self.SetHorizJustify(-self.GetHorizJustify())
            self.SetTextX(2 * aCentre.x - position.x)

    def ViewBBox(self):
        return self.GetBoundingBox()

    def ViewGetLayers(self):
        if locked_item(self):
            return [int(self.GetLayer()), C.LAYER_LOCKED_ITEM_SHADOW]
        return [int(self.GetLayer())]


class ZONE_VIEW:
    def SetLayerSet(self, aLayerSet):
        layers = sorted(int(layer) for layer in aLayerSet.Seq())
        if not layers:
            return
        if layers != sorted(int(layer) for layer in self.GetLayerSet().Seq()):
            self.SetNeedRefill(True)
            self.UnFill()
        del self._proto.layers[:]
        self._proto.layers.extend(layer_to_proto(layer) for layer in layers)
        self._touch()

    def Mirror(self, aMirrorRef, aFlipDirection):
        for polygon in self._proto.outline.polygons:
            for chain in [polygon.outline, *polygon.holes]:
                for node in chain.nodes:
                    if node.HasField("point"):
                        mirrored = mirror_point(VECTOR2I(node.point.x_nm, node.point.y_nm), aMirrorRef, aFlipDirection)
                        node.point.x_nm, node.point.y_nm = mirrored.x, mirrored.y
                    elif node.HasField("arc"):
                        for name in ("start", "mid", "end"):
                            point = getattr(node.arc, name)
                            mirrored = mirror_point(VECTOR2I(point.x_nm, point.y_nm), aMirrorRef, aFlipDirection)
                            point.x_nm, point.y_nm = mirrored.x, mirrored.y
        self._touch()

    def ViewGetLayers(self):
        layers = []
        for layer in sorted(int(layer) for layer in self.GetLayerSet().Seq()):
            layers += [layer, layer + C.LAYER_ZONE_START]
        if self.IsConflicting():
            layers.append(C.LAYER_CONFLICTS_SHADOW)
        return layers

    def SetPosition(self, aPos):
        return None

    SetPos = SetPosition


class GROUP_VIEW:
    def ViewGetLayers(self):
        return [C.LAYER_ANCHOR]


class IMAGE_VIEW:
    def ViewGetLayers(self):
        return [C.LAYER_BITMAP_START + int(self.GetLayer())]
