------------------------------ MODULE HistoryLock ------------------------------
\* The lock of the local history: crates/engine/src/vcs/local_history.rs HistoryLock (acquire, hold, break_stale_lock, Drop),
\* as merged in 6e8571f2da (a live holder keeps an exclusive flock on its open lock file).
\* Several processes (the app, a second app, a Kelvin command, a sync) run the steps of acquire one by one.
\* Unix: a file `.history/.repo.lock`. acquire reads its age; when it is over 300 s, break_stale_lock opens it, tries the
\*   flock, and removes the path unless a live holder has the flock; hold makes the file with create_new and tries
\*   its own flock (the result is ignored); Drop removes the path, whoever made the file now there.
\* Windows: the same file, held open with delete-on-close and without FILE_SHARE_DELETE: it cannot be removed
\*   while its holder lives, and it vanishes when the holder dies.
\* The file is told apart by its inode (ino): a process that opened the file keeps it when the path is removed.
\* Break = "verify" is the change that the orchestrator ordered on 2026-12-21 (three rules, each its own variant when one is left out):
\*   A (v-no-a): hold returns LOCKED when its own try_lock fails;
\*   B (v-no-b): after a successful try_lock, hold and the stale probe compare the inode of the open file with the inode at the path;
\*      when they differ, or the path is gone, they unlock and start again;
\*   C (v-no-c): the path is removed (stale break, Drop) only while the flock is held. It is already so in the merged code: the body of Drop
\*      runs before the handle closes. v-no-c gives up the flock first.
EXTENDS Integers, FiniteSets, TLC

CONSTANTS
    Procs,        \* {1, 2, 3}
    Unix,         \* TRUE: macOS or Linux; FALSE: Windows
    Stale,        \* ticks after which the lock file counts as older than 300 s
    MaxTime,      \* bound on time
    MaxIno,       \* bound on the number of lock files made
    Orphan,       \* TRUE: the run starts with the stale lock file of a holder that died (no time passes after it)
    Break         \* "none" (the code as merged), noflock (the code before 6e8571f2da), winshare, verify, v-no-a, v-no-b, v-no-c

VARIABLES file, flock, nextIno, pc, saw, probe, own, alive, now, bad

vars == << file, flock, nextIno, pc, saw, probe, own, alive, now, bad >>

\* file: the lock file at the path now: its inode, who made it, its mtime (the holder never touches it)
\* flock: for each inode, who holds its exclusive flock (0: nobody)
\* probe, own: the inode that a process has open in break_stale_lock, and in its HistoryLock (0: none)
\* bad: a ghost. TRUE once a process removed the path without holding the flock of the inode that was at the path.
Inside == {p \in Procs : pc[p] = "inside" /\ alive[p]}
HolderLives == file.exists /\ file.who \in Inside

NoFlock == Break = "noflock"
RuleA == Break \in {"verify", "v-no-b", "v-no-c"}
RuleB == Break \in {"verify", "v-no-a", "v-no-c"}
RuleC == Break # "v-no-c"

Gone == [exists |-> FALSE, ino |-> 0, who |-> 0, born |-> 0]

Init ==
    /\ file = IF Orphan THEN [exists |-> TRUE, ino |-> 1, who |-> 0, born |-> 0] ELSE Gone
    /\ flock = [i \in 1..MaxIno |-> 0]
    /\ nextIno = IF Orphan THEN 2 ELSE 1
    /\ pc = [p \in Procs |-> "idle"]
    /\ saw = [p \in Procs |-> "none"]
    /\ probe = [p \in Procs |-> 0]
    /\ own = [p \in Procs |-> 0]
    /\ alive = [p \in Procs |-> TRUE]
    /\ now = IF Orphan THEN Stale + 1 ELSE 0
    /\ bad = FALSE

Release(f, p) == [i \in DOMAIN f |-> IF f[i] = p THEN 0 ELSE f[i]]
HoldsCurrent(p) == file.exists /\ flock[file.ino] = p

\* acquire: the age of the file, read from its metadata.
ReadAge(p) ==
    /\ pc[p] = "idle" /\ alive[p]
    /\ saw' = [saw EXCEPT ![p] = IF ~file.exists THEN "none" ELSE IF now - file.born > Stale THEN "stale" ELSE "fresh"]
    /\ pc' = [pc EXCEPT ![p] = "aged"]
    /\ UNCHANGED << file, flock, nextIno, probe, own, alive, now, bad >>

\* Unix, break_stale_lock: File::open(path), the file that is there now (it fails when there is none).
BOpen(p) ==
    /\ Unix /\ pc[p] = "aged" /\ alive[p]
    /\ IF saw[p] = "stale" /\ file.exists
         THEN /\ probe' = [probe EXCEPT ![p] = file.ino] /\ pc' = [pc EXCEPT ![p] = "probed"]
         ELSE /\ probe' = probe /\ pc' = [pc EXCEPT ![p] = "hold"]
    /\ UNCHANGED << file, flock, nextIno, saw, own, alive, now, bad >>

\* probe.try_lock(): WouldBlock means a holder has it, and the breaker leaves the file; otherwise the probe holds the flock.
BLock(p) ==
    /\ Unix /\ pc[p] = "probed" /\ alive[p]
    /\ IF flock[probe[p]] # 0 /\ ~NoFlock
         THEN /\ probe' = [probe EXCEPT ![p] = 0] /\ pc' = [pc EXCEPT ![p] = "hold"] /\ flock' = flock
         ELSE /\ flock' = [flock EXCEPT ![probe[p]] = p] /\ pc' = [pc EXCEPT ![p] = IF RuleB THEN "pcheck" ELSE "locked"] /\ probe' = probe
    /\ UNCHANGED << file, nextIno, saw, own, alive, now, bad >>

\* Rule B in the probe: the inode of the open file must be the one at the path; else unlock and start again.
BCheck(p) ==
    /\ Unix /\ pc[p] = "pcheck" /\ alive[p]
    /\ IF file.exists /\ file.ino = probe[p]
         THEN /\ pc' = [pc EXCEPT ![p] = "locked"] /\ UNCHANGED << flock, probe >>
         ELSE /\ pc' = [pc EXCEPT ![p] = "idle"] /\ flock' = Release(flock, p) /\ probe' = [probe EXCEPT ![p] = 0]
    /\ UNCHANGED << file, nextIno, saw, own, alive, now, bad >>

\* remove_file(path): the file at the path now, whichever inode that is; then the probe closes and its flock goes.
BRemove(p) ==
    /\ Unix /\ pc[p] = "locked" /\ alive[p]
    /\ bad' = (bad \/ (file.exists /\ flock[file.ino] # p))
    /\ file' = Gone
    /\ flock' = Release(flock, p)
    /\ probe' = [probe EXCEPT ![p] = 0]
    /\ pc' = [pc EXCEPT ![p] = "hold"]
    /\ UNCHANGED << nextIno, saw, own, alive, now >>

\* Windows, break_stale_lock: remove_file on a file that its holder has open without delete sharing fails.
WRemove(p) ==
    /\ ~Unix /\ pc[p] = "aged" /\ alive[p]
    /\ pc' = [pc EXCEPT ![p] = "hold"]
    /\ IF saw[p] = "stale" /\ file.exists /\ ~(Break # "winshare" /\ HolderLives)
         THEN file' = Gone
         ELSE file' = file
    /\ UNCHANGED << flock, nextIno, saw, probe, own, alive, now, bad >>

\* hold: OpenOptions::create_new. It fails when the file exists.
Create(p) ==
    /\ pc[p] = "hold" /\ alive[p]
    /\ IF ~file.exists
         THEN /\ nextIno <= MaxIno
              /\ file' = [exists |-> TRUE, ino |-> nextIno, who |-> p, born |-> now]
              /\ own' = [own EXCEPT ![p] = nextIno]
              /\ nextIno' = nextIno + 1
              /\ pc' = [pc EXCEPT ![p] = IF Unix THEN "flocking" ELSE "inside"]
         ELSE /\ pc' = [pc EXCEPT ![p] = "idle"] /\ UNCHANGED << file, nextIno, own >>
    /\ UNCHANGED << flock, saw, probe, alive, now, bad >>

\* hold: `let _ = handle.try_lock()`. As merged, its failure is ignored. Rule A: it returns LOCKED and removes nothing.
HLock(p) ==
    /\ Unix /\ pc[p] = "flocking" /\ alive[p]
    /\ IF flock[own[p]] = 0 /\ ~NoFlock
         THEN /\ flock' = [flock EXCEPT ![own[p]] = p] /\ pc' = [pc EXCEPT ![p] = IF RuleB THEN "hcheck" ELSE "inside"] /\ own' = own
         ELSE IF RuleA /\ ~NoFlock
                THEN /\ pc' = [pc EXCEPT ![p] = "idle"] /\ own' = [own EXCEPT ![p] = 0] /\ flock' = flock
                ELSE /\ pc' = [pc EXCEPT ![p] = "inside"] /\ own' = own /\ flock' = flock
    /\ UNCHANGED << file, nextIno, saw, probe, alive, now, bad >>

\* Rule B in hold: the inode of the open file must be the one at the path; else unlock and start again.
HCheck(p) ==
    /\ Unix /\ pc[p] = "hcheck" /\ alive[p]
    /\ IF file.exists /\ file.ino = own[p]
         THEN /\ pc' = [pc EXCEPT ![p] = "inside"] /\ UNCHANGED << flock, own >>
         ELSE /\ pc' = [pc EXCEPT ![p] = "idle"] /\ flock' = Release(flock, p) /\ own' = [own EXCEPT ![p] = 0]
    /\ UNCHANGED << file, nextIno, saw, probe, alive, now, bad >>

\* Drop (Unix): remove_file(&self.path), whoever the file belongs to now, and only then does the handle close and its flock go
\* (the body of Drop runs before its fields are dropped). That is rule C. Windows: the handle closes, and its own file goes with it.
Leave(p) ==
    /\ pc[p] = "inside" /\ alive[p] /\ ~(Unix /\ ~RuleC)
    /\ pc' = [pc EXCEPT ![p] = "idle"]
    /\ bad' = (bad \/ (Unix /\ file.exists /\ flock[file.ino] # p))
    /\ IF file.exists /\ (Unix \/ file.ino = own[p])
         THEN file' = Gone
         ELSE file' = file
    /\ flock' = Release(flock, p)
    /\ own' = [own EXCEPT ![p] = 0]
    /\ UNCHANGED << nextIno, saw, probe, alive, now >>

\* Break = "v-no-c": the flock is given up before the path is removed.
LeaveUnlock(p) ==
    /\ Unix /\ ~RuleC /\ pc[p] = "inside" /\ alive[p]
    /\ flock' = Release(flock, p)
    /\ pc' = [pc EXCEPT ![p] = "leaving"]
    /\ UNCHANGED << file, nextIno, saw, probe, own, alive, now, bad >>

LeaveRemove(p) ==
    /\ Unix /\ pc[p] = "leaving" /\ alive[p]
    /\ pc' = [pc EXCEPT ![p] = "idle"]
    /\ bad' = (bad \/ (file.exists /\ flock[file.ino] # p))
    /\ file' = Gone
    /\ own' = [own EXCEPT ![p] = 0]
    /\ UNCHANGED << flock, nextIno, saw, probe, alive, now >>

\* The process dies. Unix: the file stays and its flocks are released. Windows: the handle closes and the file goes.
Crash(p) ==
    /\ alive[p]
    /\ alive' = [alive EXCEPT ![p] = FALSE]
    /\ pc' = [pc EXCEPT ![p] = "dead"]
    /\ flock' = Release(flock, p)
    /\ IF ~Unix /\ file.exists /\ file.who = p
         THEN file' = Gone
         ELSE file' = file
    /\ UNCHANGED << nextIno, saw, probe, own, now, bad >>

Tick == /\ now < MaxTime /\ now' = now + 1 /\ UNCHANGED << file, flock, nextIno, pc, saw, probe, own, alive, bad >>

Next == \/ \E p \in Procs : ReadAge(p) \/ BOpen(p) \/ BLock(p) \/ BCheck(p) \/ BRemove(p) \/ WRemove(p) \/ Create(p) \/ HLock(p) \/ HCheck(p)
                          \/ Leave(p) \/ LeaveUnlock(p) \/ LeaveRemove(p) \/ Crash(p)
        \/ Tick

Spec == Init /\ [][Next]_vars

\* The lock excludes a second process: two live processes are never both inside.
Exclusion == Cardinality(Inside) <= 1

\* Whoever is inside has the lock file: a holder never works without its lock (its file was not removed by another).
HolderHasFile == \A p \in Inside : file.exists /\ file.ino = own[p]

\* The path is removed only by the holder of the flock of the inode that is at the path.
RemovesOnlyOwn == ~bad
=============================================================================
