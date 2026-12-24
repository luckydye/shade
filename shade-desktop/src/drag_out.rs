//! Dragging grid and filmstrip tiles out of the app, to Finder, browsers and
//! other apps. Local files ride on gpui's own external drag. As soon as a
//! remote item (S3, peer, camera) is among them, a native macOS drag takes
//! over instead: each remote item starts downloading to a temp file when the
//! drag leaves the window, and its pasteboard item hands out that file's URL
//! once a drop target asks for it. File promises would spare the download
//! until the drop, but browsers don't accept them. Other platforms don't drag
//! remote items out.

use std::path::PathBuf;

use gpui::{App, Entity, ExternalDragPayload, FileDragPaths, Window};
use shade_app::media::MediaItem;

use shade_gpui::store::Store;

/// `external_drag_payload` resolver for the dragged tiles `keys`; called by
/// gpui when the drag leaves the window.
pub fn payload(
    store: &Entity<Store>,
    keys: &[String],
    window: &mut Window,
    cx: &mut App,
) -> Option<ExternalDragPayload> {
    let state = store.read(cx);
    let items: Vec<MediaItem> = keys
        .iter()
        .filter_map(|key| state.item_by_key(key).cloned())
        .collect();
    let local: Option<Vec<PathBuf>> = items
        .iter()
        .map(|item| item.local_file_path().map(PathBuf::from))
        .collect();
    if let Some(paths) = local {
        return (!paths.is_empty()).then(|| {
            ExternalDragPayload::Files(FileDragPaths::new(
                paths.into_iter().map(|path| (path, false)),
            ))
        });
    }
    #[cfg(target_os = "macos")]
    if let Err(error) = remote::start(store, items, window, cx) {
        store.update(cx, |s, cx| {
            s.set_status(format!("Drag out failed: {error}"), cx)
        });
    }
    #[cfg(not(target_os = "macos"))]
    let _ = window;
    None
}

#[cfg(target_os = "macos")]
mod remote {
    use std::path::{Path, PathBuf};
    use std::time::{SystemTime, UNIX_EPOCH};

    use futures::channel::mpsc::{unbounded, UnboundedSender};
    use futures::future::{BoxFuture, Shared};
    use futures::{FutureExt, StreamExt};
    use gpui::{App, Entity, Window};
    use objc2::rc::Retained;
    use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
    use objc2::{define_class, msg_send, AnyThread, DefinedClass, MainThreadMarker};
    use objc2_app_kit::{
        NSApp, NSDraggingItem, NSDraggingSession, NSEventType, NSImage,
        NSImageNameMultipleDocuments, NSPasteboard, NSPasteboardItem,
        NSPasteboardItemDataProvider, NSPasteboardType, NSPasteboardTypeFileURL,
        NSPasteboardWriting,
    };
    use objc2_foundation::{NSArray, NSPoint, NSRect, NSSize, NSURL};
    use shade_app::media::MediaItem;

    use shade_gpui::store::Store;

    /// The temp file a remote item is being downloaded to, or why it failed.
    pub type Download = Shared<BoxFuture<'static, Result<PathBuf, String>>>;

    pub struct ProviderIvars {
        pub name: String,
        pub download: Download,
        /// Failed downloads, shown as toasts by the task `start` spawns.
        pub failures: UnboundedSender<String>,
    }

    define_class!(
        // AppKit asks on the main thread, while the drag runs.
        #[unsafe(super(NSObject))]
        #[name = "ShadeDragOutProvider"]
        #[ivars = ProviderIvars]
        pub struct FileUrlProvider;

        unsafe impl NSObjectProtocol for FileUrlProvider {}

        unsafe impl NSPasteboardItemDataProvider for FileUrlProvider {
            /// Waits for the download, which runs on the core runtime, so a
            /// drop target asking before it finished holds the drag until then.
            #[unsafe(method(pasteboard:item:provideDataForType:))]
            fn provide(
                &self,
                _pasteboard: Option<&NSPasteboard>,
                item: &NSPasteboardItem,
                kind: &NSPasteboardType,
            ) {
                match futures::executor::block_on(self.ivars().download.clone()) {
                    Ok(path) => {
                        let url = NSURL::from_file_path(&path)
                            .expect("temp directory paths are absolute");
                        let string =
                            url.absoluteString().expect("file URLs have a string");
                        item.setString_forType(&string, kind);
                    }
                    Err(message) => {
                        // The receiver is gone only while the app quits.
                        let _ = self
                            .ivars()
                            .failures
                            .unbounded_send(format!("{}: {message}", self.ivars().name));
                    }
                }
            }
        }
    );

    impl FileUrlProvider {
        pub fn new(ivars: ProviderIvars) -> Retained<Self> {
            let this = Self::alloc().set_ivars(ivars);
            unsafe { msg_send![super(this), init] }
        }
    }

    /// Download `item` to its own directory under `drag` (named by the
    /// item's `index` in the drag), keeping its file name for the receiver.
    pub fn download(
        store: &Entity<Store>,
        item: &MediaItem,
        drag: &Path,
        index: usize,
        cx: &App,
    ) -> Download {
        let path = drag.join(index.to_string()).join(&item.name);
        let item = item.clone();
        store
            .read(cx)
            .core
            .spawn(|app| async move {
                let bytes = app.load_media_bytes(&item).await?;
                let directory = path.parent().expect("item paths have a directory");
                std::fs::create_dir_all(directory)
                    .and_then(|()| std::fs::write(&path, bytes))
                    .map_err(|error| format!("{}: {error}", path.display()))?;
                Ok(path)
            })
            .map(|result| result.map_err(|error| error.to_string()))
            .boxed()
            .shared()
    }

    /// Start a native drag of `items` from the current mouse-dragged event and
    /// end gpui's in-app drag, which AppKit's drag session replaces.
    pub fn start(
        store: &Entity<Store>,
        items: Vec<MediaItem>,
        window: &mut Window,
        cx: &mut App,
    ) -> shade_app::Result<()> {
        let mtm = MainThreadMarker::new().expect("gpui starts drags on the main thread");
        let event = NSApp(mtm).currentEvent().ok_or("no current mouse event")?;
        if event.r#type() != NSEventType::LeftMouseDragged {
            return Err(format!("drag started from a {:?} event", event.r#type()).into());
        }
        let ns_window = event.window(mtm).ok_or("the drag event has no window")?;
        let view = ns_window
            .contentView()
            .ok_or("the window has no content view")?;
        let location = view.convertPoint_fromView(event.locationInWindow(), None);
        let frame = NSRect::new(
            NSPoint::new(location.x - 16., location.y - 16.),
            NSSize::new(32., 32.),
        );
        let icon = NSImage::imageNamed(unsafe { NSImageNameMultipleDocuments })
            .ok_or("missing drag icon")?;
        let started = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("the clock is past the epoch")
            .as_nanos();
        let drag = std::env::temp_dir()
            .join("shade-drag-out")
            .join(started.to_string());
        let file_url = unsafe { NSPasteboardTypeFileURL };
        let (failures, mut failed) = unbounded();
        let dragging_items: Vec<Retained<NSDraggingItem>> = items
            .iter()
            .enumerate()
            .map(|(index, item)| {
                let writer: Retained<ProtocolObject<dyn NSPasteboardWriting>> = match item
                    .local_file_path()
                {
                    Some(path) => ProtocolObject::from_retained(
                        NSURL::from_file_path(path).expect("library paths are absolute"),
                    ),
                    None => {
                        let provider = FileUrlProvider::new(ProviderIvars {
                            name: item.name.clone(),
                            download: download(store, item, &drag, index, cx),
                            failures: failures.clone(),
                        });
                        let pasteboard_item = NSPasteboardItem::new();
                        // The item retains its data provider until AppKit
                        // releases the item at the end of the drag.
                        let accepted = pasteboard_item.setDataProvider_forTypes(
                            ProtocolObject::from_ref(&*provider),
                            &NSArray::from_slice(&[file_url]),
                        );
                        assert!(accepted, "a fresh pasteboard item takes a provider");
                        ProtocolObject::from_retained(pasteboard_item)
                    }
                };
                let dragging_item = NSDraggingItem::initWithPasteboardWriter(
                    NSDraggingItem::alloc(),
                    &writer,
                );
                unsafe { dragging_item.setDraggingFrame_contents(frame, Some(&icon)) };
                dragging_item
            })
            .collect();
        drop(failures);
        // gpui's window is the dragging source (as for gpui's own file
        // drags), so its session-end bookkeeping runs as usual.
        let session: Option<Retained<NSDraggingSession>> = unsafe {
            msg_send![
                &*view,
                beginDraggingSessionWithItems: &*NSArray::from_retained_slice(&dragging_items),
                event: &*event,
                source: &*ns_window
            ]
        };
        session.ok_or("AppKit refused to start the drag")?;
        cx.stop_active_drag(window);
        let store = store.clone();
        // Ends once every provider (and its sender) is released.
        cx.spawn(async move |cx| {
            while let Some(message) = failed.next().await {
                store.update(cx, |s, cx| {
                    s.set_status(format!("Drag out failed: {message}"), cx)
                });
            }
        })
        .detach();
        Ok(())
    }
}
