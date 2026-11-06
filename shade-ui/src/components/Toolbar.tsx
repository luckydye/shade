import { type Component, onCleanup, onMount, Show } from "solid-js";
import { ToolbarExport } from "../actions/toolbar-export";
import { ToolbarOpen } from "../actions/toolbar-open";
import backSvg from "../assets/icons/back.svg?raw";
import saveSvg from "../assets/icons/save.svg?raw";
import uploadSvg from "../assets/icons/upload.svg?raw";
import { actions, buildActionContext } from "../utils/actions";
import { showEditorView, showMediaView, state } from "../utils/editor-store";
import { ActionButton } from "./ActionButton";
import { Button } from "./Button";

const ToolbarActions: Component<{
  canExport: boolean;
  runAction: (id: string) => void;
}> = (props) => (
  <>
    <ActionButton
      label="Export"
      icon={saveSvg}
      onClick={() => props.runAction("toolbar.export")}
      disabled={!props.canExport}
      primary
    />
    <ActionButton
      label="Open"
      icon={uploadSvg}
      disabled={!state.webgpuAvailable}
      onClick={() => props.runAction("toolbar.open")}
    />
  </>
);

export const Toolbar: Component = () => {
  const canResumeEditor = () =>
    state.artboards.length > 0 && state.currentView === "media";
  const hasLoadedImage = () =>
    state.artboards.length > 0 &&
    state.selectedArtboardId !== null &&
    state.canvasWidth > 0 &&
    state.canvasHeight > 0;
  const canExport = () => hasLoadedImage();
  const showMobileLibraryButton = () => state.currentView === "editor";
  const runAction = (id: string) => actions.run(id, buildActionContext());

  const statusText = () => {
    if (state.loadError) return state.loadError;
    if (!state.webgpuAvailable) {
      return state.webgpuReason ?? "WebGPU unavailable";
    }
    if (!hasLoadedImage()) return "No image loaded";
    const previewResolution =
      state.previewRenderWidth > 0 && state.previewRenderHeight > 0
        ? `${state.previewRenderWidth} × ${state.previewRenderHeight}`
        : "Pending";
    return [
      `Image ${state.canvasWidth} × ${state.canvasHeight}`,
      `Preview ${previewResolution}`,
      `Display ${state.previewDisplayColorSpace}`,
      `Source ${state.sourceBitDepth}`,
    ].join(" · ");
  };

  onMount(() => {
    actions.register(ToolbarExport);
    actions.register(ToolbarOpen);
    onCleanup(() => {
      actions.unregister("toolbar.export");
      actions.unregister("toolbar.open");
    });
  });

  return (
    <header
      class={`mobile-slider-fade static z-40 grid w-full select-none grid-cols-[56px_minmax(0,1fr)_auto] items-center gap-3xs border-b style-border style-surface-header px-2xs pb-3xs pt-3xs backdrop-blur-[18px] transition-opacity duration-150 touch-compact:fixed touch-compact:inset-x-0 touch-compact:top-0 touch-compact:pt-[calc(env(safe-area-inset-top)+0.75rem)] touch-mobile:grid-cols-[40px_minmax(0,1fr)_auto] ${
        hasLoadedImage() ? "" : "touch-compact:hidden"
      }`}
    >
      <div class="flex h-8 items-center gap-4xs">
        <Show when={showMobileLibraryButton()}>
          <Button
            type="button"
            class="hidden h-8 w-8 items-center justify-center rounded-md border style-border style-surface style-text-muted transition-colors hover:style-border-active hover:style-surface-hover hover:style-text touch-compact:flex"
            aria-label="Back to library"
            onClick={() => showMediaView()}
          >
            <span innerHTML={backSvg}></span>
          </Button>
        </Show>
      </div>

      <div class="min-w-0 flex justify-center text-center pointer-events-none">
        <Button
          type="button"
          class={`pointer-events-auto min-w-0 max-w-full min-w-0 rounded-md px-4xs py-5xs transition-colors focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-(--style-border-active) ${
            canResumeEditor()
              ? "cursor-pointer hover:style-surface-subtle"
              : "cursor-default"
          }`}
          onClick={() => {
            if (!canResumeEditor()) return;
            showEditorView();
          }}
          disabled={!canResumeEditor()}
        >
          <span class="block max-w-full truncate type-label style-text-muted">
            {(state.isLoading && <span>Processing</span>) || statusText()}
          </span>
        </Button>
      </div>

      <div>
        <div class="flex items-center justify-end gap-4xs">
          <ToolbarActions canExport={canExport()} runAction={runAction} />
        </div>
      </div>
    </header>
  );
};
