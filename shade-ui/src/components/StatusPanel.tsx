import { type Accessor, type Component, createMemo, Show } from "solid-js";

const ErrorPanel: Component<{ message: string }> = (props) => (
  <div class="rounded-xl border border-(--style-border-danger) bg-panel-bg-94 px-3xs py-4xs type-body text-(--style-text-danger) shadow-floating-lg backdrop-blur-md">
    {props.message}
  </div>
);

const MessagePanel: Component<{ message: string }> = (props) => (
  <div class="rounded-xl border style-border bg-panel-bg-94 px-3xs py-4xs type-body style-text-muted shadow-floating-lg backdrop-blur-md">
    {props.message}
  </div>
);

export const StatusPanel: Component<{
  mediaViewActionStatus: Accessor<string | null>;
  mediaViewError: Accessor<string | null>;
}> = (props) => {
  const hasStatus = createMemo(
    () => props.mediaViewActionStatus() !== null || props.mediaViewError() !== null,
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
      </div>
    </Show>
  );
};
