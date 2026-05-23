import {
  createEffect,
  createMemo,
  createRoot,
  createSignal,
  onCleanup,
  onMount,
} from "solid-js";
import {
  clipboardImageFiles,
  draggedItemCount,
  draggedPathCount,
  droppedFiles,
  isS3Library,
  type LibraryEntry,
  libraryIsWritable,
  targetAcceptsTextInput,
  type UploadDragFeedback,
} from "./media-utils";
import { mediaItemsStore } from "./media-items-store";
import { mediaLibraryStore } from "./media-library-store";
import { mediaUiStore } from "./media-ui-store";
import {
  filenameFromUrl,
  transformImageUrl,
} from "../components/media-view/url-transformers";
import { isTauriRuntime } from "../utils";
import { listenNativeDragDrop } from "./use-native-drag-drop";

export type MediaUploadProgress = {
  phase: "uploading" | "refreshing";
  totalFiles: number;
  completedFiles: number;
  currentFileName: string | null;
};

const [uploadProgress, setUploadProgress] = createRoot(() =>
  createSignal<MediaUploadProgress | null>(null),
);

export { uploadProgress };

function toErrorMessage(err: unknown): string {
  return err instanceof Error ? err.message : String(err);
}

export function useMediaUploadHandlers() {
  const [uploadDragFeedback, setUploadDragFeedback] =
    createSignal<UploadDragFeedback | null>(null);
  const [usesNativeDragDrop, setUsesNativeDragDrop] = createSignal(false);

  const isUploadDragActive = createMemo(() => uploadDragFeedback() !== null);
  const uploadDragLabel = createMemo(() => {
    const feedback = uploadDragFeedback();
    if (!feedback) {
      return "";
    }
    if (feedback.itemCount === null) {
      return "Drop Files To Upload";
    }
    return feedback.itemCount === 1
      ? "Drop 1 File To Upload"
      : `Drop ${feedback.itemCount} Files To Upload`;
  });

  createEffect(() => {
    if (mediaLibraryStore.canWriteSelectedLibrary()) {
      return;
    }
    setUploadDragFeedback(null);
  });

  async function refreshAfterUpload(library: LibraryEntry) {
    setUploadProgress({
      phase: "refreshing",
      totalFiles: 1,
      completedFiles: 1,
      currentFileName: null,
    });
    if (isS3Library(library)) {
      await mediaLibraryStore.refreshLibraryIndex(library.id);
    }
    await mediaItemsStore.refetchItems();
  }

  async function handleUploadLibraryFiles(
    files: File[],
    appendTimestampOnConflict = false,
  ) {
    const library = mediaLibraryStore.selectedLibrary();
    if (!library || !libraryIsWritable(library)) {
      throw new Error("selected library is readonly");
    }
    if (files.length === 0) {
      return;
    }
    if (mediaUiStore.isSubmitting()) {
      mediaUiStore.setError("media library operation already in progress");
      return;
    }
    mediaUiStore.setIsSubmitting(true);
    mediaUiStore.setError(null);
    try {
      for (const [index, file] of files.entries()) {
        setUploadProgress({
          phase: "uploading",
          totalFiles: files.length,
          completedFiles: index,
          currentFileName: file.name,
        });
        await mediaItemsStore.uploadMediaLibraryFile(
          library.id,
          file,
          appendTimestampOnConflict,
        );
      }
      setUploadProgress({
        phase: "refreshing",
        totalFiles: files.length,
        completedFiles: files.length,
        currentFileName: null,
      });
      if (isS3Library(library)) {
        await mediaLibraryStore.refreshLibraryIndex(library.id);
      }
      await mediaItemsStore.refetchItems();
    } catch (err) {
      mediaUiStore.setError(toErrorMessage(err));
    } finally {
      setUploadProgress(null);
      mediaUiStore.setIsSubmitting(false);
    }
  }

  async function handleUploadLibraryPaths(paths: string[]) {
    const library = mediaLibraryStore.selectedLibrary();
    if (!library || !libraryIsWritable(library)) {
      throw new Error("selected library is readonly");
    }
    if (paths.length === 0) {
      return;
    }
    if (mediaUiStore.isSubmitting()) {
      mediaUiStore.setError("media library operation already in progress");
      return;
    }
    mediaUiStore.setIsSubmitting(true);
    mediaUiStore.setError(null);
    try {
      for (const [index, path] of paths.entries()) {
        setUploadProgress({
          phase: "uploading",
          totalFiles: paths.length,
          completedFiles: index,
          currentFileName: path.split(/[/\\\\]/).pop() ?? path,
        });
        await mediaItemsStore.uploadMediaLibraryPath(library.id, path);
      }
      setUploadProgress({
        phase: "refreshing",
        totalFiles: paths.length,
        completedFiles: paths.length,
        currentFileName: null,
      });
      if (isS3Library(library)) {
        await mediaLibraryStore.refreshLibraryIndex(library.id);
      }
      await mediaItemsStore.refetchItems();
    } catch (err) {
      mediaUiStore.setError(toErrorMessage(err));
    } finally {
      setUploadProgress(null);
      mediaUiStore.setIsSubmitting(false);
    }
  }

  async function handleUploadFromUrl(fetchUrl: string, originalUrl: string) {
    const library = mediaLibraryStore.selectedLibrary();
    if (!library || !libraryIsWritable(library)) return;
    if (mediaUiStore.isSubmitting()) {
      mediaUiStore.setError("media library operation already in progress");
      return;
    }
    mediaUiStore.setIsSubmitting(true);
    mediaUiStore.setError(null);
    const fileName = filenameFromUrl(originalUrl);
    setUploadProgress({
      phase: "uploading",
      totalFiles: 1,
      completedFiles: 0,
      currentFileName: fileName,
    });
    try {
      await mediaItemsStore.uploadMediaLibraryUrl(library.id, fetchUrl, fileName);
      await refreshAfterUpload(library);
    } catch (error) {
      mediaUiStore.setError(toErrorMessage(error));
    } finally {
      setUploadProgress(null);
      mediaUiStore.setIsSubmitting(false);
    }
  }

  function handleUploadDragEnter(event: DragEvent) {
    if (usesNativeDragDrop() || !mediaLibraryStore.canWriteSelectedLibrary()) {
      return;
    }
    event.preventDefault();
    setUploadDragFeedback({
      itemCount: draggedItemCount(event.dataTransfer),
    });
  }

  function handleUploadDragOver(event: DragEvent) {
    if (usesNativeDragDrop() || !mediaLibraryStore.canWriteSelectedLibrary()) {
      return;
    }
    event.preventDefault();
    if (event.dataTransfer) {
      event.dataTransfer.dropEffect = "copy";
    }
    setUploadDragFeedback({
      itemCount: draggedItemCount(event.dataTransfer),
    });
  }

  function handleUploadDragLeave(event: DragEvent) {
    if (!mediaLibraryStore.canWriteSelectedLibrary() || usesNativeDragDrop()) {
      return;
    }
    if (event.relatedTarget !== null) {
      return;
    }
    setUploadDragFeedback(null);
  }

  function handleUploadDrop(event: DragEvent) {
    if (usesNativeDragDrop() || !mediaLibraryStore.canWriteSelectedLibrary()) {
      return;
    }
    event.preventDefault();
    setUploadDragFeedback(null);
    const files = droppedFiles(event.dataTransfer);
    if (files.length === 0) {
      mediaUiStore.setError("drop did not contain files");
      return;
    }
    void handleUploadLibraryFiles(files);
  }

  function handleUploadPaste(event: ClipboardEvent) {
    if (
      !mediaLibraryStore.canWriteSelectedLibrary() ||
      targetAcceptsTextInput(event.target)
    ) {
      return;
    }
    let files: File[];
    try {
      files = clipboardImageFiles(event.clipboardData);
    } catch (error) {
      event.preventDefault();
      mediaUiStore.setError(toErrorMessage(error));
      return;
    }
    if (files.length > 0) {
      event.preventDefault();
      void handleUploadLibraryFiles(files, true);
      return;
    }
    const text = event.clipboardData?.getData("text/plain")?.trim();
    if (!text) return;
    const imageUrl = transformImageUrl(text);
    if (!imageUrl) return;
    event.preventDefault();
    void handleUploadFromUrl(imageUrl, text);
  }

  onMount(() => {
    let unlisten: (() => void) | null = null;
    if (isTauriRuntime()) {
      setUsesNativeDragDrop(true);
      void listenNativeDragDrop((payload) => {
        if (!mediaLibraryStore.canWriteSelectedLibrary()) {
          setUploadDragFeedback(null);
          return;
        }
        if (payload.type === "leave") {
          setUploadDragFeedback(null);
          return;
        }
        if (payload.type === "enter") {
          setUploadDragFeedback({
            itemCount: draggedPathCount(payload.paths),
          });
          return;
        }
        if (payload.type === "over") {
          setUploadDragFeedback((current) => current ?? { itemCount: null });
          return;
        }
        setUploadDragFeedback(null);
        if (payload.paths.length === 0) {
          mediaUiStore.setError("drop did not contain files");
          return;
        }
        void handleUploadLibraryPaths(payload.paths);
      }).then((u) => {
        unlisten = u;
      });
    }
    onCleanup(() => {
      unlisten?.();
    });
  });

  return {
    isUploadDragActive,
    uploadDragLabel,
    handleUploadDragEnter,
    handleUploadDragOver,
    handleUploadDragLeave,
    handleUploadDrop,
    handleUploadPaste,
  };
}
