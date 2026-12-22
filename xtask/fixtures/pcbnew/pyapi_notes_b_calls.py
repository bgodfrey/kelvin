import os
import tempfile

BOXB = pcbnew.BOX2I
BOXV = pcbnew.VECTOR2I
SHV = pcbnew.VECTOR2I
SHA = pcbnew.EDA_ANGLE
SHR = pcbnew.SHAPE_RECT
SHC = pcbnew.SHAPE_CIRCLE
SHS = pcbnew.SHAPE_SEGMENT
RD_O = pcbnew.FILE_OUTPUTFORMATTER
RD_DIR = tempfile.mkdtemp(prefix="kelvin_nb_")
SH_RECTS = [lambda: SHR(), lambda: SHR(1, 2, 3, 4), lambda: SHR(-50, -20, 100, 40), lambda: SHR(0, 0, 100, 50), lambda: SHR(10, 10, 0, 0), lambda: SHR(5, 5, -3, -3), lambda: SHR(1000000, 2000000, 3000000, 1500000)]
SH_CIRCLES = [lambda: SHC(), lambda: SHC(SHV(10, 20), 5), lambda: SHC(SHV(150, 25), 30), lambda: SHC(SHV(0, 0), 100), lambda: SHC(SHV(-5, -5), 0), lambda: SHC(SHV(50, 25), 5)]
SH_SEGS = [lambda: SHS(), lambda: SHS(SHV(0, 0), SHV(100, 0), 10), lambda: SHS(SHV(0, 100), SHV(100, 100), 20), lambda: SHS(SHV(10, 10), SHV(20, 20), 4), lambda: SHS(SHV(0, 0), SHV(0, 0), 8), lambda: SHS(SHV(0, 0), SHV(30, 40), 0), lambda: SHS(SHV(100, 100), SHV(0, 0), 6)]
SH_POINTS = [SHV(0, 0), SHV(5, 5), SHV(50, 25), SHV(200, 200), SHV(-10, -10), SHV(100, 50), SHV(101, 50), SHV(1, 1), SHV(150, 25), SHV(180, 25), SHV(50, 100), SHV(50, 111)]
SH_SEG_ARGS = [pcbnew.SEG(-10, 25, 10, 25), pcbnew.SEG(-10, 25, -5, 25), pcbnew.SEG(-10, 60, 150, 60), pcbnew.SEG(10, 10, 20, 20), pcbnew.SEG(0, 25, 100, 25), pcbnew.SEG(0, 25, 200, 25), pcbnew.SEG(0, 0, 100, 0), pcbnew.SEG(5, 5, 5, 5), pcbnew.SEG(0, 140, 100, 140)]
SH_CHAIN_SPECS = [("tri", [(0, 0), (100, 0), (50, 80)], True), ("open", [(0, 0), (100, 0), (100, 100)], False), ("quad", [(20, 20), (60, 20), (60, 60), (20, 60)], True), ("far", [(500, 500), (600, 500), (600, 600)], True), ("dup", [(0, 0), (0, 0), (10, 10)], False)]


def box_state(b):
    return [b.GetX(), b.GetY(), b.GetWidth(), b.GetHeight(), b.IsValid()]


def sh_state(s):
    box = s.BBox()
    box10 = s.BBox(10)
    return [type(s).__name__, s.Type(), s.TypeName(), s.Format(), s.Format(False), s.GetStart().x, s.GetStart().y, s.GetEnd().x, s.GetEnd().y, s.GetWidth(), s.IsNull(), s.IsSolid(), s.Centre().x, s.Centre().y, s.HasIndexableSubshapes(), s.GetIndexableSubshapeCount(), [box.GetX(), box.GetY(), box.GetWidth(), box.GetHeight()], [box10.GetX(), box10.GetY(), box10.GetWidth(), box10.GetHeight()]]


def sh_pool():
    return [("R%d" % i, make) for i, make in enumerate(SH_RECTS)] + [("C%d" % i, make) for i, make in enumerate(SH_CIRCLES)] + [("S%d" % i, make) for i, make in enumerate(SH_SEGS)]


def sh_loc(a, b, clearance):
    loc = SHV()
    res = a.Collide(b, clearance, None, loc)
    return [res, loc.x, loc.y]


def sh_nearest(a, b):
    p, q = SHV(-7, -7), SHV(-8, -8)
    res = a.NearestPoints(b, p, q)
    return [res, p.x, p.y, q.x, q.y]


def sh_chain(points, closed):
    chain = pcbnew.SHAPE_LINE_CHAIN()
    for x, y in points:
        chain.Append(x, y)
    chain.SetClosed(closed)
    return chain


def rd_out(name):
    path = os.path.join(RD_DIR, "o_" + name)
    for leftover in os.listdir(RD_DIR):
        if leftover.startswith("o_" + name):
            os.remove(os.path.join(RD_DIR, leftover))
    return path


def rd_listing(name):
    return sorted(leftover.split(".kicad-save-")[0] + (".kicad-save" if ".kicad-save-" in leftover else "") for leftover in os.listdir(RD_DIR) if leftover.startswith("o_" + name))


NB_PF = pcbnew.PRETTIFIED_FILE_OUTPUTFORMATTER
NB_SF = pcbnew.STRING_FORMATTER


def nb_pf(name, text, finish=True):
    path = rd_out("pf_" + name)
    formatter = NB_PF(path)
    formatter.Print(text)
    if finish:
        formatter.Finish()
    return path


call("pf.new", lambda: (lambda p: (lambda f: (rd_listing("pf_a"), type(f).__name__, isinstance(f, pcbnew.OUTPUTFORMATTER)))(NB_PF(p)))(rd_out("pf_a")))
call("pf.noarg", lambda: NB_PF())
call("pf.two_args", lambda: NB_PF(rd_out("pf_b"), "wt"))
call("pf.int_arg", lambda: NB_PF(5))
call("pf.dir", lambda: sorted(n for n in dir(NB_PF) if not n.startswith("_")))
call("pf.simple", lambda: open(nb_pf("c", "(a (b c) d)\n"), "rb").read())
call("pf.nested", lambda: open(nb_pf("d", "(kicad_pcb (version 1) (generator pcbnew) (layers (0 F.Cu signal) (31 B.Cu signal)) (net 0 \"\"))"), "rb").read())
call("pf.quoted", lambda: open(nb_pf("e", '(a "b c" (d "e (f) g") h)'), "rb").read())
call("pf.escaped", lambda: open(nb_pf("f", '(a "b \\" c" d)'), "rb").read())
call("pf.empty", lambda: open(nb_pf("g", ""), "rb").read())
call("pf.noparens", lambda: open(nb_pf("h", "abc def"), "rb").read())
call("pf.unbalanced", lambda: open(nb_pf("i", "(a (b c"), "rb").read())
call("pf.nofinish", lambda: (lambda p: (os.path.exists(p), rd_listing("pf_j")))(nb_pf("j", "(a b)", finish=False)))
call("pf.long", lambda: open(nb_pf("k", "(" + " ".join("item%d" % i for i in range(60)) + ")"), "rb").read())
call("pf.deep", lambda: open(nb_pf("l", "(a (b (c (d (e (f (g h)))))))"), "rb").read())
call("pf.multi", lambda: (lambda p: (lambda f: (f.Print("(a "), f.Print(1, "b"), f.Print(") (c d)"), f.Finish(), open(p, "rb").read()))(NB_PF(p)))(rd_out("pf_m")))
call("pf.quotes", lambda: (lambda f: [f.Quotes(t) for t in ("a", "a b", "a\nb", "", 'a"b')])(NB_PF(rd_out("pf_p"))))
call("pf.quotew", lambda: (lambda f: f.Quotew(pcbnew.wxString("a b")))(NB_PF(rd_out("pf_q"))))
call("pf.quotechar", lambda: [NB_PF(rd_out("pf_r")).GetQuoteChar(t) for t in ("a", "a b", "")])
call("pf.print_count", lambda: NB_PF(rd_out("pf_s")).Print(2, "hello"))
call("pf.utf8", lambda: open(nb_pf("t", "(a \"é\")"), "rb").read())
call("pf.crlf", lambda: open(nb_pf("u", "(a\r\n b)"), "rb").read())
call("pf.tabs", lambda: open(nb_pf("v", "(a\t(b\tc))"), "rb").read())
call("pf.fp", lambda: open(nb_pf("w", '(footprint "R" (layer "F.Cu") (at 1 2) (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu" "F.Paste" "F.Mask")))'), "rb").read())
call("pf.overwrite", lambda: (lambda p: (open(p, "wb").write(b"old"), (lambda f: (f.Print("(new)"), f.Finish()))(NB_PF(p)), open(p, "rb").read())[2])(rd_out("pf_x")))

NB_TF = pcbnew.TEMPLATE_FIELDNAME


def nb_tf(name="Field", visible=True, url=False):
    field = NB_TF(name)
    field.m_Visible = visible
    field.m_URL = url
    return field


for index, (label, text_name, visible, url) in enumerate((("plain", "Field", True, False), ("hidden", "Field", False, False), ("url", "Datasheet", True, True), ("quote", "A B", True, False), ("empty", "", True, False), ("paren", "a(b)", True, True), ("utf", "é", False, True))):
    call(f"tf.format.{label}", lambda: (lambda f, out: (f.Format(out, 0), out.GetString())[1])(nb_tf(text_name, visible, url), NB_SF()))
    call(f"tf.format.{label}.nest", lambda: (lambda f, out: (f.Format(out, 3), out.GetString())[1])(nb_tf(text_name, visible, url), NB_SF()))
call("tf.format.noargs", lambda: nb_tf().Format())
call("tf.format.one", lambda: nb_tf().Format(NB_SF()))
call("tf.format.badnest", lambda: nb_tf().Format(NB_SF(), "a"))
call("tf.format.neg", lambda: (lambda out: (nb_tf().Format(out, -2), out.GetString())[1])(NB_SF()))
call("tf.format.file", lambda: (lambda p: (lambda f: (nb_tf().Format(f, 1), f.Finish(), open(p, "rb").read()))(RD_O(p)))(rd_out("tf_a")))
call("tf.format.pretty", lambda: (lambda p: (lambda f: (nb_tf().Format(f, 1), f.Finish(), open(p, "rb").read()))(NB_PF(p)))(rd_out("tf_b")))
call("tf.format.none", lambda: nb_tf().Format(None, 0))
call("tf.format.str", lambda: nb_tf().Format("x", 0))
call("tf.parse.noargs", lambda: nb_tf().Parse())
call("tf.parse.str", lambda: nb_tf().Parse("(a)"))
call("tf.parse.sf", lambda: nb_tf().Parse(NB_SF()))
call("tf.parse.two", lambda: nb_tf().Parse(None, None))

CN = pcbnew.CN_DISJOINT_NET_ENTRY
call("cn.new", lambda: [type(CN()).__name__, CN().net, CN().anchorA, CN().anchorB, CN().a, CN().b])
call("cn.set_net", lambda: (lambda c: (setattr(c, "net", 7), c.net)[1])(CN()))
call("cn.set_net_bad", lambda: setattr(CN(), "net", "x"))
call("cn.set_net_float", lambda: setattr(CN(), "net", 1.5))
call("cn.set_a", lambda: setattr(CN(), "a", None))
call("cn.set_a_int", lambda: setattr(CN(), "a", 5))
call("cn.set_anchor_vec", lambda: setattr(CN(), "anchorA", pcbnew.VECTOR2I(1, 2)))
call("cn.args", lambda: CN(1))
call("cn.dir", lambda: sorted(n for n in dir(CN) if not n.startswith("_")))
call("cn.eq", lambda: CN() == CN())
call("cn.copy", lambda: type(CN().__class__(CN())).__name__)
call("cn.board_a", lambda: (lambda c: (setattr(c, "a", list(board.GetTracks())[0] if board.GetTracks() else None), type(c.a).__name__)[1])(CN()))

for label, args in (("normal", (0, 0, 10, 5)), ("neg", (10, 5, 0, 0)), ("zero", (0, 0, 0, 0)), ("big", (0, 0, 2 ** 31 - 1, 2 ** 31 - 1)), ("wide", (-2 ** 30, 0, 2 ** 31 - 1, 5)), ("wide2", (-2 ** 31, 0, 2 ** 31 - 1, 5)), ("neg_size", (5, 5, -2 ** 31, 3))):
    call(f"box.ctor.{label}", lambda: box_state(BOXB(BOXV(args[0], args[1]), BOXV(args[2], args[3]))))
    call(f"box.set.{label}", lambda: (lambda b: (b.SetOrigin(BOXV(args[0], args[1])), b.SetSize(BOXV(args[2], args[3])), box_state(b))[2])(BOXB()))
    if label in ("normal", "neg", "zero", "big"):
        call(f"box.bycorners.{label}", lambda: box_state(BOXB.ByCorners(BOXV(args[0], args[1]), BOXV(args[2], args[3]))))
    call(f"box.merge.{label}", lambda: (lambda b: (b.Merge(BOXB(BOXV(args[0], args[1]), BOXV(args[2], args[3]))), box_state(b))[1])(BOXB(BOXV(0, 0), BOXV(1, 1))))
    call(f"box.inflate.{label}", lambda: box_state(BOXB(BOXV(args[0], args[1]), BOXV(abs(args[2]), abs(args[3]))).Inflate(args[2] // 2)))


def nb_rr(x, y, w, h, radius):
    rect = SHR(x, y, w, h)
    rect.SetRadius(radius)
    return rect


NB_RRECTS = [("RRa", lambda: nb_rr(0, 0, 100, 50, 10)), ("RRb", lambda: nb_rr(-50, -20, 100, 40, 5)), ("RRc", lambda: nb_rr(0, 0, 100, 40, 30)), ("RRd", lambda: nb_rr(0, 0, 40, 100, 20)), ("RRf", lambda: nb_rr(1000000, 2000000, 3000000, 1500000, 250000))]
NB_POOL = NB_RRECTS + sh_pool()


def nb_poly(shape, error, location):
    poly = pcbnew.SHAPE_POLY_SET()
    shape.TransformToPolygon(poly, error, location)
    return [(poly.Outline(i).PointCount(), [(poly.Outline(i).CPoint(j).x, poly.Outline(i).CPoint(j).y) for j in range(poly.Outline(i).PointCount())]) for i in range(poly.OutlineCount())]


for name, make in NB_RRECTS:
    call("rr.state." + name, lambda: sh_state(make()))
    call("rr.members." + name, lambda: (lambda r: [r.GetRadius(), r.GetPosition().x, r.GetPosition().y, r.GetSize().x, r.GetSize().y, r.Diagonal(), r.MajorDimension(), r.MinorDimension()])(make()))
    call("rr.outline." + name, lambda: (lambda o: [type(o).__name__, o.PointCount(), [(o.CPoint(i).x, o.CPoint(i).y) for i in range(o.PointCount())], o.IsClosed(), o.ArcCount(), [o.IsArcStart(i) for i in range(o.PointCount())]])(make().Outline()))
    call("rr.inflated." + name, lambda: [(lambda r: [r.Format(), r.GetRadius()])(make().GetInflated(off)) for off in (-60, -5, 0, 5, 1000)])
    call("rr.move." + name, lambda: (lambda s: (s.Move(SHV(7, -9)), sh_state(s), s.GetRadius())[1:])(make()))
    for deg in (0, 90, 45, 33.3, 180):
        call("rr.rotate.%s.%s" % (name, deg), lambda: (lambda s: (s.Rotate(SHA(deg), SHV(10, 10)), type(s).__name__, sh_state(s))[1:])(make()))
    call("rr.clone." + name, lambda: (lambda c: [type(c).__name__, c.Format(), c.GetRadius() if hasattr(c, "GetRadius") else None])(make().Clone()))
    for err in (1, 10, 1000):
        for loc in (pcbnew.ERROR_INSIDE, pcbnew.ERROR_OUTSIDE):
            call("rr.polygon.%s.%d.%d" % (name, err, loc), lambda: nb_poly(make(), err, loc))
    call("rr.distance." + name, lambda: [[make().Distance(p), make().SquaredDistance(p), make().SquaredDistance(p, True), make().PointInside(p), make().PointInside(p, 3), make().PointInside(p, 0, True)] for p in SH_POINTS])
    for p in SH_POINTS:
        for clearance in (0, 2, 30):
            call("rr.collide_pt.%s.%d.%d.%d" % (name, p.x, p.y, clearance), lambda: [make().Collide(p, clearance), sh_loc(make(), p, clearance)])
    for si, seg in enumerate(SH_SEG_ARGS):
        for clearance in (0, 6, 30):
            call("rr.collide_seg.%s.%d.%d" % (name, si, clearance), lambda: [make().Collide(seg, clearance), sh_loc(make(), seg, clearance)])
    for name_b, make_b in NB_POOL:
        for clearance in (0, 5, 40):
            call("rr.collide.%s.%s.%d" % (name, name_b, clearance), lambda: [make().Collide(make_b(), clearance), sh_loc(make(), make_b(), clearance)])
        call("rr.collide_rev.%s.%s" % (name, name_b), lambda: [make_b().Collide(make(), 3), sh_loc(make_b(), make(), 3)])
        call("rr.clearance.%s.%s" % (name, name_b), lambda: make().GetClearance(make_b()))
        call("rr.nearest.%s.%s" % (name, name_b), lambda: sh_nearest(make(), make_b()))
    for cname, points, closed in SH_CHAIN_SPECS:
        for clearance in (0, 5, 40):
            call("rr.chain_collide.%s.%s.%d" % (name, cname, clearance), lambda: [make().Collide(sh_chain(points, closed), clearance), sh_loc(make(), sh_chain(points, closed), clearance)])
        call("rr.chain_nearest.%s.%s" % (name, cname), lambda: sh_nearest(make(), sh_chain(points, closed)))
        call("rr.chain_clearance.%s.%s" % (name, cname), lambda: make().GetClearance(sh_chain(points, closed)))


def nb_chain(points, closed, width=0):
    chain = pcbnew.SHAPE_LINE_CHAIN()
    for x, y in points:
        chain.Append(x, y)
    chain.SetClosed(closed)
    chain.SetWidth(width)
    return chain


def nb_polyset():
    poly = pcbnew.SHAPE_POLY_SET()
    poly.AddOutline(nb_chain([(0, 0), (100, 0), (100, 60), (0, 60)], True))
    poly.AddHole(nb_chain([(30, 20), (70, 20), (70, 40), (30, 40)], True), 0)
    return poly


NB_ARC = pcbnew.SHAPE_ARC
NB_CROSS = [
    ("R3", lambda: SHR(0, 0, 100, 50)),
    ("RRa", lambda: nb_rr(0, 0, 100, 50, 10)),
    ("C1", lambda: SHC(SHV(10, 20), 5)),
    ("C2", lambda: SHC(SHV(150, 25), 30)),
    ("S1", lambda: SHS(SHV(0, 0), SHV(100, 0), 10)),
    ("S3", lambda: SHS(SHV(10, 10), SHV(20, 20), 4)),
    ("A1", lambda: NB_ARC(SHV(0, 0), SHV(50, 50), SHV(100, 0), 10)),
    ("A2", lambda: NB_ARC(SHV(20, 40), SHV(60, 20), SHV(90, 60), 0)),
    ("Lt", lambda: nb_chain([(0, 0), (100, 0), (50, 80)], True)),
    ("Lo", lambda: nb_chain([(0, 0), (100, 0), (100, 100)], False, 6)),
    ("Pc", nb_polyset),
    ("Si", lambda: pcbnew.SHAPE_SIMPLE(nb_chain([(0, 0), (100, 0), (50, 80)], True))),
]
for name_a, make_a in NB_CROSS:
    call(f"cross.state.{name_a}", lambda: [type(make_a()).__name__, make_a().Type(), make_a().TypeName(), make_a().IsNull(), make_a().IsSolid(), (lambda b: [b.GetX(), b.GetY(), b.GetWidth(), b.GetHeight()])(make_a().BBox()), (lambda b: [b.GetX(), b.GetY(), b.GetWidth(), b.GetHeight()])(make_a().BBox(7)), make_a().Format()])
    for point in SH_POINTS[:8]:
        call(f"cross.pt.{name_a}.{point.x}.{point.y}", lambda: [make_a().Collide(point, 3), sh_loc(make_a(), point, 3)])
    for si, seg in enumerate(SH_SEG_ARGS[:6]):
        call(f"cross.seg.{name_a}.{si}", lambda: [make_a().Collide(seg, 4), sh_loc(make_a(), seg, 4)])
    for name_b, make_b in NB_CROSS:
        for clearance in (0, 5, 40):
            call(f"cross.collide.{name_a}.{name_b}.{clearance}", lambda: [make_a().Collide(make_b(), clearance), sh_loc(make_a(), make_b(), clearance)])
        call(f"cross.clearance.{name_a}.{name_b}", lambda: make_a().GetClearance(make_b()))
        call(f"cross.nearest.{name_a}.{name_b}", lambda: sh_nearest(make_a(), make_b()))

for name, make in [(n, m) for n, m in sh_pool() if n.startswith("S")]:
    call("seg.distance." + name, lambda: [[make().Distance(p), make().SquaredDistance(p), make().SquaredDistance(p, True), make().PointInside(p), make().PointInside(p, 3), make().PointInside(p, 0, True)] for p in SH_POINTS])
    for err in (1, 10, 1000):
        for loc in (pcbnew.ERROR_INSIDE, pcbnew.ERROR_OUTSIDE):
            call("seg.polygon.%s.%d.%d" % (name, err, loc), lambda: nb_poly(make(), err, loc))
    call("seg.polygon_nodef." + name, lambda: make().TransformToPolygon(pcbnew.SHAPE_POLY_SET(), 10))
    call("seg.polygon_bad." + name, lambda: make().TransformToPolygon(None, 10, pcbnew.ERROR_INSIDE))
    call("seg.polygon_ret." + name, lambda: make().TransformToPolygon(pcbnew.SHAPE_POLY_SET(), 10, pcbnew.ERROR_INSIDE))
    call("seg.members." + name, lambda: (lambda s: [s.GetSeg().A.x, s.GetSeg().B.x, s.GetWidth(), s.Is45Degree() if hasattr(s, "Is45Degree") else None, s.GetSeg().Length()])(make()))
    call("seg.setseg." + name, lambda: (lambda s: (s.SetSeg(pcbnew.SEG(1, 2, 30, 40)), sh_state(s))[1])(make()))
    call("seg.bysizeandcenter." + name, lambda: sh_state(make()))
for name, make in sh_pool():
    for pi, p in enumerate(SH_POINTS):
        call(f"poly_pt.{name}.{pi}", lambda: [make().PointInside(p, 0, False), make().PointInside(p, 5, True), make().Distance(p), make().SquaredDistance(p)] if not name.startswith("S") else None)
for name, make in NB_CROSS:
    call(f"cross.pointinside.{name}", lambda: [[make().PointInside(p) if hasattr(make(), "PointInside") else None, make().Distance(p) if hasattr(make(), "Distance") else None, make().SquaredDistance(p) if hasattr(make(), "SquaredDistance") else None] for p in SH_POINTS])
    for err in (1, 10, 1000) if name != "Lo" else ():
        for loc in (pcbnew.ERROR_INSIDE, pcbnew.ERROR_OUTSIDE):
            call("cross.polygon.%s.%d.%d" % (name, err, loc), lambda: nb_poly(make(), err, loc))
    for deg in (0, 90, 33.3):
        call(f"cross.rotate.{name}.{deg}", lambda: (lambda s: (s.Rotate(SHA(deg), SHV(10, 10)), type(s).__name__, s.Format(), (lambda b: [b.GetX(), b.GetY(), b.GetWidth(), b.GetHeight()])(s.BBox()))[1:])(make()))
    call(f"cross.move.{name}", lambda: (lambda s: (s.Move(SHV(7, -9)), s.Format(), (lambda b: [b.GetX(), b.GetY(), b.GetWidth(), b.GetHeight()])(s.BBox()))[1:])(make()))
    call(f"cross.clone.{name}", lambda: (lambda c: [type(c).__name__, c.Format(), c.Type()])(make().Clone()))
    call(f"cross.setwidth.{name}", lambda: (lambda s: (s.SetWidth(9), s.GetWidth(), s.Format())[1:])(make()))
    call(f"cross.startend.{name}", lambda: [make().GetStart().x, make().GetStart().y, make().GetEnd().x, make().GetEnd().y, make().Centre().x, make().Centre().y, make().GetWidth()])
    call(f"cross.subshapes.{name}", lambda: [make().HasIndexableSubshapes(), make().GetIndexableSubshapeCount()])

NB_VCLS = ("VECTOR2I", "VECTOR2L", "wxPoint", "wxSize")
NB_ARGS = [("none", ()), ("one", (5,)), ("two", (5, 6)), ("float", (1.5, 2)), ("float2", (1, 2.5)), ("str", ("a", 2)), ("nonex", (None, 2)), ("bool", (True, False)), ("max31", (2 ** 31 - 1, -2 ** 31)), ("over31", (2 ** 31, 0)), ("under31", (0, -2 ** 31 - 1)), ("max63", (2 ** 63 - 1, -2 ** 63)), ("over63", (2 ** 63, 0)), ("three", (1, 2, 3)), ("tuple", ((1, 2),)), ("list", ([1, 2],)), ("vi", (pcbnew.VECTOR2I(3, 4),)), ("vl", (pcbnew.VECTOR2L(3, 4),)), ("wp", (pcbnew.wxPoint(3, 4),)), ("ws", (pcbnew.wxSize(3, 4),)), ("big_vl", (pcbnew.VECTOR2L(2 ** 40, 4),))]
for cls_name in NB_VCLS:
    for label, arguments in NB_ARGS:
        call(f"vec.ctor.{cls_name}.{label}", lambda: (lambda v: [type(v).__name__, v.x, v.y, type(v.x).__name__])(getattr(pcbnew, cls_name)(*arguments)))
for cls_name in NB_VCLS:
    call(f"vec.ops.{cls_name}", lambda: (lambda a, b: [type(a + b).__name__, type(a - b).__name__, type(a * 2).__name__, type(-a).__name__, type(a.Perpendicular()).__name__ if hasattr(a, "Perpendicular") else None, type(a.Resize(5)).__name__ if hasattr(a, "Resize") else None])(getattr(pcbnew, cls_name)(3, 4), getattr(pcbnew, cls_name)(1, 2)))
    call(f"vec.wrap_add.{cls_name}", lambda: (lambda a, b: [(a + b).x, (a - b).x, (a * 2).x])(getattr(pcbnew, cls_name)(2 ** 31 - 1, 0), getattr(pcbnew, cls_name)(1, 0)))
    call(f"vec.wrap_sub.{cls_name}", lambda: (lambda a, b: [(a + b).x, (a - b).x])(getattr(pcbnew, cls_name)(-2 ** 31, 0), getattr(pcbnew, cls_name)(1, 0)))
    call(f"vec.set_over.{cls_name}", lambda: (lambda v: (setattr(v, "x", 2 ** 31), v.x)[1])(getattr(pcbnew, cls_name)(1, 2)))
    call(f"vec.set_max.{cls_name}", lambda: (lambda v: (setattr(v, "x", 2 ** 40), v.x)[1])(getattr(pcbnew, cls_name)(1, 2)))
    call(f"vec.repr.{cls_name}", lambda: repr(getattr(pcbnew, cls_name)(3, 4)))
call("vec.cross_types", lambda: [type(pcbnew.VECTOR2I(1, 2) + pcbnew.VECTOR2L(1, 2)).__name__ if True else None])
call("vec.cross_types2", lambda: [type(pcbnew.VECTOR2L(1, 2) + pcbnew.VECTOR2I(1, 2)).__name__])
call("vec.cross_types3", lambda: [type(pcbnew.wxPoint(1, 2) + pcbnew.wxSize(1, 2)).__name__])
call("vec.cross_types4", lambda: [type(pcbnew.VECTOR2I(1, 2) - pcbnew.wxPoint(1, 2)).__name__])
call("vec.mul_float", lambda: pcbnew.VECTOR2I(3, 4) * 1.5)
call("vec.mul_float_l", lambda: pcbnew.VECTOR2L(3, 4) * 1.5)
call("vec.floordiv", lambda: pcbnew.VECTOR2I(7, -9) // 2)
call("vec.truediv", lambda: pcbnew.VECTOR2I(7, -9) / 2)

for label, factory in (("sizevec_ctor", lambda: BOXB(BOXV(1, 2), pcbnew.VECTOR2L(3, 4))), ("vi_ctor", lambda: BOXB(BOXV(1, 2), BOXV(3, 4))), ("bad_origin_vl", lambda: BOXB(pcbnew.VECTOR2L(1, 2), BOXV(3, 4))), ("bad_origin_ws", lambda: BOXB(pcbnew.wxPoint(1, 2), BOXV(3, 4))), ("origin_only", lambda: BOXB(BOXV(1, 2)))):
    call(f"box.types.{label}", lambda: (lambda b: [type(b.GetOrigin()).__name__, type(b.GetSize()).__name__, type(b.GetPosition()).__name__, type(b.GetEnd()).__name__, type(b.GetCenter()).__name__, type(b.GetWidth()).__name__, box_state(b)])(factory()))
call("box.setsize.vi", lambda: BOXB().SetSize(BOXV(3, 4)))
call("box.setsize.vl", lambda: (lambda b: (b.SetSize(pcbnew.VECTOR2L(3, 4)), box_state(b))[1])(BOXB()))
call("box.setsize.ints", lambda: (lambda b: (b.SetSize(3, 4), box_state(b))[1])(BOXB()))
call("box.setsize.big", lambda: (lambda b: (b.SetSize(2 ** 40, 4), box_state(b))[1])(BOXB()))
call("box.setwidth.over", lambda: BOXB().SetWidth(2 ** 64))
call("box.setx.over", lambda: BOXB().SetX(2 ** 31))
call("box.bycenter.vl", lambda: box_state(BOXB.ByCenter(BOXV(10, 10), pcbnew.VECTOR2L(4, 6))))
call("box.bycenter.vi", lambda: BOXB.ByCenter(BOXV(10, 10), BOXV(4, 6)))
call("box.merge_wrap", lambda: (lambda b: (b.Merge(BOXV(2 ** 31 - 1, 0)), b.Merge(BOXV(-2 ** 31, 0)), box_state(b), type(b.GetSize()).__name__)[2:])(BOXB(BOXV(0, 0), BOXV(1, 1))))
call("box.offset_wrap", lambda: (lambda b: (b.Offset(2 ** 31 - 1, 0), b.Offset(10, 0), box_state(b))[2])(BOXB(BOXV(0, 0), BOXV(1, 1))))
call("box.move_wrap", lambda: (lambda b: (b.Move(BOXV(2 ** 31 - 1, 0)), b.Move(BOXV(10, 0)), box_state(b))[2])(BOXB(BOXV(0, 0), BOXV(1, 1))))
call("box.setend_wrap", lambda: (lambda b: (b.SetEnd(2 ** 31 - 1, 5), box_state(b), b.GetEnd().x)[1:])(BOXB(BOXV(-100, 0), BOXV(1, 1))))
call("box.inflate_wrap", lambda: (lambda b: (b.Inflate(2 ** 30), b.Inflate(2 ** 30), b.Inflate(2 ** 30), box_state(b))[3])(BOXB(BOXV(0, 0), BOXV(10, 10))))
call("box.inflate_dxdy", lambda: (lambda b: (b.Inflate(5, 7), box_state(b))[1])(BOXB(BOXV(0, 0), BOXV(10, 10))))
call("box.getwithoffset", lambda: (lambda b: box_state(b.GetWithOffset(BOXV(5, 6))))(BOXB(BOXV(0, 0), BOXV(10, 10))))
call("box.getwithoffset_wrap", lambda: (lambda b: box_state(b.GetWithOffset(BOXV(2 ** 31 - 1, 6))))(BOXB(BOXV(10, 0), BOXV(10, 10))))

NB_TB = pcbnew.TITLE_BLOCK
call("tb.tvr.noargs", lambda: NB_TB().TextVarResolver())
call("tb.tvr.token", lambda: NB_TB().TextVarResolver("TITLE"))
call("tb.tvr.none", lambda: NB_TB().TextVarResolver("TITLE", None))
call("tb.tvr.str", lambda: NB_TB().TextVarResolver("TITLE", "x"))
call("tb.tvr.badtoken", lambda: NB_TB().TextVarResolver(5, None))
call("tb.gctv.noargs", lambda: NB_TB().GetContextualTextVars())
call("tb.gctv.list", lambda: NB_TB().GetContextualTextVars([]))
call("tb.gctv.str", lambda: NB_TB().GetContextualTextVars("x"))
call("ppp.parse.noargs", lambda: pcbnew.PCB_PLOT_PARAMS().Parse())
call("ppp.parse.str", lambda: pcbnew.PCB_PLOT_PARAMS().Parse("x"))
call("ppp.parse.int", lambda: pcbnew.PCB_PLOT_PARAMS().Parse(5))
call("ppp.parse.two", lambda: pcbnew.PCB_PLOT_PARAMS().Parse(None, None))
call("tf.parse.int", lambda: NB_TF("a").Parse(5))
call("ipc.write.noargs", lambda: pcbnew.IPC356D_WRITER(pcbnew.BOARD()).Write())
call("ipc.write.int", lambda: (os.chdir(RD_DIR), pcbnew.IPC356D_WRITER(pcbnew.BOARD()).Write(5))[1])
call("ipc.write.none", lambda: (os.chdir(RD_DIR), pcbnew.IPC356D_WRITER(pcbnew.BOARD()).Write(None))[1])
call("ipc.ctor.noargs", lambda: pcbnew.IPC356D_WRITER())
call("ipc.ctor.int", lambda: pcbnew.IPC356D_WRITER(5))
call("ipc.write.file", lambda: (lambda p: (pcbnew.IPC356D_WRITER(board).Write(p), os.path.exists(p), open(p).read()[:40])[1:])(os.path.join(RD_DIR, "w.ipc")))
call("ipc.write.file_donot", lambda: (lambda p, w: (w.SetDoNotExportUnconnectedPads(True), w.Write(p), os.path.exists(p), len(open(p).read()) > 0)[2:])(os.path.join(RD_DIR, "w2.ipc"), pcbnew.IPC356D_WRITER(board)))
call("compound.dir", lambda: sorted(n for n in dir(pcbnew.SHAPE_COMPOUND) if not n.startswith("_")))
call("compound.empty", lambda: (lambda c: [c.Empty(), len(c.Shapes()) if hasattr(c.Shapes(), "__len__") else None, c.IsNull(), c.Type(), c.TypeName()])(pcbnew.SHAPE_COMPOUND()))
call("compound.unique", lambda: pcbnew.SHAPE_COMPOUND().UniqueSubshape())
call("compound.addshape_bad", lambda: pcbnew.SHAPE_COMPOUND().AddShape(5))
call("compound.addshape_none", lambda: pcbnew.SHAPE_COMPOUND().AddShape(None))
call("compound.addshape_noargs", lambda: pcbnew.SHAPE_COMPOUND().AddShape())
call("compound.ctor_bad", lambda: pcbnew.SHAPE_COMPOUND(5))
call("units.optval.dist", lambda: [pcbnew.UNITS_PROVIDER(pcbnew.pcbIUScale, pcbnew.EDA_UNITS_MM).OptionalValueFromString(text) for text in ("1.5", "1.5 mm", "", "x", "10 mil")])
call("units.optval.bad", lambda: pcbnew.UNITS_PROVIDER(pcbnew.pcbIUScale, pcbnew.EDA_UNITS_MM).OptionalValueFromString(5))
call("ptrvec.board.types", lambda: [type(getattr(board, n)()).__name__ for n in ("Groups", "Zones", "Markers", "Generators", "GetPads")])
call("ptrvec.board.getgroups", lambda: board.GetGroups())
call("ptrvec.fp.types", lambda: [type(getattr(board.GetFootprints()[0], n)()).__name__ for n in ("Pads", "GraphicalItems", "Zones", "Groups", "GetFields", "Models")])
call("fp.models.read", lambda: sorted((f.GetReference(), [(m.m_Filename, m.m_Show, round(m.m_Opacity, 6), [round(v, 6) + 0.0 for v in (m.m_Scale.x, m.m_Scale.y, m.m_Scale.z, m.m_Rotation.x, m.m_Rotation.y, m.m_Rotation.z, m.m_Offset.x, m.m_Offset.y, m.m_Offset.z)]) for m in f.Models()]) for f in board.GetFootprints()))
call("ptrvec.fp.fields", lambda: [(len(board.GetFootprints()[0].GetFields()), board.GetFootprints()[0].GetFields()[0].GetName())])
call("ptrvec.fp.zones_len", lambda: len(board.GetFootprints()[0].Zones()))
call("kiid.hash.values", lambda: [pcbnew.KIID(text).Hash() for text in ("00000000-0000-0000-0000-000000000001", "00000000-0000-0000-0000-000000000100", "12345678-9abc-def0-1234-56789abcdef0", "ffffffff-ffff-ffff-ffff-ffffffffffff", "00000000-0000-0000-0000-000000000000", "a1b2c3d4-e5f6-4789-8abc-def012345678")])
call("kiid.hash.bad", lambda: pcbnew.KIID.Hash(5))
call("kiid.hash.nil", lambda: [pcbnew.KIID(0).Hash(), pcbnew.KIID("1a2b3c4d").Hash()])
