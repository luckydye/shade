import {
  createEffect,
  createMemo,
  createResource,
  createRoot,
  createSignal,
  on,
  onCleanup,
} from "solid-js";
import { onChannelMessage } from "../bridge/channel";
import * as bridge from "../bridge/index";
import { mediaLibraryStore } from "./media-library-store";
import { mediaUiStore } from "./media-ui-store";

export const mediaCollectionsStore = createRoot(() => {
  const [selectedCollectionId, setSelectedCollectionId] = createSignal<string | null>(
    null,
  );

  const [collectionList, { refetch: refetchCollections }] = createResource(
    mediaLibraryStore.selectedLibraryId,
    (libraryId) =>
      libraryId ? bridge.listCollections(libraryId) : Promise.resolve([]),
  );
  const [collectionItemList, { refetch: refetchCollectionItems }] = createResource(
    selectedCollectionId,
    (collectionId) =>
      collectionId ? bridge.listCollectionItems(collectionId) : Promise.resolve([]),
  );

  const unsubscribeCollectionListChanged = onChannelMessage(
    "collection_list_changed",
    () => {
      void refetchCollections();
    },
  );
  const unsubscribeCollectionCreated = onChannelMessage("collection_created", () => {
    void refetchCollections();
  });
  const unsubscribeCollectionChanged = onChannelMessage("collection_changed", (msg) => {
    if (msg.collection_id === selectedCollectionId()) {
      void refetchCollectionItems();
    }
  });

  onCleanup(() => {
    unsubscribeCollectionListChanged();
    unsubscribeCollectionCreated();
    unsubscribeCollectionChanged();
  });

  const collections = () => collectionList() ?? [];
  const collectionItemPaths = createMemo(
    () => new Set((collectionItemList() ?? []).map((item) => item.fingerprint)),
  );
  const refreshCollections = async () => {
    await refetchCollections();
  };
  const refreshCollectionItems = async () => {
    await refetchCollectionItems();
  };

  async function handleCreateCollection() {
    const libraryId = mediaLibraryStore.selectedLibraryId();
    if (!libraryId) return;
    const collection = await bridge.createCollection(libraryId, "Untitled");
    await refreshCollections();
    setSelectedCollectionId(collection.id);
  }

  async function handleRenameCollection(id: string, name: string) {
    await bridge.renameCollection(id, name);
    await refreshCollections();
  }

  async function handleDeleteCollection(id: string) {
    await bridge.deleteCollection(id);
    if (selectedCollectionId() === id) {
      setSelectedCollectionId(null);
    }
    await refreshCollections();
  }

  async function handleAddToCollection(collectionId: string, fingerprints: string[]) {
    if (fingerprints.length === 0) return;
    await bridge.addToCollection(collectionId, fingerprints);
    mediaUiStore.setShowAddToCollectionMenu(false);
    if (selectedCollectionId() === collectionId) {
      await refreshCollectionItems();
    }
    await refreshCollections();
  }

  async function handleRemoveFromCollection(fingerprints: string[]) {
    const collectionId = selectedCollectionId();
    if (!collectionId || fingerprints.length === 0) return;
    await bridge.removeFromCollection(collectionId, fingerprints);
    await refreshCollectionItems();
    await refreshCollections();
  }

  async function handleCreateAndAddToCollection(fingerprints: string[]) {
    const libraryId = mediaLibraryStore.selectedLibraryId();
    if (!libraryId) return;
    const collection = await bridge.createCollection(libraryId, "Untitled");
    await refreshCollections();
    await handleAddToCollection(collection.id, fingerprints);
  }

  createEffect(
    on(mediaLibraryStore.selectedLibraryId, () => {
      setSelectedCollectionId(null);
    }),
  );

  return {
    collections,
    selectedCollectionId,
    setSelectedCollectionId,
    collectionItemPaths,
    refreshCollections,
    refreshCollectionItems,
    handleCreateCollection,
    handleRenameCollection,
    handleDeleteCollection,
    handleAddToCollection,
    handleRemoveFromCollection,
    handleCreateAndAddToCollection,
  };
});
