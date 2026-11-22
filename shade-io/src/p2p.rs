use anyhow::Result;
use async_trait::async_trait;
use iroh::{
    address_lookup::{self, AddressLookup, DiscoveryEvent, EndpointData, MdnsAddressLookup},
    endpoint::Connection,
    endpoint_info::UserData,
    protocol::{AcceptError, ProtocolHandler, Router},
    Endpoint, EndpointId, RelayMode, SecretKey, Watcher,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    net::{Ipv4Addr, SocketAddrV4},
    pin::Pin,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Duration,
};
use tokio::{
    sync::{Notify, RwLock},
    task::JoinHandle,
};
use tokio_stream::{Stream, StreamExt};

/// How often to check whether IPv4 mDNS has become available after it could
/// not be set up, and how long to wait before retrying a failed mDNS start.
const MDNS_RETRY_INTERVAL: Duration = Duration::from_secs(10);
const MDNS_PORT: u16 = 5353;
const MDNS_IPV4: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 251);

const SHADE_P2P_ALPN: &[u8] = b"/shade/p2p/2";
const MAX_REQUEST_MESSAGE_BYTES: usize = 64 * 1024;
const MAX_THUMBNAIL_MESSAGE_BYTES: usize = 8 * 1024 * 1024;
const MAX_THUMBNAIL_BATCH_MESSAGE_BYTES: usize = 64 * 1024 * 1024;
/// How many picture ids to request per batch during bulk thumbnail sync. Keeps
/// each response comfortably under `MAX_THUMBNAIL_BATCH_MESSAGE_BYTES`.
pub const THUMBNAIL_BATCH_SIZE: usize = 48;
const MAX_IMAGE_MESSAGE_BYTES: usize = 256 * 1024 * 1024;
const MAX_SNAPSHOT_MESSAGE_BYTES: usize = 1024 * 1024;
const PEER_PICTURE_PAGE_SIZE: usize = 256;
/// Edit changes per `ListEditChanges` page. Each entry is ~150 bytes of JSON,
/// keeping a page well under `MAX_SNAPSHOT_MESSAGE_BYTES`.
const EDIT_CHANGES_PAGE_SIZE: usize = 2048;
/// Metadata changes per `ListMetadataChanges` page. Entries carry their tag
/// lists, so pages are smaller than edit change pages.
const METADATA_CHANGES_PAGE_SIZE: usize = 512;

/// Ephemeral presence state for a peer. Never persisted.
#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct AwarenessState {
    pub display_name: Option<String>,
    pub active_fingerprint: Option<String>,
    pub active_snapshot_id: Option<String>,
}

/// One edit version as last written on the provider. `changed_seq` is the
/// provider's local change clock (only comparable to its own values);
/// `updated_at` is the wall-clock time of the edit, or of the deletion when
/// `deleted`, used for latest-edit-wins merging.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EditChange {
    pub id: String,
    pub fingerprint: String,
    pub changed_seq: i64,
    pub updated_at: i64,
    pub deleted: bool,
}

/// Current rating and tag set of a picture on the provider. `changed_seq` is
/// the provider's local change clock; the `*_updated_at` wall-clock times
/// (also set when the rating or tags were removed) drive latest-edit-wins
/// merging of the rating and of the tag set as a whole.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MetadataChange {
    pub fingerprint: String,
    pub changed_seq: i64,
    pub rating: Option<u8>,
    pub rating_updated_at: Option<i64>,
    pub tags: Vec<String>,
    pub tags_updated_at: Option<i64>,
}

/// One picture's thumbnail in a bulk-sync batch response. `bytes` is `None` when
/// the provider couldn't produce it (skipped on the consumer). `fingerprint` is
/// the provider's content hash when known — it lets the consumer sync snapshots
/// (keyed by fingerprint) without downloading full images.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PeerThumbnail {
    pub picture_id: String,
    pub bytes: Option<Vec<u8>>,
    pub fingerprint: Option<String>,
}

#[async_trait]
pub trait PeerProvider: Send + Sync + 'static {
    /// Called on every incoming connection before any request is handled.
    /// Triggers the pairing dialog for unknown peers.
    async fn authorize_peer(&self, peer_endpoint_id: &str) -> Result<()>;

    async fn list_pictures(&self) -> Result<Vec<SharedPicture>>;
    async fn get_thumbnail(&self, picture_id: &str) -> Result<Vec<u8>>;
    async fn get_image_bytes(&self, picture_id: &str) -> Result<Vec<u8>>;

    /// Bulk thumbnail fetch for sync. Default implementation loops over
    /// `get_thumbnail` (no fingerprints); providers should override to also
    /// return fingerprints so the consumer can sync snapshots.
    async fn get_thumbnails(&self, picture_ids: &[String]) -> Result<Vec<PeerThumbnail>> {
        let mut items = Vec::with_capacity(picture_ids.len());
        for picture_id in picture_ids {
            let bytes = self.get_thumbnail(picture_id).await.ok();
            items.push(PeerThumbnail {
                picture_id: picture_id.clone(),
                bytes,
                fingerprint: None,
            });
        }
        Ok(items)
    }

    async fn get_awareness(&self) -> Result<AwarenessState>;
    /// Up to `limit` edit changes with `changed_seq > after_seq`, ascending.
    async fn list_edit_changes(&self, after_seq: i64, limit: usize)
        -> Result<Vec<EditChange>>;
    async fn get_snapshot_data(&self, id: &str) -> Result<Vec<u8>>;
    /// An edit asset (image layer, mask, font) a snapshot refers to by hash.
    async fn get_edit_asset(&self, hash: &str) -> Result<PeerEditAsset> {
        Err(anyhow::anyhow!("edit asset not found: {hash}"))
    }
    /// Up to `limit` metadata changes with `changed_seq > after_seq`, ascending.
    async fn list_metadata_changes(&self, after_seq: i64, limit: usize)
        -> Result<Vec<MetadataChange>>;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SharedPicture {
    pub id: String,
    pub name: String,
    pub modified_at: Option<u64>,
}

/// An edit asset as served to peers.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PeerEditAsset {
    pub bytes: Vec<u8>,
    pub name: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
enum Request {
    // browsing
    ListPictures { offset: usize, limit: usize },
    GetThumbnail { picture_id: String },
    GetThumbnailBatch { picture_ids: Vec<String> },
    GetImageBytes { picture_id: String },
    // presence
    GetAwareness,
    // snapshot sync
    ListEditChanges { after_seq: i64 },
    GetSnapshotData { id: String },
    GetEditAsset { hash: String },
    // metadata sync
    ListMetadataChanges { after_seq: i64 },
}

#[derive(Debug, Serialize, Deserialize)]
enum Response {
    // browsing
    PicturesPage {
        pictures: Vec<SharedPicture>,
        has_more: bool,
    },
    Thumbnail(Vec<u8>),
    ThumbnailBatch {
        items: Vec<PeerThumbnail>,
    },
    ImageBytes(Vec<u8>),
    // presence
    Awareness(AwarenessState),
    // snapshot sync
    EditChanges(Vec<EditChange>),
    SnapshotData(Vec<u8>),
    EditAsset(PeerEditAsset),
    // metadata sync
    MetadataChanges(Vec<MetadataChange>),
    Error(String),
}

#[derive(Clone, Debug, Serialize)]
pub struct LocalPeer {
    pub endpoint_id: String,
    pub name: String,
    pub direct_addresses: Vec<String>,
    pub last_updated: Option<u64>,
}

#[derive(Clone, Debug, Serialize)]
pub struct LocalPeerDiscoverySnapshot {
    pub local_endpoint_id: String,
    pub local_direct_addresses: Vec<String>,
    pub peers: Vec<LocalPeer>,
    /// Whether mDNS listens on IPv4. Without it, most devices on the network
    /// (which announce themselves over IPv4) are not found.
    pub ipv4_discovery: bool,
}

pub struct LocalPeerDiscovery {
    endpoint: Endpoint,
    router: Router,
    peers: Arc<RwLock<BTreeMap<String, LocalPeer>>>,
    ipv4_discovery: Arc<AtomicBool>,
    restart: Arc<Notify>,
    event_task: JoinHandle<()>,
}

/// The endpoint's mDNS lookup, replaceable while the endpoint runs.
///
/// swarm-discovery sets up its IPv4 and IPv6 sockets once, and when the IPv4
/// one fails (no IPv4 network yet at startup, for example) it carries on with
/// IPv6 alone and never retries. iroh has no way to remove a lookup from an
/// endpoint, so the endpoint gets this wrapper and the mDNS lookup inside it
/// is rebuilt when the network changes or IPv4 becomes available.
#[derive(Debug)]
struct ReloadableMdns {
    current: std::sync::RwLock<MdnsAddressLookup>,
    /// The endpoint's addresses as last published, for advertising them from
    /// a rebuilt lookup.
    published: std::sync::Mutex<Option<EndpointData>>,
}

impl ReloadableMdns {
    fn current(&self) -> MdnsAddressLookup {
        self.current.read().expect("mdns lock poisoned").clone()
    }

    fn replace(&self, mdns: MdnsAddressLookup) {
        if let Some(data) = self.published.lock().expect("mdns lock poisoned").as_ref() {
            mdns.publish(data);
        }
        *self.current.write().expect("mdns lock poisoned") = mdns;
    }
}

impl AddressLookup for ReloadableMdns {
    fn publish(&self, data: &EndpointData) {
        *self.published.lock().expect("mdns lock poisoned") = Some(data.clone());
        self.current().publish(data);
    }

    fn resolve(
        &self,
        endpoint_id: EndpointId,
    ) -> Option<
        Pin<
            Box<
                dyn Stream<Item = Result<address_lookup::Item, address_lookup::Error>>
                    + Send
                    + 'static,
            >,
        >,
    > {
        self.current().resolve(endpoint_id)
    }
}

/// Whether an mDNS socket can listen on IPv4, set up the way swarm-discovery
/// sets up its own: shared port 5353, joined to the mDNS multicast group.
fn ipv4_mdns_available() -> bool {
    use socket2::{Domain, Protocol, Socket, Type};
    let probe = || -> std::io::Result<()> {
        let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
        socket.set_reuse_address(true)?;
        #[cfg(unix)]
        socket.set_reuse_port(true)?;
        socket.bind(&SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, MDNS_PORT).into())?;
        socket.join_multicast_v4(&MDNS_IPV4, &Ipv4Addr::UNSPECIFIED)?;
        Ok(())
    };
    match probe() {
        Ok(()) => true,
        Err(error) => {
            log::debug!("IPv4 mDNS is not available: {error}");
            false
        }
    }
}

/// Starts an mDNS lookup and reports whether it listens on IPv4.
fn build_mdns(endpoint_id: EndpointId) -> Result<(MdnsAddressLookup, bool)> {
    let ipv4 = ipv4_mdns_available();
    let mdns = MdnsAddressLookup::builder().build(endpoint_id)?;
    if !ipv4 {
        log::warn!("mDNS runs without IPv4; retrying every {MDNS_RETRY_INTERVAL:?}");
    }
    Ok((mdns, ipv4))
}

impl LocalPeerDiscovery {
    pub async fn bind_with_name(
        advertised_name: String,
        secret_key: Option<SecretKey>,
        peer_provider: Arc<dyn PeerProvider>,
    ) -> Result<Self> {
        let device_name = normalize_discovery_name(&advertised_name)?;
        let mut builder = Endpoint::empty_builder(RelayMode::Disabled);
        if let Some(secret_key) = secret_key {
            builder = builder.secret_key(secret_key);
        }
        builder = builder.user_data_for_address_lookup(UserData::try_from(device_name)?);
        let endpoint = builder.bind().await?;
        let (mdns, ipv4) = build_mdns(endpoint.id())?;
        let mdns = Arc::new(ReloadableMdns {
            current: std::sync::RwLock::new(mdns),
            published: std::sync::Mutex::new(None),
        });
        let ipv4_discovery = Arc::new(AtomicBool::new(ipv4));
        endpoint.address_lookup().add(Arc::clone(&mdns));
        let router = Router::builder(endpoint.clone())
            .accept(
                SHADE_P2P_ALPN,
                ShadeProtocol {
                    peer_provider: peer_provider.clone(),
                },
            )
            .spawn();

        let peers = Arc::new(RwLock::new(BTreeMap::new()));
        let restart = Arc::new(Notify::new());
        let event_task = tokio::spawn(run_discovery(
            endpoint.clone(),
            mdns,
            Arc::clone(&peers),
            Arc::clone(&ipv4_discovery),
            Arc::clone(&restart),
        ));

        Ok(Self {
            endpoint,
            router,
            peers,
            ipv4_discovery,
            restart,
            event_task,
        })
    }

    /// Restarts mDNS discovery. It also restarts by itself when the network
    /// changes or IPv4 mDNS becomes available.
    pub fn restart_discovery(&self) {
        self.restart.notify_one();
    }

    pub fn secret_key_bytes(&self) -> [u8; 32] {
        self.endpoint.secret_key().to_bytes()
    }

    pub async fn snapshot(&self) -> LocalPeerDiscoverySnapshot {
        let peers = self.peers.read().await.values().cloned().collect();
        let local_direct_addresses = self
            .endpoint
            .addr()
            .ip_addrs()
            .map(|addr| addr.to_string())
            .collect();

        LocalPeerDiscoverySnapshot {
            local_endpoint_id: self.endpoint.id().to_string(),
            local_direct_addresses,
            peers,
            ipv4_discovery: self.ipv4_discovery.load(Ordering::Relaxed),
        }
    }

    // ── browsing ─────────────────────────────────────────────────────────────

    pub async fn list_peer_pictures(
        &self,
        peer_endpoint_id: &str,
    ) -> Result<Vec<SharedPicture>> {
        let mut pictures = Vec::new();
        let mut offset = 0;
        loop {
            match self
                .send_request(
                    peer_endpoint_id,
                    Request::ListPictures {
                        offset,
                        limit: PEER_PICTURE_PAGE_SIZE,
                    },
                    MAX_REQUEST_MESSAGE_BYTES,
                )
                .await?
            {
                Response::PicturesPage {
                    pictures: page,
                    has_more,
                } => {
                    offset += page.len();
                    pictures.extend(page);
                    if !has_more {
                        return Ok(pictures);
                    }
                }
                Response::Error(message) => return Err(anyhow::anyhow!(message)),
                _ => return Err(anyhow::anyhow!("unexpected response for ListPictures")),
            }
        }
    }

    pub async fn get_peer_thumbnail(
        &self,
        peer_endpoint_id: &str,
        picture_id: &str,
    ) -> Result<Vec<u8>> {
        match self
            .send_request(
                peer_endpoint_id,
                Request::GetThumbnail {
                    picture_id: picture_id.to_owned(),
                },
                MAX_THUMBNAIL_MESSAGE_BYTES,
            )
            .await?
        {
            Response::Thumbnail(bytes) => Ok(bytes),
            Response::Error(message) => Err(anyhow::anyhow!(message)),
            _ => Err(anyhow::anyhow!("unexpected response for GetThumbnail")),
        }
    }

    pub async fn get_peer_thumbnail_batch(
        &self,
        peer_endpoint_id: &str,
        picture_ids: &[String],
    ) -> Result<Vec<PeerThumbnail>> {
        match self
            .send_request(
                peer_endpoint_id,
                Request::GetThumbnailBatch {
                    picture_ids: picture_ids.to_vec(),
                },
                MAX_THUMBNAIL_BATCH_MESSAGE_BYTES,
            )
            .await?
        {
            Response::ThumbnailBatch { items } => Ok(items),
            Response::Error(message) => Err(anyhow::anyhow!(message)),
            _ => Err(anyhow::anyhow!("unexpected response for GetThumbnailBatch")),
        }
    }

    pub async fn get_peer_image_bytes(
        &self,
        peer_endpoint_id: &str,
        picture_id: &str,
    ) -> Result<Vec<u8>> {
        match self
            .send_request(
                peer_endpoint_id,
                Request::GetImageBytes {
                    picture_id: picture_id.to_owned(),
                },
                MAX_IMAGE_MESSAGE_BYTES,
            )
            .await?
        {
            Response::ImageBytes(bytes) => Ok(bytes),
            Response::Error(message) => Err(anyhow::anyhow!(message)),
            _ => Err(anyhow::anyhow!("unexpected response for GetImageBytes")),
        }
    }

    // ── presence ─────────────────────────────────────────────────────────────

    pub async fn get_peer_awareness(
        &self,
        peer_endpoint_id: &str,
    ) -> Result<AwarenessState> {
        match self
            .send_request(
                peer_endpoint_id,
                Request::GetAwareness,
                MAX_REQUEST_MESSAGE_BYTES,
            )
            .await?
        {
            Response::Awareness(state) => Ok(state),
            Response::Error(message) => Err(anyhow::anyhow!(message)),
            _ => Err(anyhow::anyhow!("unexpected response for GetAwareness")),
        }
    }

    // ── snapshot sync ─────────────────────────────────────────────────────────

    /// All of the peer's edit changes after `after_seq`, ascending by
    /// `changed_seq`.
    pub async fn list_peer_edit_changes(
        &self,
        peer_endpoint_id: &str,
        after_seq: i64,
    ) -> Result<Vec<EditChange>> {
        self.list_peer_changes(
            peer_endpoint_id,
            after_seq,
            EDIT_CHANGES_PAGE_SIZE,
            |after_seq| Request::ListEditChanges { after_seq },
            |response| match response {
                Response::EditChanges(page) => Some(page),
                _ => None,
            },
            |change| change.changed_seq,
        )
        .await
    }

    pub async fn get_peer_snapshot_data(
        &self,
        peer_endpoint_id: &str,
        id: &str,
    ) -> Result<Vec<u8>> {
        match self
            .send_request(
                peer_endpoint_id,
                Request::GetSnapshotData { id: id.to_owned() },
                MAX_SNAPSHOT_MESSAGE_BYTES,
            )
            .await?
        {
            Response::SnapshotData(data) => Ok(data),
            Response::Error(message) => Err(anyhow::anyhow!(message)),
            _ => Err(anyhow::anyhow!("unexpected response for GetSnapshotData")),
        }
    }

    pub async fn get_peer_edit_asset(
        &self,
        peer_endpoint_id: &str,
        hash: &str,
    ) -> Result<PeerEditAsset> {
        match self
            .send_request(
                peer_endpoint_id,
                Request::GetEditAsset {
                    hash: hash.to_owned(),
                },
                MAX_IMAGE_MESSAGE_BYTES,
            )
            .await?
        {
            Response::EditAsset(asset) => Ok(asset),
            Response::Error(message) => Err(anyhow::anyhow!(message)),
            _ => Err(anyhow::anyhow!("unexpected response for GetEditAsset")),
        }
    }

    // ── metadata sync ─────────────────────────────────────────────────────────

    /// All of the peer's rating/tag changes after `after_seq`, ascending by
    /// `changed_seq`.
    pub async fn list_peer_metadata_changes(
        &self,
        peer_endpoint_id: &str,
        after_seq: i64,
    ) -> Result<Vec<MetadataChange>> {
        self.list_peer_changes(
            peer_endpoint_id,
            after_seq,
            METADATA_CHANGES_PAGE_SIZE,
            |after_seq| Request::ListMetadataChanges { after_seq },
            |response| match response {
                Response::MetadataChanges(page) => Some(page),
                _ => None,
            },
            |change| change.changed_seq,
        )
        .await
    }

    // ── internal ──────────────────────────────────────────────────────────────

    /// Pages through a peer's change feed until it returns a short page.
    async fn list_peer_changes<T>(
        &self,
        peer_endpoint_id: &str,
        after_seq: i64,
        page_size: usize,
        request: impl Fn(i64) -> Request,
        page_of: impl Fn(Response) -> Option<Vec<T>>,
        seq_of: impl Fn(&T) -> i64,
    ) -> Result<Vec<T>> {
        let mut changes = Vec::new();
        let mut cursor = after_seq;
        loop {
            let response = self
                .send_request(peer_endpoint_id, request(cursor), MAX_SNAPSHOT_MESSAGE_BYTES)
                .await?;
            let page = match response {
                Response::Error(message) => return Err(anyhow::anyhow!(message)),
                response => page_of(response)
                    .ok_or_else(|| anyhow::anyhow!("unexpected response to change feed request"))?,
            };
            let is_last = page.len() < page_size;
            if let Some(last) = page.last() {
                anyhow::ensure!(seq_of(last) > cursor, "peer changes not ascending");
                cursor = seq_of(last);
            }
            changes.extend(page);
            if is_last {
                return Ok(changes);
            }
        }
    }

    async fn send_request(
        &self,
        peer_endpoint_id: &str,
        request: Request,
        max_response_bytes: usize,
    ) -> Result<Response> {
        let peer_endpoint_id = peer_endpoint_id.parse::<EndpointId>()?;
        let connection = self
            .endpoint
            .connect(peer_endpoint_id, SHADE_P2P_ALPN)
            .await?;
        let (mut send, mut recv) = connection.open_bi().await?;
        let request = serde_json::to_vec(&request)?;
        send.write_all(&request).await?;
        send.finish()?;
        let response = recv.read_to_end(max_response_bytes).await?;
        Ok(serde_json::from_slice(&response)?)
    }
}

fn normalize_discovery_name(name: &str) -> Result<String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err(anyhow::anyhow!("device name is empty"));
    }
    Ok(trimmed.to_owned())
}

impl Drop for LocalPeerDiscovery {
    fn drop(&mut self) {
        self.event_task.abort();
        let router = self.router.clone();
        tokio::spawn(async move {
            let _ = router.shutdown().await;
        });
    }
}

fn ip_addrs(addr: &iroh::EndpointAddr) -> BTreeSet<String> {
    addr.ip_addrs().map(|addr| addr.to_string()).collect()
}

/// Tracks discovered peers, and rebuilds the mDNS lookup when the endpoint's
/// addresses change (network switch, wake from sleep) or when IPv4 mDNS
/// becomes available after it was not.
async fn run_discovery(
    endpoint: Endpoint,
    mdns: Arc<ReloadableMdns>,
    peers: Arc<RwLock<BTreeMap<String, LocalPeer>>>,
    ipv4_discovery: Arc<AtomicBool>,
    restart: Arc<Notify>,
) {
    let mut addr_watcher = endpoint.watch_addr();
    let mut addrs = ip_addrs(&endpoint.addr());
    let mut retry = tokio::time::interval(MDNS_RETRY_INTERVAL);
    retry.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        let mut events = mdns.current().subscribe().await;
        loop {
            tokio::select! {
                event = events.next() => match event {
                    Some(event) => apply_discovery_event(&peers, event).await,
                    None => {
                        log::warn!("mDNS stopped; restarting it");
                        break;
                    }
                },
                changed = addr_watcher.updated() => {
                    let Ok(addr) = changed else {
                        // The endpoint is closed.
                        return;
                    };
                    let new_addrs = ip_addrs(&addr);
                    if new_addrs != addrs {
                        log::info!("Network addresses changed; restarting mDNS");
                        addrs = new_addrs;
                        break;
                    }
                },
                _ = restart.notified() => break,
                _ = retry.tick() => {
                    if !ipv4_discovery.load(Ordering::Relaxed) && ipv4_mdns_available() {
                        log::info!("IPv4 mDNS is available; restarting mDNS");
                        break;
                    }
                },
            }
        }
        match build_mdns(endpoint.id()) {
            Ok((new_mdns, ipv4)) => {
                mdns.replace(new_mdns);
                ipv4_discovery.store(ipv4, Ordering::Relaxed);
                // The new lookup finds the peers still around within seconds;
                // the old one can no longer report the ones that left.
                peers.write().await.clear();
            }
            Err(error) => {
                log::warn!("Could not restart mDNS: {error}");
                tokio::time::sleep(MDNS_RETRY_INTERVAL).await;
            }
        }
    }
}

async fn apply_discovery_event(
    peers: &RwLock<BTreeMap<String, LocalPeer>>,
    event: DiscoveryEvent,
) {
    match event {
        DiscoveryEvent::Discovered {
            endpoint_info,
            last_updated,
        } => {
            let endpoint_id = endpoint_info.endpoint_id.to_string();
            // Shade advertises its device name; other iroh apps on the
            // network that use the same mDNS service do not.
            let Some(name) = endpoint_info.data.user_data() else {
                log::debug!("Ignoring mDNS peer {endpoint_id} without a device name");
                return;
            };
            let name = name.to_string();
            let direct_addresses = endpoint_info
                .ip_addrs()
                .map(|addr| addr.to_string())
                .collect();
            peers.write().await.insert(
                endpoint_id.clone(),
                LocalPeer {
                    endpoint_id,
                    name,
                    direct_addresses,
                    last_updated,
                },
            );
        }
        DiscoveryEvent::Expired { endpoint_id } => {
            peers.write().await.remove(&endpoint_id.to_string());
        }
    }
}

/// The hostname. Not on Android, where it is "localhost": the app reads the
/// device name from the system settings instead.
#[cfg(all(unix, not(target_os = "android")))]
pub fn local_device_name() -> Result<String> {
    let mut buffer = [0u8; 256];
    let result = unsafe {
        libc::gethostname(buffer.as_mut_ptr() as *mut libc::c_char, buffer.len())
    };
    if result != 0 {
        return Err(anyhow::anyhow!(std::io::Error::last_os_error()));
    }
    let length = buffer
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(buffer.len());
    let name = std::str::from_utf8(&buffer[..length])?.trim();
    if name.is_empty() {
        return Err(anyhow::anyhow!("device name is empty"));
    }
    Ok(name.to_owned())
}

#[cfg(windows)]
pub fn local_device_name() -> Result<String> {
    let name = std::env::var("COMPUTERNAME")?;
    if name.is_empty() {
        return Err(anyhow::anyhow!("device name is empty"));
    }
    Ok(name)
}

#[derive(Clone)]
struct ShadeProtocol {
    peer_provider: Arc<dyn PeerProvider>,
}

impl std::fmt::Debug for ShadeProtocol {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ShadeProtocol")
    }
}

impl ProtocolHandler for ShadeProtocol {
    async fn accept(&self, connection: Connection) -> Result<(), AcceptError> {
        let peer_endpoint_id = connection.remote_id().to_string();
        if let Err(error) = self.peer_provider.authorize_peer(&peer_endpoint_id).await {
            let (mut send, _) = connection.accept_bi().await?;
            let response = serde_json::to_vec(&Response::Error(error.to_string()))
                .map_err(AcceptError::from_err)?;
            send.write_all(&response)
                .await
                .map_err(AcceptError::from_err)?;
            send.finish().map_err(AcceptError::from_err)?;
            connection.closed().await;
            return Ok(());
        }
        let (mut send, mut recv) = connection.accept_bi().await?;
        let request = recv
            .read_to_end(MAX_REQUEST_MESSAGE_BYTES)
            .await
            .map_err(AcceptError::from_err)?;
        let request =
            serde_json::from_slice::<Request>(&request).map_err(AcceptError::from_err)?;
        let response = match request {
            Request::ListPictures { offset, limit } => {
                match self.peer_provider.list_pictures().await {
                    Ok(pictures) => {
                        let total = pictures.len();
                        let page =
                            pictures.into_iter().skip(offset).take(limit).collect();
                        Response::PicturesPage {
                            pictures: page,
                            has_more: offset.saturating_add(limit) < total,
                        }
                    }
                    Err(error) => Response::Error(error.to_string()),
                }
            }
            Request::GetThumbnail { picture_id } => {
                match self.peer_provider.get_thumbnail(&picture_id).await {
                    Ok(bytes) => Response::Thumbnail(bytes),
                    Err(error) => Response::Error(error.to_string()),
                }
            }
            Request::GetThumbnailBatch { picture_ids } => {
                match self.peer_provider.get_thumbnails(&picture_ids).await {
                    Ok(items) => Response::ThumbnailBatch { items },
                    Err(error) => Response::Error(error.to_string()),
                }
            }
            Request::GetImageBytes { picture_id } => {
                match self.peer_provider.get_image_bytes(&picture_id).await {
                    Ok(bytes) => Response::ImageBytes(bytes),
                    Err(error) => Response::Error(error.to_string()),
                }
            }
            Request::GetAwareness => match self.peer_provider.get_awareness().await {
                Ok(state) => Response::Awareness(state),
                Err(error) => Response::Error(error.to_string()),
            },
            Request::ListEditChanges { after_seq } => {
                match self
                    .peer_provider
                    .list_edit_changes(after_seq, EDIT_CHANGES_PAGE_SIZE)
                    .await
                {
                    Ok(list) => Response::EditChanges(list),
                    Err(error) => Response::Error(error.to_string()),
                }
            }
            Request::GetSnapshotData { id } => {
                match self.peer_provider.get_snapshot_data(&id).await {
                    Ok(data) => Response::SnapshotData(data),
                    Err(error) => Response::Error(error.to_string()),
                }
            }
            Request::GetEditAsset { hash } => {
                match self.peer_provider.get_edit_asset(&hash).await {
                    Ok(asset) => Response::EditAsset(asset),
                    Err(error) => Response::Error(error.to_string()),
                }
            }
            Request::ListMetadataChanges { after_seq } => {
                match self
                    .peer_provider
                    .list_metadata_changes(after_seq, METADATA_CHANGES_PAGE_SIZE)
                    .await
                {
                    Ok(list) => Response::MetadataChanges(list),
                    Err(error) => Response::Error(error.to_string()),
                }
            }
        };
        let response = serde_json::to_vec(&response).map_err(AcceptError::from_err)?;
        send.write_all(&response)
            .await
            .map_err(AcceptError::from_err)?;
        send.finish().map_err(AcceptError::from_err)?;
        connection.closed().await;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use tokio::time::{sleep, timeout, Duration};

    static NEXT_PEER_ID: AtomicU64 = AtomicU64::new(1);

    struct TestPeerProvider {
        id: u64,
    }

    impl TestPeerProvider {
        fn new() -> Self {
            Self {
                id: NEXT_PEER_ID.fetch_add(1, Ordering::Relaxed),
            }
        }
    }

    #[async_trait]
    impl PeerProvider for TestPeerProvider {
        async fn authorize_peer(&self, _peer_endpoint_id: &str) -> Result<()> {
            Ok(())
        }

        async fn list_pictures(&self) -> Result<Vec<SharedPicture>> {
            let _ = self.id;
            Ok(Vec::new())
        }

        async fn get_thumbnail(&self, _picture_id: &str) -> Result<Vec<u8>> {
            Ok(Vec::new())
        }

        async fn get_image_bytes(&self, _picture_id: &str) -> Result<Vec<u8>> {
            Ok(Vec::new())
        }

        async fn get_awareness(&self) -> Result<AwarenessState> {
            Ok(AwarenessState::default())
        }

        async fn list_edit_changes(
            &self,
            _after_seq: i64,
            _limit: usize,
        ) -> Result<Vec<EditChange>> {
            Ok(Vec::new())
        }

        async fn get_snapshot_data(&self, _id: &str) -> Result<Vec<u8>> {
            Ok(Vec::new())
        }

        async fn list_metadata_changes(
            &self,
            _after_seq: i64,
            _limit: usize,
        ) -> Result<Vec<MetadataChange>> {
            Ok(Vec::new())
        }
    }

    /// A rebuilt mDNS lookup (after a network change, or once IPv4 works)
    /// finds the other device again and advertises this one again.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn discovery_recovers_after_mdns_restart() -> Result<()> {
        let a = LocalPeerDiscovery::bind_with_name("a".into(), None, Arc::new(TestPeerProvider::new())).await?;
        let b = LocalPeerDiscovery::bind_with_name("b".into(), None, Arc::new(TestPeerProvider::new())).await?;
        let a_id = a.snapshot().await.local_endpoint_id;
        let b_id = b.snapshot().await.local_endpoint_id;
        wait_for_peer(&a, &b_id).await?;

        a.restart_discovery();
        timeout(Duration::from_secs(5), async {
            while !a.snapshot().await.peers.is_empty() {
                sleep(Duration::from_millis(50)).await;
            }
        })
        .await
        .map_err(|_| anyhow::anyhow!("restart did not reset the peer list"))?;

        wait_for_peer(&a, &b_id).await?;
        b.restart_discovery();
        sleep(Duration::from_millis(500)).await;
        wait_for_peer(&b, &a_id).await?;
        // Connections still resolve through the rebuilt lookup.
        a.list_peer_pictures(&b_id).await?;
        Ok(())
    }

    async fn wait_for_peer(
        discovery: &LocalPeerDiscovery,
        expected_peer_id: &str,
    ) -> Result<()> {
        timeout(Duration::from_secs(15), async {
            loop {
                let snapshot = discovery.snapshot().await;
                if snapshot
                    .peers
                    .iter()
                    .any(|peer| peer.endpoint_id == expected_peer_id)
                {
                    return Ok(());
                }
                sleep(Duration::from_millis(100)).await;
            }
        })
        .await
        .map_err(|_| anyhow::anyhow!("timed out waiting for peer discovery"))?
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn two_local_instances_discover_each_other() -> Result<()> {
        let a = LocalPeerDiscovery::bind_with_name("test".into(), None, Arc::new(TestPeerProvider::new())).await?;
        let b = LocalPeerDiscovery::bind_with_name("test".into(), None, Arc::new(TestPeerProvider::new())).await?;

        let a_id = a.snapshot().await.local_endpoint_id;
        let b_id = b.snapshot().await.local_endpoint_id;
        assert_ne!(a_id, b_id);

        wait_for_peer(&a, &b_id).await?;
        wait_for_peer(&b, &a_id).await?;

        let a_snapshot = a.snapshot().await;
        let b_snapshot = b.snapshot().await;
        assert!(
            a_snapshot.peers.iter().all(|peer| !peer.name.is_empty()),
            "peer names must be published"
        );
        assert!(
            b_snapshot.peers.iter().all(|peer| !peer.name.is_empty()),
            "peer names must be published"
        );

        Ok(())
    }
}
