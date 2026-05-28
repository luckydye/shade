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
    <div class="rounded-xl border border-[var(--border-medium)] bg-[color-mix(in_srgb,var(--panel-bg)_92%,transparent)] px-3 py-2 shadow-[0_12px_32px_rgba(0,0,0,0.22)] backdrop-blur-md">
      <div class="flex items-center justify-between gap-3 text-[11px] font-semibold uppercase tracking-[0.03em] text-[var(--text)]">
        <span>{props.title}</span>
        <span class="text-[var(--text-dim)]">
          <Show
            when={hasKnownTotal()}
            fallback={`${props.completed.toLocaleString()} indexed`}
          >
            {props.completed.toLocaleString()}/{props.total.toLocaleString()}
          </Show>
        </span>
      </div>
      <Show when={props.currentName}>
        <p class="mt-1 overflow-hidden whitespace-nowrap text-ellipsis text-[12px] font-medium text-[var(--text-dim)]">
          {props.currentName}
        </p>
      </Show>
      <div class="mt-2 h-1.5 overflow-hidden rounded-full bg-[var(--surface-subtle)]">
        <div
          class="h-full rounded-full bg-[var(--border-active)] transition-[width] duration-150"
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
  <div class="rounded-xl border border-[var(--danger-border)] bg-[color-mix(in_srgb,var(--panel-bg)_94%,transparent)] px-3 py-2 text-[12px] font-medium text-[var(--danger-text)] shadow-[0_12px_32px_rgba(0,0,0,0.22)] backdrop-blur-md">
    {props.message}
  </div>
);

const MessagePanel: Component<{ message: string }> = (props) => (
  <div class="rounded-xl border border-[var(--border-medium)] bg-[color-mix(in_srgb,var(--panel-bg)_94%,transparent)] px-3 py-2 text-[12px] font-medium text-[var(--text-value)] shadow-[0_12px_32px_rgba(0,0,0,0.22)] backdrop-blur-md">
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
      <div class="pointer-events-none absolute bottom-4 right-4 z-30 flex w-[min(20rem,calc(100%-2rem))] flex-col gap-2">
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
