import { type Accessor, type Component, createMemo, Show } from "solid-js";
import { useBatchOperations } from "../utils/use-batch-operations";
import {
  libraryScanProgress,
  librarySyncProgress,
  thumbnailProgress,
} from "../utils/use-library-items";
import { uploadProgress } from "../utils/use-media-upload-handlers";

type ProgressPanelProps = {
  title: string;
  completed: number;
  total: number;
  currentName: string | null;
};

const ProgressPanel: Component<ProgressPanelProps> = (props) => {
  const hasKnownTotal = () => props.total > 0;
  const percent = () =>
    props.total > 0 ? Math.round((props.completed / props.total) * 100) : 0;

  return (
    <div class="rounded-xl border border-(--style-base-border) bg-(--style-panel-bg-92) px-3xs py-4xs shadow-floating-lg backdrop-blur-md">
      <div class="flex items-center justify-between gap-3xs type-control text-(--style-base-text)">
        <span>{props.title}</span>
        <span class="text-(--style-base-text-faint)">
          <Show
            when={hasKnownTotal()}
            fallback={`${props.completed.toLocaleString()} indexed`}
          >
            {props.completed.toLocaleString()}/{props.total.toLocaleString()}
          </Show>
        </span>
      </div>
      <Show when={props.currentName}>
        <p class="mt-5xs overflow-hidden whitespace-nowrap text-ellipsis type-body text-(--style-base-text-faint)">
          {props.currentName}
        </p>
      </Show>
      <div class="mt-4xs h-1.5 overflow-hidden rounded-full bg-(--style-base-surface-subtle)">
        <div
          class="h-full rounded-full bg-(--style-base-border-active) transition-[width] duration-150"
          classList={{
            "w-1/3 animate-[status-panel-indeterminate_1.2s_ease-in-out_infinite]":
              !hasKnownTotal(),
          }}
          style={hasKnownTotal() ? { width: `${percent()}%` } : undefined}
        />
      </div>
    </div>
  );
};

const ErrorPanel: Component<{ message: string }> = (props) => (
  <div class="rounded-xl border border-(--style-danger-border) bg-(--style-panel-bg-94) px-3xs py-4xs type-body text-(--style-danger-text) shadow-floating-lg backdrop-blur-md">
    {props.message}
  </div>
);

const MessagePanel: Component<{ message: string }> = (props) => (
  <div class="rounded-xl border border-(--style-base-border) bg-(--style-panel-bg-94) px-3xs py-4xs type-body text-(--style-base-text-muted) shadow-floating-lg backdrop-blur-md">
    {props.message}
  </div>
);

export const StatusPanel: Component<{
  mediaViewActionStatus: Accessor<string | null>;
  mediaViewError: Accessor<string | null>;
}> = (props) => {
  const { exportProgress } = useBatchOperations();
  const hasStatus = createMemo(
    () =>
      props.mediaViewActionStatus() !== null ||
      props.mediaViewError() !== null ||
      uploadProgress() !== null ||
      libraryScanProgress() !== null ||
      librarySyncProgress() !== null ||
      thumbnailProgress() !== null ||
      exportProgress() !== null,
  );

  return (
    <Show when={hasStatus()}>
      <div class="pointer-events-none absolute bottom-4 right-4 z-30 flex w-[min(20rem,calc(100%-2rem))] flex-col gap-4xs">
        <Show when={props.mediaViewActionStatus()}>
          {(message) => <MessagePanel message={message()} />}
        </Show>
        <Show when={props.mediaViewError()}>
          {(message) => <ErrorPanel message={message()} />}
        </Show>
        <Show when={uploadProgress()}>
          {(progress) => (
            <ProgressPanel
              title={
                progress().phase === "uploading" ? "Uploading" : "Refreshing Library"
              }
              completed={progress().completedFiles}
              total={progress().totalFiles}
              currentName={progress().currentFileName}
            />
          )}
        </Show>
        <Show when={librarySyncProgress()}>
          {(progress) => (
            <ProgressPanel
              title="Syncing Library"
              completed={progress().completed}
              total={progress().total}
              currentName={progress().current_name}
            />
          )}
        </Show>
        <Show when={libraryScanProgress()}>
          {(progress) => (
            <ProgressPanel
              title="Indexing Library"
              completed={progress().scanned}
              total={progress().total}
              currentName={null}
            />
          )}
        </Show>
        <Show when={thumbnailProgress()}>
          {(progress) => (
            <ProgressPanel
              title="Generating Thumbnails"
              completed={progress().completed}
              total={progress().total}
              currentName={null}
            />
          )}
        </Show>
        <Show when={exportProgress()}>
          {(progress) => (
            <ProgressPanel
              title="Exporting Images"
              completed={progress().completed}
              total={progress().total}
              currentName={progress().current_name}
            />
          )}
        </Show>
      </div>
    </Show>
  );
};
