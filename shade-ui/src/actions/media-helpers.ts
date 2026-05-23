import type { ActionContext } from "../utils/actions";

export function mediaLibrarySelected(ctx: ActionContext): boolean {
  return ctx.currentView === "media" && ctx.selectedLibraryId !== null;
}
