//! Native promised-file drag-out.
//!
//! Lets the user drag media tiles out of the app into Finder / other apps even
//! when the bytes aren't on disk yet (S3-backed items). We start a native macOS
//! dragging session backed by `NSFilePromiseProvider`s; the OS only asks us to
//! materialize each file when the drag is actually dropped, at which point we
//! download (S3) or copy (local) the original into the destination the OS hands
//! us. This is the same mechanism Finder/Photos use for lazy file drags.
//!
//! Only compiled on macOS; other platforms get a stub that reports it's
//! unsupported (callers fall back to the plugin-based path for local files).

use serde::Deserialize;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PromiseDragItem {
    /// Media path: a real filesystem path or an `s3://…` locator.
    pub path: String,
    /// Filename to present to the drop receiver.
    pub filename: String,
}

#[cfg(target_os = "macos")]
#[tauri::command]
pub async fn start_promise_drag(
    window: tauri::WebviewWindow,
    items: Vec<PromiseDragItem>,
) -> Result<(), String> {
    macos::start(window, items)
}

#[cfg(not(target_os = "macos"))]
#[tauri::command]
pub async fn start_promise_drag(
    _window: tauri::WebviewWindow,
    _items: Vec<PromiseDragItem>,
) -> Result<(), String> {
    Err("native promised-file drag-out is only supported on macOS".to_string())
}

#[cfg(target_os = "macos")]
mod macos {
    use super::PromiseDragItem;
    use crate::image_loaders::load_s3_image_from_tauri;
    use block2::DynBlock;
    use objc2::rc::Retained;
    use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
    use objc2::{
        define_class, msg_send, AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly,
    };
    use objc2_app_kit::{
        NSApp, NSDraggingContext, NSDraggingItem, NSDraggingSession, NSDraggingSource, NSEvent,
        NSEventModifierFlags, NSEventType, NSFilePromiseProvider, NSFilePromiseProviderDelegate,
        NSImage, NSView,
    };
    use objc2_foundation::{
        NSError, NSMutableArray, NSOperationQueue, NSPoint, NSRect, NSSize, NSString, NSURL,
    };

    // ── File promise delegate ───────────────────────────────────────────
    // Used cross-thread: AppKit calls `fileNameForType` / `operationQueueFor…`
    // on the main thread, then `writePromiseToURL` on the queue we hand back.

    struct PromiseDelegateIvars {
        path: String,
        filename: String,
    }

    define_class!(
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[name = "ShadeFilePromiseDelegate"]
        #[ivars = PromiseDelegateIvars]
        struct FilePromiseDelegate;

        unsafe impl NSObjectProtocol for FilePromiseDelegate {}

        unsafe impl NSFilePromiseProviderDelegate for FilePromiseDelegate {
            #[unsafe(method_id(filePromiseProvider:fileNameForType:))]
            fn file_name_for_type(
                &self,
                _provider: &NSFilePromiseProvider,
                _file_type: &NSString,
            ) -> Retained<NSString> {
                NSString::from_str(&self.ivars().filename)
            }

            #[unsafe(method_id(operationQueueForFilePromiseProvider:))]
            fn operation_queue(
                &self,
                _provider: &NSFilePromiseProvider,
            ) -> Retained<NSOperationQueue> {
                // Background queue so the (blocking) download doesn't freeze the UI.
                NSOperationQueue::new()
            }

            #[unsafe(method(filePromiseProvider:writePromiseToURL:completionHandler:))]
            fn write_promise(
                &self,
                _provider: &NSFilePromiseProvider,
                url: &NSURL,
                completion: &DynBlock<dyn Fn(*mut NSError)>,
            ) {
                let ivars = self.ivars();
                let result = materialize(&ivars.path, url);
                match result {
                    Ok(()) => completion.call((std::ptr::null_mut(),)),
                    Err(message) => {
                        log::error!("promised-file drag write failed: {message}");
                        let error = unsafe {
                            NSError::errorWithDomain_code_userInfo(
                                &NSString::from_str("ShadeDragError"),
                                1,
                                None,
                            )
                        };
                        completion.call((Retained::into_raw(error),));
                    }
                }
            }
        }
    );

    impl FilePromiseDelegate {
        fn new(path: String, filename: String, mtm: MainThreadMarker) -> Retained<Self> {
            let this = Self::alloc(mtm).set_ivars(PromiseDelegateIvars { path, filename });
            unsafe { msg_send![super(this), init] }
        }
    }

    fn materialize(path: &str, url: &NSURL) -> Result<(), String> {
        let dest = url
            .path()
            .map(|p| p.to_string())
            .ok_or_else(|| "drop destination URL has no path".to_string())?;
        if path.starts_with("s3://") {
            let bytes = tauri::async_runtime::block_on(load_s3_image_from_tauri(path))?;
            std::fs::write(&dest, bytes).map_err(|e| e.to_string())
        } else if path.starts_with("ccapi://") {
            Err("camera-backed items cannot be dragged out".to_string())
        } else {
            std::fs::copy(path, &dest)
                .map(|_| ())
                .map_err(|e| e.to_string())
        }
    }

    // ── Dragging source ─────────────────────────────────────────────────
    // Retained by the session for its lifetime; holds the promise delegates
    // alive (the providers reference them weakly).

    struct DragSourceIvars {
        _delegates: Vec<Retained<FilePromiseDelegate>>,
    }

    define_class!(
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[name = "ShadeDragSource"]
        #[ivars = DragSourceIvars]
        struct DragSource;

        unsafe impl NSObjectProtocol for DragSource {}

        unsafe impl NSDraggingSource for DragSource {
            #[unsafe(method(draggingSession:sourceOperationMaskForDraggingContext:))]
            unsafe fn source_operation_mask(
                &self,
                _session: &NSDraggingSession,
                _context: NSDraggingContext,
            ) -> objc2_app_kit::NSDragOperation {
                objc2_app_kit::NSDragOperation::Copy
            }
        }
    );

    impl DragSource {
        fn new(
            delegates: Vec<Retained<FilePromiseDelegate>>,
            mtm: MainThreadMarker,
        ) -> Retained<Self> {
            let this = Self::alloc(mtm).set_ivars(DragSourceIvars {
                _delegates: delegates,
            });
            unsafe { msg_send![super(this), init] }
        }
    }

    fn file_type_for(filename: &str) -> &'static str {
        match filename.rsplit('.').next().map(|e| e.to_ascii_lowercase()) {
            Some(ext) => match ext.as_str() {
                "jpg" | "jpeg" => "public.jpeg",
                "png" => "public.png",
                "tif" | "tiff" => "public.tiff",
                "heic" => "public.heic",
                "webp" => "org.webmproject.webp",
                "gif" => "com.compuserve.gif",
                "dng" => "com.adobe.raw-image",
                _ => "public.data",
            },
            None => "public.data",
        }
    }

    pub fn start(window: tauri::WebviewWindow, items: Vec<PromiseDragItem>) -> Result<(), String> {
        if items.is_empty() {
            return Err("no items to drag".to_string());
        }
        let ns_window_ptr = window.ns_window().map_err(|e| e.to_string())?;
        if ns_window_ptr.is_null() {
            return Err("window has no native handle".to_string());
        }

        // Raw pointers aren't `Send`; carry the address across to the main thread.
        let ns_window_addr = ns_window_ptr as usize;
        let (tx, rx) = std::sync::mpsc::channel::<Result<(), String>>();
        window
            .run_on_main_thread(move || {
                let result =
                    unsafe { begin_drag(ns_window_addr as *mut std::ffi::c_void, &items) };
                let _ = tx.send(result);
            })
            .map_err(|e| e.to_string())?;
        rx.recv().map_err(|e| e.to_string())?
    }

    unsafe fn begin_drag(
        ns_window_ptr: *mut std::ffi::c_void,
        items: &[PromiseDragItem],
    ) -> Result<(), String> {
        let mtm = MainThreadMarker::new().ok_or("not on the main thread")?;
        let ns_window: &objc2_app_kit::NSWindow = &*(ns_window_ptr as *const objc2_app_kit::NSWindow);
        let content_view = ns_window
            .contentView()
            .ok_or("window has no content view")?;

        let position: NSPoint = ns_window.mouseLocationOutsideOfEventStream();

        // A small blank drag image (per-item file icons are provided by the OS).
        let image = NSImage::initWithSize(NSImage::alloc(), NSSize::new(48.0, 48.0));
        let image_size = image.size();
        let image_rect = NSRect::new(
            NSPoint::new(
                position.x - image_size.width / 2.0,
                position.y - image_size.height / 2.0,
            ),
            image_size,
        );

        let dragging_items = NSMutableArray::new();
        let mut delegates: Vec<Retained<FilePromiseDelegate>> = Vec::with_capacity(items.len());
        for item in items {
            let delegate = FilePromiseDelegate::new(item.path.clone(), item.filename.clone(), mtm);
            let file_type = NSString::from_str(file_type_for(&item.filename));
            let provider = NSFilePromiseProvider::initWithFileType_delegate(
                NSFilePromiseProvider::alloc(),
                &file_type,
                ProtocolObject::from_ref(&*delegate),
            );
            let dragging_item = NSDraggingItem::initWithPasteboardWriter(
                NSDraggingItem::alloc(),
                &ProtocolObject::from_retained(provider),
            );
            dragging_item.setDraggingFrame_contents(image_rect, Some(&*image));
            dragging_items.addObject(&*dragging_item);
            delegates.push(delegate);
        }

        let timestamp = NSApp(mtm).currentEvent().map(|e| e.timestamp()).unwrap_or(0.0);
        let drag_event = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
            NSEventType::LeftMouseDragged,
            position,
            NSEventModifierFlags::empty(),
            timestamp,
            ns_window.windowNumber(),
            None,
            0,
            1,
            1.0,
        )
        .ok_or("failed to synthesize drag event")?;

        let source = DragSource::new(delegates, mtm);
        content_view.beginDraggingSessionWithItems_event_source(
            &dragging_items,
            &drag_event,
            &ProtocolObject::<dyn NSDraggingSource>::from_retained(source),
        );
        Ok(())
    }
}
