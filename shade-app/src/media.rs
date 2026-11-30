//! Pure media-library view logic shared by every host, ported from
//! `shade-web/src/ui/utils/{media-utils,url-transformers,use-media-selection}.ts`:
//! item identity, search filters, month grouping, selection, library order
//! and pasted-URL resolution. No I/O, no clock: callers pass timestamps.

use serde::{Deserialize, Serialize};

/// A picture shared by a paired peer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PeerPicture {
    pub peer_id: String,
    pub id: String,
}

/// One tile of the media grid.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MediaItem {
    /// Stable identity in the grid: `local:<path>` or `peer:<peer>:<id>`.
    pub key: String,
    /// Media locator: filesystem path, `s3://…`, `ccapi://…` or `peer://<peer>/<id>`.
    pub path: String,
    pub peer: Option<PeerPicture>,
    pub name: String,
    pub fingerprint: Option<String>,
    /// Milliseconds since the Unix epoch.
    pub modified_at: Option<u64>,
    pub has_snapshots: bool,
    pub latest_snapshot_id: Option<String>,
    pub rating: Option<u8>,
    pub tags: Vec<String>,
}

impl MediaItem {
    /// Id passed to the thumbnail loader (`App::load_thumbnail_bytes`); the
    /// `#…` suffixes bust its cache when the source or its edits change.
    pub fn thumbnail_id(&self) -> String {
        if let Some(peer) = &self.peer {
            return match self.modified_at {
                Some(ms) => format!("peer://{}/{}#{ms}", peer.peer_id, peer.id),
                None => format!("peer://{}/{}", peer.peer_id, peer.id),
            };
        }
        let mut id = match self.modified_at {
            Some(ms) if self.path.starts_with("s3://") => format!("{}#{ms}", self.path),
            _ => self.path.clone(),
        };
        if let Some(snapshot) = &self.latest_snapshot_id {
            id.push_str("#snapshot:");
            id.push_str(snapshot);
        }
        id
    }

    /// The document `source_name` the core reports after opening this item.
    pub fn source_name(&self) -> &str {
        media_source_name(&self.path)
    }

    /// Collection membership key; only local items can join collections.
    pub fn collection_fingerprint(&self) -> Option<&str> {
        if self.peer.is_some() {
            return None;
        }
        Some(self.fingerprint.as_deref().unwrap_or(&self.path))
    }

    /// Key of the item's rating and tags: the fingerprint, which peers share.
    pub fn metadata_fingerprint(&self) -> Option<&str> {
        match self.peer {
            Some(_) => self.fingerprint.as_deref(),
            None => self.collection_fingerprint(),
        }
    }

    /// Path of an on-disk file (not S3, camera or peer).
    pub fn local_file_path(&self) -> Option<&str> {
        let remote = self.peer.is_some()
            || self.path.starts_with("s3://")
            || self.path.starts_with("ccapi://");
        (!remote).then_some(self.path.as_str())
    }

    /// Search: every comma-separated filter must match the name or a tag.
    pub fn matches_filters(&self, filters: &[String]) -> bool {
        let name = self.name.to_lowercase();
        filters.iter().all(|filter| {
            name.contains(filter.as_str())
                || self.tags.iter().any(|tag| tag.to_lowercase().contains(filter.as_str()))
        })
    }
}

/// The document `source_name` the core reports after opening media locator
/// `path`: the picture id for `peer://<peer>/<id>`, else `path` itself.
pub fn media_source_name(path: &str) -> &str {
    match path.strip_prefix("peer://") {
        Some(rest) => rest.split_once('/').expect("peer media path has a picture id").1,
        None => path,
    }
}

pub fn local_media_key(path: &str) -> String {
    format!("local:{path}")
}

pub fn peer_media_key(peer_id: &str, id: &str) -> String {
    format!("peer:{peer_id}:{id}")
}

pub fn normalize_filename_filter(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(|part| part.trim().to_lowercase())
        .filter(|part| !part.is_empty())
        .collect()
}

// ── Month grouping ──────────────────────────────────────────────────────────

/// `(year, month 1..=12)` of a modification time, in the zone `utc_offset_seconds` east of UTC.
pub type MonthKey = (i64, u32);

pub fn modification_month(modified_at: Option<u64>, utc_offset_seconds: i64) -> Option<MonthKey> {
    let seconds = (modified_at? / 1000) as i64 + utc_offset_seconds;
    let (year, month, _) = civil_from_days(seconds.div_euclid(86_400));
    Some((year, month))
}

pub const MONTH_NAMES: [&str; 12] = [
    "January", "February", "March", "April", "May", "June", "July", "August", "September",
    "October", "November", "December",
];

pub fn format_month(month: Option<MonthKey>) -> String {
    match month {
        Some((year, month)) => format!("{} {year}", MONTH_NAMES[month as usize - 1]),
        None => "Unknown".into(),
    }
}

/// Date of a day count since 1970-01-01 (Howard Hinnant's `civil_from_days`).
pub fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// `YYYY-MM-DD-HH-MM-SS` in UTC, as the Solid UI derived from `toISOString`.
pub fn file_timestamp(now_ms: u64) -> String {
    let seconds = (now_ms / 1000) as i64;
    let (year, month, day) = civil_from_days(seconds.div_euclid(86_400));
    let time = seconds.rem_euclid(86_400);
    format!(
        "{year:04}-{month:02}-{day:02}-{:02}-{:02}-{:02}",
        time / 3600,
        time / 60 % 60,
        time % 60
    )
}

/// One virtualized row of the media grid.
#[derive(Clone, Debug, PartialEq)]
pub enum MediaGridRow {
    Month(Option<MonthKey>),
    /// Indices into the displayed items.
    Items(std::ops::Range<usize>),
}

/// Rows of `columns` tiles, with a month header before each new month.
pub fn media_grid_rows(months: &[Option<MonthKey>], columns: usize) -> Vec<MediaGridRow> {
    assert!(columns > 0, "media grid needs at least one column");
    let mut rows = Vec::new();
    let mut start = 0;
    while start < months.len() {
        let month = months[start];
        rows.push(MediaGridRow::Month(month));
        let end = months[start..]
            .iter()
            .position(|candidate| *candidate != month)
            .map_or(months.len(), |offset| start + offset);
        let mut row_start = start;
        while row_start < end {
            let row_end = (row_start + columns).min(end);
            rows.push(MediaGridRow::Items(row_start..row_end));
            row_start = row_end;
        }
        start = end;
    }
    rows
}

// ── Selection ───────────────────────────────────────────────────────────────

/// Grid selection by item key (`use-media-selection.ts`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MediaSelection {
    pub selected: Vec<String>,
    /// Anchor of shift-range selection.
    pub anchor: Option<String>,
    /// Keyboard focus.
    pub focused: Option<String>,
}

impl MediaSelection {
    pub fn contains(&self, key: &str) -> bool {
        self.selected.iter().any(|selected| selected == key)
    }

    pub fn toggle(&mut self, key: &str) {
        self.anchor = Some(key.to_owned());
        match self.selected.iter().position(|selected| selected == key) {
            Some(index) => {
                self.selected.remove(index);
            }
            None => self.selected.push(key.to_owned()),
        }
    }

    /// Add everything between the anchor and `key` (in `keys` order); toggles
    /// `key` when there is no usable anchor.
    pub fn select_range(&mut self, key: &str, keys: &[String]) {
        let from = self
            .anchor
            .as_ref()
            .and_then(|anchor| keys.iter().position(|candidate| candidate == anchor));
        let to = keys.iter().position(|candidate| candidate == key);
        let (Some(from), Some(to)) = (from, to) else {
            self.toggle(key);
            return;
        };
        for candidate in &keys[from.min(to)..=from.max(to)] {
            if !self.contains(candidate) {
                self.selected.push(candidate.clone());
            }
        }
        self.anchor = Some(key.to_owned());
    }

    pub fn select_all(&mut self, keys: &[String]) {
        self.selected = keys.to_vec();
        if self.focused.is_none() {
            self.focused = keys.first().cloned();
        }
    }

    pub fn clear(&mut self) {
        self.selected.clear();
        self.anchor = None;
    }

    /// Drop keys that are no longer displayed.
    pub fn retain_available(&mut self, keys: &[String]) {
        self.selected.retain(|selected| keys.contains(selected));
        if self.focused.as_ref().is_some_and(|focused| !keys.contains(focused)) {
            self.focused = None;
        }
    }

    /// Arrow-key focus movement by `delta` items; focuses the first item when
    /// nothing is focused yet.
    pub fn move_focus(&mut self, keys: &[String], delta: isize) {
        let current = self
            .focused
            .as_ref()
            .and_then(|focused| keys.iter().position(|candidate| candidate == focused));
        let next = match current {
            None => 0,
            Some(index) => match index.checked_add_signed(delta) {
                Some(next) if next < keys.len() => next,
                _ => return,
            },
        };
        self.focused = keys.get(next).cloned();
    }
}

// ── Library order ───────────────────────────────────────────────────────────

/// Move `order[from]` so it lands before the item currently at `to`
/// (`to == order.len()` appends).
pub fn move_id_in_order(order: &[String], from: usize, to: usize) -> Vec<String> {
    assert!(from < order.len(), "source library index is out of bounds");
    assert!(to <= order.len(), "target library index is out of bounds");
    let mut next = order.to_vec();
    if from == to || from + 1 == to {
        return next;
    }
    let moved = next.remove(from);
    next.insert(if to > from { to - 1 } else { to }, moved);
    next
}

// ── Pasted URLs (`url-transformers.ts`) ─────────────────────────────────────

/// The parts of an `http(s)` URL the transformers look at.
pub struct HttpUrl<'a> {
    pub href: &'a str,
    pub host: String,
    pub path: &'a str,
    pub query: &'a str,
}

pub fn parse_http_url(raw: &str) -> Option<HttpUrl<'_>> {
    let (scheme, rest) = raw.split_once("://")?;
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return None;
    }
    let rest = rest.split('#').next().expect("split yields at least one item");
    let authority_end = rest.find(['/', '?']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    let host = authority.rsplit('@').next().expect("rsplit yields at least one item");
    let host = host.split(':').next().expect("split yields at least one item");
    if host.is_empty() {
        return None;
    }
    let tail = &rest[authority_end..];
    let (path, query) = tail.split_once('?').unwrap_or((tail, ""));
    Some(HttpUrl {
        href: raw,
        host: host.to_ascii_lowercase(),
        path: if path.is_empty() { "/" } else { path },
        query,
    })
}

pub fn is_word(segment: &str) -> bool {
    !segment.is_empty() && segment.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

pub fn is_slug(segment: &str) -> bool {
    !segment.is_empty() && segment.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

pub fn has_image_extension(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, extension)| {
        ["jpg", "jpeg", "png", "webp", "tif", "tiff", "avif", "heic", "bmp", "gif"]
            .iter()
            .any(|known| extension.eq_ignore_ascii_case(known))
    })
}

/// Direct image URL to fetch for a pasted URL, or `None` when no service
/// pattern or image extension matches.
pub fn transform_image_url(raw: &str) -> Option<String> {
    let url = parse_http_url(raw)?;
    let host = url.host.as_str();
    let segments: Vec<&str> = url.path.split('/').collect();
    let segment = |index: usize| segments.get(index).copied().unwrap_or("");
    let direct = Some(url.href.to_owned());
    match host {
        "unsplash.com" if segment(1) == "photos" && is_slug(segment(2)) => Some(format!(
            "https://unsplash.com/photos/{}/download?force=true",
            segment(2)
        )),
        "images.unsplash.com" | "i.imgur.com" | "i.redd.it" | "upload.wikimedia.org"
        | "commons.wikimedia.org" | "pbs.twimg.com" => direct,
        "imgur.com" | "www.imgur.com" if segments.len() == 2 && is_word(segment(1)) => {
            Some(format!("https://i.imgur.com/{}.jpg", segment(1)))
        }
        "flickr.com" | "www.flickr.com"
            if segment(1) == "photos"
                && segment(2)
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "_@-".contains(c))
                && !segment(2).is_empty()
                && segment(3).starts_with(|c: char| c.is_ascii_digit()) =>
        {
            Some(format!(
                "https://www.flickr.com/photos/{}/{}/sizes/o/",
                segment(2),
                segment(3)
            ))
        }
        "pexels.com" | "www.pexels.com" if url.path.starts_with("/photo/") => {
            let trimmed = url.path.trim_end_matches('/');
            let digits = &trimmed[trimmed.trim_end_matches(|c: char| c.is_ascii_digit()).len()..];
            if digits.is_empty() || url.path.len() - trimmed.len() > 1 {
                return direct;
            }
            Some(format!(
                "https://images.pexels.com/photos/{digits}/pexels-photo-{digits}.jpeg?auto=compress&cs=tinysrgb&w=1260"
            ))
        }
        "preview.redd.it" => {
            let slug = segments.iter().find(|s| !s.is_empty()).copied().unwrap_or("");
            let id = slug.rsplit('-').next().expect("rsplit yields at least one item");
            Some(format!("https://i.redd.it/{id}"))
        }
        "instagram.com" | "www.instagram.com"
            if matches!(segment(1), "p" | "reel") && is_slug(segment(2)) =>
        {
            direct
        }
        _ if host.ends_with("staticflickr.com") || host.ends_with("cdninstagram.com") => direct,
        _ if has_image_extension(url.path) => direct,
        _ => None,
    }
}

/// File name for an image fetched from a pasted URL.
pub fn filename_from_url(raw: &str, now_ms: u64) -> crate::Result<String> {
    let Some(url) = parse_http_url(raw) else {
        return Ok("pasted-url-image.jpg".into());
    };
    let last = url.path.rsplit('/').next().expect("rsplit yields at least one item");
    let decoded = percent_decode(last)?;
    if has_image_extension(&decoded) {
        return Ok(decoded);
    }
    let format = url
        .query
        .split('&')
        .find_map(|pair| pair.strip_prefix("format="))
        .map(str::to_ascii_lowercase)
        .filter(|format| ["jpg", "jpeg", "png", "webp", "tif", "tiff", "avif", "gif"].contains(&format.as_str()));
    let extension = match format.as_deref() {
        Some("jpeg") | None => "jpg",
        Some(other) => other,
    };
    Ok(format!("url-image-{}.{extension}", file_timestamp(now_ms)))
}

/// File name for the `index`-th (1-based) image pasted at `now_ms`.
pub fn pasted_image_file_name(extension: &str, now_ms: u64, index: usize) -> String {
    format!("pasted-image-{}-{index}.{extension}", file_timestamp(now_ms))
}

pub fn percent_decode(input: &str) -> crate::Result<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = input
                .get(i + 1..i + 3)
                .and_then(|hex| u8::from_str_radix(hex, 16).ok())
                .ok_or_else(|| format!("malformed URL escape in {input}"))?;
            out.push(hex);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| format!("URL segment is not UTF-8: {input}").into())
}
