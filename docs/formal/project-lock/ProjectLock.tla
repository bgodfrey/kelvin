---------------------------- MODULE ProjectLock ----------------------------
\* One project lock file (`~name.kicad_pcb.lck`) claimed by several Kelvin processes (the app, `kelvin mcp`, a CLI job).
\* Code: crates/engine/src/project/lockfile.rs (Lockfile::new, held_by_other_process, override_lock, unlock_file, Hold)
\*       crates/ax/src/claim.rs (take), crates/app/src/project_manager/mod.rs (claim)
\* Protocol = "current": the code at 992f6d5831. Protocol = "fixed": create the file and lock it in one handle, take a stale file over by
\* locking it exclusively, removing it and creating a new one (the fix on this branch).
\* One model step is one system call (or one probe of the file system) in the code: another process can run between any two steps.

EXTENDS Naturals, FiniteSets

CONSTANTS
    Procs,        \* the claiming processes, all of one user on one host
    MaxGen,       \* bound on the number of files (inodes) that ever exist at the lock path
    Initial,      \* "none": no lock file; "stale": a file left by a dead process; "live": a live holder (the first process) holds it
    Protocol,     \* "current" or "fixed"
    Mandatory,    \* TRUE on Windows: a write through another handle fails while any other process holds a lock on the file
    CanRelease,   \* a holder may release (remove the file, drop its lock)
    MaxCrashes,   \* at most this many processes die; a dead process keeps its file and loses its OS locks
    Break         \* "none" or a deliberate break of the fixed protocol (see expected-model.txt)

None == "none"
Inodes == 1..MaxGen

VARIABLES
    path,     \* the inode the lock path names now; 0 when there is no file
    gen,      \* inodes created so far
    wrote,    \* wrote[g]: the owner text is in inode g
    shared,   \* shared[g]: processes with a shared OS lock on inode g
    excl,     \* excl[g]: the process with the exclusive OS lock on inode g, or None
    pc,       \* each process's next step
    h,        \* the inode that a process opened to probe or to take over (0: none)
    nh,       \* the inode that a process created or opened to hold
    res,      \* the result a process will return from the claim ("none" until known)
    st        \* "idle", "valid" (the claim returned and the process works on the project), "releasing" (unlock_file runs), "refused", "released", "crashed"

vars == <<path, gen, wrote, shared, excl, pc, h, nh, res, st>>

Holder == CHOOSE p \in Procs : TRUE
Free(g) == shared[g] = {} /\ excl[g] = None
OthersHold(p, g) == (shared[g] \ {p}) # {} \/ (excl[g] # None /\ excl[g] # p)
AfterProbe == IF Protocol = "current" THEN "ovWrite" ELSE "rOpen"
\* A creator that fails goes on to ask whether a live process holds the lock and to reclaim it (claim::take, the app's claim); a process already in reclaim is refused.
FailRes(p) == IF res[p] = "reclaim" THEN "refused" ELSE res[p]
FailPc(p) == IF res[p] = "reclaim" THEN "fin" ELSE "probe1"
Crashed == {p \in Procs : st[p] = "crashed"}

Init ==
    /\ Initial \in {"none", "stale", "live"}
    /\ gen = IF Initial = "none" THEN 0 ELSE 1
    /\ path = gen
    /\ wrote = [g \in Inodes |-> g = 1 /\ Initial # "none"]
    /\ shared = [g \in Inodes |-> IF g = 1 /\ Initial = "live" THEN {Holder} ELSE {}]
    /\ excl = [g \in Inodes |-> None]
    /\ pc = [p \in Procs |-> IF Initial = "live" /\ p = Holder THEN "held" ELSE "start"]
    /\ h = [p \in Procs |-> 0]
    /\ nh = [p \in Procs |-> IF Initial = "live" /\ p = Holder THEN 1 ELSE 0]
    /\ res = [p \in Procs |-> "none"]
    /\ st = [p \in Procs |-> IF Initial = "live" /\ p = Holder THEN "valid" ELSE "idle"]

\* Make an inode at the lock path (create_new, or an open with create that finds no file).
Create(p, next) ==
    /\ path = 0
    /\ gen < MaxGen
    /\ gen' = gen + 1
    /\ path' = gen + 1
    /\ wrote' = [wrote EXCEPT ![gen + 1] = FALSE]
    /\ nh' = [nh EXCEPT ![p] = gen + 1]
    /\ pc' = [pc EXCEPT ![p] = next]

\* Lockfile::new: OpenOptions create_new.
Start(p) ==
    /\ pc[p] = "start"
    /\ \/ /\ Create(p, IF Protocol = "current" THEN "cWrite" ELSE "tWrite")
          /\ UNCHANGED <<shared, excl, h, res, st>>
       \/ /\ path # 0
          /\ pc' = [pc EXCEPT ![p] = "probe1"]
          /\ UNCHANGED <<path, gen, wrote, shared, excl, h, nh, res, st>>

\* held_by_other_process -> held_by_a_live_process: File::open, then try_lock (exclusive), then the handle is dropped.
Probe1(p) ==
    /\ pc[p] = "probe1"
    /\ IF path = 0
          THEN /\ pc' = [pc EXCEPT ![p] = AfterProbe]
               /\ UNCHANGED h
          ELSE /\ h' = [h EXCEPT ![p] = path]
               /\ pc' = [pc EXCEPT ![p] = "probe2"]
    /\ UNCHANGED <<path, gen, wrote, shared, excl, nh, res, st>>

Probe2(p) ==
    /\ pc[p] = "probe2"
    /\ IF Free(h[p])
          THEN /\ excl' = [excl EXCEPT ![h[p]] = p]
               /\ pc' = [pc EXCEPT ![p] = "probe3"]
               /\ st' = st
          ELSE /\ st' = [st EXCEPT ![p] = "refused"]
               /\ pc' = [pc EXCEPT ![p] = "done"]
               /\ excl' = excl
    /\ UNCHANGED <<path, gen, wrote, shared, h, nh, res>>

Probe3(p) ==
    /\ pc[p] = "probe3"
    /\ excl' = IF Break = "leakprobe" THEN excl ELSE [excl EXCEPT ![h[p]] = None]
    /\ pc' = [pc EXCEPT ![p] = AfterProbe]
    /\ UNCHANGED <<path, gen, wrote, shared, h, nh, res, st>>

\* ------------------------------------------------------------------ current code

\* Lockfile::new after create_new: write_all, drop the file, then Hold::new: File::open(path), try_lock_shared (an Err is ignored).
CWrite(p) ==
    /\ pc[p] = "cWrite"
    /\ wrote' = [wrote EXCEPT ![nh[p]] = TRUE]
    /\ pc' = [pc EXCEPT ![p] = "cOpen"]
    /\ UNCHANGED <<path, gen, shared, excl, h, nh, res, st>>

COpen(p) ==
    /\ pc[p] = "cOpen"
    /\ nh' = [nh EXCEPT ![p] = path]
    /\ pc' = [pc EXCEPT ![p] = "cShare"]
    /\ UNCHANGED <<path, gen, wrote, shared, excl, h, res, st>>

CShare(p) ==
    /\ pc[p] = "cShare"
    /\ shared' = IF nh[p] # 0 /\ excl[nh[p]] = None
                    THEN [shared EXCEPT ![nh[p]] = @ \cup {p}]
                    ELSE shared
    /\ st' = [st EXCEPT ![p] = "valid"]
    /\ pc' = [pc EXCEPT ![p] = "held"]
    /\ UNCHANGED <<path, gen, wrote, excl, h, nh, res>>

\* override_lock: std::fs::write (open with create and truncate, then write), then Hold::new.
\* Mandatory (Windows): the write fails while another process holds a lock; the code then asks held_by_a_live_process, which says yes,
\* and returns true; claim::take ignores the result either way, so the claim stands without a lock of its own.
OvWrite(p) ==
    /\ pc[p] = "ovWrite"
    /\ IF path = 0
          THEN /\ Create(p, "ovData")
               /\ h' = [h EXCEPT ![p] = gen + 1]
               /\ st' = st
          ELSE IF Mandatory /\ OthersHold(p, path)
               THEN /\ st' = [st EXCEPT ![p] = "valid"]
                    /\ pc' = [pc EXCEPT ![p] = "held"]
                    /\ UNCHANGED <<path, gen, wrote, h, nh>>
               ELSE /\ h' = [h EXCEPT ![p] = path]
                    /\ wrote' = [wrote EXCEPT ![path] = FALSE]
                    /\ pc' = [pc EXCEPT ![p] = "ovData"]
                    /\ UNCHANGED <<path, gen, nh, st>>
    /\ UNCHANGED <<shared, excl, res>>

OvData(p) ==
    /\ pc[p] = "ovData"
    /\ wrote' = [wrote EXCEPT ![h[p]] = TRUE]
    /\ pc' = [pc EXCEPT ![p] = "ovHold"]
    /\ UNCHANGED <<path, gen, shared, excl, h, nh, res, st>>

OvHold(p) ==
    /\ pc[p] = "ovHold"
    /\ nh' = [nh EXCEPT ![p] = path]
    /\ pc' = [pc EXCEPT ![p] = "ovShare"]
    /\ UNCHANGED <<path, gen, wrote, shared, excl, h, res, st>>

OvShare(p) ==
    /\ pc[p] = "ovShare"
    /\ shared' = IF nh[p] # 0 /\ excl[nh[p]] = None
                    THEN [shared EXCEPT ![nh[p]] = @ \cup {p}]
                    ELSE shared
    /\ st' = [st EXCEPT ![p] = "valid"]
    /\ pc' = [pc EXCEPT ![p] = "held"]
    /\ UNCHANGED <<path, gen, wrote, excl, h, nh, res>>

\* ------------------------------------------------------------------ fixed protocol

\* create_locked: write the owner through the handle that create_new returned, take the shared lock on that handle, then check that the path still names it.
\* Mandatory (Windows): a write fails while another process holds a lock on the file. The creator then removes the file at the path only when it holds the exclusive lock on it
\* and the path still names it (Break "removeany": the file the path names now; Break "removeunlocked": without the exclusive lock).
TWrite(p) ==
    /\ pc[p] = "tWrite"
    /\ IF Mandatory /\ OthersHold(p, nh[p])
          THEN /\ path' = IF Break = "removeany" \/ (path = nh[p] /\ (Free(nh[p]) \/ Break = "removeunlocked")) THEN 0 ELSE path
               /\ res' = [res EXCEPT ![p] = FailRes(p)]
               /\ pc' = [pc EXCEPT ![p] = FailPc(p)]
               /\ wrote' = wrote
          ELSE /\ wrote' = [wrote EXCEPT ![nh[p]] = TRUE]
               /\ pc' = [pc EXCEPT ![p] = "tShare"]
               /\ UNCHANGED <<path, res>>
    /\ UNCHANGED <<gen, shared, excl, h, nh, st>>

TShare(p) ==
    /\ pc[p] = "tShare"
    /\ IF excl[nh[p]] = None
          THEN /\ shared' = [shared EXCEPT ![nh[p]] = @ \cup {p}]
               /\ res' = res
               /\ pc' = [pc EXCEPT ![p] = "tVerify"]
          ELSE IF Break = "swallow"
               THEN /\ shared' = shared
                    /\ res' = res
                    /\ pc' = [pc EXCEPT ![p] = "tVerify"]
               ELSE /\ shared' = shared
                    /\ res' = [res EXCEPT ![p] = FailRes(p)]
                    /\ pc' = [pc EXCEPT ![p] = FailPc(p)]
    /\ UNCHANGED <<path, gen, wrote, excl, h, nh, st>>

TVerify(p) ==
    /\ pc[p] = "tVerify"
    /\ IF path = nh[p] \/ Break = "noverify"
          THEN /\ res' = [res EXCEPT ![p] = "valid"]
               /\ shared' = shared
          ELSE /\ res' = [res EXCEPT ![p] = FailRes(p)]
               /\ shared' = IF Break = "keepshared" THEN shared ELSE [shared EXCEPT ![nh[p]] = @ \ {p}]
    /\ pc' = [pc EXCEPT ![p] = IF path = nh[p] \/ Break = "noverify" THEN "fin" ELSE FailPc(p)]
    /\ UNCHANGED <<path, gen, wrote, excl, h, nh, st>>

\* reclaim: open the stale file, try the exclusive lock, check that the path still names it, remove it, create a new one the way new does.
ROpen(p) ==
    /\ pc[p] = "rOpen"
    /\ IF path = 0
          THEN /\ Create(p, "tWrite")
               /\ UNCHANGED h
          ELSE /\ h' = [h EXCEPT ![p] = path]
               /\ pc' = [pc EXCEPT ![p] = "rLock"]
               /\ UNCHANGED <<path, gen, wrote, nh>>
    /\ res' = [res EXCEPT ![p] = "reclaim"]
    /\ UNCHANGED <<shared, excl, st>>

RLock(p) ==
    /\ pc[p] = "rLock"
    /\ IF Break = "noexcl"
          THEN /\ pc' = [pc EXCEPT ![p] = "rVerify"]
               /\ UNCHANGED <<excl, res>>
          ELSE IF Free(h[p])
               THEN /\ excl' = [excl EXCEPT ![h[p]] = p]
                    /\ pc' = [pc EXCEPT ![p] = "rVerify"]
                    /\ UNCHANGED res
               ELSE /\ res' = [res EXCEPT ![p] = "refused"]
                    /\ pc' = [pc EXCEPT ![p] = "fin"]
                    /\ UNCHANGED excl
    /\ UNCHANGED <<path, gen, wrote, shared, h, nh, st>>

RVerify(p) ==
    /\ pc[p] = "rVerify"
    /\ IF path = h[p] \/ Break = "noverify"
          THEN pc' = [pc EXCEPT ![p] = "rRemove"]
          ELSE pc' = [pc EXCEPT ![p] = "fin"]
    /\ res' = IF path = h[p] \/ Break = "noverify" THEN res ELSE [res EXCEPT ![p] = "refused"]
    /\ UNCHANGED <<path, gen, wrote, shared, excl, h, nh, st>>

RRemove(p) ==
    /\ pc[p] = "rRemove"
    /\ path' = 0
    /\ pc' = [pc EXCEPT ![p] = "rCreate"]
    /\ UNCHANGED <<gen, wrote, shared, excl, h, nh, res, st>>

\* create_new again: it fails when another process made a file in the meantime.
RCreate(p) ==
    /\ pc[p] = "rCreate"
    /\ \/ /\ Create(p, "tWrite")
          /\ UNCHANGED <<shared, excl, h, res, st>>
       \/ /\ path # 0
          /\ res' = [res EXCEPT ![p] = "refused"]
          /\ pc' = [pc EXCEPT ![p] = "fin"]
          /\ UNCHANGED <<path, gen, wrote, shared, excl, h, nh, st>>

\* The stale handle is dropped when reclaim returns, and the claim's result becomes known to the caller.
Fin(p) ==
    /\ pc[p] = "fin"
    /\ excl' = IF h[p] # 0 /\ excl[h[p]] = p THEN [excl EXCEPT ![h[p]] = None] ELSE excl
    /\ st' = [st EXCEPT ![p] = res[p]]
    /\ pc' = [pc EXCEPT ![p] = IF res[p] = "valid" THEN "held" ELSE "done"]
    /\ UNCHANGED <<path, gen, wrote, shared, h, nh, res>>

\* ------------------------------------------------------------------ release and death

\* unlock_file: check_user_and_host reads the file at the path; the hold drops (an unlock, which ends the lock for a child that shares the handle).
RelDrop(p) ==
    /\ CanRelease
    /\ pc[p] = "held"
    /\ st[p] = "valid"
    /\ shared' = [g \in Inodes |-> shared[g] \ {p}]
    /\ st' = [st EXCEPT ![p] = "releasing"]
    /\ pc' = [pc EXCEPT ![p] = "relOpen"]
    /\ UNCHANGED <<path, gen, wrote, excl, h, nh, res>>

\* remove_unless_held: open the file at the path, try the exclusive lock, check that the path still names it, remove it, drop the handle.
RelOpen(p) ==
    /\ pc[p] = "relOpen"
    /\ h' = [h EXCEPT ![p] = path]
    /\ pc' = [pc EXCEPT ![p] = IF path = 0 THEN "relEnd" ELSE "relLock"]
    /\ UNCHANGED <<path, gen, wrote, shared, excl, nh, res, st>>

RelLock(p) ==
    /\ pc[p] = "relLock"
    /\ IF Break = "relblind"
          THEN /\ pc' = [pc EXCEPT ![p] = "relRemove"]
               /\ UNCHANGED excl
          ELSE IF Free(h[p])
               THEN /\ excl' = [excl EXCEPT ![h[p]] = p]
                    /\ pc' = [pc EXCEPT ![p] = "relRemove"]
               ELSE /\ pc' = [pc EXCEPT ![p] = "relEnd"]
                    /\ UNCHANGED excl
    /\ UNCHANGED <<path, gen, wrote, shared, h, nh, res, st>>

RelRemove(p) ==
    /\ pc[p] = "relRemove"
    /\ path' = IF path = h[p] THEN 0 ELSE path
    /\ pc' = [pc EXCEPT ![p] = "relEnd"]
    /\ UNCHANGED <<gen, wrote, shared, excl, h, nh, res, st>>

RelEnd(p) ==
    /\ pc[p] = "relEnd"
    /\ excl' = [g \in Inodes |-> IF excl[g] = p THEN None ELSE excl[g]]
    /\ st' = [st EXCEPT ![p] = "released"]
    /\ pc' = [pc EXCEPT ![p] = "done"]
    /\ UNCHANGED <<path, gen, wrote, shared, h, nh, res>>

Crash(p) ==
    /\ Cardinality(Crashed) < MaxCrashes
    /\ st[p] \in {"idle", "valid", "releasing"}
    /\ pc[p] # "done"
    /\ shared' = [g \in Inodes |-> shared[g] \ {p}]
    /\ excl' = [g \in Inodes |-> IF excl[g] = p THEN None ELSE excl[g]]
    /\ st' = [st EXCEPT ![p] = "crashed"]
    /\ pc' = [pc EXCEPT ![p] = "done"]
    /\ UNCHANGED <<path, gen, wrote, h, nh, res>>

Done ==
    /\ \A p \in Procs : pc[p] \in {"done", "held"} /\ (pc[p] = "held" => ~CanRelease)
    /\ UNCHANGED vars

Step(p) ==
    \/ Start(p) \/ Probe1(p) \/ Probe2(p) \/ Probe3(p)
    \/ CWrite(p) \/ COpen(p) \/ CShare(p)
    \/ OvWrite(p) \/ OvData(p) \/ OvHold(p) \/ OvShare(p)
    \/ TWrite(p) \/ TShare(p) \/ TVerify(p)
    \/ ROpen(p) \/ RLock(p) \/ RVerify(p) \/ RRemove(p) \/ RCreate(p) \/ Fin(p)
    \/ RelDrop(p) \/ RelOpen(p) \/ RelLock(p) \/ RelRemove(p) \/ RelEnd(p) \/ Crash(p)

Next == (\E p \in Procs : Step(p)) \/ Done

Spec == Init /\ [][Next]_vars

\* ------------------------------------------------------------------ properties

TypeOK ==
    /\ path \in 0..MaxGen
    /\ gen \in 0..MaxGen
    /\ \A p \in Procs : st[p] \in {"idle", "valid", "releasing", "refused", "released", "crashed"}

\* At most one live process believes it owns the project lock.
MutualExclusion ==
    \A p, q \in Procs : p # q => ~(st[p] = "valid" /\ st[q] = "valid")

\* A process that owns the lock holds an OS lock on the file it created or opened, so that a probe of another process sees it.
HoldsOsLock ==
    \A p \in Procs : st[p] = "valid" => nh[p] # 0 /\ p \in shared[nh[p]]

\* The lock file that the owner holds is the file at the lock path: a third process that creates the path finds it taken, and KiCad sees the owner.
HoldIsVisible ==
    \A p \in Procs : st[p] = "valid" => path = nh[p]

\* A refused claimant leaves no OS lock behind (claim::take drops its earlier locks and returns an error).
RefusedHoldsNothing ==
    \A p \in Procs : st[p] = "refused" => \A g \in Inodes : p \notin shared[g] /\ excl[g] # p

\* When every claim has ended, nobody died, and nobody released: if the lock was not live at the start, one claimant owns it.
SomeoneWins ==
    (Initial # "live" /\ \A p \in Procs : st[p] \in {"valid", "refused", "crashed"})
        => \E p \in Procs : st[p] \in {"valid", "crashed"}

=============================================================================
