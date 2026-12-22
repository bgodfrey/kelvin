------------------------------ MODULE AfterEdit ------------------------------
(***************************************************************************)
(* The app side of the incremental check: when a check starts after an    *)
(* edit, what a drag or an explicit Run does to it, and what the Checks    *)
(* panel may call current.                                                 *)
(*   crates/app/src/shell/checks/after_edit.rs  (AfterEdit, poll_after_edit) *)
(*   crates/app/src/shell/checks/run.rs        (run_drc, finish_check,      *)
(*                                              checked_fills_merged)       *)
(*   crates/app/src/shell/zone_fill.rs         (keep_filled_zones)          *)
(*                                                                         *)
(* The engine is one function here: a check of the board at version v      *)
(* gives the findings of a full run at v. IncrementalDrc.tla proves that   *)
(* an update from a base equals a full run, for any base that is a state   *)
(* of a full run. This model shows that the app only hands the engine such *)
(* a base, and that it labels each result with the version it ran on.      *)
(* Versions: a number that grows with each edit (engine.stamp()).          *)
(***************************************************************************)
EXTENDS Naturals, FiniteSets

CONSTANTS MaxVer, Break   \* Break: "none", or one deliberate break: "label", "drop", "share", "merge", "lose", "flag"

None == 0
Versions == 1..MaxVer

VARIABLES
    ver,        \* the document version (engine.stamp())
    gesture,    \* a drag, a draft or a route is in progress (State::edit_in_progress)
    open,       \* the Checks panel is open (dock::checks_open)
    explicit,   \* the explicit Run: version it started on, or None (checks.running)
    job,        \* the after-edit check: [of, stopped] or None (AfterEdit.job)
    jobBase,    \* the base that the job took (Job holds it in Done.base)
    base,       \* [src, live] or None (AfterEdit.base): src is the version its findings ran on, live the version it compares edits with
    shown,      \* [content, label] or None (checks.drc and ran_for): content is the version the findings ran on, label the version the panel says
    mergeOf,    \* mergeOf[v] is the version whose fills v took in (checked_fills_merged), or None
    had,        \* a base exists that no explicit Run has thrown away
    updated,    \* the findings shown were updated after an edit, not found by a full Run (checks.updated_after_edit)
    written     \* what the last output (saved report, plot or fab job) was made from: [kind]

vars == <<ver, gesture, open, explicit, job, jobBase, base, shown, mergeOf, had, updated, written>>

NoJob == [of |-> None, stopped |-> FALSE]
NoBase == [src |-> None, live |-> None]
NoShown == [content |-> None, label |-> None, kind |-> "none"]
NoWritten == [kind |-> "none"]

Init == /\ ver = 1
        /\ gesture = FALSE
        /\ open = FALSE
        /\ explicit = None
        /\ job = NoJob
        /\ jobBase = NoBase
        /\ base = NoBase
        /\ shown = NoShown
        /\ mergeOf = [v \in Versions |-> None]
        /\ had = FALSE
        /\ updated = FALSE
        /\ written = NoWritten

\* after_edit_due (after_edit.rs): a design check ran before, nothing runs, nothing is being drawn, the panel is open, the board moved on.
Due == /\ ~gesture /\ open /\ shown.label # None /\ explicit = None /\ job.of = None /\ shown.label # ver

Edit == /\ ~gesture /\ ver < MaxVer /\ ver' = ver + 1 /\ UNCHANGED <<gesture, open, explicit, job, jobBase, base, shown, mergeOf, had, updated, written>>

GestureStart == /\ ~gesture /\ gesture' = TRUE
                /\ job' = IF job.of # None THEN [job EXCEPT !.stopped = TRUE] ELSE job
                /\ UNCHANGED <<ver, open, explicit, jobBase, base, shown, mergeOf, had, updated, written>>

GestureEnd == /\ gesture /\ ver < MaxVer /\ gesture' = FALSE /\ ver' = ver + 1
              /\ UNCHANGED <<open, explicit, job, jobBase, base, shown, mergeOf, had, updated, written>>

TogglePanel == /\ open' = ~open /\ UNCHANGED <<ver, gesture, explicit, job, jobBase, base, shown, mergeOf, had, updated, written>>

StartAfterEdit == /\ Due
                  /\ job' = [of |-> ver, stopped |-> FALSE]
                  /\ jobBase' = base
                  /\ base' = IF Break = "share" THEN base ELSE NoBase
                  /\ UNCHANGED <<ver, gesture, open, explicit, shown, mergeOf, had, updated, written>>

\* collect_after_edit: a stopped job gives its base back and shows nothing; a finished job shows its result unless an explicit Run runs.
FinishAfterEdit ==
    /\ job.of # None
    /\ job' = NoJob /\ jobBase' = NoBase
    /\ IF job.stopped
       THEN /\ base' = (IF Break = "drop" THEN NoBase ELSE jobBase)
            /\ shown' = (IF Break = "lose" THEN NoShown ELSE shown)
            /\ updated' = updated
       ELSE /\ base' = [src |-> job.of, live |-> job.of]
            /\ shown' = IF explicit = None THEN [content |-> job.of, label |-> IF Break = "label" THEN ver ELSE job.of, kind |-> "updated"] ELSE shown
            /\ updated' = IF explicit = None /\ Break # "flag" THEN TRUE ELSE updated
    /\ UNCHANGED <<ver, gesture, open, explicit, mergeOf, had, written>>

\* run_drc: forget() stops the job and drops the base, then the Run starts on the present version.
StartExplicit == /\ explicit = None /\ ~gesture
                 /\ explicit' = ver
                 /\ job' = NoJob /\ jobBase' = NoBase /\ base' = NoBase /\ had' = FALSE
                 /\ UNCHANGED <<ver, gesture, open, shown, mergeOf, updated, written>>

\* finish_check: the Run's findings are for the version it started on; the base is its checked board.
FinishExplicit == /\ explicit # None
                  /\ explicit' = None
                  /\ shown' = [content |-> explicit, label |-> explicit, kind |-> "full"]
                  /\ base' = [src |-> explicit, live |-> explicit]
                  /\ had' = TRUE
                  /\ updated' = FALSE
                  /\ UNCHANGED <<ver, gesture, open, job, jobBase, mergeOf, written>>

\* keep_filled_zones then checked_fills_merged: the fills of the Run go into the document (a new version, a merge) while the document is unchanged since the Run started;
\* the panel then says the findings are for the new version, and the base compares edits with the merged document.
MergeFills == /\ shown.label # None /\ (Break = "merge" \/ (shown.label = ver /\ shown.content = ver)) /\ ~gesture /\ explicit = None /\ job.of = None /\ ver < MaxVer
              /\ ver' = ver + 1
              /\ mergeOf' = [mergeOf EXCEPT ![ver + 1] = ver]
              /\ shown' = [shown EXCEPT !.label = ver + 1]
              /\ base' = IF base.src # None THEN [base EXCEPT !.live = ver + 1] ELSE base
              /\ UNCHANGED <<gesture, open, explicit, job, jobBase, had, updated, written>>

\* A saved report, a plot or a fab job (edit.rs save report, plot_board.rs, job_run.rs): a result updated after an edit is never used, a full Run is made first.
WriteOutput == /\ shown.label # None /\ explicit = None
               /\ written' = [kind |-> IF updated THEN "full" ELSE shown.kind]
               /\ UNCHANGED <<ver, gesture, open, job, jobBase, base, shown, mergeOf, had, updated, explicit>>

Next == Edit \/ GestureStart \/ GestureEnd \/ TogglePanel \/ StartAfterEdit \/ FinishAfterEdit \/ StartExplicit \/ FinishExplicit \/ MergeFills \/ WriteOutput

Spec == Init /\ [][Next]_vars

(***************************************************************************)
(* Rules                                                                   *)
(***************************************************************************)
Equivalent(a, b) == a = b \/ (b # None /\ mergeOf[b] = a)

\* The panel calls the findings current for a version only when they ran on that version, or on the version that the merge of fills came from.
LabelIsTrue == shown.label # None => Equivalent(shown.content, shown.label)

\* Nothing is shown as current for the present version unless it ran on it (or on its merge source).
CurrentIsNotStale == (shown.label # None /\ shown.label = ver) => Equivalent(shown.content, ver)

\* The base compares edits with a document that has its findings, or with the merge of that document.
BaseIsOfItsFindings == base.src # None => Equivalent(base.src, base.live)

\* A running job owns the base: the engine is never given one twice.
JobOwnsBase == job.of # None => base = NoBase

\* A base that no explicit Run threw away is never lost: the job holds it, or the panel does (a stopped job gives it back).
NoLostBase == had => (base # NoBase \/ job.of # None)

\* A stopped check changes nothing the panel shows: the findings of the last full or finished check stay.
CancelKeepsShown == [][(job.of # None /\ job.stopped /\ job'.of = None) => shown' = shown]_vars

\* Once the panel shows findings it never goes back to showing none.
ShownIsKept == [][shown.label # None => shown'.label # None]_vars

\* No output reads a result that was updated after an edit.
OutputIsFullRun == written.kind # "updated"

\* The flag tells the truth about what is shown.
FlagIsTrue == updated = (shown.kind = "updated")

\* The base never belongs to a version newer than the document.
BaseNotFromTheFuture == base.live # None => base.live <= ver

=============================================================================
