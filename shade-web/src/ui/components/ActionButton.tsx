import type { Component, JSX } from "solid-js";
import { Button } from "./Button";

const TOOLBAR_BUTTON_BASE_CLASS =
  "inline-flex h-7 items-center gap-4xs rounded-md px-3xs type-control transition-colors focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-(--style-border-active) disabled:opacity-45";
const TOOLBAR_BUTTON_PRIMARY_CLASS =
  "border-(--style-button-fill-base) bg-(--style-button-fill-base) text-(--style-button-text-base) enabled:hover:bg-(--style-button-hover-base)";
const TOOLBAR_BUTTON_SECONDARY_CLASS =
  "style-text-muted enabled:hover:style-border-active enabled:hover:style-surface-hover enabled:hover:style-text";

export const ActionButton: Component<{
  label: string;
  class?: string;
  icon: string;
  onClick?: () => void;
  disabled?: boolean;
  primary?: boolean;
}> = (props) => (
  <Button
    type="button"
    onClick={props.onClick}
    disabled={props.disabled}
    class={`${props.class ?? ""} ${TOOLBAR_BUTTON_BASE_CLASS} ${
      props.primary ? TOOLBAR_BUTTON_PRIMARY_CLASS : TOOLBAR_BUTTON_SECONDARY_CLASS
    }`}
  >
    <span class="inline-flex items-center justify-center" innerHTML={props.icon}></span>
    <span class="hidden sm:inline">{props.label}</span>
  </Button>
);
