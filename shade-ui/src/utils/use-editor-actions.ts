import { onCleanup, onMount } from "solid-js";
import { EditorCopy } from "../actions/editor-copy";
import { EditorDeleteLayer } from "../actions/editor-delete-layer";
import { EditorPaste } from "../actions/editor-paste";
import { EditorRedo } from "../actions/editor-redo";
import { EditorNextImage, EditorPreviousImage } from "../actions/editor-switch-image";
import { EditorUndo } from "../actions/editor-undo";
import { actions } from "./actions";

export function useEditorActions() {
  onMount(() => {
    actions.register(EditorUndo);
    actions.register(EditorRedo);
    actions.register(EditorCopy);
    actions.register(EditorPaste);
    actions.register(EditorDeleteLayer);
    actions.register(EditorPreviousImage);
    actions.register(EditorNextImage);

    onCleanup(() => {
      actions.unregister("editor.undo");
      actions.unregister("editor.redo");
      actions.unregister("editor.copy-edits");
      actions.unregister("editor.paste-edits");
      actions.unregister("editor.delete-layer");
      actions.unregister("editor.prev-image");
      actions.unregister("editor.next-image");
    });
  });
}
