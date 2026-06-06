import { Show } from "solid-js";
import { Portal } from "solid-js/web";
import { toastMessage } from "../utils/toast";

export function Toast() {
  return (
    <Portal>
      <div class="pointer-events-none fixed inset-x-0 top-4 z-[9999] flex justify-center">
        <Show when={toastMessage()}>
          {(message) => (
            <div class="rounded-lg style-surface-header px-2xs py-4xs text-sm font-medium style-text shadow-toast">
              {message()}
            </div>
          )}
        </Show>
      </div>
    </Portal>
  );
}
