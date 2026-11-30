//! The bridge between GPUI and the application core (`shade_app::App`).
//!
//! Core → GPUI: [`Bridge`] implements `AppHost` and turns every callback into
//! a [`HostMessage`] on one unbounded channel, which the root view drains on
//! the foreground executor. Preview frames are parked per artboard: a full
//! frame replaces everything undelivered, partial (dirty-region) frames stack
//! on top of it, so a slow UI never queues up stale pixel buffers and a
//! partial frame never loses the frame it patches.
//!
//! GPUI → core: plain method calls on [`Core::app`] for cheap synchronous
//! work, [`Core::spawn`] for concurrent async work whose result the UI awaits,
//! and [`Core::queue`] for document mutations, which run strictly one after
//! another in submission order and report back as [`HostMessage::JobDone`]
//! (after any events the job emitted).

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use futures::channel::mpsc::{unbounded, UnboundedReceiver, UnboundedSender};
use shade_app::{App, AppEvent, AppHost, AppPaths, PairingRequest, PreviewFrame};

pub enum HostMessage {
    Event(AppEvent),
    /// New frames are waiting in [`Bridge::take_frames`].
    FramesReady,
    /// Ask the user; answer on `reply`. The core thread blocks until then.
    ConfirmPairing {
        message: String,
        reply: std::sync::mpsc::Sender<bool>,
    },
    /// A [`Core::queue`] job finished.
    JobDone(shade_app::Result<()>),
    /// A remote-control tool acting on UI state; answer on `reply`.
    RemoteUi {
        request: shade_app::remote_control::UiRequest,
        reply: futures::channel::oneshot::Sender<shade_app::Result<serde_json::Value>>,
    },
}

pub struct Bridge {
    pub sender: UnboundedSender<HostMessage>,
    /// Undelivered frames per artboard: the newest full frame followed by
    /// the partial (dirty-region) frames on top of it, in render order.
    pub frames: Mutex<HashMap<String, Vec<PreviewFrame>>>,
}

impl Bridge {
    pub fn send(&self, message: HostMessage) {
        // Fails only once the UI's receiver is gone, i.e. while quitting; there
        // is nobody left to notify.
        let _ = self.sender.unbounded_send(message);
    }

    /// Undelivered frames of every artboard, oldest first.
    pub fn take_frames(&self) -> Vec<PreviewFrame> {
        let mut frames = self.frames.lock().expect("frame slot poisoned");
        frames.drain().flat_map(|(_, frames)| frames).collect()
    }
}

impl AppHost for Bridge {
    fn emit(&self, event: AppEvent) {
        self.send(HostMessage::Event(event));
    }

    fn preview_frame(&self, frame: PreviewFrame) {
        let mut frames = self.frames.lock().expect("frame slot poisoned");
        let pending = frames.entry(frame.artboard_id.clone()).or_default();
        // A full frame supersedes everything before it; a partial one only
        // makes sense on top of the frames before it.
        if frame.dirty.is_none() {
            pending.clear();
        }
        pending.push(frame);
        drop(frames);
        self.send(HostMessage::FramesReady);
    }

    fn confirm_peer_pairing(&self, request: PairingRequest) -> bool {
        let message = match request {
            PairingRequest::Outbound { peer_endpoint_id } => {
                format!("Pair peer {peer_endpoint_id} with this device?")
            }
            PairingRequest::Inbound { peer_endpoint_id } => format!(
                "Peer {peer_endpoint_id} wants to browse your media library.\nAllow and pair this peer on this device?"
            ),
        };
        let (reply, answer) = std::sync::mpsc::channel();
        self.send(HostMessage::ConfirmPairing { message, reply });
        // A dropped reply means the prompt never resolved (app quitting): deny.
        answer.recv().unwrap_or(false)
    }
}

/// A queued document mutation. `None`: the job reported its result itself
/// ([`Core::run_ordered`]) and no `JobDone` is sent.
pub type Job = Box<
    dyn FnOnce(
            Arc<App>,
        )
            -> Pin<Box<dyn Future<Output = Option<shade_app::Result<()>>> + Send>>
        + Send,
>;

pub struct Core {
    pub app: Arc<App>,
    pub bridge: Arc<Bridge>,
    pub jobs: tokio::sync::mpsc::UnboundedSender<Job>,
    /// Drives the core's background tasks; lives as long as the GPUI app.
    pub runtime: tokio::runtime::Runtime,
}

impl Core {
    /// Start the application core on `paths`, shown to peers as
    /// `device_name`. Blocks until databases and services are up.
    pub fn start(
        paths: AppPaths,
        device_name: String,
    ) -> (Arc<Core>, UnboundedReceiver<HostMessage>) {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("failed to create the core tokio runtime");
        let (sender, receiver) = unbounded();
        let bridge = Arc::new(Bridge {
            sender,
            frames: Mutex::new(HashMap::new()),
        });
        let app = runtime
            .block_on(App::start(bridge.clone(), paths, device_name))
            .expect("failed to start the application core");
        let (jobs, mut job_receiver) = tokio::sync::mpsc::unbounded_channel::<Job>();
        runtime.spawn({
            let app = app.clone();
            let bridge = bridge.clone();
            async move {
                while let Some(job) = job_receiver.recv().await {
                    if let Some(result) = job(app.clone()).await {
                        bridge.send(HostMessage::JobDone(result));
                    }
                }
            }
        });
        let core = Core {
            app,
            bridge,
            jobs,
            runtime,
        };
        (Arc::new(core), receiver)
    }

    /// Run a document mutation after every previously queued one.
    pub fn queue<F, Fut>(&self, job: F)
    where
        F: FnOnce(Arc<App>) -> Fut + Send + 'static,
        Fut: Future<Output = shade_app::Result<()>> + Send + 'static,
    {
        self.jobs
            .send(Box::new(move |app| {
                Box::pin(async move { Some(job(app).await) })
            }))
            .expect("core job queue closed");
    }

    /// Like [`Core::queue`] (runs after every previously queued mutation),
    /// but the result goes to the returned future instead of `JobDone`.
    pub fn run_ordered<F, Fut, T>(
        &self,
        job: F,
    ) -> impl Future<Output = shade_app::Result<T>>
    where
        F: FnOnce(Arc<App>) -> Fut + Send + 'static,
        Fut: Future<Output = shade_app::Result<T>> + Send + 'static,
        T: Send + 'static,
    {
        let (reply, result) = futures::channel::oneshot::channel();
        self.jobs
            .send(Box::new(move |app| {
                Box::pin(async move {
                    // The awaiting side may be gone (e.g. a closed remote
                    // control connection); nobody needs the result then.
                    let _ = reply.send(job(app).await);
                    None
                })
            }))
            .expect("core job queue closed");
        async move { result.await.expect("core dropped an ordered job") }
    }

    /// Run `job` concurrently on the core runtime; await the handle from GPUI.
    pub fn spawn<F, Fut, T>(&self, job: F) -> impl Future<Output = shade_app::Result<T>>
    where
        F: FnOnce(Arc<App>) -> Fut,
        Fut: Future<Output = shade_app::Result<T>> + Send + 'static,
        T: Send + 'static,
    {
        let handle = self.runtime.spawn(job(self.app.clone()));
        async move { handle.await.expect("core task panicked") }
    }
}
