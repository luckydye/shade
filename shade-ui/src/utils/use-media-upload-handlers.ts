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
import { useMediaItems } from "./use-media-items";
import { useMediaLibrary } from "./use-media-library";
import { useMediaUi } from "./use-media-ui";
import {
  filenameFromUrl,
  transformImageUrl,
} from "../utils/url-transformers";
import { isTauriRuntime } from "../utils";
import { listenNativeDragDrop } from "./use-native-drag-drop";
import { useCollectionDrag } from "./use-collection-drag";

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
  const mediaItems = useMediaItems();
  const mediaLibrary = useMediaLibrary();
  const collectionDrag = useCollectionDrag();
  const mediaUi = useMediaUi();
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
    if (mediaLibrary.canWriteSelectedLibrary()) {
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
      await mediaLibrary.refreshLibraryIndex(library.id);
    }
    await mediaItems.refetchItems();
  }

  async function handleUploadLibraryFiles(
    files: File[],
    appendTimestampOnConflict = false,
  ) {
    const library = mediaLibrary.selectedLibrary();
    if (!library || !libraryIsWritable(library)) {
      throw new Error("selected library is readonly");
    }
    if (files.length === 0) {
      return;
    }
    if (mediaUi.isSubmitting()) {
      mediaUi.setError("media library operation already in progress");
      return;
    }
    mediaUi.setIsSubmitting(true);
    mediaUi.setError(null);
    try {
      for (const [index, file] of files.entries()) {
        setUploadProgress({
          phase: "uploading",
          totalFiles: files.length,
          completedFiles: index,
          currentFileName: file.name,
        });
        await mediaItems.uploadMediaLibraryFile(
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
        await mediaLibrary.refreshLibraryIndex(library.id);
      }
      await mediaItems.refetchItems();
    } catch (err) {
      mediaUi.setError(toErrorMessage(err));
    } finally {
      setUploadProgress(null);
      mediaUi.setIsSubmitting(false);
    }
  }

  async function handleUploadLibraryPaths(paths: string[]) {
    const library = mediaLibrary.selectedLibrary();
    if (!library || !libraryIsWritable(library)) {
      throw new Error("selected library is readonly");
    }
    if (paths.length === 0) {
      return;
    }
    if (mediaUi.isSubmitting()) {
      mediaUi.setError("media library operation already in progress");
      return;
    }
    mediaUi.setIsSubmitting(true);
    mediaUi.setError(null);
    try {
      for (const [index, path] of paths.entries()) {
        setUploadProgress({
          phase: "uploading",
          totalFiles: paths.length,
          completedFiles: index,
          currentFileName: path.split(/[/\\\\]/).pop() ?? path,
        });
        await mediaItems.uploadMediaLibraryPath(library.id, path);
      }
      setUploadProgress({
        phase: "refreshing",
        totalFiles: paths.length,
        completedFiles: paths.length,
        currentFileName: null,
      });
      if (isS3Library(library)) {
        await mediaLibrary.refreshLibraryIndex(library.id);
      }
      await mediaItems.refetchItems();
    } catch (err) {
      mediaUi.setError(toErrorMessage(err));
    } finally {
      setUploadProgress(null);
      mediaUi.setIsSubmitting(false);
    }
  }

  async function handleUploadFromUrl(fetchUrl: string, originalUrl: string) {
    const library = mediaLibrary.selectedLibrary();
    if (!library || !libraryIsWritable(library)) return;
    if (mediaUi.isSubmitting()) {
      mediaUi.setError("media library operation already in progress");
      return;
    }
    mediaUi.setIsSubmitting(true);
    mediaUi.setError(null);
    const fileName = filenameFromUrl(originalUrl);
    setUploadProgress({
      phase: "uploading",
      totalFiles: 1,
      completedFiles: 0,
      currentFileName: fileName,
    });
    try {
      await mediaItems.uploadMediaLibraryUrl(library.id, fetchUrl, fileName);
      await refreshAfterUpload(library);
    } catch (error) {
      mediaUi.setError(toErrorMessage(error));
    } finally {
      setUploadProgress(null);
      mediaUi.setIsSubmitting(false);
    }
  }

  function handleUploadDragEnter(event: DragEvent) {
    if (usesNativeDragDrop() || !mediaLibrary.canWriteSelectedLibrary()) {
      return;
    }
    event.preventDefault();
    setUploadDragFeedback({
      itemCount: draggedItemCount(event.dataTransfer),
    });
  }

  function handleUploadDragOver(event: DragEvent) {
    if (usesNativeDragDrop() || !mediaLibrary.canWriteSelectedLibrary()) {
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
    if (!mediaLibrary.canWriteSelectedLibrary() || usesNativeDragDrop()) {
      return;
    }
    if (event.relatedTarget !== null) {
      return;
    }
    setUploadDragFeedback(null);
  }

  function handleUploadDrop(event: DragEvent) {
    if (usesNativeDragDrop() || !mediaLibrary.canWriteSelectedLibrary()) {
      return;
    }
    event.preventDefault();
    setUploadDragFeedback(null);
    const files = droppedFiles(event.dataTransfer);
    if (files.length === 0) {
      mediaUi.setError("drop did not contain files");
      return;
    }
    void handleUploadLibraryFiles(files);
  }

  function handleUploadPaste(event: ClipboardEvent) {
    if (
      !mediaLibrary.canWriteSelectedLibrary() ||
      targetAcceptsTextInput(event.target)
    ) {
      return;
    }
    let files: File[];
    try {
      files = clipboardImageFiles(event.clipboardData);
    } catch (error) {
      event.preventDefault();
      mediaUi.setError(toErrorMessage(error));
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
        // A drag we started ourselves and released back onto our own window must
        // not be treated as a file upload. `active` covers events during the
        // drag; `isOwnDragOutDrop` recognizes the OS file-drop by matching its
        // paths against what we handed to the OS drag (order-independent).
        if (collectionDrag.active() || collectionDrag.isOwnDragOutDrop(payload.paths)) {
          setUploadDragFeedback(null);
          return;
        }
        if (!mediaLibrary.canWriteSelectedLibrary()) {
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
          mediaUi.setError("drop did not contain files");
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
