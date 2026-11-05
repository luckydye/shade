//! Native drag-out of media tiles.
//!
//! Tiles are dragged out of the app via a native macOS dragging session so they
//! can land in Finder / other apps. Local files are referenced directly; remote
//! (S3) items use `NSFilePromiseProvider`s that materialize the bytes lazily on
//! drop. The dragging *source* also streams the cursor position (converted to
//! webview coordinates) back over a channel, so the frontend can highlight and
//! drop onto sidebar collections — the webview itself receives no events while a
//! native drag is in flight.
//!
//! macOS only; other platforms get a stub.

use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TileDragItem {
    /// Media path: a real filesystem path or an `s3://…` locator.
    pub path: String,
    /// Filename presented to the drop receiver.
    pub filename: String,
}

/// Cursor updates streamed to the frontend during the drag, in webview client
/// (CSS) coordinates.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DragPositionEvent {
    pub phase: &'static str, // "move" | "end"
    pub x: f64,
    pub y: f64,
    pub dropped: bool,
}

#[cfg(target_os = "macos")]
#[tauri::command]
pub async fn start_tile_drag(
    window: tauri::WebviewWindow,
    items: Vec<TileDragItem>,
    on_position: tauri::ipc::Channel<DragPositionEvent>,
) -> Result<(), String> {
    macos::start(window, items, on_position)
}

#[cfg(not(target_os = "macos"))]
#[tauri::command]
pub async fn start_tile_drag(
    _window: tauri::WebviewWindow,
    _items: Vec<TileDragItem>,
    _on_position: tauri::ipc::Channel<DragPositionEvent>,
) -> Result<(), String> {
    Err("native tile drag-out is only supported on macOS".to_string())
}

#[cfg(target_os = "macos")]
mod macos {
    use super::{DragPositionEvent, TileDragItem};
    use block2::DynBlock;
    use objc2::rc::Retained;
    use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
    use objc2::{
        define_class, msg_send, AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly,
    };
    use objc2_app_kit::{
        NSDragOperation, NSDraggingContext, NSDraggingItem, NSDraggingSession,
        NSDraggingSource, NSEvent, NSEventModifierFlags, NSEventType,
        NSFilePromiseProvider, NSFilePromiseProviderDelegate, NSImage,
        NSPasteboardWriting, NSView,
    };
    use objc2_foundation::{
        NSError, NSMutableArray, NSOperationQueue, NSPoint, NSRect, NSSize, NSString,
        NSURL,
    };
    use shade_app::App;
    use std::sync::Arc;
    use tauri::ipc::Channel;
    use tauri::Manager;

    fn is_remote(path: &str) -> bool {
        path.starts_with("s3://")
    }

    // ── File promise delegate (remote items) ────────────────────────────

    struct PromiseDelegateIvars {
        path: String,
        filename: String,
        app: Arc<App>,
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
                match materialize(&ivars.app, &ivars.path, url) {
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
        fn new(
            path: String,
            filename: String,
            app: Arc<App>,
            mtm: MainThreadMarker,
        ) -> Retained<Self> {
            let this = Self::alloc(mtm).set_ivars(PromiseDelegateIvars {
                path,
                filename,
                app,
            });
            unsafe { msg_send![super(this), init] }
        }
    }

    fn materialize(app: &App, path: &str, url: &NSURL) -> Result<(), String> {
        let dest = url
            .path()
            .map(|p| p.to_string())
            .ok_or_else(|| "drop destination URL has no path".to_string())?;
        let bytes = tauri::async_runtime::block_on(app.load_s3_image(path))?;
        std::fs::write(&dest, bytes).map_err(|e| e.to_string())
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

    // ── Dragging source: keeps delegates alive + streams cursor position ──

    struct DragSourceIvars {
        _delegates: Vec<Retained<FilePromiseDelegate>>,
        channel: Channel<DragPositionEvent>,
        view: Retained<NSView>,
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
            ) -> NSDragOperation {
                NSDragOperation::Copy
            }

            #[unsafe(method(draggingSession:movedToPoint:))]
            unsafe fn moved_to_point(
                &self,
                _session: &NSDraggingSession,
                screen_point: NSPoint,
            ) {
                self.emit("move", screen_point, false);
            }

            #[unsafe(method(draggingSession:endedAtPoint:operation:))]
            unsafe fn ended_at_point(
                &self,
                _session: &NSDraggingSession,
                screen_point: NSPoint,
                operation: NSDragOperation,
            ) {
                self.emit("end", screen_point, operation != NSDragOperation::None);
            }
        }
    );

    impl DragSource {
        fn new(
            delegates: Vec<Retained<FilePromiseDelegate>>,
            channel: Channel<DragPositionEvent>,
            view: Retained<NSView>,
            mtm: MainThreadMarker,
        ) -> Retained<Self> {
            let this = Self::alloc(mtm).set_ivars(DragSourceIvars {
                _delegates: delegates,
                channel,
                view,
            });
            unsafe { msg_send![super(this), init] }
        }

        fn emit(&self, phase: &'static str, screen_point: NSPoint, dropped: bool) {
            let ivars = self.ivars();
            let (x, y) = match screen_to_client(&ivars.view, screen_point) {
                Some(p) => p,
                None => return,
            };
            let _ = ivars.channel.send(DragPositionEvent {
                phase,
                x,
                y,
                dropped,
            });
        }
    }

    /// Screen coordinates (points, bottom-left origin) → webview client (CSS,
    /// top-left origin) coordinates, matching `document.elementFromPoint`.
    fn screen_to_client(view: &NSView, screen_point: NSPoint) -> Option<(f64, f64)> {
        let window = view.window()?;
        let window_point = window.convertPointFromScreen(screen_point);
        let view_point = view.convertPoint_fromView(window_point, None);
        let y = if view.isFlipped() {
            view_point.y
        } else {
            view.bounds().size.height - view_point.y
        };
        Some((view_point.x, y))
    }

    pub fn start(
        window: tauri::WebviewWindow,
        items: Vec<TileDragItem>,
        on_position: Channel<DragPositionEvent>,
    ) -> Result<(), String> {
        if items.is_empty() {
            return Err("no items to drag".to_string());
        }
        let app = window.state::<crate::AppState>().0.clone();
        window
            .with_webview(move |webview| {
                // Runs on the main thread; `inner()` is the WKWebView (an NSView).
                let view_ptr = webview.inner() as *mut NSView;
                let view = unsafe { Retained::retain(view_ptr) };
                if let (Some(view), Some(mtm)) = (view, MainThreadMarker::new()) {
                    unsafe { begin_drag(view, &items, on_position, app, mtm) };
                }
            })
            .map_err(|e| e.to_string())
    }

    unsafe fn begin_drag(
        view: Retained<NSView>,
        items: &[TileDragItem],
        on_position: Channel<DragPositionEvent>,
        app: Arc<App>,
        mtm: MainThreadMarker,
    ) {
        let window = match view.window() {
            Some(w) => w,
            None => return,
        };
        let position: NSPoint = window.mouseLocationOutsideOfEventStream();
        let image = drag_image(items, mtm);
        let image_size = image.size();
        let image_rect = NSRect::new(
            NSPoint::new(
                position.x - image_size.width / 2.0,
                position.y - image_size.height / 2.0,
            ),
            image_size,
        );

        let dragging_items = NSMutableArray::new();
        let mut delegates: Vec<Retained<FilePromiseDelegate>> = Vec::new();
        for item in items {
            let writer: Retained<ProtocolObject<dyn NSPasteboardWriting>> =
                if is_remote(&item.path) {
                    let delegate = FilePromiseDelegate::new(
                        item.path.clone(),
                        item.filename.clone(),
                        app.clone(),
                        mtm,
                    );
                    let file_type = NSString::from_str(file_type_for(&item.filename));
                    let provider = NSFilePromiseProvider::initWithFileType_delegate(
                        NSFilePromiseProvider::alloc(),
                        &file_type,
                        ProtocolObject::from_ref(&*delegate),
                    );
                    delegates.push(delegate);
                    ProtocolObject::from_retained(provider)
                } else {
                    let url = NSURL::fileURLWithPath_isDirectory(
                        &NSString::from_str(&item.path),
                        false,
                    );
                    ProtocolObject::from_retained(url)
                };
            let dragging_item = NSDraggingItem::initWithPasteboardWriter(
                NSDraggingItem::alloc(),
                &writer,
            );
            dragging_item.setDraggingFrame_contents(image_rect, Some(&*image));
            dragging_items.addObject(&*dragging_item);
        }

        let timestamp = objc2_app_kit::NSApp(mtm)
            .currentEvent()
            .map(|e| e.timestamp())
            .unwrap_or(0.0);
        let drag_event = match NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
            NSEventType::LeftMouseDragged,
            position,
            NSEventModifierFlags::empty(),
            timestamp,
            window.windowNumber(),
            None,
            0,
            1,
            1.0,
        ) {
            Some(event) => event,
            None => return,
        };

        let source = DragSource::new(delegates, on_position, view.clone(), mtm);
        view.beginDraggingSessionWithItems_event_source(
            &dragging_items,
            &drag_event,
            &ProtocolObject::<dyn NSDraggingSource>::from_retained(source),
        );
    }

    /// A small drag preview: the first local image scaled down, else a blank box.
    fn drag_image(items: &[TileDragItem], _mtm: MainThreadMarker) -> Retained<NSImage> {
        const MAX: f64 = 128.0;
        let local = items.iter().find(|i| !is_remote(&i.path));
        if let Some(item) = local {
            let image = NSImage::initByReferencingFile(
                NSImage::alloc(),
                &NSString::from_str(&item.path),
            );
            if let Some(image) = image {
                let size = image.size();
                if size.width > 0.0 && size.height > 0.0 {
                    let scale = (MAX / size.width).min(MAX / size.height).min(1.0);
                    image.setSize(NSSize::new(size.width * scale, size.height * scale));
                    return image;
                }
            }
        }
        NSImage::initWithSize(NSImage::alloc(), NSSize::new(48.0, 48.0))
    }
}
