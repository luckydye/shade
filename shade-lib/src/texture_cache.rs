use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use wgpu::Texture;

use crate::{context::work_texture_bytes, FloatImage, TextureId};

const TEXTURE_CACHE_BUDGET_BYTES: u64 = 512 * 1024 * 1024;

pub struct TextureCacheEntry {
    /// The pixels the texture was uploaded from. Holding the `Arc` makes every
    /// later `Arc::make_mut` on them reallocate, so pointer identity is a
    /// reliable version check (and the address cannot be reused).
    pub pixels: Arc<[f32]>,
    pub texture: Arc<Texture>,
    pub bytes: u64,
}

pub struct TextureCacheState {
    pub map: HashMap<TextureId, TextureCacheEntry>,
    /// Least recently used first.
    pub lru: VecDeque<TextureId>,
    pub bytes: u64,
}

/// GPU textures of layer sources by texture id, uploaded again only when the
/// id's pixels change. Evicts the least recently used beyond a byte budget.
pub struct TextureCache {
    pub state: RefCell<TextureCacheState>,
}

impl TextureCache {
    pub fn new() -> Self {
        Self {
            state: RefCell::new(TextureCacheState {
                map: HashMap::new(),
                lru: VecDeque::new(),
                bytes: 0,
            }),
        }
    }

    /// The texture of `image` under `id`, created with `upload` when the id is
    /// new or its pixels changed.
    pub fn get_or_upload(
        &self,
        id: TextureId,
        image: &FloatImage,
        upload: impl FnOnce() -> Texture,
    ) -> Arc<Texture> {
        let mut state = self.state.borrow_mut();
        if let Some(position) = state.lru.iter().position(|&candidate| candidate == id) {
            state.lru.remove(position);
        }
        if let Some(entry) = state.map.get(&id) {
            if Arc::ptr_eq(&entry.pixels, &image.pixels) {
                let texture = entry.texture.clone();
                state.lru.push_back(id);
                return texture;
            }
        }
        if let Some(stale) = state.map.remove(&id) {
            state.bytes -= stale.bytes;
        }
        let texture = Arc::new(upload());
        let bytes = work_texture_bytes(image.width, image.height);
        if bytes > TEXTURE_CACHE_BUDGET_BYTES {
            return texture;
        }
        state.bytes += bytes;
        state.lru.push_back(id);
        state.map.insert(
            id,
            TextureCacheEntry {
                pixels: image.pixels.clone(),
                texture: texture.clone(),
                bytes,
            },
        );
        trim_texture_cache(&mut state);
        texture
    }

    /// Clear all cached textures.
    pub fn clear(&self) {
        let mut state = self.state.borrow_mut();
        state.map.clear();
        state.lru.clear();
        state.bytes = 0;
    }
}

pub fn trim_texture_cache(state: &mut TextureCacheState) {
    while state.bytes > TEXTURE_CACHE_BUDGET_BYTES {
        let id = state
            .lru
            .pop_front()
            .expect("texture cache lru must contain evictable texture");
        let entry = state
            .map
            .remove(&id)
            .expect("texture cache lru entry must exist in map");
        state.bytes -= entry.bytes;
    }
}
