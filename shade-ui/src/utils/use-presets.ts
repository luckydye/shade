import { createResource, createRoot, onCleanup, type InitializedResource } from "solid-js";
import { onChannelMessage } from "../bridge/channel";
import * as bridge from "../bridge/index";
import type { PresetInfo } from "../types";

export type MediaPresetStore = {
  presets: InitializedResource<PresetInfo[]>;
  refetch: () => Promise<void>;
  savePreset: (name: string) => Promise<void>;
  renamePreset: (oldName: string, newName: string) => Promise<void>;
  deletePreset: (name: string) => Promise<void>;
  savePresetFromJson: (name: string, json: string) => Promise<void>;
  serializeCurrentPreset: () => Promise<string>;
  getSnapshotPresetJson: (
    fingerprint: string | null,
    imagePath: string,
  ) => Promise<string | null>;
};

const mediaPresetStore = createRoot(() => {
  const [presets, { refetch }] = createResource(bridge.listPresets, {
    initialValue: [] as PresetInfo[],
  });

  const unsubscribePresetListChanged = onChannelMessage("preset_list_changed", () => {
    void refetch();
  });

  onCleanup(unsubscribePresetListChanged);

  return {
    presets,
    refetch: async () => {
      await refetch();
    },
    savePreset: bridge.savePreset,
    renamePreset: bridge.renamePreset,
    deletePreset: bridge.deletePreset,
    savePresetFromJson: bridge.savePresetFromJson,
    serializeCurrentPreset: bridge.serializeCurrentPreset,
    getSnapshotPresetJson: bridge.getSnapshotPresetJson,
  } satisfies MediaPresetStore;
});

export function usePresets() {
  return mediaPresetStore;
}
