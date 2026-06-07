import { createSignal } from "solid-js";
import * as Y from "yjs";

const doc = new Y.Doc();
const snapshot = doc.getMap("snapshot");
const undoManager = new Y.UndoManager(snapshot, { captureTimeout: 500 });
const HISTORY_BASELINE_ORIGIN = Symbol("history-baseline");

const [canUndo, setCanUndo] = createSignal(false);
const [canRedo, setCanRedo] = createSignal(false);

function syncSignals() {
  setCanUndo(undoManager.undoStack.length > 0);
  setCanRedo(undoManager.redoStack.length > 0);
}

undoManager.on("stack-item-added", syncSignals);
undoManager.on("stack-item-popped", syncSignals);
undoManager.on("stack-item-updated", syncSignals);
undoManager.on("stack-cleared", syncSignals);

let restoreHandler: ((data: string) => void) | null = null;
let recording = false;

export function onRestore(handler: (data: string) => void) {
  restoreHandler = handler;
}

snapshot.observe(() => {
  if (recording) return;
  const data = snapshot.get("layers");
  if (typeof data !== "string" || !restoreHandler) return;
  restoreHandler(data);
});

export function recordSnapshot(data: string) {
  recording = true;
  try {
    undoManager.stopCapturing();
    doc.transact(() => {
      snapshot.set("layers", data);
    });
    undoManager.stopCapturing();
  } finally {
    recording = false;
  }
}

export function undo() {
  undoManager.undo();
}

export function redo() {
  undoManager.redo();
}

export function resetHistory(data?: string) {
  undoManager.clear();
  recording = true;
  try {
    doc.transact(() => {
      if (typeof data === "string") {
        snapshot.set("layers", data);
      } else {
        snapshot.delete("layers");
      }
    }, HISTORY_BASELINE_ORIGIN);
  } finally {
    recording = false;
  }
  undoManager.stopCapturing();
  syncSignals();
}

export { canRedo, canUndo };
