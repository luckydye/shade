//! Preview render thread. This module is the only place that touches
//! `shade_lib::Renderer`, so the preview path can be swapped behind
//! [`RenderWorker::render`] / [`RenderWorker::trim_memory`].
//!
//! `Renderer` is `!Send`, so it lives on a dedicated OS thread. Requests go
//! through a "latest-job-wins" slot: a pending job is overwritten before the
//! thread picks it up, so rapid slider moves only render the newest frame.
//! An overwritten job drops its reply sender, which cancels its receiver.

use std::sync::{Arc, Condvar, Mutex};

use futures_channel::oneshot;
use shade_lib::{AdjustmentOp, Renderer};

pub struct RenderInput {
    pub pixels: Arc<Vec<u8>>,
    pub width: u32,
    pub height: u32,
    pub ops: Vec<AdjustmentOp>,
    /// Release cached GPU resources before rendering (source image changed).
    pub trim_before: bool,
}

pub type RenderReply = oneshot::Receiver<anyhow::Result<Vec<u8>>>;

enum Request {
    Render(RenderInput, oneshot::Sender<anyhow::Result<Vec<u8>>>),
    Trim,
}

struct Slot {
    request: Mutex<Option<Request>>,
    wake: Condvar,
}

#[derive(Clone)]
pub struct RenderWorker(Arc<Slot>);

impl RenderWorker {
    pub fn spawn() -> Self {
        let slot = Arc::new(Slot {
            request: Mutex::new(None),
            wake: Condvar::new(),
        });
        let thread_slot = slot.clone();
        std::thread::Builder::new()
            .name("shade-render".into())
            .spawn(move || {
                let renderer = pollster::block_on(Renderer::new())
                    .expect("failed to create shade-lib Renderer on render thread");
                loop {
                    let request = {
                        let guard = thread_slot.request.lock().expect("render slot poisoned");
                        let mut guard = thread_slot
                            .wake
                            .wait_while(guard, |request| request.is_none())
                            .expect("render slot poisoned");
                        guard.take().expect("woken without a request")
                    };
                    match request {
                        Request::Render(input, reply) => {
                            if input.trim_before {
                                renderer.trim_memory();
                            }
                            let result = pollster::block_on(renderer.render_with_ops(
                                &input.pixels,
                                input.width,
                                input.height,
                                &input.ops,
                            ));
                            // The receiver is gone when the UI already moved on.
                            let _ = reply.send(result);
                        }
                        Request::Trim => renderer.trim_memory(),
                    }
                }
            })
            .expect("failed to spawn render thread");
        Self(slot)
    }

    /// Queue a render, replacing any job that has not started yet.
    pub fn render(&self, input: RenderInput) -> RenderReply {
        let (tx, rx) = oneshot::channel();
        self.0.put(Request::Render(input, tx));
        rx
    }

    pub fn trim_memory(&self) {
        self.0.put(Request::Trim);
    }
}

impl Slot {
    pub fn put(&self, request: Request) {
        *self.request.lock().expect("render slot poisoned") = Some(request);
        self.wake.notify_one();
    }
}
