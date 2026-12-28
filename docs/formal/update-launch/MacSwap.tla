------------------------------ MODULE MacSwap ------------------------------
\* macOS updater: a helper replaces Kelvin.app with one exchange and keeps the old app in previous/.
\* Code: crates/engine/src/update/bundle.rs (install, publish, run_helper, recover_in),
\*       swap.rs (run, retire, exchange_atomically, give_up), journal.rs (lock, write, read, clear, wait_alone).
\* One action is one step of the code; a crash, a quit or a power loss can fall between any two.
EXTENDS Naturals, Sequences, FiniteSets, TLC

CONSTANTS
    Old,          \* the installed version
    New,          \* the downloaded version, newer than Old
    Newer,        \* a version the user installs by hand, newer than New
    MaxCrash,     \* kills and power losses
    MaxApps,      \* running copies of Kelvin that may start
    MaxUser,      \* user files put into an app bundle
    Break         \* "none" is the code; any other name is one deliberate change, see matrix.txt

Apps == 1..MaxApps
Ents == 1..3

NoEnt == [ex |-> FALSE, ver |-> 0, sealed |-> TRUE]
NoApp == [st |-> "free", ver |-> 0, joined |-> FALSE, rec |-> "todo"]
Gone == [pc |-> "off", a |-> 0]

VARIABLES
    root,    \* [ver, sealed]: Kelvin.app, always a whole bundle; sealed is FALSE once a user file is inside
    stage,   \* [ex, ver, c, sealed]: .Kelvin.app-update-<id>; c is "none", "part" (being unpacked), "new" (whole) or "old" (the bundle that the exchange moved out)
    jr,      \* the journal: [ex, ver, old], written by temp file and rename
    jyoung,  \* the journal is younger than 300 s
    prev,    \* previous/: entries Kelvin-<v>.app
    dl,      \* the verified download of New exists
    wl,      \* work/lock: "none", "inst", "help" or "rec"
    bl,      \* the lock beside the bundle that a process holds exclusively: "none", "help" or "rec"
    ip, hp, rp,  \* the install in an app, the helper, the recovery at an app's start: each [pc, a]
    ap,      \* running copies
    g        \* counters and the ghosts back and lost

vars == <<root, stage, jr, jyoung, prev, dl, wl, bl, ip, hp, rp, ap, g>>

Init ==
    /\ root = [ver |-> Old, sealed |-> TRUE]
    /\ stage = [ex |-> FALSE, ver |-> 0, c |-> "none", sealed |-> TRUE]
    /\ jr = [ex |-> FALSE, ver |-> 0, old |-> 0]
    /\ jyoung = FALSE
    /\ prev = [i \in Ents |-> IF i = 1 THEN [ex |-> TRUE, ver |-> 0, sealed |-> TRUE] ELSE NoEnt]
    /\ dl = TRUE
    /\ wl = "none" /\ bl = "none"
    /\ ip = Gone /\ hp = Gone /\ rp = Gone
    /\ ap = [a \in Apps |-> NoApp]
    /\ g = [napp |-> 0, ncr |-> 0, nusr |-> 0, manual |-> FALSE, back |-> FALSE, lost |-> FALSE]

Alive(a) == ap[a].st \in {"window", "run"}
Joined == {a \in Apps : Alive(a) /\ ap[a].joined}
HelperLive == hp.pc # "off"
Active(p) == p.pc # "off"

\* ---------------------------------------------------------------- environment

StartApp ==
    /\ g.napp < MaxApps
    /\ ap' = [ap EXCEPT ![g.napp + 1] = [NoApp EXCEPT !.st = "window", !.ver = root.ver]]
    /\ g' = [g EXCEPT !.napp = @ + 1]
    /\ UNCHANGED <<root, stage, jr, jyoung, prev, dl, wl, bl, ip, hp, rp>>

\* the user installs a newer Kelvin.app by hand
ManualInstall ==
    /\ ~g.manual /\ root.ver < Newer
    /\ root' = [ver |-> Newer, sealed |-> TRUE]
    /\ g' = [g EXCEPT !.manual = TRUE]
    /\ UNCHANGED <<stage, jr, jyoung, prev, dl, wl, bl, ip, hp, rp, ap>>

\* bundle::begin_launch: recover first (or find the work lock busy), then hold the lock beside the bundle for 20 s
AppSkipsRecovery(a) ==
    /\ ap[a].st = "window" /\ ap[a].rec = "todo" /\ wl # "none"
    /\ ap' = [ap EXCEPT ![a].rec = "done"]
    /\ UNCHANGED <<root, stage, jr, jyoung, prev, dl, wl, bl, ip, hp, rp, g>>

AppJoin(a) ==
    /\ ap[a].st = "window" /\ ap[a].rec = "done" /\ bl = "none"
    /\ ap' = [ap EXCEPT ![a].st = "run", ![a].joined = TRUE]
    /\ UNCHANGED <<root, stage, jr, jyoung, prev, dl, wl, bl, ip, hp, rp, g>>

AppJoinGivesUp(a) ==
    /\ ap[a].st = "window" /\ ap[a].rec = "done" /\ bl # "none"
    /\ ap' = [ap EXCEPT ![a].st = "run"]
    /\ UNCHANGED <<root, stage, jr, jyoung, prev, dl, wl, bl, ip, hp, rp, g>>

Tick ==
    /\ jyoung
    /\ jyoung' = FALSE
    /\ UNCHANGED <<root, stage, jr, prev, dl, wl, bl, ip, hp, rp, ap, g>>

UserFile ==
    /\ g.nusr < MaxUser
    /\ \/ /\ root.sealed /\ root' = [root EXCEPT !.sealed = FALSE] /\ UNCHANGED <<prev, stage>>
       \/ /\ \E i \in Ents : prev[i].ex /\ prev[i].sealed /\ prev' = [prev EXCEPT ![i].sealed = FALSE] /\ UNCHANGED <<root, stage>>
    /\ g' = [g EXCEPT !.nusr = @ + 1]
    /\ UNCHANGED <<jr, jyoung, dl, wl, bl, ip, hp, rp, ap>>

\* ---------------------------------------------------------------- the install in an app (bundle.rs install, publish)

IStart(a) ==
    /\ ~Active(ip) /\ ap[a].st = "run" /\ ap[a].rec = "done" /\ dl /\ wl = "none"
    /\ ip' = [pc |-> "publish", a |-> a]
    /\ wl' = "inst"
    /\ UNCHANGED <<root, stage, jr, jyoung, prev, dl, bl, hp, rp, ap, g>>

IEnd == /\ ip' = Gone /\ wl' = "none"

\* publish: an earlier journal that is young, or whose stage exists, stops the install; otherwise it is cleared; New must be later than the installed version
IPublish ==
    /\ ip.pc = "publish"
    /\ \/ /\ jr.ex /\ (jyoung \/ stage.ex)
          /\ IEnd /\ UNCHANGED <<jr, jyoung>>
       \/ /\ ~(jr.ex /\ (jyoung \/ stage.ex))
          /\ root.ver >= New
          /\ IEnd /\ jr' = [jr EXCEPT !.ex = FALSE] /\ UNCHANGED jyoung
       \/ /\ ~(jr.ex /\ (jyoung \/ stage.ex)) /\ root.ver < New
          /\ jr' = [ex |-> TRUE, ver |-> New, old |-> root.ver] /\ jyoung' = TRUE
          /\ ip' = [ip EXCEPT !.pc = "helper"] /\ UNCHANGED wl
    /\ UNCHANGED <<root, stage, prev, dl, bl, hp, rp, ap, g>>

IHelper ==
    /\ ip.pc = "helper"
    /\ hp' = [pc |-> "lock", a |-> 0]
    /\ IEnd
    /\ UNCHANGED <<root, stage, jr, jyoung, prev, dl, bl, rp, ap, g>>

\* ---------------------------------------------------------------- the helper (bundle.rs run_helper, swap.rs run)

HLockTakes ==
    /\ hp.pc = "lock" /\ wl = "none"
    /\ wl' = "help" /\ hp' = [hp EXCEPT !.pc = "claim"]
    /\ UNCHANGED <<root, stage, jr, jyoung, prev, dl, bl, ip, rp, ap, g>>

HLockTimesOut ==
    /\ hp.pc = "lock" /\ wl # "none"
    /\ hp' = Gone
    /\ UNCHANGED <<root, stage, jr, jyoung, prev, dl, wl, bl, ip, rp, ap, g>>

HClaim ==
    /\ hp.pc = "claim"
    /\ IF jr.ex /\ jr.ver = New /\ jr.old = Old
          THEN hp' = [hp EXCEPT !.pc = "alone"] /\ UNCHANGED wl
          ELSE hp' = Gone /\ wl' = "none"
    /\ UNCHANGED <<root, stage, jr, jyoung, prev, dl, bl, ip, rp, ap, g>>

GiveUp ==
    /\ stage' = [stage EXCEPT !.ex = FALSE, !.c = "none"]
    /\ hp' = [hp EXCEPT !.pc = "cleared"]

HAloneOk ==
    /\ hp.pc = "alone" /\ Joined = {} /\ bl = "none"
    /\ bl' = "help" /\ hp' = [hp EXCEPT !.pc = "recheck1"]
    /\ UNCHANGED <<root, stage, jr, jyoung, prev, dl, wl, ip, rp, ap, g>>

HAloneTimesOut ==
    /\ hp.pc = "alone" /\ (Joined # {} \/ bl # "none")
    /\ GiveUp
    /\ UNCHANGED <<root, jr, jyoung, prev, dl, wl, bl, ip, rp, ap, g>>

HRecheck1 ==
    /\ hp.pc = "recheck1"
    /\ IF root.ver = Old /\ New > root.ver
          THEN hp' = [hp EXCEPT !.pc = "mkstage"] /\ UNCHANGED stage
          ELSE GiveUp
    /\ UNCHANGED <<root, jr, jyoung, prev, dl, wl, bl, ip, rp, ap, g>>

HMkStage ==
    /\ hp.pc = "mkstage"
    /\ stage' = [ex |-> TRUE, ver |-> New, c |-> "none", sealed |-> TRUE]
    /\ hp' = [hp EXCEPT !.pc = "fill"]
    /\ UNCHANGED <<root, jr, jyoung, prev, dl, wl, bl, ip, rp, ap, g>>

\* bundle.rs fill: the app that unpack_early left in the download folder is moved in, or the image is unpacked; both are one fill of the stage
HFill ==
    /\ hp.pc = "fill"
    /\ \/ /\ stage' = [stage EXCEPT !.c = "part"] /\ hp' = [hp EXCEPT !.pc = "filled"]
       \/ GiveUp
    /\ UNCHANGED <<root, jr, jyoung, prev, dl, wl, bl, ip, rp, ap, g>>

HFilled ==
    /\ hp.pc = "filled"
    /\ stage' = [stage EXCEPT !.c = "new"]
    /\ hp' = [hp EXCEPT !.pc = "smoke"]
    /\ UNCHANGED <<root, jr, jyoung, prev, dl, wl, bl, ip, rp, ap, g>>

HSmoke ==
    /\ hp.pc = "smoke"
    /\ \/ hp' = [hp EXCEPT !.pc = "recheck2"] /\ UNCHANGED stage
       \/ GiveUp
    /\ UNCHANGED <<root, jr, jyoung, prev, dl, wl, bl, ip, rp, ap, g>>

\* the second recheck, then exchange (renamex_np swap): Kelvin.app is New and the stage holds the old bundle
HExchange ==
    /\ hp.pc = "recheck2"
    /\ IF (root.ver = Old /\ New > root.ver) \/ Break = "norecheck"
          THEN /\ root' = [ver |-> stage.ver, sealed |-> TRUE]
               /\ stage' = [ex |-> TRUE, ver |-> root.ver, c |-> "old", sealed |-> root.sealed]
               /\ hp' = [hp EXCEPT !.pc = "retire1"]
               /\ g' = [g EXCEPT !.back = @ \/ stage.ver <= root.ver]
          ELSE /\ GiveUp /\ UNCHANGED <<root, g>>
    /\ UNCHANGED <<jr, jyoung, prev, dl, wl, bl, ip, rp, ap>>

\* swap.rs retire, first loop: each older entry of previous/ is deleted only when its seal holds (codesign --verify), else kept
RetireOlder ==
    /\ prev' = [i \in Ents |-> IF prev[i].ex /\ (prev[i].sealed \/ Break = "noseal") THEN NoEnt ELSE prev[i]]
    /\ g' = [g EXCEPT !.lost = @ \/ (\E i \in Ents : prev[i].ex /\ ~prev[i].sealed /\ Break = "noseal")]

\* swap.rs retire, then moved(): the old app is renamed into previous/ under a free name
RetireMoveIn ==
    /\ stage.c = "old" /\ \E i \in Ents : ~prev[i].ex
    /\ LET i == CHOOSE j \in Ents : ~prev[j].ex IN prev' = [prev EXCEPT ![i] = [ex |-> TRUE, ver |-> stage.ver, sealed |-> stage.sealed]]
    /\ stage' = [stage EXCEPT !.c = "none"]

HRetire1 ==
    /\ hp.pc = "retire1"
    /\ RetireOlder
    /\ hp' = [hp EXCEPT !.pc = "retire2"]
    /\ UNCHANGED <<root, stage, jr, jyoung, dl, wl, bl, ip, rp, ap>>

HRetire2 ==
    /\ hp.pc = "retire2"
    /\ RetireMoveIn
    /\ hp' = [hp EXCEPT !.pc = "rmstage"]
    /\ UNCHANGED <<root, jr, jyoung, dl, wl, bl, ip, rp, ap, g>>

HRemoveStage ==
    /\ hp.pc = "rmstage"
    /\ stage' = [stage EXCEPT !.ex = FALSE, !.c = "none"]
    /\ hp' = [hp EXCEPT !.pc = "cleared"]
    /\ UNCHANGED <<root, jr, jyoung, prev, dl, wl, bl, ip, rp, ap, g>>

HClearJournal ==
    /\ hp.pc = "cleared"
    /\ jr' = [jr EXCEPT !.ex = FALSE]
    /\ hp' = [hp EXCEPT !.pc = "release"]
    /\ UNCHANGED <<root, stage, jyoung, prev, dl, wl, bl, ip, rp, ap, g>>

HRelease ==
    /\ hp.pc = "release"
    /\ wl' = "none" /\ bl' = "none"
    /\ hp' = Gone
    /\ UNCHANGED <<root, stage, jr, jyoung, prev, dl, ip, rp, ap, g>>

\* ---------------------------------------------------------------- the recovery at an app's start (bundle.rs recover_in)

RStart(a) ==
    /\ ~Active(rp) /\ ap[a].st = "window" /\ ap[a].rec = "todo" /\ wl = "none"
    /\ rp' = [pc |-> "read", a |-> a]
    /\ wl' = "rec"
    /\ UNCHANGED <<root, stage, jr, jyoung, prev, dl, bl, ip, hp, ap, g>>

REnd == /\ rp' = Gone /\ wl' = "none" /\ ap' = [ap EXCEPT ![rp.a].rec = "done"]

RRead ==
    /\ rp.pc = "read"
    /\ IF jr.ex /\ ~jyoung THEN rp' = [rp EXCEPT !.pc = "alone"] /\ UNCHANGED <<wl, ap>> ELSE REnd
    /\ UNCHANGED <<root, stage, jr, jyoung, prev, dl, bl, ip, hp, g>>

\* wait_alone with a zero limit: the lock beside the bundle must be free of every running copy
RAlone ==
    /\ rp.pc = "alone"
    /\ IF Joined = {} /\ bl = "none" THEN rp' = [rp EXCEPT !.pc = "decide"] /\ UNCHANGED <<wl, ap>> ELSE REnd
    /\ UNCHANGED <<root, stage, jr, jyoung, prev, dl, bl, ip, hp, g>>

\* the installed version decides: the old one, or the new one with no bundle in the stage: remove the stage; the new one with the old bundle in the stage: retire it; anything else stays
RDecide ==
    /\ rp.pc = "decide"
    /\ IF root.ver = jr.old \/ (root.ver = jr.ver /\ stage.c = "none")
          THEN rp' = [rp EXCEPT !.pc = "rm"] /\ UNCHANGED <<wl, ap>>
          ELSE IF root.ver = jr.ver /\ stage.ver = jr.old /\ stage.c = "old"
          THEN rp' = [rp EXCEPT !.pc = "retire1"] /\ UNCHANGED <<wl, ap>>
          ELSE REnd
    /\ UNCHANGED <<root, stage, jr, jyoung, prev, dl, bl, ip, hp, g>>

RRetire1 ==
    /\ rp.pc = "retire1"
    /\ RetireOlder
    /\ rp' = [rp EXCEPT !.pc = "retire2"]
    /\ UNCHANGED <<root, stage, jr, jyoung, dl, wl, bl, ip, hp, ap>>

RRetire2 ==
    /\ rp.pc = "retire2"
    /\ RetireMoveIn
    /\ rp' = [rp EXCEPT !.pc = "rm"]
    /\ UNCHANGED <<root, jr, jyoung, dl, wl, bl, ip, hp, ap, g>>

RRemoveStage ==
    /\ rp.pc = "rm"
    /\ stage' = [stage EXCEPT !.ex = FALSE, !.c = "none"]
    /\ rp' = [rp EXCEPT !.pc = "clear"]
    /\ UNCHANGED <<root, jr, jyoung, prev, dl, wl, bl, ip, hp, ap, g>>

RClear ==
    /\ rp.pc = "clear"
    /\ jr' = [jr EXCEPT !.ex = FALSE]
    /\ REnd
    /\ UNCHANGED <<root, stage, jyoung, prev, dl, bl, ip, hp, g>>

\* ---------------------------------------------------------------- crashes

CrashHelper ==
    /\ g.ncr < MaxCrash /\ HelperLive
    /\ hp' = Gone
    /\ wl' = IF wl = "help" THEN "none" ELSE wl
    /\ bl' = IF bl = "help" THEN "none" ELSE bl
    /\ g' = [g EXCEPT !.ncr = @ + 1]
    /\ UNCHANGED <<root, stage, jr, jyoung, prev, dl, ip, rp, ap>>

Dies(a, how) ==
    /\ ap' = [ap EXCEPT ![a].st = how]
    /\ ip' = IF ip.a = a THEN Gone ELSE ip
    /\ rp' = IF rp.a = a THEN Gone ELSE rp
    /\ wl' = IF (ip.a = a /\ wl = "inst") \/ (rp.a = a /\ wl = "rec") THEN "none" ELSE wl
    /\ bl' = IF rp.a = a /\ bl = "rec" THEN "none" ELSE bl

AppQuits(a) ==
    /\ Alive(a)
    /\ Dies(a, "exit")
    /\ UNCHANGED <<root, stage, jr, jyoung, prev, dl, hp, g>>

CrashApp(a) ==
    /\ g.ncr < MaxCrash /\ Alive(a)
    /\ Dies(a, "crash")
    /\ g' = [g EXCEPT !.ncr = @ + 1]
    /\ UNCHANGED <<root, stage, jr, jyoung, prev, dl, hp>>

\* a power loss: every process dies; the exchange, the journal and the staged tree were synced before they counted
PowerLoss ==
    /\ g.ncr < MaxCrash
    /\ ap' = [a \in Apps |-> IF Alive(a) THEN [ap[a] EXCEPT !.st = "crash"] ELSE ap[a]]
    /\ ip' = Gone /\ hp' = Gone /\ rp' = Gone
    /\ wl' = "none" /\ bl' = "none"
    /\ g' = [g EXCEPT !.ncr = @ + 1]
    /\ UNCHANGED <<root, stage, jr, jyoung, prev, dl>>

Next ==
    \/ StartApp \/ Tick \/ UserFile \/ ManualInstall
    \/ \E a \in Apps : AppSkipsRecovery(a) \/ AppJoin(a) \/ AppJoinGivesUp(a) \/ AppQuits(a) \/ CrashApp(a) \/ IStart(a) \/ RStart(a)
    \/ IPublish \/ IHelper
    \/ HLockTakes \/ HLockTimesOut \/ HClaim \/ HAloneOk \/ HAloneTimesOut \/ HRecheck1 \/ HMkStage \/ HFill \/ HFilled \/ HSmoke \/ HExchange
    \/ HRetire1 \/ HRetire2 \/ HRemoveStage \/ HClearJournal \/ HRelease
    \/ RRead \/ RAlone \/ RDecide \/ RRetire1 \/ RRetire2 \/ RRemoveStage \/ RClear
    \/ CrashHelper \/ PowerLoss

Spec == Init /\ [][Next]_vars

\* ---------------------------------------------------------------- rules

\* Kelvin.app is one of the versions that were ever whole there
RootWhole == root.ver \in {Old, New, Newer}

\* the exchange never puts an older bundle over a newer one
NeverBackwards == ~g.back

\* a previous version whose seal is broken (a user file is in it) is never deleted
UserFileKept == ~g.lost

\* once the new app is in place, the old one is in the stage or in previous/ until a later update replaces it
OldKept == (root.ver = New /\ ~g.manual) => (stage.c = "old" \/ \E i \in Ents : prev[i].ex /\ prev[i].ver = Old)

\* a stage folder never outlives its journal
StageHasJournal == stage.ex => jr.ex

\* the install, the helper and the recovery never run past their lock together
OneAtATime == /\ ~(Active(rp) /\ hp.pc \notin {"off", "lock"})
              /\ ~(Active(ip) /\ hp.pc \notin {"off", "lock"})
              /\ ~(Active(ip) /\ Active(rp))
=============================================================================
