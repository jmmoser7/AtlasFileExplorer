//! Lazy original-image textures above the instant folder-map thumbnail tier.
//! Decoding and cloud protection belong to atlas_core::preview; this adapter
//! owns only File Atlas's bounded GPU cache and source-revision admission.

use atlas_core::preview::{PreviewOutcome, PreviewPool, PreviewRequest, PreviewResult, MAX_PX_MAX};
use atlas_core::thumbs::THUMB_PX;
use atlas_core::types::{Family, FileEntry};
use eframe::egui::{self, TextureHandle, TextureId, Vec2};
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

const CACHE_BYTES: usize = 256 * 1024 * 1024;
const REQUESTS_PER_FRAME: usize = 2;
const RESULTS_PER_FRAME: usize = 32;
const UPLOADS_PER_FRAME: usize = 1;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Stamp {
    size: u64,
    mtime: i64,
}
impl Stamp {
    fn of(entry: &FileEntry) -> Self {
        Self {
            size: entry.size,
            mtime: entry.mtime,
        }
    }
}

struct Pending {
    path: PathBuf,
    stamp: Stamp,
    target: u32,
}
struct Cached {
    stamp: Stamp,
    target: u32,
    texture: TextureHandle,
    bytes: usize,
    last_used: u64,
}

pub(super) struct ImagePreviews {
    pool: PreviewPool,
    pending: HashMap<u32, Pending>,
    inflight: HashMap<PathBuf, u32>,
    cache: HashMap<PathBuf, Cached>,
    unavailable: HashMap<PathBuf, Stamp>,
    budget_evicted: HashMap<PathBuf, (Stamp, u64)>,
    next_slot: u32,
    requests: usize,
    frame: u64,
    max_side: u32,
    bytes: usize,
    budget: usize,
}

impl ImagePreviews {
    pub(super) fn new() -> Self {
        Self {
            pool: PreviewPool::new(),
            pending: HashMap::new(),
            inflight: HashMap::new(),
            cache: HashMap::new(),
            unavailable: HashMap::new(),
            budget_evicted: HashMap::new(),
            next_slot: 0,
            requests: 0,
            frame: 0,
            max_side: MAX_PX_MAX,
            bytes: 0,
            budget: CACHE_BYTES,
        }
    }

    /// Epoch changes drop all old source bindings. Slots never restart, so an
    /// already-decoding old result cannot match a new root's pending request.
    pub(super) fn clear(&mut self) {
        self.pending.clear();
        self.inflight.clear();
        self.cache.clear();
        self.unavailable.clear();
        self.budget_evicted.clear();
        self.bytes = 0;
    }

    pub(super) fn forget(&mut self, path: &std::path::Path) {
        self.remove(path);
        self.unavailable.remove(path);
        self.budget_evicted.remove(path);
        self.inflight.remove(path);
        self.pending.retain(|_, pending| pending.path != path);
    }

    /// A watcher upsert may mean a placeholder became local without a content
    /// stamp change. Permit another worker-side local-only check in that case.
    pub(super) fn retry(&mut self, path: &std::path::Path) {
        self.unavailable.remove(path);
    }

    pub(super) fn begin_frame(&mut self, ctx: &egui::Context, frame: u64) {
        self.frame = frame;
        self.requests = 0;
        self.max_side = MAX_PX_MAX.min(ctx.input(|i| i.max_texture_side) as u32);
        let mut ready = 0;
        for _ in 0..RESULTS_PER_FRAME {
            if ready >= UPLOADS_PER_FRAME {
                break;
            }
            let Ok(result) = self.pool.rx.try_recv() else {
                break;
            };
            ready += usize::from(matches!(result.outcome, PreviewOutcome::Ready(..)));
            self.accept(ctx, result);
        }
        if !self.pending.is_empty() || !self.pool.rx.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(16));
        }
    }

    pub(super) fn texture(&mut self, entry: &FileEntry) -> Option<(TextureId, Vec2)> {
        let stamp = Stamp::of(entry);
        if self
            .cache
            .get(&entry.path)
            .is_some_and(|cached| cached.stamp != stamp)
        {
            self.remove(&entry.path);
        }
        let cached = self.cache.get_mut(&entry.path)?;
        cached.last_used = self.frame;
        Some((cached.texture.id(), cached.texture.size_vec2()))
    }

    pub(super) fn request(&mut self, entry: &FileEntry, ctx: &egui::Context) {
        if let Some(request) = self.prepare(entry) {
            self.pool.request(request);
            ctx.request_repaint_after(Duration::from_millis(16));
        }
    }

    fn prepare(&mut self, entry: &FileEntry) -> Option<PreviewRequest> {
        if entry.dead
            || entry.family != Family::Image
            || self.max_side == 0
            || self.requests >= REQUESTS_PER_FRAME
        {
            return None;
        }
        let stamp = Stamp::of(entry);
        if let Some((previous, last_wanted)) = self.budget_evicted.get_mut(&entry.path) {
            if *previous == stamp && self.frame <= last_wanted.saturating_add(1) {
                *last_wanted = self.frame;
                return None;
            }
            self.budget_evicted.remove(&entry.path);
        }
        if self
            .cache
            .get(&entry.path)
            .is_some_and(|c| c.stamp == stamp && c.target >= self.max_side)
            || self.unavailable.get(&entry.path) == Some(&stamp)
        {
            return None;
        }
        if self
            .inflight
            .get(&entry.path)
            .and_then(|id| self.pending.get(id))
            .is_some_and(|p| p.stamp == stamp && p.target >= self.max_side)
        {
            return None;
        }
        let id = self.next_slot;
        self.next_slot = self.next_slot.checked_add(1)?;
        self.requests += 1;
        self.pending.insert(
            id,
            Pending {
                path: entry.path.clone(),
                stamp,
                target: self.max_side,
            },
        );
        self.inflight.insert(entry.path.clone(), id);
        Some(PreviewRequest {
            min_edge: THUMB_PX as u32,
            local_only: true,
            id,
            path: entry.path.clone(),
            // A stable path key lets the shared LIFO pool supersede a queued
            // revision. The pending receipt separately pins size and mtime.
            key: format!("atlas-original:{}", entry.path.to_string_lossy()),
            target_px: self.max_side,
            pdf_page: None,
        })
    }

    fn accept(&mut self, ctx: &egui::Context, result: PreviewResult) {
        let Some(pending) = self.pending.remove(&result.id) else {
            return;
        };
        if self.inflight.get(&pending.path) != Some(&result.id) {
            return;
        }
        self.inflight.remove(&pending.path);
        match result.outcome {
            PreviewOutcome::Cancelled => {}
            PreviewOutcome::Unavailable => {
                self.unavailable.insert(pending.path, pending.stamp);
            }
            PreviewOutcome::Ready(width, height, rgba) => {
                let size = [width as usize, height as usize];
                let bytes = size[0].checked_mul(size[1]).and_then(|n| n.checked_mul(4));
                let Some(bytes) = bytes.filter(|&bytes| {
                    bytes == rgba.len()
                        && bytes <= self.budget
                        && width > 0
                        && height > 0
                        && width.max(height) <= pending.target
                        && width.max(height) <= self.max_side
                }) else {
                    self.unavailable.insert(pending.path, pending.stamp);
                    return;
                };
                self.remove(&pending.path);
                while self.bytes + bytes > self.budget {
                    let Some(oldest) = self
                        .cache
                        .iter()
                        .min_by_key(|(_, c)| c.last_used)
                        .map(|(path, _)| path.clone())
                    else {
                        break;
                    };
                    if let Some(old) = self.cache.get(&oldest) {
                        // Keep a continuously visible over-budget neighbor on
                        // its thumbnail instead of decoding it every frame.
                        // Leaving closeup for a frame permits a later retry.
                        self.budget_evicted
                            .insert(oldest.clone(), (old.stamp, old.last_used));
                    }
                    self.remove(&oldest);
                }
                let image = egui::ColorImage::from_rgba_unmultiplied(size, &rgba);
                let texture = ctx.load_texture(
                    format!("atlas-original-{}", result.id),
                    image,
                    egui::TextureOptions::LINEAR,
                );
                self.bytes += bytes;
                self.cache.insert(
                    pending.path,
                    Cached {
                        stamp: pending.stamp,
                        target: pending.target,
                        texture,
                        bytes,
                        last_used: self.frame,
                    },
                );
            }
        }
    }

    fn remove(&mut self, path: &std::path::Path) {
        if let Some(cached) = self.cache.remove(path) {
            self.bytes -= cached.bytes;
        }
    }
}

#[cfg(test)]
mod tests;
