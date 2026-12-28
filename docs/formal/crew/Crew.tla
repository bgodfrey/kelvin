---- MODULE Crew ----
EXTENDS Naturals, Sequences, FiniteSets

CONSTANTS Bots, Lead, MaxLaunch, MaxLog, Slots, Deaths, Break

VARIABLES phase, parent, launch, live, tries, log, read, seen, on, stale, late, sure

vars == <<phase, parent, launch, live, tries, log, read, seen, on, stale, late, sure>>

None == "none"
Person == "person"
Ended == {"done", "stopped", "failed"}
Started(m) == phase[m] # "absent"
Kids(m) == {c \in Bots : parent[c] = m /\ Started(c)}
RECURSIVE Below(_)
Below(m) == {m} \cup UNION {Below(c) : c \in Kids(m)}

Line(key, from, to, ask, ans) == [key |-> key, from |-> from, to |-> to, ask |-> ask, ans |-> ans]
Answered(key) == \E i \in DOMAIN log : log[i].ans = key
Known(key) == \E i \in DOMAIN log : log[i].key = key
Unread(m, upto) == \E i \in DOMAIN log : i > upto /\ log[i].to = m
Open == {i \in DOMAIN log : log[i].ask /\ ~Answered(log[i].key)}
KeyOf(m, to) == m \o ">" \o to

Targets(m, set) ==
    {c \in set \cap Bots : phase[c] \notin Ended}
    \cup {log[i].to : i \in {j \in Open : log[j].key \in set}}
Satisfied(m) == Targets(m, on[m]) = {}

RECURSIVE Reach(_, _)
Reach(from, been) ==
    LET next == UNION {IF n \in Bots /\ phase[n] = "parked" THEN Targets(n, on[n]) ELSE {} : n \in from}
    IN IF next \subseteq been THEN been ELSE Reach(next, been \cup next)
Circle(m, set) == LET t == Targets(m, set) IN m \in Reach(t, t)

RECURSIVE AsSeq(_)
AsSeq(set) == IF set = {} THEN <<>> ELSE LET x == CHOOSE y \in set : \A z \in set : y <= z IN <<x>> \o AsSeq(set \ {x})
ClosingAll(gone) ==
    LET open == AsSeq({i \in Open : log[i].to \in gone})
        told == [k \in DOMAIN open |-> Line(None, "kelvin", log[open[k]].from, FALSE, log[open[k]].key)]
        dropped == AsSeq({i \in Open : log[i].from \in gone /\ log[i].to \notin gone})
        void == [k \in DOMAIN dropped |-> Line(None, "kelvin", None, FALSE, log[dropped[k]].key)]
    IN told \o void
Closing(m) == ClosingAll({m})

Init ==
    /\ phase = [m \in Bots |-> IF m = Lead THEN "ready" ELSE "absent"]
    /\ parent = [m \in Bots |-> None]
    /\ launch = [m \in Bots |-> 0]
    /\ live = [m \in Bots |-> {}]
    /\ tries = [m \in Bots |-> 0]
    /\ log = <<>>
    /\ read = [m \in Bots |-> 0]
    /\ seen = [m \in Bots |-> 0]
    /\ on = [m \in Bots |-> {}]
    /\ stale = FALSE
    /\ late = FALSE
    /\ sure = [m \in Bots |-> 0]

Fits(n) == Len(log) + n <= MaxLog

Wakeable(m) == phase[m] = "ready" \/ (phase[m] = "parked" /\ Satisfied(m))
Working == {m \in Bots : phase[m] = "working"}

Launched(m) ==
    /\ Wakeable(m)
    /\ Cardinality(Working) < Slots
    /\ launch[m] < MaxLaunch
    /\ phase' = [phase EXCEPT ![m] = "working"]
    /\ launch' = [launch EXCEPT ![m] = @ + 1]
    /\ seen' = [seen EXCEPT ![m] = read[m]]
    /\ on' = [on EXCEPT ![m] = {}]
    /\ UNCHANGED <<parent, live, tries, log, read, stale, late, sure>>

Spawn(m) ==
    /\ phase[m] = "working"
    /\ launch[m] \notin live[m]
    /\ seen[m] = read[m]
    /\ live' = [live EXCEPT ![m] = @ \cup {launch[m]}]
    /\ seen' = [seen EXCEPT ![m] = Len(log)]
    /\ UNCHANGED <<phase, parent, launch, tries, log, read, on, stale, late, sure>>

Die(m, l) ==
    /\ l \in live[m]
    /\ live' = [live EXCEPT ![m] = @ \ {l}]
    /\ UNCHANGED <<phase, parent, launch, tries, log, read, seen, on, stale, late, sure>>

Reap(m) ==
    /\ phase[m] = "working"
    /\ launch[m] \notin live[m]
    /\ phase' = [phase EXCEPT ![m] = IF tries[m] = 0 THEN "ready" ELSE "failed"]
    /\ tries' = [tries EXCEPT ![m] = 1]
    /\ log' = IF tries[m] = 0 \/ Break = "silentfail" THEN log ELSE log \o Closing(m)
    /\ UNCHANGED <<parent, launch, live, read, seen, on, stale, late, sure>>

RECURSIVE UnderStopped(_)
UnderStopped(m) == phase[m] = "stopped" \/ (parent[m] \in Bots /\ UnderStopped(parent[m]))

May(m, l) ==
    /\ l \in live[m]
    /\ \/ Break = "nofence"
       \/ l = launch[m] /\ phase[m] = "working"

Marks(m, l) ==
    /\ stale' = (stale \/ l # launch[m])
    /\ late' = (late \/ phase[m] = "stopped")
    /\ sure' = [sure EXCEPT ![m] = seen[m]]
    /\ read' = [read EXCEPT ![m] = IF Break = "readearly" THEN Len(log') ELSE seen[m]]
    /\ seen' = [seen EXCEPT ![m] = Len(log')]

Start(m, l, c) ==
    /\ May(m, l) /\ ~Started(c) /\ c # Lead
    /\ phase' = [phase EXCEPT ![c] = "ready"]
    /\ parent' = [parent EXCEPT ![c] = m]
    /\ UNCHANGED log
    /\ Marks(m, l)
    /\ UNCHANGED <<launch, live, tries, on>>

RECURSIVE Above(_, _)
Above(m, to) == parent[to] = m \/ (parent[to] \in Bots /\ Above(m, parent[to]))

Continues(m, to) == phase[to] = "stopped" /\ Above(m, to) /\ ~UnderStopped(parent[to])

Reopened(to) == IF to \in Bots /\ phase[to] \in {"parked", "done", "failed"} THEN [phase EXCEPT ![to] = "ready"] ELSE phase

Ask(m, l, to) ==
    /\ May(m, l) /\ to # m /\ Fits(2)
    /\ to \in Bots => Started(to) /\ (~UnderStopped(to) \/ Continues(m, to))
    /\ to = Person => m = Lead
    /\ ~Known(KeyOf(m, to)) \/ Break = "norepeat"
    /\ log' = Append(log, Line(KeyOf(m, to), m, to, TRUE, None))
    /\ phase' = IF to \in Bots /\ Continues(m, to) THEN [phase EXCEPT ![to] = "ready"] ELSE Reopened(to)
    /\ Marks(m, l)
    /\ UNCHANGED <<parent, launch, live, tries, on>>

Reply(m, l, i) ==
    /\ May(m, l) /\ i \in Open /\ log[i].to = m /\ i <= seen[m]
    /\ log' = Append(log, Line(None, m, log[i].from, FALSE, log[i].key))
    /\ phase' = Reopened(log[i].from)
    /\ Marks(m, l)
    /\ UNCHANGED <<parent, launch, live, tries, on>>

Active(m) == {c \in Kids(m) : phase[c] \notin Ended}

Park(m, l, set) ==
    /\ May(m, l)
    /\ set # {} /\ Targets(m, set) # {}
    /\ Break = "closeunread" \/ ~Unread(m, seen[m])
    /\ Break = "nocircle" \/ ~Circle(m, set)
    /\ phase' = [phase EXCEPT ![m] = "parked"]
    /\ on' = [on EXCEPT ![m] = set]
    /\ live' = [live EXCEPT ![m] = @ \ {l}]
    /\ UNCHANGED log
    /\ Marks(m, l)
    /\ UNCHANGED <<parent, launch, tries>>

Told(n, closed) == \E i \in DOMAIN closed : closed[i].to = n
Called(m, n) == Break # "noroundcall" /\ Circle(m, Active(m)) /\ (\E i \in Open : log[i].to = n)

End(m, l) ==
    /\ May(m, l)
    /\ Break = "closeunread" \/ ~Unread(m, seen[m])
    /\ LET closed == IF Break = "openends" THEN <<>> ELSE Closing(m) IN
       /\ log' = log \o closed
       /\ IF Active(m) = {} \/ Break = "endearly"
          THEN /\ phase' = [n \in Bots |-> IF n = m THEN "done" ELSE IF phase[n] = "parked" /\ \E i \in DOMAIN closed : closed[i].to = n THEN "ready" ELSE phase[n]]
               /\ UNCHANGED on
          ELSE /\ phase' = [n \in Bots |-> IF n = m THEN "parked" ELSE IF phase[n] = "parked" /\ (Told(n, closed) \/ Called(m, n)) THEN "ready" ELSE phase[n]]
               /\ on' = [on EXCEPT ![m] = Active(m)]
    /\ live' = [live EXCEPT ![m] = @ \ {l}]
    /\ Marks(m, l)
    /\ UNCHANGED <<parent, launch, tries>>

Stop(m) ==
    /\ Started(m) /\ phase[m] \notin Ended
    /\ LET gone == Below(m) \cap {n \in Bots : phase[n] \notin Ended} IN
       /\ log' = log \o ClosingAll(gone)
       /\ phase' = [n \in Bots |-> IF n \in gone THEN "stopped" ELSE IF phase[n] = "parked" /\ \E i \in DOMAIN ClosingAll(gone) : ClosingAll(gone)[i].to = n THEN "ready" ELSE phase[n]]
    /\ UNCHANGED <<parent, launch, live, tries, read, seen, on, stale, late, sure>>

PersonAnswers(i) ==
    /\ i \in Open /\ log[i].from \in Bots
    /\ log' = Append(log, Line(None, Person, log[i].from, FALSE, log[i].key))
    /\ phase' = Reopened(log[i].from)
    /\ UNCHANGED <<parent, launch, live, tries, read, seen, on, stale, late, sure>>

Kelvin == \E m \in Bots : Launched(m) \/ Spawn(m) \/ Reap(m)

Next ==
    \/ Kelvin
    \/ \E m \in Bots : \/ Stop(m)
                       \/ \E l \in live[m] :
                            \/ Die(m, l)
                            \/ \E c \in Bots : Start(m, l, c)
                            \/ \E to \in Bots \cup {Person} : Ask(m, l, to)
                            \/ \E i \in DOMAIN log : Reply(m, l, i)
                            \/ \E set \in SUBSET (Active(m) \cup {log[i].key : i \in {j \in Open : log[j].from = m}}) : Park(m, l, set)
                            \/ End(m, l)
    \/ \E i \in DOMAIN log : PersonAnswers(i)

Small == Cardinality({m \in Bots : tries[m] > 0}) <= Deaths

Spec == Init /\ [][Next]_vars

OnlyTheLastLaunchWrites == ~stale
StoppedStaysSilent == ~late
SaidOnce == \A i, j \in DOMAIN log : i # j /\ log[i].ask => log[i].key # log[j].key
AnsweredOnce == \A i, j \in DOMAIN log : i # j /\ log[i].ans # None => log[i].ans # log[j].ans
ReadMeansRead == \A m \in Bots : read[m] <= sure[m]
InSlots == Cardinality(Working) <= Slots
NothingUnreadAtTheEnd == \A m \in Bots : phase[m] = "done" => ~Unread(m, read[m])
StoppedAllBelow == \A m \in Bots : Started(m) /\ parent[m] \in Bots /\ phase[parent[m]] = "stopped" => phase[m] \in Ended

AtRest == \A m \in Bots : phase[m] # "working" /\ ~Wakeable(m)
NobodySleepsForever == AtRest => \A m \in Bots : phase[m] = "parked" => LET t == Targets(m, on[m]) IN Person \in Reach(t, t)
====
