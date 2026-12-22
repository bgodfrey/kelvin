# AfterEdit.tla as a chart

Made with the statechart skill from `AfterEdit.tla` (MaxVer 3: 472 states, 1,508 steps) and `AfterEdit.view.mjs`. Every rule holds. Steps the chart hides because they stay in one state: opening and closing the Checks panel, merging the Run's fills into the board, saving a report, plot or fab job from the findings (a result updated after an edit is never used: a full Run comes first).

```mermaid
---
title: "Checks panel after an edit"
---
stateDiagram-v2
  state "Legend" as legend {
    lg0: working
    lg1: old
    lg2: current
  }
  class lg0 blue
  class lg1 yellow
  class lg2 teal
  s0: No findings yet
  s1: You run the check
  s2: Findings are current
  s3: Findings are for an older board
  s4: After-edit check running
  s5: After-edit check stopped
  [*] --> s0
  s0 --> s1: you press Run
  s1 --> s2: the Run finishes
  s1 --> s3: the Run finishes
  s2 --> s1: you press Run
  s2 --> s3: you edit the board or you drop the drag (an edit)
  s3 --> s1: you press Run
  s3 --> s4: the check starts on the new board
  s4 --> s1: you press Run
  s4 --> s2: the check finishes
  s4 --> s5: you start a drag
  s4 --> s3: the check finishes
  s5 --> s3: the stopped check hands its base back
  s5 --> s1: you press Run
  class s0 teal
  class s1 blue
  class s2 teal
  class s3 yellow
  class s4 blue
  class s5 blue
```
