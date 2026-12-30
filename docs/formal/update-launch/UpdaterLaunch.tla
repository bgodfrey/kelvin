---------------------------- MODULE UpdaterLaunch ----------------------------
\* Windows and Linux updater: versions side by side, a launcher, apps, a cleanup.
\* One action is one step of the code; a crash or a power loss can fall between any two.
\* Code: crates/engine/src/update/side.rs, journal.rs, mod.rs; crates/launcher/src/launch.rs, layout.rs.
EXTENDS Naturals, Sequences, FiniteSets, TLC

CONSTANTS
    Vs,           \* version numbers, larger is newer; the install starts with Vs's least one
    MaxApps,      \* app and command line copies that may start in one run
    MaxLaunch,    \* launcher runs that may start
    MaxCrash,     \* kills and power losses
    MaxUser,      \* user files put into install folders
    MaxRet,       \* retired-<id> folders that may exist
    MaxPrep,      \* downloads
    FromDurable,  \* TRUE: retire syncs its record before the move (the code does not today)
    PartSynced,   \* TRUE: the download syncs each chunk of the .part file (the code only flushes)
    Prefilled,    \* TRUE: three versions are installed, the newest is pending, and a copy of the oldest is already open
    Grace,        \* TRUE: tidy keeps a bad version while a copy of it may still be starting (marked less than the launcher's confirm limit ago)
    OldTidied,    \* TRUE: the prefilled open copy has run its own cleanup already
    Break         \* "none" is the code; any other name is one deliberate change, see matrix.txt

Apps == 1..MaxApps
Ls == 1..MaxLaunch
Ids == 1..MaxRet
First == CHOOSE v \in Vs : \A w \in Vs : v <= w
Last == CHOOSE v \in Vs : \A w \in Vs : w <= v

NoRet == [home |-> FALSE, ver |-> 0, from |-> "none", unit |-> "none", usr |-> FALSE]
NoApp == [st |-> "free", ver |-> 0, kind |-> "gui", watched |-> FALSE, broken |-> FALSE, joined |-> FALSE, okd |-> FALSE, forg |-> "done", tdone |-> FALSE, idone |-> FALSE, pdone |-> FALSE]
NoLa == [pc |-> "off", snap |-> <<>>, i |-> 1, watch |-> TRUE, child |-> 0, w |-> "run"]
Idle == [k |-> "none", a |-> 0, pc |-> "", v |-> 0, id |-> 0, todo |-> {}, vs |-> <<>>, ctx |-> "", claimed |-> 0]
PrIdle == [a |-> 0, v |-> 0, pc |-> "off", dur |-> FALSE]

VARIABLES fs, ap, la, ik, tk, pr, g

\* fs.app[v]   app-<v> in the install folder: "none", "full", "raw" (moved in with unsynced content), "part"
\* fs.usr[v]   a user's file is inside app-<v>
\* fs.mk[v]    marks in state/marks: pending ok window forwarded bad
\* fs.refd     versions in refused.txt
\* fs.fld[v]   the download folder state/<v>; unit, frm, rdy: its unit folder, staged-from and ready.json
\* fs.inc[v]   the archive being downloaded: "none", "part" (a .part file with some chunks), "done"; incd: a power loss left a damaged tail in it
\* fs.ret[i]   state/retired-<i>: home exists, the version in its record, the record ("none", "ok", "empty"), the unit folder, a user file inside
\* fs.pend     renames in the install folder not yet synced, each with what a power loss would restore
\* fs.ex[v]    the exclusive presence lock of a cleanup
\* ap[a]       a running copy: st spawned window run exit crash; joined holds the shared presence lock
\* la[l]       a launcher run
\* ik, tk      an install and a cleanup in progress, each in an app; state/lock lets only one of them run
\* pr          a download or unpack holding download.lock
\* g           counters and the two ghosts lost and back

Init ==
    /\ fs = [app |-> [v \in Vs |-> IF v = First \/ Prefilled THEN "full" ELSE "none"], usr |-> [v \in Vs |-> FALSE],
             mk |-> [v \in Vs |-> IF Prefilled /\ v = Last THEN {"pending"} ELSE IF Prefilled /\ v # First THEN {"ok"} ELSE {}], refd |-> {}, fld |-> [v \in Vs |-> FALSE],
             unit |-> [v \in Vs |-> "none"], frm |-> [v \in Vs |-> FALSE], rdy |-> [v \in Vs |-> FALSE],
             inc |-> [v \in Vs |-> "none"], incd |-> [v \in Vs |-> FALSE],
             ret |-> [i \in Ids |-> NoRet], pend |-> <<>>, ex |-> [v \in Vs |-> FALSE]]
    /\ ap = [a \in Apps |-> IF Prefilled /\ a = 1 THEN [NoApp EXCEPT !.st = "run", !.ver = First, !.joined = TRUE, !.tdone = OldTidied] ELSE NoApp]
    /\ la = [l \in Ls |-> NoLa]
    /\ ik = Idle
    /\ tk = Idle
    /\ pr = PrIdle
    /\ g = [napp |-> IF Prefilled THEN 1 ELSE 0, nla |-> 0, ncr |-> 0, nusr |-> 0, nprep |-> 0, lost |-> FALSE, back |-> FALSE, dmg |-> FALSE,
            opened |-> IF Prefilled THEN {v \in Vs : v # First /\ v # Last} ELSE {}]

\* ---------------------------------------------------------------- helpers

Standing(m) ==
    IF Break = "oldmarks" /\ "bad" \in m THEN "Bad"
    ELSE IF "ok" \in m THEN "Confirmed"
    ELSE IF "bad" \in m THEN "Bad"
    ELSE IF "pending" \in m THEN "Pending"
    ELSE "Trusted"
Good(s) == s \in {"Trusted", "Confirmed"}
Runnable(v) == fs.app[v] # "none"
Cands == {v \in Vs : Runnable(v)}
RECURSIVE Desc(_)
Desc(S) == IF S = {} THEN <<>> ELSE LET m == CHOOSE x \in S : \A y \in S : y <= x IN <<m>> \o Desc(S \ {m})
Newest == IF Cands = {} THEN 0 ELSE CHOOSE m \in Cands : \A y \in Cands : y <= m
Alive(a) == ap[a].st \in {"spawned", "window", "run"}
Holders(v) == {a \in Apps : Alive(a) /\ ap[a].joined /\ ap[a].ver = v}
Snapshot == [i \in 1..Cardinality(Cands) |-> LET v == Desc(Cands)[i] IN [v |-> v, s |-> Standing(fs.mk[v])]]
Fresh(f) == \E i \in Ids : ~f.ret[i].home
FreeId(f) == CHOOSE i \in Ids : ~f.ret[i].home
Unclaim(f, c) == IF c = 0 THEN f ELSE [f EXCEPT !.ex[c] = FALSE]
Staged(v) == fs.frm[v] /\ fs.unit[v] \in {"full", "raw"}

NewApp(v, w, kind) ==
    [NoApp EXCEPT !.st = IF kind = "cli" THEN "run" ELSE "spawned", !.ver = v, !.kind = kind, !.watched = w,
                  !.broken = fs.app[v] \in {"raw", "part"}, !.joined = (kind = "cli")]

Undo(e, f) ==
    CASE e.kind = "inst" -> [f EXCEPT !.app[e.v] = e.app, !.unit[e.v] = e.unit]
      [] OTHER -> [f EXCEPT !.app[e.v] = e.app, !.usr[e.v] = e.usr, !.ret[e.id] = e.ret]

RECURSIVE Revert(_, _, _)
Revert(f, i, k) == IF i <= k THEN f ELSE Revert(Undo(f.pend[i], f), i - 1, k)

\* ---------------------------------------------------------------- the user

UserLaunch ==
    /\ g.nla < MaxLaunch
    /\ la' = [la EXCEPT ![g.nla + 1] = [NoLa EXCEPT !.pc = "snap"]]
    /\ g' = [g EXCEPT !.nla = @ + 1]
    /\ UNCHANGED <<fs, ap, ik, tk, pr>>

UserFile(v) ==
    /\ g.nusr < MaxUser
    /\ fs.app[v] \in {"full", "raw"} /\ ~fs.usr[v]
    /\ fs' = [fs EXCEPT !.usr[v] = TRUE]
    /\ g' = [g EXCEPT !.nusr = @ + 1]
    /\ UNCHANGED <<ap, la, ik, tk, pr>>

\* run_cli (launch.rs): the first known-good version whose presence can be held, then the pending ones
UserCli ==
    /\ g.napp < MaxApps
    /\ LET order == SelectSeq(Desc(Cands), LAMBDA v : Good(Standing(fs.mk[v]))) \o SelectSeq(Desc(Cands), LAMBDA v : Standing(fs.mk[v]) = "Pending")
       IN \E i \in 1..Len(order) :
            /\ ~fs.ex[order[i]]
            /\ \A j \in 1..(i - 1) : fs.ex[order[j]]
            /\ ap' = [ap EXCEPT ![g.napp + 1] = NewApp(order[i], FALSE, "cli")]
    /\ g' = [g EXCEPT !.napp = @ + 1]
    /\ UNCHANGED <<fs, la, ik, tk, pr>>

\* ---------------------------------------------------------------- the launcher (launch.rs run_gui)

LSnap(l) ==
    /\ la[l].pc = "snap"
    /\ Cands # {}
    /\ la' = [la EXCEPT ![l].pc = "pick", ![l].snap = Snapshot, ![l].i = 1]
    /\ UNCHANGED <<fs, ap, ik, tk, pr, g>>

LNone(l) ==
    /\ la[l].pc = "snap" /\ Cands = {}
    /\ la' = [la EXCEPT ![l].pc = "failed"]
    /\ UNCHANGED <<fs, ap, ik, tk, pr, g>>

LPick(l) ==
    LET L == la[l]
        c == L.snap[L.i]
    IN /\ L.pc = "pick"
       /\ \/ /\ L.i > Len(L.snap)
             /\ la' = [la EXCEPT ![l].pc = "failed"]
             /\ UNCHANGED <<fs, ap, g>>
          \/ /\ L.i <= Len(L.snap) /\ c.s \in {"Bad", "Unreadable"}
             /\ la' = [la EXCEPT ![l].i = @ + 1]
             /\ UNCHANGED <<fs, ap, g>>
          \/ /\ L.i <= Len(L.snap) /\ (Good(c.s) \/ ~L.watch)
             /\ \/ /\ Runnable(c.v) /\ g.napp < MaxApps
                   /\ ap' = [ap EXCEPT ![g.napp + 1] = NewApp(c.v, FALSE, "gui")]
                   /\ g' = [g EXCEPT !.napp = @ + 1]
                   /\ la' = [la EXCEPT ![l].pc = "done"]
                   /\ UNCHANGED fs
                \/ /\ ~Runnable(c.v)
                   /\ la' = [la EXCEPT ![l].i = @ + 1]
                   /\ UNCHANGED <<fs, ap, g>>
          \/ /\ L.i <= Len(L.snap) /\ c.s = "Pending" /\ L.watch
             /\ la' = [la EXCEPT ![l].pc = "clear"]
             /\ UNCHANGED <<fs, ap, g>>
       /\ UNCHANGED <<ik, tk, pr>>

LClear(l) ==
    LET c == la[l].snap[la[l].i]
    IN /\ la[l].pc = "clear"
       /\ fs' = [fs EXCEPT !.mk[c.v] = @ \ {"window", "forwarded"}]
       /\ la' = [la EXCEPT ![l].pc = "spawn"]
       /\ UNCHANGED <<ap, ik, tk, pr, g>>

LSpawn(l) ==
    LET c == la[l].snap[la[l].i]
    IN /\ la[l].pc = "spawn"
       /\ \/ /\ Runnable(c.v) /\ g.napp < MaxApps
             /\ ap' = [ap EXCEPT ![g.napp + 1] = NewApp(c.v, TRUE, "gui")]
             /\ g' = [g EXCEPT !.napp = @ + 1]
             /\ la' = [la EXCEPT ![l].pc = "wait", ![l].child = g.napp + 1]
          \/ /\ ~Runnable(c.v)
             /\ la' = [la EXCEPT ![l].pc = "pick", ![l].i = @ + 1]
             /\ UNCHANGED <<ap, g>>
       /\ UNCHANGED <<fs, ik, tk, pr>>

LWait(l) ==
    /\ la[l].pc = "wait"
    /\ la' = [la EXCEPT ![l].pc = "chk_ok", ![l].w = IF ap[la[l].child].st \in {"exit", "crash"} THEN ap[la[l].child].st ELSE "run"]
    /\ UNCHANGED <<fs, ap, ik, tk, pr, g>>

LChkOk(l) ==
    LET c == la[l].snap[la[l].i]
    IN /\ la[l].pc = "chk_ok"
       /\ \/ /\ "ok" \in fs.mk[c.v] /\ la' = [la EXCEPT ![l].pc = "done"]
          \/ /\ "ok" \notin fs.mk[c.v] /\ la[l].w = "run" /\ la' = [la EXCEPT ![l].pc = "done"]
          \/ /\ "ok" \notin fs.mk[c.v] /\ la[l].w = "run" /\ la' = [la EXCEPT ![l].pc = "wait"]
          \/ /\ "ok" \notin fs.mk[c.v] /\ la[l].w # "run" /\ la' = [la EXCEPT ![l].pc = "chk_fwd"]
       /\ UNCHANGED <<fs, ap, ik, tk, pr, g>>

LChkFwd(l) ==
    LET c == la[l].snap[la[l].i]
    IN /\ la[l].pc = "chk_fwd"
       /\ la' = [la EXCEPT ![l].pc = IF "forwarded" \in fs.mk[c.v] THEN "done" ELSE "chk_win"]
       /\ UNCHANGED <<fs, ap, ik, tk, pr, g>>

LChkWin(l) ==
    LET c == la[l].snap[la[l].i]
    IN /\ la[l].pc = "chk_win"
       /\ la' = [la EXCEPT ![l].pc = IF "window" \in fs.mk[c.v] \/ la[l].w = "crash" THEN "failed_start" ELSE "done"]
       /\ UNCHANGED <<fs, ap, ik, tk, pr, g>>

LFailedStart(l) ==
    LET L == la[l]
    IN /\ L.pc = "failed_start"
       /\ la' = [la EXCEPT ![l].pc = IF \E j \in (L.i + 1)..Len(L.snap) : Good(L.snap[j].s) THEN "markbad" ELSE "failed"]
       /\ UNCHANGED <<fs, ap, ik, tk, pr, g>>

LMarkBad(l) ==
    LET c == la[l].snap[la[l].i]
    IN /\ la[l].pc = "markbad"
       /\ fs' = [fs EXCEPT !.mk[c.v] = @ \cup {"bad"}]
       /\ la' = [la EXCEPT ![l].pc = "refuse"]
       /\ UNCHANGED <<ap, ik, tk, pr, g>>

LRefuse(l) ==
    LET c == la[l].snap[la[l].i]
    IN /\ la[l].pc = "refuse"
       /\ fs' = [fs EXCEPT !.refd = @ \cup {c.v}]
       /\ la' = IF Break = "oldmarks" THEN [la EXCEPT ![l].pc = "pick", ![l].i = @ + 1] ELSE [la EXCEPT ![l].pc = "recheck"]
       /\ UNCHANGED <<ap, ik, tk, pr, g>>

\* layout.rs mark_bad after refuse: an ok that landed meanwhile takes back the bad mark and the refusal
LRecheck(l) ==
    LET c == la[l].snap[la[l].i]
    IN /\ la[l].pc = "recheck"
       /\ la' = IF "ok" \in fs.mk[c.v] THEN [la EXCEPT ![l].pc = "undo_bad"] ELSE [la EXCEPT ![l].pc = "pick", ![l].i = @ + 1]
       /\ UNCHANGED <<fs, ap, ik, tk, pr, g>>

LUndoBad(l) ==
    LET c == la[l].snap[la[l].i]
    IN /\ la[l].pc = "undo_bad"
       /\ fs' = [fs EXCEPT !.mk[c.v] = @ \ {"bad"}]
       /\ la' = [la EXCEPT ![l].pc = "undo_ref"]
       /\ UNCHANGED <<ap, ik, tk, pr, g>>

LUndoRef(l) ==
    LET c == la[l].snap[la[l].i]
    IN /\ la[l].pc = "undo_ref"
       /\ fs' = [fs EXCEPT !.refd = @ \ {c.v}]
       /\ la' = [la EXCEPT ![l].pc = "pick", ![l].i = @ + 1]
       /\ UNCHANGED <<ap, ik, tk, pr, g>>

\* ---------------------------------------------------------------- an app (main.rs, update/side.rs begin, started)

AppForward(a) ==
    /\ ap[a].st = "spawned" /\ ap[a].kind = "gui" /\ ~ap[a].broken
    /\ \E b \in Apps : b # a /\ Alive(b) /\ ap[b].kind = "gui"
    /\ fs' = IF ap[a].watched THEN [fs EXCEPT !.mk[ap[a].ver] = @ \cup {"forwarded"}] ELSE fs
    /\ ap' = [ap EXCEPT ![a].st = "exit"]
    /\ UNCHANGED <<la, ik, tk, pr, g>>

AppWindow(a) ==
    /\ ap[a].st = "spawned" /\ ~ap[a].broken
    /\ fs' = IF ap[a].watched THEN [fs EXCEPT !.mk[ap[a].ver] = @ \cup {"window"}] ELSE fs
    /\ ap' = [ap EXCEPT ![a].st = "window"]
    /\ UNCHANGED <<la, ik, tk, pr, g>>

AppBrokenStop(a) ==
    /\ ap[a].st = "spawned" /\ ap[a].broken
    /\ ap' = [ap EXCEPT ![a].st = "crash"]
    /\ UNCHANGED <<fs, la, ik, tk, pr, g>>

AppJoin(a) ==
    /\ ap[a].st = "window" /\ ~fs.ex[ap[a].ver]
    /\ ap' = [ap EXCEPT ![a].st = "run", ![a].joined = TRUE]
    /\ UNCHANGED <<fs, la, ik, tk, pr, g>>

AppJoinGivesUp(a) ==
    /\ ap[a].st = "window" /\ fs.ex[ap[a].ver]
    /\ ap' = [ap EXCEPT ![a].st = "run"]
    /\ UNCHANGED <<fs, la, ik, tk, pr, g>>

\* side.rs confirm_for: the launcher watched this start, or an update installed the version and nothing has judged it yet
Confirms(a) == ap[a].watched \/ Standing(fs.mk[ap[a].ver]) = "Pending"

AppOk(a) ==
    /\ ap[a].st = "run" /\ ~ap[a].okd /\ ap[a].kind = "gui"
    /\ fs' = IF Confirms(a) THEN [fs EXCEPT !.mk[ap[a].ver] = @ \cup {"ok"}] ELSE fs
    /\ ap' = [ap EXCEPT ![a].okd = TRUE, ![a].forg = IF Confirms(a) /\ Break # "oldmarks" THEN "bad" ELSE "done"]
    /\ g' = IF Confirms(a) THEN [g EXCEPT !.opened = @ \cup {ap[a].ver}] ELSE g
    /\ UNCHANGED <<la, ik, tk, pr>>

\* layout.rs confirm after the ok mark: forgive takes back a bad mark, then the refusal
AppForgiveBad(a) ==
    /\ Alive(a) /\ ap[a].forg = "bad"
    /\ fs' = [fs EXCEPT !.mk[ap[a].ver] = @ \ {"bad"}]
    /\ ap' = [ap EXCEPT ![a].forg = "refd"]
    /\ UNCHANGED <<la, ik, tk, pr, g>>

AppForgiveRefd(a) ==
    /\ Alive(a) /\ ap[a].forg = "refd"
    /\ fs' = [fs EXCEPT !.refd = @ \ {ap[a].ver}]
    /\ ap' = [ap EXCEPT ![a].forg = "done"]
    /\ UNCHANGED <<la, ik, tk, pr, g>>

AppExit(a) ==
    /\ Alive(a)
    /\ ap' = [ap EXCEPT ![a].st = "exit"]
    /\ ik' = IF ik.a = a /\ ik.k # "none" THEN Idle ELSE ik
    /\ tk' = IF tk.a = a /\ tk.k # "none" THEN Idle ELSE tk
    /\ fs' = IF tk.a = a /\ tk.claimed # 0 THEN [fs EXCEPT !.ex[tk.claimed] = FALSE] ELSE fs
    /\ pr' = IF pr.a = a THEN PrIdle ELSE pr
    /\ UNCHANGED <<la, g>>

\* ---------------------------------------------------------------- a download and unpack (side.rs stage, mod.rs prepare_in)

PrepStart(a, v) ==
    /\ pr.pc = "off" /\ g.nprep < MaxPrep
    /\ ap[a].st = "run" /\ ~ap[a].pdone /\ v > ap[a].ver /\ v \notin fs.refd
    /\ fs' = [fs EXCEPT !.fld[v] = TRUE]
    /\ pr' = [a |-> a, v |-> v, pc |-> IF Staged(v) THEN "ready" ELSE "download", dur |-> FALSE]
    /\ ap' = [ap EXCEPT ![a].pdone = TRUE]
    /\ g' = [g EXCEPT !.nprep = @ + 1]
    /\ UNCHANGED <<la, ik, tk>>

PrepGone ==
    /\ pr.pc # "off" /\ ~fs.fld[pr.v]
    /\ pr' = PrIdle
    /\ UNCHANGED <<fs, ap, la, ik, tk, g>>

\* fetch.rs download: ranged chunks into a .part file that a later run continues; the last chunk is renamed to incoming
PDownload ==
    /\ pr.pc = "download" /\ fs.fld[pr.v]
    /\ \/ /\ fs.inc[pr.v] \in {"none", "part"} /\ fs' = [fs EXCEPT !.inc[pr.v] = "part"] /\ UNCHANGED pr
       \/ /\ fs.inc[pr.v] \in {"none", "part"} /\ fs' = [fs EXCEPT !.inc[pr.v] = "done"] /\ pr' = [pr EXCEPT !.pc = "verify"]
       \/ /\ fs.inc[pr.v] = "done" /\ pr' = [pr EXCEPT !.pc = "verify"] /\ UNCHANGED fs
    /\ UNCHANGED <<ap, la, ik, tk, g>>

\* mod.rs prepare_in: the hash of incoming against SHA256SUMS; a mismatch is a verdict on the release (Rejected) and prepare() writes refused.txt
PVerify ==
    /\ pr.pc = "verify" /\ fs.fld[pr.v]
    /\ IF fs.incd[pr.v] /\ Break = "norefetch"
          THEN /\ fs' = [fs EXCEPT !.refd = @ \cup {pr.v}, !.inc[pr.v] = "none", !.incd[pr.v] = FALSE, !.unit[pr.v] = "none", !.frm[pr.v] = FALSE, !.rdy[pr.v] = FALSE, !.fld[pr.v] = FALSE]
               /\ g' = [g EXCEPT !.dmg = TRUE]
               /\ pr' = PrIdle
          ELSE IF fs.incd[pr.v]
          THEN /\ fs' = [fs EXCEPT !.inc[pr.v] = "none", !.incd[pr.v] = FALSE]
               /\ pr' = [pr EXCEPT !.pc = "download"]
               /\ UNCHANGED g
          ELSE /\ fs' = [fs EXCEPT !.inc[pr.v] = "none"]
               /\ pr' = [pr EXCEPT !.pc = "forget_from"]
               /\ UNCHANGED g
    /\ UNCHANGED <<ap, la, ik, tk>>

PForgetFrom ==
    /\ pr.pc = "forget_from" /\ fs.fld[pr.v]
    /\ fs' = [fs EXCEPT !.frm[pr.v] = FALSE]
    /\ pr' = [pr EXCEPT !.pc = "forget_unit"]
    /\ UNCHANGED <<ap, la, ik, tk, g>>

PForgetUnit ==
    /\ pr.pc = "forget_unit" /\ fs.fld[pr.v]
    /\ IF fs.unit[pr.v] = "none"
          THEN /\ pr' = [pr EXCEPT !.pc = "extract"] /\ UNCHANGED fs
          ELSE /\ fs' = [fs EXCEPT !.unit[pr.v] = "part"] /\ pr' = [pr EXCEPT !.pc = "forget_unit2"]
    /\ UNCHANGED <<ap, la, ik, tk, g>>

PForgetUnit2 ==
    /\ pr.pc = "forget_unit2" /\ fs.fld[pr.v]
    /\ fs' = [fs EXCEPT !.unit[pr.v] = "none"]
    /\ pr' = [pr EXCEPT !.pc = "extract"]
    /\ UNCHANGED <<ap, la, ik, tk, g>>

PExtract ==
    /\ pr.pc = "extract" /\ fs.fld[pr.v]
    /\ pr' = [pr EXCEPT !.pc = "sync"]
    /\ UNCHANGED <<fs, ap, la, ik, tk, g>>

PSync ==
    /\ pr.pc = "sync"
    /\ pr' = [pr EXCEPT !.pc = "rename", !.dur = Break # "nosync"]
    /\ UNCHANGED <<fs, ap, la, ik, tk, g>>

PRename ==
    /\ pr.pc = "rename" /\ fs.fld[pr.v]
    /\ fs' = [fs EXCEPT !.unit[pr.v] = IF pr.dur THEN "full" ELSE "raw"]
    /\ pr' = [pr EXCEPT !.pc = "write_from"]
    /\ UNCHANGED <<ap, la, ik, tk, g>>

PWriteFrom ==
    /\ pr.pc = "write_from" /\ fs.fld[pr.v]
    /\ fs' = [fs EXCEPT !.frm[pr.v] = TRUE]
    /\ pr' = [pr EXCEPT !.pc = "ready"]
    /\ UNCHANGED <<ap, la, ik, tk, g>>

PReady ==
    /\ pr.pc = "ready" /\ fs.fld[pr.v]
    /\ fs' = [fs EXCEPT !.rdy[pr.v] = TRUE]
    /\ pr' = PrIdle
    /\ UNCHANGED <<ap, la, ik, tk, g>>

\* ---------------------------------------------------------------- the install (side.rs install)

InstallStart(a, v) ==
    /\ ik.k = "none" /\ (tk.k = "none" \/ Break = "nolock")
    /\ ap[a].st = "run" /\ ~ap[a].idone /\ v > ap[a].ver /\ v \notin fs.refd
    /\ fs.rdy[v] /\ fs.unit[v] # "none"
    /\ ik' = [Idle EXCEPT !.k = "in", !.a = a, !.pc = "check", !.v = v]
    /\ ap' = [ap EXCEPT ![a].idone = TRUE]
    /\ UNCHANGED <<fs, la, tk, pr, g>>

IEnd == ik' = Idle

ICheck ==
    LET v == ik.v
        refuse == \/ (Break # "backwards" /\ ~(v > Newest /\ v > ap[ik.a].ver))
                  \/ Standing(fs.mk[v]) = "Bad"
                  \/ fs.app[v] # "none"
    IN /\ ik.k = "in" /\ ik.pc = "check"
       /\ IF refuse THEN IEnd ELSE ik' = [ik EXCEPT !.pc = "unit"]
       /\ UNCHANGED <<fs, ap, la, tk, pr, g>>

IUnit ==
    LET v == ik.v
    IN /\ ik.k = "in" /\ ik.pc = "unit"
       /\ IF fs.unit[v] \in {"full", "raw"}
             THEN /\ ik' = [ik EXCEPT !.pc = IF Break = "nomark" THEN "move" ELSE "mark"] /\ UNCHANGED fs
             ELSE /\ fs' = [fs EXCEPT !.unit[v] = "none", !.frm[v] = FALSE, !.rdy[v] = FALSE, !.fld[v] = FALSE] /\ IEnd
       /\ UNCHANGED <<ap, la, tk, pr, g>>

IMark ==
    /\ ik.k = "in" /\ ik.pc = "mark"
    /\ fs' = [fs EXCEPT !.mk[ik.v] = @ \cup {"pending"}]
    /\ ik' = [ik EXCEPT !.pc = "move"]
    /\ UNCHANGED <<ap, la, tk, pr, g>>

IMove ==
    LET v == ik.v
    IN /\ ik.k = "in" /\ ik.pc = "move"
       /\ IF fs.app[v] = "none" /\ fs.unit[v] # "none"
             THEN /\ fs' = [fs EXCEPT !.app[v] = fs.unit[v], !.unit[v] = "none", !.usr[v] = FALSE,
                                      !.pend = Append(@, [kind |-> "inst", v |-> v, id |-> 0, app |-> fs.app[v], usr |-> FALSE, unit |-> fs.unit[v], ret |-> NoRet])]
                  /\ g' = [g EXCEPT !.back = @ \/ v <= Newest \/ v <= ap[ik.a].ver]
                  /\ ik' = [ik EXCEPT !.pc = "sync"]
             ELSE /\ fs' = [fs EXCEPT !.mk[v] = @ \ {"pending"}]
                  /\ IEnd /\ UNCHANGED g
       /\ UNCHANGED <<ap, la, tk, pr>>

ISync ==
    /\ ik.k = "in" /\ ik.pc = "sync"
    /\ fs' = [fs EXCEPT !.pend = <<>>]
    /\ ik' = [ik EXCEPT !.pc = "forget"]
    /\ UNCHANGED <<ap, la, tk, pr, g>>

IForget ==
    /\ ik.k = "in" /\ ik.pc = "forget"
    /\ fs' = [fs EXCEPT !.unit[ik.v] = "none", !.frm[ik.v] = FALSE, !.rdy[ik.v] = FALSE, !.fld[ik.v] = FALSE]
    /\ ik' = [ik EXCEPT !.pc = "relaunch"]
    /\ UNCHANGED <<ap, la, tk, pr, g>>

IRelaunch ==
    /\ ik.k = "in" /\ ik.pc = "relaunch"
    /\ IEnd
    /\ \/ /\ UNCHANGED <<la, g>>
       \/ /\ g.nla < MaxLaunch
          /\ \E w \in BOOLEAN : la' = [la EXCEPT ![g.nla + 1] = [NoLa EXCEPT !.pc = "snap", !.watch = w]]
          /\ g' = [g EXCEPT !.nla = @ + 1]
    /\ UNCHANGED <<fs, ap, tk, pr>>

\* ---------------------------------------------------------------- the cleanup (side.rs tidy, resume, drop_stale, retire, settle)

TidyStart(a) ==
    /\ tk.k = "none" /\ (ik.k = "none" \/ Break = "nolock")
    /\ ap[a].st = "run" /\ ~ap[a].tdone
    /\ tk' = [Idle EXCEPT !.k = "td", !.a = a, !.pc = "r_pick", !.todo = {i \in Ids : fs.ret[i].home}]
    /\ ap' = [ap EXCEPT ![a].tdone = TRUE]
    /\ UNCHANGED <<fs, la, ik, pr, g>>

TEnd == tk' = Idle

TResumePick ==
    /\ tk.k = "td" /\ tk.pc = "r_pick"
    /\ \/ /\ tk.todo = {}
          /\ tk' = [tk EXCEPT !.pc = "stale_dl"]
       \/ /\ \E i \in tk.todo :
             IF fs.ret[i].from = "ok"
                THEN tk' = [tk EXCEPT !.pc = "r_claim", !.id = i]
                ELSE tk' = [tk EXCEPT !.todo = @ \ {i}]
    /\ UNCHANGED <<fs, ap, la, ik, pr, g>>

TResumeClaim ==
    LET i == tk.id
        v == fs.ret[i].ver
    IN /\ tk.k = "td" /\ tk.pc = "r_claim"
       /\ IF Holders(v) = {} /\ ~fs.ex[v]
             THEN /\ fs' = [fs EXCEPT !.ex[v] = TRUE]
                  /\ tk' = [tk EXCEPT !.claimed = v, !.ctx = "resume", !.v = v, !.pc = IF fs.ret[i].unit # "none" THEN "s_check" ELSE "r_rmhome"]
             ELSE /\ tk' = [tk EXCEPT !.todo = @ \ {i}, !.pc = "r_pick"]
                  /\ UNCHANGED fs
       /\ UNCHANGED <<ap, la, ik, pr, g>>

TResumeRemoveHome ==
    /\ tk.k = "td" /\ tk.pc = "r_rmhome"
    /\ fs' = [fs EXCEPT !.ret[tk.id] = NoRet]
    /\ tk' = [tk EXCEPT !.pc = "release"]
    /\ UNCHANGED <<ap, la, ik, pr, g>>

SettleCheck ==
    LET i == tk.id
    IN /\ tk.k = "td" /\ tk.pc = "s_check"
       /\ tk' = [tk EXCEPT !.pc = IF fs.ret[i].usr /\ Break # "nocheck" THEN "s_put" ELSE "s_rm_a"]
       /\ UNCHANGED <<fs, ap, la, ik, pr, g>>

\* side.rs condemn: the unit folder is renamed to deleting and removed entry by entry while the record stays; Break "recordfirst" is the code before
\* (swap::remove(home) deleted the record first, then the unit folder)
SettleRemoveA ==
    LET i == tk.id
    IN /\ tk.k = "td" /\ tk.pc = "s_rm_a"
       /\ fs' = [fs EXCEPT !.ret[i].from = IF Break = "recordfirst" THEN "none" ELSE @, !.ret[i].unit = "part"]
       /\ g' = [g EXCEPT !.lost = @ \/ fs.ret[i].usr]
       /\ tk' = [tk EXCEPT !.pc = "s_rm_b"]
       /\ UNCHANGED <<ap, la, ik, pr>>

SettleRemoveB ==
    /\ tk.k = "td" /\ tk.pc = "s_rm_b"
    /\ fs' = [fs EXCEPT !.ret[tk.id] = NoRet]
    /\ tk' = [tk EXCEPT !.pc = "release"]
    /\ UNCHANGED <<ap, la, ik, pr, g>>

SettlePut ==
    LET i == tk.id
        v == fs.ret[i].ver
    IN /\ tk.k = "td" /\ tk.pc = "s_put"
       /\ IF fs.app[v] = "none"
             THEN /\ fs' = [fs EXCEPT !.app[v] = fs.ret[i].unit, !.usr[v] = fs.ret[i].usr, !.ret[i].unit = "none",
                                      !.pend = Append(@, [kind |-> "put", v |-> v, id |-> i, app |-> fs.app[v], usr |-> fs.usr[v], unit |-> "none", ret |-> fs.ret[i]])]
                  /\ tk' = [tk EXCEPT !.pc = "s_putfin"]
             ELSE /\ tk' = [tk EXCEPT !.pc = "release"]
                  /\ UNCHANGED fs
       /\ UNCHANGED <<ap, la, ik, pr, g>>

SettlePutFinish ==
    /\ tk.k = "td" /\ tk.pc = "s_putfin"
    /\ fs' = [fs EXCEPT !.ret[tk.id] = NoRet]
    /\ tk' = [tk EXCEPT !.pc = "release"]
    /\ UNCHANGED <<ap, la, ik, pr, g>>

Release ==
    /\ tk.k = "td" /\ tk.pc = "release"
    /\ fs' = Unclaim(fs, tk.claimed)
    /\ tk' = [tk EXCEPT !.claimed = 0, !.pc = IF tk.ctx = "resume" THEN "r_pick" ELSE "t_next", !.todo = IF tk.ctx = "resume" THEN @ \ {tk.id} ELSE @]
    /\ UNCHANGED <<ap, la, ik, pr, g>>

StaleDownloads ==
    LET run == ap[tk.a].ver
        installed == IF Newest > run THEN Newest ELSE run
        stale == {v \in Vs : v <= installed \/ v \in fs.refd}
    IN /\ tk.k = "td" /\ tk.pc = "stale_dl"
       /\ fs' = [fs EXCEPT !.unit = [v \in Vs |-> IF v \in stale THEN "none" ELSE @[v]],
                           !.frm = [v \in Vs |-> IF v \in stale THEN FALSE ELSE @[v]],
                           !.rdy = [v \in Vs |-> IF v \in stale THEN FALSE ELSE @[v]],
                           !.fld = [v \in Vs |-> IF v \in stale THEN FALSE ELSE @[v]]]
       /\ tk' = [tk EXCEPT !.pc = "stale_marks"]
       /\ UNCHANGED <<ap, la, ik, pr, g>>

StaleMarks ==
    /\ tk.k = "td" /\ tk.pc = "stale_marks"
    /\ fs' = [fs EXCEPT !.mk = [v \in Vs |-> IF fs.app[v] = "none" THEN @[v] \ {"pending", "ok", "window", "forwarded"} ELSE @[v]]]
    /\ tk' = [tk EXCEPT !.pc = "t_snap"]
    /\ UNCHANGED <<ap, la, ik, pr, g>>

\* tidy: the candidates are read once; each decision uses the standing read then
TSnap ==
    LET run == ap[tk.a].ver
        snap == Snapshot
        older == {c \in 1..Len(snap) : Good(snap[c].s) /\ snap[c].v < run}
        previous == IF older = {} THEN 0 ELSE snap[CHOOSE c \in older : \A d \in older : c <= d].v
        starting(v) == \/ \E a \in Apps : Alive(a) /\ ap[a].ver = v /\ ~ap[a].joined
                       \/ \E l \in Ls : la[l].pc \in {"pick", "clear", "spawn"} /\ \E c \in la[l].i..Len(la[l].snap) : la[l].snap[c].v = v
        kept(c) == \/ c.v = run
                   \/ (Grace /\ c.s = "Bad" /\ starting(c.v))
                   \/ c.s \in {"Pending", "Unreadable"}
                   \/ (Good(c.s) /\ (c.v > run \/ (c.v = previous /\ Break # "noprevious")))
        drop == SelectSeq(snap, LAMBDA c : ~kept(c))
    IN /\ tk.k = "td" /\ tk.pc = "t_snap"
       /\ tk' = [tk EXCEPT !.vs = [j \in 1..Len(drop) |-> drop[j].v], !.pc = "t_next"]
       /\ UNCHANGED <<fs, ap, la, ik, pr, g>>

TNext ==
    /\ tk.k = "td" /\ tk.pc = "t_next"
    /\ IF tk.vs = <<>>
          THEN TEnd
          ELSE tk' = [tk EXCEPT !.v = Head(tk.vs), !.vs = Tail(tk.vs), !.pc = "R_claim"]
    /\ UNCHANGED <<fs, ap, la, ik, pr, g>>

RetireClaim ==
    LET v == tk.v
    IN /\ tk.k = "td" /\ tk.pc = "R_claim"
       /\ IF Break = "noclaim"
             THEN /\ tk' = [tk EXCEPT !.pc = "R_mkdir", !.claimed = 0] /\ UNCHANGED fs
             ELSE IF Holders(v) = {} /\ ~fs.ex[v]
                    THEN /\ fs' = [fs EXCEPT !.ex[v] = TRUE] /\ tk' = [tk EXCEPT !.pc = "R_mkdir", !.claimed = v]
                    ELSE /\ tk' = [tk EXCEPT !.pc = "t_next"] /\ UNCHANGED fs
       /\ UNCHANGED <<ap, la, ik, pr, g>>

RetireMkdir ==
    /\ tk.k = "td" /\ tk.pc = "R_mkdir"
    /\ Fresh(fs)
    /\ LET i == FreeId(fs) IN
         /\ fs' = [fs EXCEPT !.ret[i] = [NoRet EXCEPT !.home = TRUE, !.ver = tk.v]]
         /\ tk' = [tk EXCEPT !.id = i, !.pc = "R_from"]
    /\ UNCHANGED <<ap, la, ik, pr, g>>

RetireFrom ==
    /\ tk.k = "td" /\ tk.pc = "R_from"
    /\ fs' = [fs EXCEPT !.ret[tk.id].from = "ok"]
    /\ tk' = [tk EXCEPT !.pc = "R_move"]
    /\ UNCHANGED <<ap, la, ik, pr, g>>

RetireMove ==
    LET v == tk.v
        i == tk.id
    IN /\ tk.k = "td" /\ tk.pc = "R_move"
       /\ IF fs.app[v] # "none"
             THEN /\ fs' = [fs EXCEPT !.ret[i].unit = fs.app[v], !.ret[i].usr = fs.usr[v], !.app[v] = "none", !.usr[v] = FALSE,
                                      !.pend = Append(@, [kind |-> "ret", v |-> v, id |-> i, app |-> fs.app[v], usr |-> fs.usr[v], unit |-> "none", ret |-> fs.ret[i]])]
                  /\ tk' = [tk EXCEPT !.pc = "R_sync"]
             ELSE /\ fs' = Unclaim([fs EXCEPT !.ret[i] = NoRet], tk.claimed)
                  /\ tk' = [tk EXCEPT !.pc = "t_next", !.claimed = 0]
       /\ UNCHANGED <<ap, la, ik, pr, g>>

RetireSync ==
    /\ tk.k = "td" /\ tk.pc = "R_sync"
    /\ fs' = [fs EXCEPT !.pend = <<>>]
    /\ tk' = [tk EXCEPT !.pc = "s_check", !.ctx = "retire"]
    /\ UNCHANGED <<ap, la, ik, pr, g>>

\* ---------------------------------------------------------------- crashes

CrashApp(a) ==
    /\ g.ncr < MaxCrash
    /\ Alive(a)
    /\ ap' = [ap EXCEPT ![a].st = "crash"]
    /\ ik' = IF ik.a = a /\ ik.k # "none" THEN Idle ELSE ik
    /\ tk' = IF tk.a = a /\ tk.k # "none" THEN Idle ELSE tk
    /\ fs' = IF tk.a = a /\ tk.claimed # 0 THEN [fs EXCEPT !.ex[tk.claimed] = FALSE] ELSE fs
    /\ pr' = IF pr.a = a THEN PrIdle ELSE pr
    /\ g' = [g EXCEPT !.ncr = @ + 1]
    /\ UNCHANGED la

CrashLauncher(l) ==
    /\ g.ncr < MaxCrash
    /\ la[l].pc \notin {"off", "done", "failed", "gone"}
    /\ la' = [la EXCEPT ![l].pc = "gone"]
    /\ g' = [g EXCEPT !.ncr = @ + 1]
    /\ UNCHANGED <<fs, ap, ik, tk, pr>>

PowerLoss ==
    /\ g.ncr < MaxCrash
    /\ \E k \in 0..Len(fs.pend), lossy \in BOOLEAN :
         LET r == Revert(fs, Len(fs.pend), k)
         IN fs' = [r EXCEPT !.pend = SubSeq(fs.pend, 1, k),
                            !.ex = [v \in Vs |-> FALSE],
                            !.incd = [v \in Vs |-> r.incd[v] \/ (lossy /\ ~PartSynced /\ r.inc[v] # "none")],
                            !.app = [v \in Vs |-> IF r.app[v] = "raw" THEN "part" ELSE r.app[v]],
                            !.unit = [v \in Vs |-> IF r.unit[v] = "raw" THEN "part" ELSE r.unit[v]],
                            !.ret = [i \in Ids |-> [r.ret[i] EXCEPT !.from = IF lossy /\ ~FromDurable /\ @ = "ok" THEN "empty" ELSE @,
                                                                     !.unit = IF @ = "raw" THEN "part" ELSE @]]]
    /\ ap' = [a \in Apps |-> IF Alive(a) THEN [ap[a] EXCEPT !.st = "crash"] ELSE ap[a]]
    /\ la' = [l \in Ls |-> IF la[l].pc \in {"off", "done", "failed", "gone"} THEN la[l] ELSE [la[l] EXCEPT !.pc = "gone"]]
    /\ ik' = Idle /\ tk' = Idle /\ pr' = PrIdle
    /\ g' = [g EXCEPT !.ncr = @ + 1]

\* ---------------------------------------------------------------- the spec

Next ==
    \/ UserLaunch \/ UserCli
    \/ \E v \in Vs : UserFile(v)
    \/ \E l \in Ls : LSnap(l) \/ LNone(l) \/ LPick(l) \/ LClear(l) \/ LSpawn(l) \/ LWait(l) \/ LChkOk(l) \/ LChkFwd(l) \/ LChkWin(l)
                     \/ LFailedStart(l) \/ LMarkBad(l) \/ LRefuse(l) \/ LRecheck(l) \/ LUndoBad(l) \/ LUndoRef(l) \/ CrashLauncher(l)
    \/ \E a \in Apps : AppForward(a) \/ AppWindow(a) \/ AppBrokenStop(a) \/ AppJoin(a) \/ AppJoinGivesUp(a) \/ AppOk(a) \/ AppForgiveBad(a) \/ AppForgiveRefd(a) \/ AppExit(a) \/ CrashApp(a)
    \/ \E a \in Apps, v \in Vs : PrepStart(a, v) \/ InstallStart(a, v)
    \/ PrepGone \/ PDownload \/ PVerify \/ PForgetFrom \/ PForgetUnit \/ PForgetUnit2 \/ PExtract \/ PSync \/ PRename \/ PWriteFrom \/ PReady
    \/ ICheck \/ IUnit \/ IMark \/ IMove \/ ISync \/ IForget \/ IRelaunch
    \/ \E a \in Apps : TidyStart(a)
    \/ TResumePick \/ TResumeClaim \/ TResumeRemoveHome \/ SettleCheck \/ SettleRemoveA \/ SettleRemoveB \/ SettlePut \/ SettlePutFinish
    \/ Release \/ StaleDownloads \/ StaleMarks \/ TSnap \/ TNext \/ RetireClaim \/ RetireMkdir \/ RetireFrom \/ RetireMove \/ RetireSync
    \/ PowerLoss

Spec == Init /\ [][Next]_<<fs, ap, la, ik, tk, pr, g>>

\* ---------------------------------------------------------------- rules

KnownGoodStartable == \E v \in Vs : fs.app[v] = "full" /\ Good(Standing(fs.mk[v]))

UserFileKept == ~g.lost

NoHalfVisible == \A v \in Vs : fs.app[v] \in {"none", "full"}

NeverBackwards == ~g.back

PendingBeforeVisible == \A v \in Vs : (v # First /\ fs.app[v] # "none") => fs.mk[v] \cap {"pending", "ok", "bad"} # {}

RunningFolderPresent == \A a \in Apps : (Alive(a) /\ ap[a].joined) => fs.app[ap[a].ver] # "none"

SpawnedFolderPresent == \A a \in Apps : Alive(a) => fs.app[ap[a].ver] # "none"

LauncherFailsOnlyWhenNothingStarts == \A l \in Ls : la[l].pc = "failed" => ~KnownGoodStartable

NoFalseRefusal == ~g.dmg

OpenedNotBad == \A v \in g.opened : Standing(fs.mk[v]) # "Bad"

BadIsReachable == ~(\E v \in Vs, i \in Ids : v \notin g.opened /\ "bad" \in fs.mk[v] /\ v \in fs.refd /\ fs.app[v] = "none" /\ fs.ret[i].home /\ fs.ret[i].ver = v)

NoOrphanContent == \A i \in Ids : (fs.ret[i].home /\ fs.ret[i].unit # "none" /\ fs.ret[i].from # "ok") => (tk.k = "td" /\ tk.id = i)

TypeOK ==
    /\ \A v \in Vs : fs.app[v] \in {"none", "full", "raw", "part"} /\ fs.unit[v] \in {"none", "full", "raw", "part"}
    /\ Len(fs.pend) <= 3
=============================================================================
