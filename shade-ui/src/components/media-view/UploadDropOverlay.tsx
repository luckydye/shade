import type { Component } from "solid-js";
import { onCleanup, onMount, Show } from "solid-js";
import { useMediaLibrary } from "../../utils/use-media-library";
import { useMediaUploadHandlers } from "../../utils/use-media-upload-handlers";

export const UploadDropOverlay: Component = () => {
  const mediaLibrary = useMediaLibrary();
  const uploads = useMediaUploadHandlers();

  onMount(() => {
    const handleDragEnter = (event: DragEvent) => uploads.handleUploadDragEnter(event);
    const handleDragOver = (event: DragEvent) => uploads.handleUploadDragOver(event);
    const handleDragLeave = (event: DragEvent) => uploads.handleUploadDragLeave(event);
    const handleDrop = (event: DragEvent) => uploads.handleUploadDrop(event);
    const handlePaste = (event: ClipboardEvent) => uploads.handleUploadPaste(event);

    window.addEventListener("dragenter", handleDragEnter);
    window.addEventListener("dragover", handleDragOver);
    window.addEventListener("dragleave", handleDragLeave);
    window.addEventListener("drop", handleDrop);
    window.addEventListener("paste", handlePaste);

    onCleanup(() => {
      window.removeEventListener("dragenter", handleDragEnter);
      window.removeEventListener("dragover", handleDragOver);
      window.removeEventListener("dragleave", handleDragLeave);
      window.removeEventListener("drop", handleDrop);
      window.removeEventListener("paste", handlePaste);
    });
  });

  return (
    <Show when={uploads.isUploadDragActive()}>
      <div class="pointer-events-none absolute inset-3 z-20 flex items-center justify-center rounded-xl border border-dashed border-(--style-base-border-active) bg-(--style-base-surface-active-68)">
        <div class="flex flex-col items-center gap-4xs rounded-2xl border border-(--style-base-border-active) bg-(--style-panel) px-xs py-2xs text-center shadow-floating-md">
          <div class="type-control-wide text-(--style-base-text)">
            {uploads.uploadDragLabel()}
          </div>
          <p class="type-body text-(--style-base-text-faint)">
            {mediaLibrary.selectedLibrary()?.name ?? "Selected library"}
          </p>
        </div>
      </div>
    </Show>
  );
};
