---------------------------- MODULE IncrementalDrc ----------------------------
(***************************************************************************)
(* Model of the incremental design-rules check of the Checks panel:        *)
(*   crates/engine/src/pcb/drc/incremental/{mod,diff,fills,merge}.rs       *)
(* against the full check it must equal                                    *)
(*   incremental::full (mod.rs), i.e. DrcInput::refill_zones then run.     *)
(*                                                                         *)
(* PROPERTY (the owner's words: "exactly correct"): after every check the *)
(* findings shown, as a list in KiCad's order, equal the findings of a     *)
(* full run on the board that was checked, and the base that the next      *)
(* check starts from is itself the state of a full run on its board.       *)
(*                                                                         *)
(* The board is one line of W cells. An item has a position, a net (0 =    *)
(* none), a pad flag (a pad anchors copper) and a "big" flag (a pad with a *)
(* clearance override, clearance_overrides in drc/cache.rs). Two zones     *)
(* fill cells of the line. Providers:                                      *)
(*   1 copper_clearance  scope Near  (merge.rs scope())                    *)
(*   2 connection_width  scope Nets                                        *)
(*   3 connectivity      scope Whole (dangling and isolated copper)        *)
(* What each model name stands for in the Rust code is written next to it. *)
(* What the model leaves out is listed in locality.md and the verify skill.*)
(***************************************************************************)
EXTENDS Naturals, Integers, Sequences, FiniteSets, TLC

CONSTANTS
    W,                \* cells 0..W-1
    NSlots,           \* item slots 1..NSlots (board order = slot order)
    MaxEdits,         \* bound on the number of edits
    AlwaysTwo,        \* the higher-priority zone also removes islands, so its fill depends on pads far away
    Exact,            \* EXACT_REACH (incremental/mod.rs): slack added to every radius
    ReachDelta,       \* 0 is the code. -1 is the break "inflate by radius - 1"
    ItemHalf,         \* half extent of an item box (item_bbox.rs)
    MostRefilled,     \* MOST_REFILLED (incremental/fills.rs)
    Refill,           \* Wanted.refill
    UseBig,           \* items may carry a clearance override
    Plan2,            \* FALSE: round 1 (providers 4 and 5 run whole, Near re-examines). TRUE: the speed plan (every provider narrowed, merge by key, no fallback on a mix)
    FarChain,         \* TRUE: the board starts with zone 1 kept only by a pad past the reach, through a chain of tracks (4 slots)
    Break             \* "none" or the name of one deliberate break of the algorithm

BreakNames == {"none", "nets", "zones", "order", "spread", "rules", "renets", "carry", "ranreach", "copperskip", "anchor", "reexamine", "nearbox", "comps", "dupkey", "closure", "netsnear", "netswhole", "farnet"}
ASSUME Break \in BreakNames
ASSUME FarChain => NSlots >= 4

Cells == 0..(W - 1)
\* The spans a zone outline can have (zone edits) and the spans at the start. They need W >= 7.
Spans == {<<0, 2>>, <<4, 6>>, <<2, 4>>}
Span1 == <<0, 2>>
Span2 == <<4, 6>>
Slots == 1..NSlots
Nets == 0..2
ZoneIds == {1, 2}
ZB == 10
Conn == 1
FillClr == 1
Rules == {1, 2, 3}
\* connection_width lists every copper item within the minimum width of the narrow spot (NetList); merge.rs examines the nets of all
\* items within NetReach (twice the largest connection width) of the dirty region.
NetList == 1
NetReach == 2

Max(a, b) == IF a > b THEN a ELSE b
Min(a, b) == IF a < b THEN a ELSE b
Abs(x) == IF x < 0 THEN -x ELSE x
Dist(a, b) == Abs(a - b)

Box(lo, hi) == [lo |-> lo, hi |-> hi]
Inflate(b, d) == Box(b.lo - d, b.hi + d)
Meets(a, b) == a.lo <= b.hi /\ b.lo <= a.hi
Holds(b, x) == b.lo <= x /\ x <= b.hi

Item == [pos: Cells, net: Nets, pad: BOOLEAN, big: IF UseBig THEN BOOLEAN ELSE {FALSE}, here: {TRUE}]
NoItem == [pos |-> 0, net |-> 0, pad |-> FALSE, big |-> FALSE, here |-> FALSE]
ItemOrNone == Item \cup {NoItem}
Zone == [span: Spans, net: {1, 2}]
Board == [items: [Slots -> ItemOrNone], zones: [ZoneIds -> Zone], docFill: [ZoneIds -> SUBSET Cells], rules: Rules]

ZoneAlways(z) == z = 1 \/ (z = 2 /\ AlwaysTwo)
\* Rules 1 and 2 differ in the clearance of two nets (the larger one raises the reach). Rules 3 asks less of two nets and
\* more of a netless item, so the largest clearance stays the same while findings far from any edit appear.
ClrPair(r) == CASE r = 1 -> 2 [] r = 2 -> 3 [] OTHER -> 1
ClrNetless(r) == IF r = 3 THEN 3 ELSE 1
ClrBig == 3

Present(items) == {i \in Slots : items[i] # NoItem}
ItemBox(it) == Box(it.pos - ItemHalf, it.pos + ItemHalf)
SpanBox(zn) == Box(zn.span[1], zn.span[2])

RECURSIVE ReachFrom(_, _, _, _)
ReachFrom(seed, nodes, adj, n) == IF n = 0 THEN seed
    ELSE LET next == seed \cup {y \in nodes : \E x \in seed : adj[x, y]}
         IN IF next = seed THEN seed ELSE ReachFrom(next, nodes, adj, n - 1)

(***************************************************************************)
(* Clearance rules: eval_rules / max_clearance_value (drc/cache.rs)        *)
(***************************************************************************)
PairClr(r, na, nb, bigA, bigB) ==
    IF na = nb THEN 0
    ELSE Max(IF na = 0 \/ nb = 0 THEN ClrNetless(r) ELSE ClrPair(r), IF bigA \/ bigB THEN ClrBig ELSE 0)

AnyBig(items) == \E i \in Present(items) : items[i].big

MaxClearance(r, items) == Max(Max(ClrPair(r), ClrNetless(r)), IF AnyBig(items) THEN ClrBig ELSE 0)

\* reach() in incremental/mod.rs: the largest distance any rule asks for, plus EXACT_REACH.
ReachOf(r, items) == MaxClearance(r, items) + Exact + ReachDelta

(***************************************************************************)
(* Net propagation: ConnectivityData::build then propagate (the netless    *)
(* items of a connected cluster that has exactly one net take it).         *)
(***************************************************************************)
Nodes(items, zones, F) ==
    {<<"i", i>> : i \in Present(items)} \cup UNION {{<<"c", z, c>> : c \in F[z]} : z \in ZoneIds}

NetOf(items, zones, nd) == IF nd[1] = "i" THEN items[nd[2]].net ELSE zones[nd[2]].net
PosOf(items, nd) == IF nd[1] = "i" THEN items[nd[2]].pos ELSE nd[3]

Compat(items, zones, a, b) ==
    /\ Dist(PosOf(items, a), PosOf(items, b)) <= Conn
    /\ (NetOf(items, zones, a) = NetOf(items, zones, b) \/ NetOf(items, zones, a) = 0 \/ NetOf(items, zones, b) = 0)

PropItems(items, zones, F) ==
    LET nodes == Nodes(items, zones, F)
        adj == [x \in nodes, y \in nodes |-> Compat(items, zones, x, y)]
        comp(nd) == ReachFrom({nd}, nodes, adj, Cardinality(nodes))
        compNets(nd) == {NetOf(items, zones, m) : m \in comp(nd)} \ {0}
    IN [i \in Slots |->
          IF items[i] = NoItem THEN NoItem
          ELSE IF items[i].net # 0 THEN items[i]
          ELSE LET ns == compNets(<<"i", i>>)
               IN IF Cardinality(ns) = 1 THEN [items[i] EXCEPT !.net = CHOOSE n \in ns : TRUE] ELSE items[i]]

(***************************************************************************)
(* Zone fill: ZONE_FILLER as ported in pcb/zone_fill/mod.rs and copper.rs. *)
(* A cell of a zone is knocked out by an item of another net within        *)
(* FillClr and by the fill of a higher-priority zone of another net        *)
(* (copper.rs build_different_net_zone_clearances). An island that no pad  *)
(* reaches through a chain of items of its net is removed in mode "always" *)
(* (connectivity/algo.rs fill_isolated_islands_map: cluster.is_orphaned).  *)
(***************************************************************************)
RunOf(S, s) == {x \in S : x >= s /\ \A y \in s..x : y \in S}
RunStarts(S) == {s \in S : (s - 1) \notin S}

RunAnchored(items, zones, z, s, S) ==
    LET run == RunOf(S, s)
        n == zones[z].net
        its == {i \in Present(items) : items[i].net = n}
        nodes == {<<"r">>} \cup {<<"i", i>> : i \in its}
        touch(a, b) == IF a = <<"r">> /\ b = <<"r">> THEN TRUE
                       ELSE IF a = <<"r">> THEN \E c \in run : Dist(c, items[b[2]].pos) <= Conn
                       ELSE IF b = <<"r">> THEN \E c \in run : Dist(c, items[a[2]].pos) <= Conn
                       ELSE Dist(items[a[2]].pos, items[b[2]].pos) <= Conn
        adj == [x \in nodes, y \in nodes |-> touch(x, y)]
        comp == ReachFrom({<<"r">>}, nodes, adj, Cardinality(nodes))
    IN \E m \in comp : m # <<"r">> /\ items[m[2]].pad

AnchoredCells(items, zones, z, S) ==
    UNION {RunOf(S, s) : s \in {t \in RunStarts(S) : RunAnchored(items, zones, z, t, S)}}

RawFill(z, items, zones, Fhigh) ==
    LET zn == zones[z]
        span == zn.span[1]..zn.span[2]
        byItem(c) == \E i \in Present(items) : items[i].net # zn.net /\ Dist(c, items[i].pos) < FillClr
        byZone(c) == \E z2 \in ZoneIds : z2 > z /\ zones[z2].net # zn.net /\ \E c2 \in Fhigh[z2] : Dist(c, c2) < FillClr
    IN {c \in span : ~byItem(c) /\ ~byZone(c)}

FillZoneWith(anchoring, z, items, zones, F) ==
    LET raw == RawFill(z, items, zones, F)
    IN IF ZoneAlways(z) /\ anchoring THEN AnchoredCells(items, zones, z, raw) ELSE raw

FillZone(z, items, zones, F) == FillZoneWith(TRUE, z, items, zones, F)

\* DrcInput::refill_zones: every zone, higher priority first.
FillAll(items, zones) ==
    LET F2 == FillZone(2, items, zones, [z \in ZoneIds |-> {}])
        F1 == FillZone(1, items, zones, [z \in ZoneIds |-> IF z = 2 THEN F2 ELSE {}])
    IN [z \in ZoneIds |-> IF z = 2 THEN F2 ELSE F1]

(***************************************************************************)
(* Providers on the board that the checker loads (items after propagation) *)
(***************************************************************************)
Finding(p, a, b, x) == [p |-> p, a |-> a, b |-> b, x |-> x, l |-> {}, ns |-> {}]

\* The providers in the order of the registry (PROVIDERS): item-local checks first, the near ones, a whole-board one
\* in the middle, the net-wide ones, and sliver_checker last. The merge must interleave kept and fresh findings.
PItems == 1
PNear == 2
PWhole == 3
PNets == 4
PComps == 5

NearFindings(items, zones, F, r) ==
    LET pairs == {q \in Present(items) \X Present(items) :
                    q[1] < q[2] /\ items[q[1]].net # items[q[2]].net
                    /\ Dist(items[q[1]].pos, items[q[2]].pos) < PairClr(r, items[q[1]].net, items[q[2]].net, items[q[1]].big, items[q[2]].big)}
        zoneCells == {q \in {<<z, c, i>> : z \in ZoneIds, c \in Cells, i \in Present(items)} :
                    q[2] \in F[q[1]] /\ items[q[3]].net # zones[q[1]].net
                    /\ Dist(q[2], items[q[3]].pos) < PairClr(r, zones[q[1]].net, items[q[3]].net, FALSE, items[q[3]].big)}
    IN {Finding(PNear, q[1], q[2], Min(items[q[1]].pos, items[q[2]].pos)) : q \in pairs}
       \cup {Finding(PNear, ZB + q[1], q[3], q[2]) : q \in zoneCells}

NetNodes(items, zones, F, n) ==
    {<<"i", i>> : i \in {k \in Present(items) : items[k].net = n}} \cup UNION {{<<"c", z, c>> : c \in F[z]} : z \in {zz \in ZoneIds : zones[zz].net = n}}

NetOpen(items, zones, F, n) ==
    LET nodes == NetNodes(items, zones, F, n)
        adj == [x \in nodes, y \in nodes |-> Dist(PosOf(items, x), PosOf(items, y)) <= Conn]
    IN Cardinality(nodes) >= 2 /\ ReachFrom({CHOOSE x \in nodes : TRUE}, nodes, adj, Cardinality(nodes)) # nodes

NetPos(items, zones, F, n) == LET nodes == NetNodes(items, zones, F, n) IN CHOOSE p \in {PosOf(items, x) : x \in nodes} : \A q \in {PosOf(items, x) : x \in nodes} : p <= q

Listed(items, x) == {i \in Present(items) : Dist(items[i].pos, x) <= NetList}

NetsFinding(items, zones, F, n) ==
    LET x == NetPos(items, zones, F, n)
        l == Listed(items, x)
    IN [p |-> PNets, a |-> n, b |-> 0, x |-> x, l |-> l, ns |-> {n} \cup {items[i].net : i \in l}]

NetsFindings(items, zones, F, only) ==
    {NetsFinding(items, zones, F, n) : n \in {m \in 1..2 : m \in only /\ NetOpen(items, zones, F, m)}}

WholeFindings(items, zones, F) ==
    LET dangling == {k \in Present(items) : items[k].net # 0 /\ ~items[k].pad
                       /\ ~(\E j \in Present(items) \ {k} : items[j].net = items[k].net /\ Dist(items[j].pos, items[k].pos) <= Conn)
                       /\ ~(\E z \in ZoneIds : zones[z].net = items[k].net /\ \E c \in F[z] : Dist(c, items[k].pos) <= Conn)}
        isolated == {q \in {<<z, s>> : z \in {zz \in ZoneIds : ~ZoneAlways(zz)}, s \in Cells} :
                       q[2] \in RunStarts(F[q[1]]) /\ ~RunAnchored(items, zones, q[1], q[2], F[q[1]])}
    IN {Finding(PWhole, k, 0, items[k].pos) : k \in dangling} \cup {Finding(PWhole, ZB + q[1], q[2], q[2]) : q \in isolated}

Before(f, g) ==
    \/ f.p < g.p
    \/ f.p = g.p /\ (f.a < g.a \/ (f.a = g.a /\ (f.b < g.b \/ (f.b = g.b /\ f.x < g.x))))

RECURSIVE Ordered(_)
Ordered(S) == IF S = {} THEN <<>>
    ELSE LET m == CHOOSE f \in S : \A g \in S \ {f} : Before(f, g)
         IN <<m>> \o Ordered(S \ {m})

\* provider 4: an item-local check (annular_width, track_width ...): a pad that has no net.
ItemFindings(items) == {Finding(PItems, i, 0, items[i].pos) : i \in {k \in Present(items) : items[k].pad /\ items[k].net = 0}}

\* provider 5: one finding for each connected group of three or more copper nodes (sliver_checker: one polygon union
\* for each layer, findings by outline; the order is the position of the outline).
CompNodes(items, zones, F) == Nodes(items, zones, F)

CompFindings(items, zones, F) ==
    LET nodes == CompNodes(items, zones, F)
        adj == [x \in nodes, y \in nodes |-> Dist(PosOf(items, x), PosOf(items, y)) <= Conn]
        comps == {ReachFrom({nd}, nodes, adj, Cardinality(nodes)) : nd \in nodes}
        lo(c) == CHOOSE p \in {PosOf(items, m) : m \in c} : \A q \in {PosOf(items, m) : m \in c} : p <= q
        hi(c) == CHOOSE p \in {PosOf(items, m) : m \in c} : \A q \in {PosOf(items, m) : m \in c} : p >= q
    IN {Finding(PComps, lo(c), hi(c), lo(c)) : c \in {cc \in comps : Cardinality(cc) >= 3}}

AllFindings(items, zones, F, r) ==
    NearFindings(items, zones, F, r) \cup NetsFindings(items, zones, F, {1, 2}) \cup WholeFindings(items, zones, F)
    \cup ItemFindings(items) \cup CompFindings(items, zones, F)

(***************************************************************************)
(* The full run: incremental::full (mod.rs). prepare + refill + the DRC    *)
(* load, which propagates nets a second time (finish_connectivity).        *)
(***************************************************************************)
Renets(checkedItems, drcItems, zones) ==
    {[id |-> i, box |-> ItemBox(drcItems[i]), was |-> checkedItems[i].net, now |-> drcItems[i].net] :
        i \in {k \in Present(checkedItems) : checkedItems[k].net # drcItems[k].net}}

Checked(items, zones, F) == [items |-> items, zones |-> zones, fill |-> F]

Reached(zones, boxes, reach) ==
    {z \in ZoneIds : \E b \in boxes : Meets(Inflate(b, reach), SpanBox(zones[z]))}

FullRun(L) ==
    LET P1 == IF Refill THEN PropItems(L.items, L.zones, L.docFill) ELSE L.items
        F == IF Refill THEN FillAll(P1, L.zones) ELSE L.docFill
        P2 == PropItems(P1, L.zones, F)
        rn == Renets(P1, P2, L.zones)
        fs == Ordered(AllFindings(P2, L.zones, F, L.rules))
    IN [kind |-> "full",
        base |-> [valid |-> TRUE, live |-> L, checked |-> Checked(P1, L.zones, F), noted |-> fs, reach |-> ReachOf(L.rules, P2), renetted |-> rn],
        shown |-> fs]

(***************************************************************************)
(* The diff: diff.rs changes(old, new). A slot or zone that differs, and a *)
(* zone whose fill differs, is changed: its old and new boxes, nets, ids.  *)
(***************************************************************************)
Changes(old, new) ==
    LET slotDiff == {i \in Slots : old.items[i] # new.items[i]}
        zoneDiff == {z \in ZoneIds : old.zones[z] # new.zones[z] \/ old.fill[z] # new.fill[z]}
        itemBoxes == {ItemBox(old.items[i]) : i \in {k \in slotDiff : old.items[k] # NoItem}} \cup {ItemBox(new.items[i]) : i \in {k \in slotDiff : new.items[k] # NoItem}}
        zoneBoxes == {SpanBox(old.zones[z]) : z \in zoneDiff} \cup {SpanBox(new.zones[z]) : z \in zoneDiff}
        itemNets == {old.items[i].net : i \in {k \in slotDiff : old.items[k] # NoItem}} \cup {new.items[i].net : i \in {k \in slotDiff : new.items[k] # NoItem}}
        zoneNets == {old.zones[z].net : z \in zoneDiff} \cup {new.zones[z].net : z \in zoneDiff}
    IN [items |-> slotDiff \cup {ZB + z : z \in zoneDiff},
        boxes |-> itemBoxes \cup zoneBoxes,
        nets |-> itemNets \cup zoneNets,
        zones |-> zoneDiff,
        copper |-> itemBoxes \cup zoneBoxes]

(***************************************************************************)
(* fills.rs refill: the zones that the copper difference reaches, then     *)
(* the zones that a changed fill reaches, to a fixpoint; more than         *)
(* MOST_REFILLED zones is a fallback to the full run.                      *)
(***************************************************************************)
FillSubset(items, zones, carried, wanted) ==
    LET F2 == IF 2 \in wanted THEN FillZoneWith(Break # "anchor", 2, items, zones, carried) ELSE carried[2]
        F1 == IF 1 \in wanted THEN FillZoneWith(Break # "anchor", 1, items, zones, [z \in ZoneIds |-> IF z = 2 THEN F2 ELSE {}]) ELSE carried[1]
    IN [z \in ZoneIds |-> IF z = 2 THEN F2 ELSE F1]

\* fills.rs joined_by_net: an island stays or goes with the pads that its net joins at any distance.
JoinedByNet(zones, nets) == IF Break = "farnet" THEN {} ELSE {z \in ZoneIds : zones[z].net \in nets}

RECURSIVE RefillLoop(_, _, _, _, _, _)
RefillLoop(items, zones, carried, checkedOld, wanted, baseReach) ==
    IF Cardinality(wanted) > MostRefilled THEN [ok |-> FALSE]
    ELSE LET F == FillSubset(items, zones, carried, wanted)
             changedZones == {z \in wanted : F[z] # checkedOld.fill[z]}
             spreadBoxes == IF Break = "spread" THEN {} ELSE {SpanBox(zones[z]) : z \in changedZones}
             spread == Reached(zones, spreadBoxes, baseReach) \cup (IF Break = "spread" THEN {} ELSE JoinedByNet(zones, {zones[z].net : z \in changedZones}))
         IN IF spread \subseteq wanted THEN [ok |-> TRUE, fills |-> F, refilled |-> wanted]
            ELSE RefillLoop(items, zones, carried, checkedOld, wanted \cup spread, baseReach)

(***************************************************************************)
(* merge.rs: Plan::of, replaces, takes, merge. Scope of a provider.        *)
(***************************************************************************)
SeqToSet(s) == {s[k] : k \in 1..Len(s)}

Scope(p) == CASE p = PNear -> "near" [] p = PNets -> "nets" [] p = PItems /\ Plan2 -> "items" [] p = PComps /\ Plan2 -> "comps" [] OTHER -> "whole"

FindingIds(f) == CASE f.p = PNear -> {f.a, f.b} [] f.p = PNets -> f.l [] f.p = PComps -> {} [] OTHER -> {f.a}

RECURSIVE CloseNets(_, _, _)
CloseNets(nets, changed, oldNets) ==
    LET more == UNION {f.ns : f \in {g \in oldNets : g.ns \cap nets # {} \/ g.l \cap changed # {}}} \ nets
    IN IF Break = "closure" \/ more = {} THEN nets ELSE CloseNets(nets \cup more, changed, oldNets)

Plan(edit, base, renets, reach, items) ==
    LET reachU == Max(reach, base.reach)
        allRenets == base.renetted \cup renets
        changed == edit.items \cup {r.id : r \in allRenets}
        boxes == edit.boxes \cup {r.box : r \in allRenets}
        nets0 == edit.nets \cup {r.was : r \in allRenets} \cup {r.now : r \in allRenets}
        dirty == {Inflate(b, Exact) : b \in boxes}
        nearNets == IF Break = "netsnear" THEN {} ELSE {items[k].net : k \in {j \in Present(items) : \E d \in dirty : Meets(Inflate(d, NetReach), ItemBox(items[j]))}}
        oldNets == {f \in SeqToSet(base.noted) : f.p = PNets}
        closed == CloseNets(nets0 \cup nearNets, changed, oldNets)
        whole == Break # "netswhole" /\ \E f \in oldNets : ~(f.ns \cap closed # {} \/ f.l \cap changed # {})
        nearFound == IF Plan2 \/ Break = "reexamine" THEN {} ELSE {f \in SeqToSet(base.noted) : f.p = PNear}
        nearItems == UNION {FindingIds(f) : f \in nearFound}
        near == {Inflate(b, reachU) : b \in dirty} \cup (IF Break = "nearbox" THEN {} ELSE {Inflate(Box(f.x, f.x), reachU) : f \in nearFound})
    IN [changed |-> changed, dirty |-> dirty, nearItems |-> nearItems, near |-> near,
        nets |-> IF Break = "nets" THEN {} ELSE closed, whole |-> whole]

Affected(plan, f) ==
    \/ FindingIds(f) \cap (plan.changed \cup plan.nearItems) # {}
    \/ \E b \in plan.dirty : Holds(b, f.x)

CompReach == IF Break = "comps" THEN Conn - 1 ELSE Conn

TouchesDirty(plan, f) == \E d \in plan.dirty : Meets(Inflate(d, CompReach), Box(f.a, f.b))

Replaces(plan, f) ==
    CASE Scope(f.p) = "whole" -> TRUE
      [] Scope(f.p) = "nets" -> plan.whole \/ f.ns \cap plan.nets # {} \/ f.l \cap plan.changed # {}
      [] Scope(f.p) = "items" -> FindingIds(f) \cap plan.changed # {}
      [] Scope(f.p) = "comps" -> TouchesDirty(plan, f)
      [] OTHER -> Affected(plan, f)

Takes(plan, f) == Scope(f.p) = "whole" \/ Scope(f.p) = "nets" \/ Scope(f.p) = "items" \/ (Scope(f.p) = "comps" /\ TouchesDirty(plan, f)) \/ (Scope(f.p) = "near" /\ Affected(plan, f))

\* The narrowed run emits, in the full run's order, what the examined items and nets produce.
Examined(items, plan, f) ==
    IF f.p = PNear THEN \E b \in plan.near : Meets(b, ItemBox(items[IF f.a >= ZB THEN f.b ELSE f.a]))
    ELSE IF f.p = PNets THEN plan.whole \/ f.a \in plan.nets
    ELSE IF f.p = PItems /\ Plan2 THEN f.a \in plan.changed
    ELSE IF f.p = PComps /\ Plan2 THEN TouchesDirty(plan, f)
    ELSE TRUE

RECURSIVE SortByProvider(_, _)
SortByProvider(s, p) == IF p > 5 THEN <<>>
    ELSE SelectSeq(s, LAMBDA f : f.p = p) \o SortByProvider(s, p + 1)

\* A stable merge by the order key of the plan (the sort key of KiCad's loop order).
RECURSIVE InsertByKey(_, _)
InsertByKey(x, sorted) == IF sorted = <<>> THEN <<x>>
    ELSE IF Before(x, Head(sorted)) THEN <<x>> \o sorted
    ELSE <<Head(sorted)>> \o InsertByKey(x, Tail(sorted))

RECURSIVE SortByKey(_)
SortByKey(s) == IF s = <<>> THEN <<>> ELSE InsertByKey(Head(s), SortByKey(Tail(s)))

Merge(plan, old, freshAll) ==
    LET kept == SelectSeq(old, LAMBDA f : ~Replaces(plan, f))
        taken == SelectSeq(freshAll, LAMBDA f : Takes(plan, f))
        mixes == \E p \in 1..5 : (\E k \in 1..Len(kept) : kept[k].p = p) /\ (\E k \in 1..Len(taken) : taken[k].p = p)
        panic == \E k \in 1..Len(old) : Scope(old[k].p) = "nets" /\ Replaces(plan, old[k]) /\ ~(plan.whole \/ old[k].ns \subseteq plan.nets)
    IN IF Plan2 THEN [ok |-> TRUE, panic |-> panic, seq |-> IF Break = "dupkey" THEN SortByProvider(kept \o taken, 1) ELSE SortByKey(kept \o taken)]
       ELSE IF mixes THEN [ok |-> FALSE]
       ELSE IF Break = "order" THEN [ok |-> TRUE, panic |-> panic, seq |-> kept \o taken]
       ELSE [ok |-> TRUE, panic |-> panic, seq |-> SortByProvider(kept \o taken, 1)]

(***************************************************************************)
(* incremental::update (mod.rs). Every "fallback" is a return of None.    *)
(***************************************************************************)
Fallback == [ok |-> FALSE]

Update(base, L) ==
    LET sameKey == L.rules = base.live.rules \/ Break = "rules"
        P1 == IF Refill THEN PropItems(L.items, L.zones, L.docFill) ELSE L.items
        copperSame == base.live.items = L.items /\ base.live.zones = L.zones /\ base.live.docFill = L.docFill
        carried == [z \in ZoneIds |-> IF base.live.zones[z] = L.zones[z] /\ base.live.docFill[z] = L.docFill[z] /\ Break # "carry" THEN base.checked.fill[z] ELSE L.docFill[z]]
        board1 == Checked(P1, L.zones, carried)
        edit1 == Changes(base.checked, board1)
        wanted0 == Reached(L.zones, edit1.copper, base.reach) \cup edit1.zones \cup JoinedByNet(L.zones, edit1.nets)
        refilled == IF ~Refill THEN [ok |-> TRUE, fills |-> L.docFill, refilled |-> {}]
                    ELSE IF copperSame /\ Break # "copperskip" THEN [ok |-> TRUE, fills |-> base.checked.fill, refilled |-> {}]
                    ELSE IF Break = "zones" \/ wanted0 = {} THEN [ok |-> TRUE, fills |-> carried, refilled |-> {}]
                    ELSE RefillLoop(P1, L.zones, carried, base.checked, wanted0, base.reach)
        board == IF Refill /\ copperSame THEN base.checked ELSE Checked(P1, L.zones, refilled.fills)
    IN IF ~sameKey \/ ~refilled.ok THEN Fallback
       ELSE LET edit == Changes(base.checked, board)
                P2 == PropItems(board.items, L.zones, board.fill)
                rn == Renets(board.items, P2, L.zones)
                reachNew == ReachOf(L.rules, P2)
                plan == Plan(edit, base, IF Break = "renets" THEN {} ELSE rn, reachNew, P2)
                full == Ordered(AllFindings(P2, L.zones, board.fill, L.rules))
                fresh == SelectSeq(full, LAMBDA f : Examined(P2, plan, f))
                merged == Merge(plan, base.noted, fresh)
            IN IF (reachNew > base.reach /\ Break # "ranreach") \/ ~merged.ok THEN Fallback
               ELSE [ok |-> TRUE, kind |-> "updated", refilled |-> refilled.refilled, panic |-> merged.panic,
                     base |-> [valid |-> TRUE, live |-> L, checked |-> board, noted |-> merged.seq, reach |-> reachNew, renetted |-> rn],
                     shown |-> merged.seq]

(***************************************************************************)
(* The state machine: edits of the document, and checks. Edits are the   *)
(* kinds that diff.rs handles; an edit that diff.rs refuses (outline,     *)
(* rule area, settings, reordered items) is a fallback and is tested by   *)
(* the differential harness, not here.                                    *)
(***************************************************************************)
VARIABLES live, base, shown, shownOf, edits, agree, took, refillCount

vars == <<live, base, shown, shownOf, edits, agree, took, refillCount>>

NoBase == [valid |-> FALSE]

ChainItem(i) == IF i > 4 THEN NoItem ELSE [pos |-> 2 + i, net |-> 1, pad |-> i = 4, big |-> FALSE, here |-> TRUE]

InitBoard == [items |-> [i \in Slots |-> IF FarChain THEN ChainItem(i) ELSE IF i = 1 THEN [pos |-> 1, net |-> 1, pad |-> TRUE, big |-> FALSE, here |-> TRUE] ELSE NoItem],
              zones |-> [z \in ZoneIds |-> [span |-> IF z = 1 \/ FarChain THEN Span1 ELSE Span2, net |-> IF FarChain THEN 1 ELSE z]],
              docFill |-> [z \in ZoneIds |-> {}],
              rules |-> 1]

Init == /\ live = InitBoard
        /\ base = NoBase
        /\ shown = <<>>
        /\ shownOf = InitBoard
        /\ edits = 0
        /\ agree = TRUE
        /\ took = "none"
        /\ refillCount = 0

Edited(L) == /\ edits < MaxEdits /\ edits' = edits + 1 /\ live' = L /\ UNCHANGED <<base, shown, shownOf, agree, took, refillCount>>

AddItem == \E i \in Slots, it \in Item : live.items[i] = NoItem /\ Edited([live EXCEPT !.items[i] = it])
DeleteItem == \E i \in Slots : live.items[i] # NoItem /\ Edited([live EXCEPT !.items[i] = NoItem])
MoveItem == \E i \in Slots, p \in Cells : live.items[i] # NoItem /\ p # live.items[i].pos /\ Edited([live EXCEPT !.items[i].pos = p])
SetNet == \E i \in Slots, n \in Nets : live.items[i] # NoItem /\ n # live.items[i].net /\ Edited([live EXCEPT !.items[i].net = n])
SetZoneSpan == \E z \in ZoneIds, s \in Spans : s # live.zones[z].span /\ Edited([live EXCEPT !.zones[z].span = s])
SetZoneNet == \E z \in ZoneIds : Edited([live EXCEPT !.zones[z].net = 3 - live.zones[z].net])
SetRules == \E r \in Rules : r # live.rules /\ Edited([live EXCEPT !.rules = r])
ExplicitFill == LET F == FillAll(PropItems(live.items, live.zones, live.docFill), live.zones)
                IN F # live.docFill /\ Edited([live EXCEPT !.docFill = F])

Check ==
    LET u == IF base.valid THEN Update(base, live) ELSE Fallback
        res == IF u.ok THEN u ELSE LET f == FullRun(live) IN [ok |-> TRUE, kind |-> "full", refilled |-> {}, panic |-> FALSE, base |-> f.base, shown |-> f.shown]
        truth == FullRun(live)
    IN /\ base' = res.base
       /\ shown' = res.shown
       /\ shownOf' = live
       /\ agree' = (res.shown = truth.shown /\ res.base = truth.base /\ ~res.panic)
       /\ took' = res.kind
       /\ refillCount' = Cardinality(res.refilled)
       /\ UNCHANGED <<live, edits>>

Next == AddItem \/ DeleteItem \/ MoveItem \/ SetNet \/ SetZoneSpan \/ SetZoneNet \/ SetRules \/ ExplicitFill \/ Check

Spec == Init /\ [][Next]_vars

TypeOK == live \in Board /\ edits \in 0..MaxEdits /\ agree \in BOOLEAN

\* After every check the findings shown equal a full run on the board that was checked (list, KiCad order)
\* and the base that the next check starts from equals the state a full run on that board leaves.
ShownAndBaseAreFull == agree

=============================================================================
