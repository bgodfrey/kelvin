from . import _wire
from ._pad_extra import _int
from ._structs import SwigPyObject


class TRACK_EXTRA:
    def _store_solder_mask(self, mask):
        _wire.replace_unknown(self._proto, self._mask_field, [mask.SerializeToString()])
        self._touch()

    def SetHasSolderMask(self, value):
        if not isinstance(value, bool):
            raise TypeError("in method 'PCB_TRACK_SetHasSolderMask', argument 2 of type 'bool'")
        mask = self._solder_mask()
        _wire.set_unknown_varint(mask, 2, 1 if value else 0)
        self._store_solder_mask(mask)

    def SetLocalSolderMaskMargin(self, margin):
        mask = self._solder_mask()
        if margin is None:
            mask.ClearField("solder_mask_margin")
        else:
            mask.solder_mask_margin.value_nm = _int(margin)
        self._store_solder_mask(mask)

    def GetEndPoint(self, end_point):
        if not isinstance(end_point, int):
            raise TypeError("in method 'PCB_TRACK_GetEndPoint', argument 2 of type 'ENDPOINT_T'")
        return self.GetStart() if end_point == 0 else self.GetEnd()

    def ApproxCollinear(self, track):
        from ._items import PCB_TRACK
        from ._seg import SEG

        if not isinstance(track, PCB_TRACK):
            raise TypeError("in method 'PCB_TRACK_ApproxCollinear', argument 2 of type 'PCB_TRACK const &'")
        return SEG(self.GetStart(), self.GetEnd()).ApproxCollinear(SEG(track.GetStart(), track.GetEnd()))

    def GetWidthConstraint(self, source=None):
        return SwigPyObject("MINOPTMAX< int > *")

    def Serialize(self, *_arguments):
        raise TypeError("in method 'PCB_TRACK_Serialize', argument 2 of type 'google::protobuf::Any &'")

    def Deserialize(self, *_arguments):
        raise TypeError("in method 'PCB_TRACK_Deserialize', argument 2 of type 'google::protobuf::Any const &'")

    def ViewGetLOD(self, layer, view):
        raise TypeError("in method 'PCB_TRACK_ViewGetLOD', argument 3 of type 'KIGFX::VIEW const *'")


class ARC_EXTRA:
    def IsCCW(self):
        start, mid, end = self.GetStart(), self.GetMid(), self.GetEnd()
        return (end.x - start.x) * (mid.y - start.y) - (end.y - start.y) * (mid.x - start.x) < 0

    def IsDegenerated(self, threshold=5):
        import math

        if self.GetRadius() >= 2147483647 / 2.0:
            return True
        start, mid, end = self.GetStart(), self.GetMid(), self.GetEnd()
        return math.hypot(mid.x - start.x, mid.y - start.y) < _int(threshold) and math.hypot(mid.x - end.x, mid.y - end.y) < threshold
