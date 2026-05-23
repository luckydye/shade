import * as bridge from "../bridge/index";
import {
  getArtboardTiles,
  nextGeneration,
  type RenderedTile as PushedRenderedTile,
  subscribeTiles,
} from "../bridge/preview";
import { onChannelMessage } from "../bridge/channel";
import { getTransport } from "../bridge/transport";
import type {
  ArtboardViewport,
  PreviewFrame,
  PreviewQuality,
  SharedPicture,
} from "../types";

export type {
  ArtboardViewport,
  PreviewFrame,
  PreviewQuality,
  PushedRenderedTile,
  SharedPicture,
};

function sendPreviewViewports(args: {
  generation: number;
  quality: PreviewQuality;
  viewports: ArtboardViewport[];
  use_float16: boolean;
}) {
  getTransport().sendPreviewViewports(args);
}

export function useImageBridge() {
  return {
    renderPreview: bridge.renderPreview,
    openImage: bridge.openImage,
    prepareImageOpen: bridge.prepareImageOpen,
    openImageFile: bridge.openImageFile,
    openPeerImage: bridge.openPeerImage,
    restoreCurrentBrowserSnapshot: bridge.restoreCurrentBrowserSnapshot,
    exportImage: bridge.exportImage,
    pickExportTarget: bridge.pickExportTarget,
    setMediaRating: bridge.setMediaRating,
    onImageOpenPhase,
    getArtboardTiles,
    nextGeneration,
    subscribeTiles,
    sendPreviewViewports,
  };
}

/** Subscribe to `image_open_phase` events for the duration of one open operation.
 * Returns the unsubscribe function. */
export function onImageOpenPhase(handler: (phase: string) => void): () => void {
  return onChannelMessage("image_open_phase", (msg) => handler(msg.phase));
}

