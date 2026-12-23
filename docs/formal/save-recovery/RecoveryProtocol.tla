---------------------------- MODULE RecoveryProtocol ----------------------------
\* Crash-safe save, autosave and the recovery offer of Kelvin, history-backed mode (the default).
\* One Kelvin session at a time, an outside program that writes project files, a crash at every step.
\* Code: crates/app/src/autosave.rs, crates/app/src/shell/saving.rs, crates/engine/src/vcs/{recovery_offer,
\* local_history,autosave_write,history_savers}.rs. Each action below names the function it transcribes.
EXTENDS Integers, Sequences, FiniteSets, TLC

CONSTANTS
    Files,        \* {"b", "s"}: the board and the schematic, the two documents of a project
    MaxTok,       \* bound on edits plus outside writes (each makes a new content)
    MaxCrash,     \* bound on crashes
    MaxCommits,   \* bound on the length of the history
    QuietRestore, \* TRUE: no outside write lands from the disk check of a restore to its last copy (the one window the history lock cannot close)
    Unix,         \* TRUE: .repo.lock stays after a crash (macOS, Linux); FALSE: Windows (handle, deleted on close)
    StaleAfter,   \* ticks until a lock file counts as older than 300 s
    Break,        \* "none" or the name of one deliberate break of the code
    Fixes         \* the changes of the code that are on (the shipped code has all five): "detachedbackup", "atomicdraft", "keepbase", "atomicrestore", "keptcontent"

NIL == -9
Kinds == {"pcb", "sch", "project"}
Order == IF Files = {"b"} THEN <<"b">> ELSE <<"b", "s">>
KindOf(f) == IF f = "b" THEN "pcb" ELSE "sch"
Empty == [f \in Files |-> NIL]
NoDraft == [f \in Files |-> [c |-> NIL, dv |-> 0, saved |-> FALSE]]

VARIABLE st

\* ----- the durable state, read from the record `st` ------------------------------------------------------------
Disk == st.disk
Commits == st.commits
Tip == Len(st.commits)
MarkSet == {st.tags[k] : k \in Kinds} \ {0}
MarkAnc ==
    LET c == {m \in MarkSet : m <= Tip} IN IF c = {} THEN 0 ELSE CHOOSE m \in c : \A n \in c : n <= m
CurTree == IF Tip = 0 THEN Empty ELSE Commits[Tip]

\* ----- recovery_offer.rs: written_by_an_unfinished_save, checked_recovery_offer -----------------------------------
JItems == st.journal.items
JPrefix ==
    CHOOSE n \in 0..Len(JItems) :
        /\ \A j \in 1..n : Disk[JItems[j][1]] = JItems[j][2]
        /\ (n = Len(JItems) \/ Disk[JItems[n + 1][1]] # JItems[n + 1][2])
JOwn == IF st.journal.head = 0 \/ Break = "nojournal" THEN {} ELSE {JItems[j][1] : j \in 1..JPrefix}
JNN == IF st.journal.head = 0 \/ Tip = 0 THEN {} ELSE {f \in JOwn : CurTree[f] = Commits[st.journal.head][f]}
Replaced == {f \in Files : CurTree[f] # NIL /\ CurTree[f] # Disk[f]}
UnderOk == Tip > 0 /\ st.under.head = Tip
WrittenOver(f) == \/ Break = "blindsuppress"
                  \/ (f \notin JOwn /\ UnderOk /\ st.under.disk[f] # NIL /\ st.under.disk[f] # Disk[f])
UnsavedSet == IF MarkAnc = 0 THEN {} ELSE {f \in Replaced : Commits[MarkAnc][f] # CurTree[f] /\ f \notin JNN}
OfferExists ==
    /\ Tip >= 1
    /\ MarkAnc > 0
    /\ MarkAnc # Tip
    /\ UnsavedSet # {}
    /\ ~(\A f \in UnsavedSet : WrittenOver(f))
LeftAlone == JNN
ChangedSince == IF MarkAnc = 0 THEN {} ELSE {f \in Replaced : f \notin LeftAlone /\ f \notin JOwn /\ Disk[f] # Commits[MarkAnc][f]}
Expected == [f \in Files |-> IF CurTree[f] # NIL THEN Disk[f] ELSE NIL]
OfferFiles == {f \in Files : CurTree[f] # NIL /\ f \notin LeftAlone /\ CurTree[f] # Disk[f]}
DialogOf == [head |-> Tip, leftAlone |-> LeftAlone, changed |-> ChangedSince, expected |-> Expected]
SameOffer(d) == OfferExists /\ d = DialogOf

\* ----- what the checks say about the offer ------------------------------------------------------------------------
\* A draft is newer than the file when it holds a content that is not on disk and nothing wrote the file after
\* the draft was taken (a write after it is an outside program or a later save: the disk is newer).
Unrecovered(f) == st.draft[f].c # NIL /\ st.draft[f].c # Disk[f] /\ ~st.draft[f].saved
DraftNewer(f) == Unrecovered(f) /\ st.dver[f] = st.draft[f].dv

AcqOk == st.lock = "free" \/ (st.lock = "orphan" /\ st.lockAge >= StaleAfter)
Take == [st EXCEPT !.lock = "held", !.lockAge = 0]
SnapFiles == {f \in Files : st.snap[f] # NIL}
PlanSeq == SelectSeq(Order, LAMBDA f : st.plan[f] # NIL)
PlanSet == {f \in Files : st.plan[f] # NIL}
Overlay(tree, over) == [f \in Files |-> IF over[f] # NIL THEN over[f] ELSE tree[f]]
Append1(cs, t) == IF Len(cs) >= 1 /\ cs[Len(cs)] = t THEN cs ELSE Append(cs, t)
LastSaves == {Commits[st.tags[k]] : k \in {"pcb", "sch"} \cap {k \in Kinds : st.tags[k] > 0}}
UnderDraft == "atomicdraft" \in Fixes /\ \E f \in Files : st.postSnap[f] # NIL
TagKinds == SelectSeq(<<"pcb", "sch">>, LAMBDA k : \E f \in st.written : KindOf(f) = k)

Init ==
    st = [ disk |-> [f \in Files |-> 0], dver |-> [f \in Files |-> 0], lastW |-> [f \in Files |-> "init"],
           backups |-> {}, commits |-> << >>, tags |-> [k \in Kinds |-> 0],
           under |-> [head |-> 0, disk |-> Empty], journal |-> [head |-> 0, items |-> << >>],
           lock |-> "free", lockAge |-> 0,
           ses |-> "down", pc |-> "closed", mem |-> [f \in Files |-> 0], modified |-> {}, known |-> [f \in Files |-> 0],
           hasBase |-> FALSE, base |-> Empty, lastAuto |-> Empty, ret |-> "idle",
           snap |-> Empty, sdver |-> [f \in Files |-> 0], sSeen |-> Empty, sMoved |-> {}, moved |-> {},
           noteHead |-> 0, noteDisk |-> Empty, edited |-> {}, jon |-> FALSE,
           plan |-> Empty, wi |-> 1, written |-> {}, collected |-> Empty, ti |-> 1, savedCommit |-> 0,
           postSnap |-> Empty, postDver |-> [f \in Files |-> 0], postSeen |-> Empty, postMoved |-> {}, closing |-> FALSE,
           dlg |-> [head |-> 0, leftAlone |-> {}, changed |-> {}, expected |-> Empty], keptDraft |-> NoDraft,
           ri |-> 1,
           tok |-> 0, crashes |-> 0, draft |-> NoDraft, falseSaved |-> FALSE, falseMark |-> FALSE, clobbered |-> FALSE, buried |-> FALSE, shadowed |-> FALSE, newerReplaced |-> FALSE, unmarked |-> FALSE, cleanStart |-> FALSE, bk |-> Empty, hasBk |-> FALSE ]

\* ----- the outside world ----------------------------------------------------------------------------------------
\* Another program (git pull, a sync client, an editor) writes a project file.
ExternalWrite(f) ==
    /\ st.tok < MaxTok /\ ~(QuietRestore /\ st.pc \in {"r_check", "r_copy", "r_write", "r_commit"})
    /\ st' = [st EXCEPT !.tok = @ + 1, !.disk[f] = -(st.tok + 1), !.dver[f] = @ + 1, !.lastW[f] = "ext"]

TickLock ==
    /\ st.lock = "orphan" /\ st.lockAge < StaleAfter
    /\ st' = [st EXCEPT !.lockAge = @ + 1]

\* The process dies: memory is gone, files and the history stay. A lock file stays on Unix.
Crash ==
    /\ st.ses # "down" /\ st.crashes < MaxCrash
    /\ st' = [st EXCEPT !.crashes = @ + 1, !.ses = "down", !.pc = "closed", !.modified = {}, !.closing = FALSE,
                        !.lock = IF st.lock = "held" THEN (IF Unix THEN "orphan" ELSE "free") ELSE st.lock,
                        !.lockAge = 0, !.hasBase = FALSE]

Launch == /\ st.ses = "down" /\ st' = [st EXCEPT !.ses = "opening", !.pc = "o_check"]

\* ----- opening a project: check_autosave, look_for_a_crash, after_crash -----------------------------------------
OpenCheck ==
    /\ st.pc = "o_check"
    /\ IF OfferExists
         THEN st' = [st EXCEPT !.pc = "dlg", !.dlg = DialogOf]
         ELSE st' = [st EXCEPT !.pc = "o_open"]

Cancel == /\ st.pc = "dlg" /\ st' = [st EXCEPT !.ses = "down", !.pc = "closed"]

AnswerRestore == /\ st.pc = "dlg" /\ st' = [st EXCEPT !.pc = "r_lock", !.cleanStart = ~st.buried]

AnswerDecline == /\ st.pc = "dlg" /\ st' = [st EXCEPT !.pc = "d_lock", !.keptDraft = st.draft, !.draft = NoDraft]

\* The project opens on the files as they are: the engine reads them, as_opened() keeps the baseline.
OpenDone ==
    /\ st.pc = "o_open"
    /\ st' = [st EXCEPT !.ses = "up", !.pc = "idle", !.mem = Disk, !.known = Disk, !.modified = {},
                        !.hasBase = TRUE, !.base = Disk, !.lastAuto = Empty, !.closing = FALSE]

\* ----- restore_offer -> lock_offer -> restore_locked -> overlay_snapshot ------------------------------------------
RLock ==
    /\ st.pc = "r_lock"
    /\ IF AcqOk THEN st' = [Take EXCEPT !.pc = "r_recheck"]
       ELSE st' = [st EXCEPT !.ses = "down", !.pc = "closed"]

RRecheck ==
    /\ st.pc = "r_recheck"
    /\ IF Break = "norecheck" \/ SameOffer(st.dlg)
         THEN st' = [st EXCEPT !.pc = "r_backup"]
         ELSE st' = [st EXCEPT !.ses = "down", !.pc = "closed", !.lock = "free"]

\* commit_snapshot_locked(collect_project_files, "Pre-restore backup"): the files that differ from the index are committed.
RBackup ==
    /\ st.pc = "r_backup"
    /\ LET wanted == {f \in Files : Disk[f] # CurTree[f]}
           tree == [f \in Files |-> IF f \in wanted THEN Disk[f] ELSE CurTree[f]]
       IN IF "detachedbackup" \in Fixes
            THEN st' = [st EXCEPT !.bk = tree, !.hasBk = wanted # {}, !.pc = "r_check"]
            ELSE st' = [st EXCEPT !.commits = IF wanted = {} THEN @ ELSE Append1(@, tree), !.pc = "r_check",
                                  !.buried = @ \/ wanted # {}]

\* overlay_snapshot: extract the draft, then disk_matches(expected); a refusal drops the lock.
RCheck ==
    /\ st.pc = "r_check"
    /\ IF Break = "norecheck" \/ \A f \in Files : st.dlg.expected[f] = NIL \/ st.dlg.expected[f] = Disk[f]
         THEN st' = [st EXCEPT !.pc = "r_copy", !.ri = 1]
         ELSE st' = [st EXCEPT !.ses = "down", !.pc = "closed", !.lock = "free"]

DraftFiles == SelectSeq(Order, LAMBDA f : Commits[st.dlg.head][f] # NIL /\ f \notin st.dlg.leftAlone)

RCopyBackup ==
    /\ st.pc = "r_copy" /\ st.ri <= Len(DraftFiles)
    /\ LET f == DraftFiles[st.ri]
       IN st' = [st EXCEPT !.backups = IF Break = "nobackup" THEN @ ELSE @ \cup {<<f, Disk[f]>>}, !.pc = "r_write"]

RCopyWrite ==
    /\ st.pc = "r_write"
    /\ LET f == DraftFiles[st.ri]
           c == Commits[st.dlg.head][f]
       IN st' = [st EXCEPT !.disk[f] = c, !.dver[f] = @ + 1, !.lastW[f] = "restore", !.ri = @ + 1, !.pc = "r_copy",
                           !.clobbered = @ \/ (Disk[f] # st.dlg.expected[f] /\ Disk[f] # c),
                           !.newerReplaced = @ \/ (st.cleanStart /\ Disk[f] # c /\ f \notin st.dlg.changed /\ st.draft[f].c # NIL
                                                     /\ (st.draft[f].saved \/ st.dver[f] > st.draft[f].dv))]

RCopyDone == /\ st.pc = "r_copy" /\ st.ri > Len(DraftFiles) /\ st' = [st EXCEPT !.pc = IF "detachedbackup" \in Fixes THEN "r_attach" ELSE "r_commit"]

\* The fix: the backup commit joins the history only after every file is installed. With "atomicrestore" attach_backup
\* builds the "Restored from" commit on the backup first and moves HEAD once, to it.
RAttach ==
    /\ st.pc = "r_attach"
    /\ LET made == IF st.hasBk THEN Append1(st.commits, st.bk) ELSE st.commits
           under == IF Len(made) = 0 THEN Empty ELSE made[Len(made)]
           restored == [f \in Files |-> IF Disk[f] # under[f] THEN Disk[f] ELSE under[f]]
       IN IF "atomicrestore" \in Fixes /\ st.hasBk
            THEN st' = [st EXCEPT !.commits = Append1(made, restored), !.pc = "r_tag"]
            ELSE st' = [st EXCEPT !.commits = made, !.pc = "r_commit"]

RCommit ==
    /\ st.pc = "r_commit"
    /\ LET wanted == {f \in Files : Disk[f] # CurTree[f]}
           tree == [f \in Files |-> IF f \in wanted THEN Disk[f] ELSE CurTree[f]]
       IN st' = [st EXCEPT !.commits = IF wanted = {} THEN @ ELSE Append1(@, tree), !.pc = "r_tag"]

RTag ==
    /\ st.pc = "r_tag"
    /\ st' = [st EXCEPT !.tags["project"] = Tip, !.pc = "r_unlock", !.draft = NoDraft, !.buried = FALSE, !.shadowed = FALSE, !.unmarked = FALSE]

RUnlock == /\ st.pc = "r_unlock" /\ st' = [st EXCEPT !.lock = "free", !.pc = "o_open"]

\* ----- decline_offer: mark_as_saved_locked(Vec::new(), &[], "Declined restore") ---------------------------------
DLock ==
    /\ st.pc = "d_lock"
    /\ IF AcqOk THEN st' = [Take EXCEPT !.pc = "d_recheck"]
       ELSE st' = [st EXCEPT !.ses = "down", !.pc = "closed", !.draft = st.keptDraft]

DRecheck ==
    /\ st.pc = "d_recheck"
    /\ IF Break = "norecheck" \/ SameOffer(st.dlg)
         THEN st' = [st EXCEPT !.pc = "d_commit"]
         ELSE st' = [st EXCEPT !.ses = "down", !.pc = "closed", !.lock = "free", !.draft = st.keptDraft]

DCommit ==
    /\ st.pc = "d_commit"
    /\ LET wanted == {f \in Files : Disk[f] # CurTree[f]}
           tree == [f \in Files |-> IF f \in wanted THEN Disk[f] ELSE CurTree[f]]
       IN st' = [st EXCEPT !.commits = IF wanted = {} THEN @ ELSE Append1(@, tree), !.pc = "d_tag"]

DTag ==
    /\ st.pc = "d_tag"
    /\ st' = [st EXCEPT !.tags["project"] = Tip, !.pc = "d_unlock", !.buried = FALSE, !.shadowed = FALSE, !.unmarked = FALSE]

DUnlock == /\ st.pc = "d_unlock" /\ st' = [st EXCEPT !.lock = "free", !.pc = "o_open"]

\* ----- the session at work ----------------------------------------------------------------------------------------
Edit(f) ==
    /\ st.pc = "idle" /\ st.tok < MaxTok
    /\ st' = [st EXCEPT !.tok = @ + 1, !.mem[f] = st.tok + 1, !.modified = @ \cup {f}]

\* The person lets the engine accept what is on disk (reload keeps nothing, keep mine overwrites at the next save).
AcceptDisk(f) == /\ st.pc = "idle" /\ st.known[f] # Disk[f] /\ st' = [st EXCEPT !.known[f] = Disk[f]]

Reload(f) ==
    /\ st.pc = "idle" /\ st.known[f] # Disk[f]
    /\ st' = [st EXCEPT !.known[f] = Disk[f], !.mem[f] = Disk[f], !.modified = @ \ {f}]

\* ----- autosave_tick -> autosave_write -----------------------------------------------------------------------------
BeginAutosave(snapshot, dv, seen, movedNow, ret) ==
    [st EXCEPT !.snap = snapshot, !.sdver = dv, !.sSeen = seen, !.sMoved = movedNow, !.ret = ret,
               !.pc = IF st.hasBase THEN "ab_lock" ELSE "a_lock",
               !.edited = {f \in Files : snapshot[f] # NIL}]

StartAutosave ==
    /\ st.pc = "idle" /\ st.modified # {}
    /\ \E f \in st.modified : st.lastAuto[f] # st.mem[f]
    /\ LET snapshot == [f \in Files |-> IF f \in st.modified THEN st.mem[f] ELSE NIL]
       IN st' = [BeginAutosave(snapshot, st.dver, Disk, {f \in Files : st.known[f] # Disk[f]}, "a_end")
                   EXCEPT !.lastAuto = snapshot]

\* mark_as_saved(as_opened, edited, "Saved files"): the first autosave marks the files as opened as saved.
ABLock ==
    /\ st.pc = "ab_lock"
    /\ IF AcqOk THEN st' = [Take EXCEPT !.pc = "ab_commit"]
       ELSE IF "keepbase" \in Fixes
              THEN st' = [st EXCEPT !.lastAuto = Empty, !.pc = "a_end_note"]
              ELSE st' = [st EXCEPT !.hasBase = FALSE, !.pc = "a_lock"]

ABCommit ==
    /\ st.pc = "ab_commit"
    /\ LET kept == {f \in Files : ~(f \notin st.edited /\ \E t \in LastSaves : t[f] = Disk[f])}
           wanted == {f \in Files : Disk[f] # CurTree[f]}
           tree == [f \in Files |-> IF f \in kept THEN st.base[f] ELSE IF f \in wanted THEN Disk[f] ELSE CurTree[f]]
       IN st' = [st EXCEPT !.commits = Append1(@, tree), !.pc = "ab_tag"]

ABTag ==
    /\ st.pc = "ab_tag"
    /\ st' = [st EXCEPT !.tags["project"] = IF Tip \in MarkSet THEN @ ELSE Tip, !.pc = "ab_unlock"]

ABUnlock == /\ st.pc = "ab_unlock" /\ st' = [st EXCEPT !.lock = "free", !.hasBase = FALSE, !.pc = "a_lock"]

\* run_registered_savers_and_commit("Autosave", "") -> commit_in_background: the lock, git add, write-tree, commit.
ALock ==
    /\ st.pc = "a_lock"
    /\ IF AcqOk THEN st' = [Take EXCEPT !.pc = "a_commit"]
       ELSE st' = [st EXCEPT !.pc = "a_moved", !.lastAuto = Empty]

ACommit ==
    /\ st.pc = "a_commit"
    /\ LET tree == Overlay(CurTree, st.snap)
           fresh == IF Tip = 0 THEN \E f \in SnapFiles : st.snap[f] # Disk[f] ELSE tree # CurTree
       IN st' = [st EXCEPT !.commits = IF fresh THEN Append(@, tree) ELSE @, !.pc = "a_unlock",
                           !.unmarked = @ \/ MarkAnc = 0,
                           !.draft = [f \in Files |-> IF st.snap[f] # NIL /\ st.draft[f].c # st.snap[f] THEN [c |-> st.snap[f], dv |-> st.sdver[f], saved |-> FALSE] ELSE @[f]]]

AUnlock == /\ st.pc = "a_unlock" /\ st' = [st EXCEPT !.lock = "free", !.pc = "a_moved"]

\* autosave_write: moved = disk_changes() plus the files whose stamp changed while the draft was written.
AMoved ==
    /\ st.pc = "a_moved"
    /\ st' = [st EXCEPT !.moved = st.sMoved \cup {f \in SnapFiles : Disk[f] # st.sSeen[f]}, !.pc = "a_note_hash"]

\* note_the_files_under_the_autosave: head, then the files on disk now, then one atomic write of the record.
ANoteHash ==
    /\ st.pc = "a_note_hash"
    /\ IF Tip = 0 THEN st' = [st EXCEPT !.pc = "a_end_note"]
       ELSE st' = [st EXCEPT !.noteHead = Tip,
                             !.noteDisk = [f \in Files |-> IF CurTree[f] # NIL /\ f \notin st.moved THEN Disk[f] ELSE NIL],
                             !.pc = "a_note_write"]

ANoteWrite ==
    /\ st.pc = "a_note_write"
    /\ st' = [st EXCEPT !.under = [head |-> st.noteHead, disk |-> st.noteDisk], !.pc = "a_end_note"]

AEndNote == /\ st.pc = "a_end_note" /\ st' = [st EXCEPT !.pc = st.ret]

\* ----- a save: save_without_waiting -> the writer job (journal, note, write) -> autosave_saved --------------------
StartSave ==
    /\ st.pc = "idle" /\ st.modified # {}
    /\ \A f \in st.modified : Disk[f] = st.known[f]
    /\ st' = [st EXCEPT !.plan = [f \in Files |-> IF f \in st.modified THEN st.mem[f] ELSE NIL],
                        !.modified = {}, !.wi = 1, !.written = {}, !.lastAuto = Empty, !.pc = "w_jstart"]

\* start_save_journal: the record of the head, one atomic write; none when the history has no commit yet.
WJournalStart ==
    /\ st.pc = "w_jstart"
    /\ st' = [st EXCEPT !.journal = IF Tip = 0 THEN [head |-> 0, items |-> << >>] ELSE [head |-> Tip, items |-> << >>],
                        !.jon = Tip > 0, !.pc = "w_next"]

WNext ==
    /\ st.pc = "w_next"
    /\ IF st.wi > Len(PlanSeq)
         THEN st' = [st EXCEPT !.pc = "w_report"]
         ELSE st' = [st EXCEPT !.pc = IF Break = "noteafter" THEN "w_write" ELSE "w_note"]

\* SaveJournal::note: add(file, bytes) appends one line and rewrites the record (atomic_file::write).
WNote ==
    /\ st.pc = "w_note"
    /\ LET f == PlanSeq[st.wi]
       IN st' = [st EXCEPT !.journal.items = IF st.jon THEN Append(@, <<f, st.plan[f]>>) ELSE @,
                           !.wi = IF Break = "noteafter" THEN @ + 1 ELSE @,
                           !.pc = IF Break = "noteafter" THEN "w_next" ELSE "w_write"]

\* atomic_file::write_text of the file; then stamps.note.
WWrite ==
    /\ st.pc = "w_write"
    /\ LET f == PlanSeq[st.wi]
       IN st' = [st EXCEPT !.disk[f] = st.plan[f], !.dver[f] = @ + 1, !.lastW[f] = "save", !.known[f] = st.plan[f],
                           !.written = @ \cup {f}, !.draft[f].saved = TRUE,
                           !.journal.items = IF Break = "noteafter" /\ st.jon THEN Append(@, <<f, st.plan[f]>>) ELSE @,
                           !.wi = IF Break = "noteafter" THEN @ ELSE @ + 1, !.pc = "w_next"]

\* The write fails (disk full): writes_noting returns Err; the rest of the files stay unsaved.
WFail ==
    /\ st.pc \in {"w_write"}
    /\ st' = [st EXCEPT !.pc = "w_failed"]

WFailed ==
    /\ st.pc = "w_failed"
    /\ st' = [st EXCEPT !.modified = PlanSet \ st.written, !.plan = [f \in Files |-> IF f \in st.written THEN st.plan[f] ELSE NIL],
                        !.pc = IF st.written = {} THEN "idle" ELSE "h_start"]

\* saved(): the person is told "Saved". Every file of the plan must be on disk with the saved content.
WReport ==
    /\ st.pc = "w_report"
    /\ st' = [st EXCEPT !.pc = "h_start",
                        !.falseSaved = @ \/ \E f \in PlanSet : Disk[f] # st.plan[f] /\ st.lastW[f] # "ext"]

\* autosave_saved: the unsaved documents are snapshotted, the baseline is taken, the history job is queued.
HStart ==
    /\ st.pc = "h_start"
    /\ st' = [st EXCEPT !.postSnap = [f \in Files |-> IF f \in st.modified THEN st.mem[f] ELSE NIL],
                        !.postDver = st.dver, !.postSeen = Disk, !.postMoved = {f \in Files : st.known[f] # Disk[f]},
                        !.ret = "hc_collect", !.pc = IF st.hasBase THEN "hb_lock" ELSE "hc_collect", !.edited = {}]

\* commit_save: history.mark_as_saved(as_opened, &[], BASELINE) before the commit (hb_* mirrors ab_*).
HBLock ==
    /\ st.pc = "hb_lock"
    /\ IF AcqOk THEN st' = [Take EXCEPT !.pc = "hb_commit"]
       ELSE st' = [st EXCEPT !.hasBase = "keepbase" \in Fixes, !.pc = IF "keepbase" \in Fixes /\ UnderDraft THEN "hr_lock" ELSE "hc_collect"]

\* commit_save_under_draft applies a baseline that was kept before it commits the save.
HRLock ==
    /\ st.pc = "hr_lock"
    /\ IF AcqOk THEN st' = [Take EXCEPT !.pc = "hb_commit", !.edited = {f \in Files : st.postSnap[f] # NIL}]
       ELSE st' = [st EXCEPT !.pc = "hc_collect"]

HBCommit ==
    /\ st.pc = "hb_commit"
    /\ LET kept == {f \in Files : ~(f \notin st.edited /\ \E t \in LastSaves : t[f] = Disk[f])}
           wanted == {f \in Files : Disk[f] # CurTree[f]}
           tree == [f \in Files |-> IF f \in kept THEN st.base[f] ELSE IF f \in wanted THEN Disk[f] ELSE CurTree[f]]
       IN st' = [st EXCEPT !.commits = Append1(@, tree), !.pc = "hb_tag"]

HBTag ==
    /\ st.pc = "hb_tag"
    /\ st' = [st EXCEPT !.tags["project"] = IF Tip \in MarkSet THEN @ ELSE Tip, !.pc = "hb_unlock"]

HBUnlock == /\ st.pc = "hb_unlock" /\ st' = [st EXCEPT !.lock = "free", !.hasBase = FALSE, !.pc = "hc_collect"]

\* The saver of commit_save: a written document is read from disk, any other from the last saved commit. With
\* "keptcontent" a baseline whose mark was refused gives the content of a file that no save has written since.
HCCollect ==
    /\ st.pc = "hc_collect"
    /\ st' = [st EXCEPT !.collected = [f \in Files |-> IF f \in st.written THEN Disk[f]
                                                        ELSE IF "keptcontent" \in Fixes /\ st.hasBase /\ ~(\E t \in LastSaves : t[f] = Disk[f]) THEN st.base[f]
                                                        ELSE IF Break = "frommem" THEN st.mem[f]
                                                        ELSE IF MarkAnc = 0 THEN NIL ELSE Commits[MarkAnc][f]],
                        !.ti = 1, !.pc = "hc_lock"]

HCLock ==
    /\ st.pc = "hc_lock"
    /\ IF AcqOk THEN st' = [Take EXCEPT !.pc = "hc_commit"]
       ELSE st' = [st EXCEPT !.pc = "h_unsaved"]

\* The saver commit. With the fix (commit_under_draft) the save commit and the draft on top of it are built as
\* objects, HEAD moves once to the draft, and the save commit is tagged under the same lock.
HCCommit ==
    /\ st.pc = "hc_commit"
    /\ LET tree == Overlay(CurTree, st.collected)
           made == IF Tip >= 1 /\ tree = CurTree THEN st.commits ELSE Append(st.commits, tree)
           tip == IF UnderDraft /\ Break # "headtosave" THEN Append1(made, Overlay(tree, st.postSnap)) ELSE made
       IN st' = [st EXCEPT !.commits = tip,
                           !.draft = IF UnderDraft /\ Break # "headtosave" THEN [f \in Files |-> IF st.postSnap[f] # NIL THEN [c |-> st.postSnap[f], dv |-> st.postDver[f], saved |-> FALSE] ELSE @[f]] ELSE @,
                           !.savedCommit = Len(made),
                           !.shadowed = @ \/ (~UnderDraft /\ tree # CurTree /\ \E f \in Files \ st.written : Unrecovered(f) /\ st.draft[f].c = CurTree[f]),
                           !.pc = IF ~UnderDraft THEN "hc_unlock" ELSE IF TagKinds # << >> THEN "ht_tag" ELSE "ht_unlock"]

HCUnlock == /\ st.pc = "hc_unlock" /\ st' = [st EXCEPT !.lock = "free", !.pc = "ht_lock"]

\* history.tag_save(tag): its own lock, then update-ref of Last_Save_<kind> at HEAD.
HTLock ==
    /\ st.pc = "ht_lock"
    /\ IF st.ti > Len(TagKinds) THEN st' = [st EXCEPT !.pc = "h_drop"]
       ELSE IF AcqOk THEN st' = [Take EXCEPT !.pc = "ht_tag"]
       ELSE st' = [st EXCEPT !.ti = @ + 1]

HTTag ==
    /\ st.pc = "ht_tag"
    /\ LET k == TagKinds[st.ti]
           of == IF UnderDraft THEN st.savedCommit ELSE Tip
           at == IF Break = "tagold" THEN of - 1 ELSE of
       IN st' = [st EXCEPT !.tags[k] = at, !.ti = @ + 1, !.pc = IF UnderDraft /\ st.ti < Len(TagKinds) THEN "ht_tag" ELSE "ht_unlock",
                           !.falseMark = @ \/ (at >= 1 /\ \E f \in Files : Commits[at][f] # NIL /\ Commits[at][f] # Disk[f] /\ st.lastW[f] # "ext")]

\* With the fix the lock is dropped once; the record of the files under the draft follows, then the journal goes.
HTUnlock ==
    /\ st.pc = "ht_unlock"
    /\ IF UnderDraft
         THEN st' = [st EXCEPT !.lock = "free", !.pc = "a_moved", !.ret = "h_drop", !.snap = st.postSnap, !.sSeen = st.postSeen, !.sMoved = st.postMoved]
         ELSE st' = [st EXCEPT !.lock = "free", !.pc = "ht_lock"]

\* wait_for_pending_save, then drop_save_journal: the record of the save is no longer needed.
HDrop == /\ st.pc = "h_drop" /\ st' = [st EXCEPT !.journal = [head |-> 0, items |-> << >>], !.pc = IF UnderDraft THEN "idle" ELSE "h_unsaved"]

\* write(unsaved, ...): without the fix, or when the save commit failed, the documents still modified get a draft now.
HUnsaved ==
    /\ st.pc = "h_unsaved"
    /\ IF \E f \in Files : st.postSnap[f] # NIL
         THEN st' = [BeginAutosave(st.postSnap, st.postDver, st.postSeen, st.postMoved, "a_end") EXCEPT !.hasBase = FALSE,
                                    !.pc = "a_lock", !.edited = {f \in Files : st.postSnap[f] # NIL}]
         ELSE st' = [st EXCEPT !.pc = "idle"]

AEnd == /\ st.pc = "a_end" /\ st' = [st EXCEPT !.pc = IF st.closing THEN "exit" ELSE "idle"]

\* ----- close with the unsaved work kept: close_autosave(true) -> run_autosave -------------------------------------
StartClose ==
    /\ st.pc = "idle"
    /\ IF st.modified = {}
         THEN st' = [st EXCEPT !.pc = "exit"]
         ELSE LET snapshot == [f \in Files |-> IF f \in st.modified THEN st.mem[f] ELSE NIL]
              IN st' = [BeginAutosave(snapshot, st.dver, Disk, {f \in Files : st.known[f] # Disk[f]}, "a_end") EXCEPT !.closing = TRUE]

Exit == /\ st.pc = "exit" /\ st' = [st EXCEPT !.ses = "down", !.pc = "closed", !.modified = {}, !.closing = FALSE]

\* ----- the whole -----------------------------------------------------------------------------------------------------
Next ==
    \/ \E f \in Files : ExternalWrite(f)
    \/ TickLock \/ Crash \/ Launch
    \/ OpenCheck \/ Cancel \/ AnswerRestore \/ AnswerDecline \/ OpenDone
    \/ RLock \/ RRecheck \/ RBackup \/ RCheck \/ RCopyBackup \/ RCopyWrite \/ RCopyDone \/ RAttach \/ RCommit \/ RTag \/ RUnlock
    \/ DLock \/ DRecheck \/ DCommit \/ DTag \/ DUnlock
    \/ \E f \in Files : Edit(f) \/ AcceptDisk(f) \/ Reload(f)
    \/ StartAutosave \/ ABLock \/ ABCommit \/ ABTag \/ ABUnlock \/ ALock \/ ACommit \/ AUnlock \/ AMoved
    \/ ANoteHash \/ ANoteWrite \/ AEndNote \/ AEnd
    \/ StartSave \/ WJournalStart \/ WNext \/ WNote \/ WWrite \/ WFail \/ WFailed \/ WReport
    \/ HStart \/ HBLock \/ HRLock \/ HBCommit \/ HBTag \/ HBUnlock \/ HCCollect \/ HCLock \/ HCCommit \/ HCUnlock
    \/ HTLock \/ HTTag \/ HTUnlock \/ HDrop \/ HUnsaved
    \/ StartClose \/ Exit

Spec == Init /\ [][Next]_st

Bounded == Len(st.commits) <= MaxCommits

\* ----- the promises ---------------------------------------------------------------------------------------------------
\* P1. After a crash or a close, a draft that holds work newer than the file is offered.
NoLostWork == st.ses = "down" /\ (Break = "strict" \/ (~st.buried /\ ~st.shadowed /\ ~st.unmarked)) => \A f \in Files : DraftNewer(f) => (OfferExists /\ f \in OfferFiles)

\* P1b. A restore that does not finish leaves the draft where the next offer finds it.
RestoreKeepsOffer == st.ses = "down" => ~st.buried

\* P1c. A save of some documents leaves the draft of the others where the next offer finds it.
PartialSaveKeepsDrafts == st.ses = "down" => ~st.shadowed

\* P1d. A draft is offered even when the history never got a first mark.
DraftNeedsNoMark == st.ses = "down" => ~st.unmarked

\* P2b. A restore never replaces a file that was written after its draft, unless the dialog warned of it.
RestoreNeverReplacesNewer == ~st.newerReplaced

\* P6. A restore started right after a crash is not refused by the lock the crash left behind.
RestoreCanLock == st.pc = "r_lock" => AcqOk

\* P3. An offer is shown only when some draft holds work newer than its file.
OfferSound == st.ses = "down" => (OfferExists => \E f \in OfferFiles : Unrecovered(f))

\* P2. A restore replaces only the content that the offer was made for, and keeps what it replaces.
NoClobber == ~st.clobbered
KeepsWhatItReplaces == st.pc = "r_write" => <<DraftFiles[st.ri], Disk[DraftFiles[st.ri]]>> \in st.backups

\* P4. "Saved" is said only when the files hold what was saved, and a mark of the history only for what is on disk.
NoFalseSaved == ~st.falseSaved /\ ~st.falseMark

TypeOk == st.disk \in [Files -> Int]
=============================================================================
