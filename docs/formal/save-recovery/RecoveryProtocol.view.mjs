const phase = (pc) => {
  if (pc === "closed") return "closed";
  if (pc === "o_check" || pc === "o_open") return "opening";
  if (pc === "dlg") return "offer";
  if (pc.startsWith("r_")) return "restore";
  if (pc.startsWith("d_")) return "decline";
  if (pc === "idle") return "editing";
  if (pc.startsWith("a_") || pc.startsWith("ab_")) return "autosave";
  if (pc.startsWith("w_")) return "save";
  if (pc.startsWith("h") || pc === "ht_lock") return "afterSave";
  if (pc === "exit") return "closing";
  return pc;
};

const names = {
  closed: "Kelvin is not running",
  opening: "Kelvin starts and looks for a crash",
  offer: "Recovery offer on screen",
  restore: "Restoring the draft",
  decline: "Discarding the draft",
  editing: "Project open",
  autosave: "Autosave is writing",
  save: "Save is writing the files",
  afterSave: "History is recording the save",
  closing: "Kelvin is closing",
};

const unrecovered = (v) => ["b", "s"].some((f) => v.st.draft[f] && v.st.draft[f].c !== -9 && v.st.draft[f].c !== v.st.disk[f] && !v.st.draft[f].saved);

export const title = "Save, autosave and the recovery offer";

export const state = (v) => {
  const label = names[phase(v.st.pc)] ?? v.st.pc;
  if (v.st.ses === "down") return unrecovered(v) ? "Kelvin is not running, unsaved work in the history" : label;
  return label;
};

export const group = (v) => {
  const p = phase(v.st.pc);
  if (p === "closed") return unrecovered(v) ? "atRisk" : "idle";
  if (p === "offer" || p === "opening") return "recovery";
  if (p === "restore" || p === "decline") return "recovery";
  return "working";
};

export const colors = { idle: "teal", atRisk: "yellow", recovery: "blue", working: "tan" };

const words = {
  Crash: "Kelvin crashes",
  Exit: "you quit",
  Launch: "you start Kelvin",
  Edit: "you edit a document",
  ExternalWrite: "another program writes a project file",
  AcceptDisk: "you let Kelvin accept the file on disk",
  Reload: "you reload a file from disk",
  TickLock: "five minutes pass",
  OpenCheck: "Kelvin looks for a crash and finds an offer or none",
  OpenDone: "the project opens",
  Cancel: "you cancel the open",
  AnswerRestore: "you press Restore",
  AnswerDecline: "you press Discard",
  RLock: "the restore takes the history lock",
  RRecheck: "the restore checks the offer again under the lock",
  RBackup: "the restore commits a Pre-restore backup",
  RCheck: "the restore checks the files on disk",
  RCopyBackup: "the restore copies a file aside",
  RCopyWrite: "the restore replaces a file with the draft",
  RCopyDone: "the restore has replaced every file",
  RAttach: "the backup commit joins the history",
  RCommit: "the restore commits the restored files",
  RTag: "the restore marks the history as saved",
  RUnlock: "the restore drops the lock",
  DLock: "the discard takes the history lock",
  DRecheck: "the discard checks the offer again under the lock",
  DCommit: "the discard commits the files on disk",
  DTag: "the discard marks the history as saved",
  DUnlock: "the discard drops the lock",
  StartAutosave: "the autosave timer fires",
  StartClose: "you close with unsaved work kept",
  ABLock: "the first autosave takes the lock to mark the files as opened",
  ABCommit: "the first autosave commits the files as opened",
  ABTag: "the first autosave marks them saved",
  ABUnlock: "the first autosave drops the lock",
  ALock: "the autosave takes the lock",
  ACommit: "the autosave commits the draft",
  AUnlock: "the autosave drops the lock",
  AMoved: "the autosave notes which files moved under it",
  ANoteHash: "the autosave reads the files on disk",
  ANoteWrite: "the autosave writes its record of the files on disk",
  AEndNote: "the autosave ends",
  AEnd: "the autosave ends",
  StartSave: "you press Save",
  WJournalStart: "the save starts its journal",
  WNext: "the save takes the next file",
  WNote: "the save writes the file's line in its journal",
  WWrite: "the save writes the file",
  WFail: "the write fails",
  WFailed: "Kelvin says the save failed",
  WReport: "Kelvin says Saved",
  HStart: "the history job of the save starts",
  HBLock: "the save takes the lock to mark the files as opened",
  HBCommit: "the save commits the files as opened",
  HBTag: "the save marks them saved",
  HBUnlock: "the save drops the lock",
  HCCollect: "the save reads its files for the history",
  HCLock: "the save takes the lock for its commit",
  HCCommit: "the save commits its files",
  HCUnlock: "the save drops the lock",
  HTLock: "the save takes the lock to tag",
  HTTag: "the save marks the history as saved",
  HTUnlock: "the save drops the lock",
  HDrop: "the save drops its journal",
  HUnsaved: "the save starts the autosave of what is still unsaved",
};

export const step = (action) => words[action] ?? action;
