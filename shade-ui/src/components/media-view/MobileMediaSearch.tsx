import type { Component, Setter } from "solid-js";

export const MobileMediaSearch: Component<{
  filenameFilter: string;
  setFilenameFilter: Setter<string>;
}> = (props) => (
  <div class="fixed bottom-[env(safe-area-inset-bottom)] left-0 right-0 hidden w-auto px-4xs pb-4xs touch-mobile:block">
    <input
      type="text"
      value={props.filenameFilter}
      onInput={(event) => props.setFilenameFilter(event.currentTarget.value)}
      class="h-8 w-full rounded-md border border-(--style-base-border) bg-(--style-input) px-4xs type-input text-(--style-base-text) outline-none transition-colors placeholder:text-(--style-base-text-faint) focus-visible:ring-1 focus-visible:ring-(--style-base-border-active) touch-mobile:h-10 touch-mobile:rounded-full touch-mobile:px-2xs touch-mobile:text-base"
      placeholder="Search names or tags"
      aria-label="Search names or tags"
    />
  </div>
);
