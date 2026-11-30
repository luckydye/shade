//! Dragging grid tiles out of the app, to Finder and other apps. Local files
//! ride on gpui's own external drag. As soon as a remote item (S3, peer,
//! camera) is among them, a native macOS drag with `NSFilePromiseProvider`s
//! takes over instead: the bytes are fetched only once the drop target asks
//! for the file. Other platforms don't drag remote items out.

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
    if let Err(error) = promise::start(store, items, window, cx) {
        store.update(cx, |s, cx| {
            s.set_status(format!("Drag out failed: {error}"), cx)
        });
    }
    #[cfg(not(target_os = "macos"))]
    let _ = window;
    None
}

#[cfg(target_os = "macos")]
mod promise {
    use std::sync::Arc;

    use block2::DynBlock;
    use futures::channel::mpsc::{unbounded, UnboundedSender};
    use futures::StreamExt;
    use gpui::{App, Entity, Window};
    use objc2::rc::Retained;
    use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
    use objc2::{define_class, msg_send, AnyThread, DefinedClass, MainThreadMarker};
    use objc2_app_kit::{
        NSApp, NSDraggingItem, NSDraggingSession, NSEventType, NSFilePromiseProvider,
        NSFilePromiseProviderDelegate, NSImage, NSImageNameMultipleDocuments,
        NSPasteboardWriting,
    };
    use objc2_foundation::{
        NSArray, NSError, NSOperationQueue, NSPoint, NSRect, NSSize, NSString, NSURL,
    };
    use shade_app::media::MediaItem;

    use shade_gpui::core::Core;
    use shade_gpui::store::Store;

    pub struct PromiseIvars {
        pub item: MediaItem,
        pub core: Arc<Core>,
        /// Failed writes, shown as toasts by the task `start` spawns.
        pub failures: UnboundedSender<String>,
    }

    define_class!(
        // AppKit calls `writePromiseToURL` on the queue returned below, not
        // on the main thread.
        #[unsafe(super(NSObject))]
        #[name = "ShadeFilePromiseDelegate"]
        #[ivars = PromiseIvars]
        pub struct PromiseDelegate;

        unsafe impl NSObjectProtocol for PromiseDelegate {}

        unsafe impl NSFilePromiseProviderDelegate for PromiseDelegate {
            #[unsafe(method_id(filePromiseProvider:fileNameForType:))]
            fn file_name(
                &self,
                _provider: &NSFilePromiseProvider,
                _file_type: &NSString,
            ) -> Retained<NSString> {
                NSString::from_str(&self.ivars().item.name)
            }

            /// A queue per promise, so several dropped items download in
            /// parallel and none of them blocks the main thread.
            #[unsafe(method_id(operationQueueForFilePromiseProvider:))]
            fn operation_queue(
                &self,
                _provider: &NSFilePromiseProvider,
            ) -> Retained<NSOperationQueue> {
                NSOperationQueue::new()
            }

            #[unsafe(method(filePromiseProvider:writePromiseToURL:completionHandler:))]
            fn write_promise(
                &self,
                _provider: &NSFilePromiseProvider,
                url: &NSURL,
                completion: &DynBlock<dyn Fn(*mut NSError)>,
            ) {
                match self.write(url) {
                    Ok(()) => completion.call((std::ptr::null_mut(),)),
                    Err(message) => {
                        // The receiver is gone only while the app quits.
                        let _ = self.ivars().failures.unbounded_send(format!(
                            "{}: {message}",
                            self.ivars().item.name
                        ));
                        let error = NSError::new(1, &NSString::from_str("ShadeDragOut"));
                        completion.call((Retained::as_ptr(&error).cast_mut(),));
                    }
                }
            }
        }
    );

    impl PromiseDelegate {
        pub fn new(ivars: PromiseIvars) -> Retained<Self> {
            let this = Self::alloc().set_ivars(ivars);
            unsafe { msg_send![super(this), init] }
        }

        /// Fetch the item on the core runtime and write it to `url`. Blocks
        /// the promise's own operation queue until done.
        pub fn write(&self, url: &NSURL) -> shade_app::Result<()> {
            let destination = url
                .to_file_path()
                .ok_or("drop destination is not a file URL")?;
            let item = self.ivars().item.clone();
            let bytes = futures::executor::block_on(
                self.ivars()
                    .core
                    .spawn(|app| async move { app.load_media_bytes(&item).await }),
            )?;
            std::fs::write(&destination, bytes)
                .map_err(|error| format!("{}: {error}", destination.display()).into())
        }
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
        let core = store.read(cx).core.clone();
        let (failures, mut failed) = unbounded();
        let dragging_items: Vec<Retained<NSDraggingItem>> = items
            .into_iter()
            .map(|item| {
                let writer: Retained<ProtocolObject<dyn NSPasteboardWriting>> = match item
                    .local_file_path()
                {
                    Some(path) => ProtocolObject::from_retained(
                        NSURL::from_file_path(path).expect("library paths are absolute"),
                    ),
                    None => {
                        let delegate = PromiseDelegate::new(PromiseIvars {
                            item,
                            core: core.clone(),
                            failures: failures.clone(),
                        });
                        let provider = NSFilePromiseProvider::initWithFileType_delegate(
                            NSFilePromiseProvider::alloc(),
                            &NSString::from_str("public.data"),
                            ProtocolObject::from_ref(&*delegate),
                        );
                        // The provider holds its delegate weakly; `userInfo`
                        // keeps it alive as long as AppKit keeps the provider.
                        unsafe { provider.setUserInfo(Some(&delegate)) };
                        ProtocolObject::from_retained(provider)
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
        // Ends once every promise delegate (and its sender) is released.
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
