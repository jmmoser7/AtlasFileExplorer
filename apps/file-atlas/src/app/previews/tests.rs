use super::*;
use crossbeam_channel::{unbounded, Sender};

fn entry(name: &str, size: u64, mtime: i64) -> FileEntry {
    FileEntry::from_rel(
        std::path::Path::new("C:/preview-test"),
        name.into(),
        size,
        mtime,
        0,
        String::new(),
    )
}
fn harness() -> (egui::Context, ImagePreviews, Sender<PreviewResult>) {
    let ctx = egui::Context::default();
    let mut cache = ImagePreviews::new();
    let (tx, rx) = unbounded();
    cache.pool.rx = rx.into();
    cache.begin_frame(&ctx, 1);
    (ctx, cache, tx)
}
fn ready(id: u32, width: u32, height: u32) -> PreviewResult {
    PreviewResult {
        id,
        outcome: PreviewOutcome::Ready(width, height, vec![255; (width * height * 4) as usize]),
    }
}

#[test]
fn originals_use_existing_local_only_worker_and_hardware_cap() {
    let (ctx, mut cache, _) = harness();
    let photo = entry("photo.png", 12, 4);
    let request = cache.prepare(&photo).unwrap();
    assert!(request.local_only, "zoom must never hydrate cloud files");
    assert_eq!(
        request.target_px,
        MAX_PX_MAX.min(ctx.input(|i| i.max_texture_side) as u32)
    );
    assert_eq!(request.min_edge, THUMB_PX as u32);
    assert!(
        cache.prepare(&photo).is_none(),
        "one decode per revision, not per paint"
    );
    assert!(cache.prepare(&entry("clip.mp4", 12, 4)).is_none());
    let mut deleted = photo.clone();
    deleted.dead = true;
    assert!(cache.prepare(&deleted).is_none());
}

#[test]
fn changed_revision_cannot_accept_an_old_result_or_reuse_its_gpu_texture() {
    let (ctx, mut cache, _) = harness();
    let old = entry("photo.png", 12, 4);
    let current = entry("photo.png", 15, 5);
    let old_id = cache.prepare(&old).unwrap().id;
    let current_id = cache.prepare(&current).unwrap().id;
    cache.accept(&ctx, ready(old_id, 3, 2));
    assert!(cache.texture(&current).is_none());
    cache.accept(&ctx, ready(current_id, 4, 2));
    assert_eq!(cache.texture(&current).unwrap().1, Vec2::new(4.0, 2.0));
    assert!(
        cache.texture(&entry("photo.png", 16, 5)).is_none(),
        "size alone invalidates"
    );
    assert_eq!(cache.bytes, 0);
    cache.requests = 0;
    let next = cache.prepare(&current).unwrap();
    cache.accept(&ctx, ready(next.id, 4, 2));
    assert!(
        cache.texture(&entry("photo.png", 15, 6)).is_none(),
        "mtime alone invalidates"
    );
}

#[test]
fn clearing_or_forgetting_a_source_discards_late_pixels_and_never_reuses_slots() {
    let (ctx, mut cache, _) = harness();
    let first = entry("photo.png", 12, 4);
    let old = cache.prepare(&first).unwrap();
    cache.clear();
    let second = entry("other.png", 12, 4);
    let current = cache.prepare(&second).unwrap();
    assert_ne!(old.id, current.id);
    cache.accept(&ctx, ready(old.id, 3, 2));
    assert!(cache.texture(&second).is_none());
    cache.forget(&second.path);
    cache.accept(&ctx, ready(current.id, 3, 2));
    assert!(cache.texture(&second).is_none());
    assert_eq!(cache.bytes, 0);
}

#[test]
fn different_roots_with_the_same_relative_file_never_share_a_preview() {
    let (ctx, mut cache, _) = harness();
    let first = entry("photo.png", 12, 4);
    let second = FileEntry::from_rel(
        std::path::Path::new("C:/different-root"),
        "photo.png".into(),
        12,
        4,
        0,
        String::new(),
    );
    let request = cache.prepare(&first).unwrap();
    cache.accept(&ctx, ready(request.id, 3, 2));
    assert!(cache.texture(&second).is_none());
    assert!(cache.texture(&first).is_some());
}

#[test]
fn source_unavailability_is_quiet_until_a_revision_or_hydration_invalidation() {
    let (ctx, mut cache, _) = harness();
    let photo = entry("photo.png", 12, 4);
    let request = cache.prepare(&photo).unwrap();
    cache.accept(
        &ctx,
        PreviewResult {
            id: request.id,
            outcome: PreviewOutcome::Unavailable,
        },
    );
    assert!(cache.prepare(&photo).is_none());
    cache.retry(&photo.path);
    let retry = cache.prepare(&photo).unwrap();
    assert!(retry.local_only);
    cache.accept(
        &ctx,
        PreviewResult {
            id: retry.id,
            outcome: PreviewOutcome::Cancelled,
        },
    );
    cache.requests = 0;
    assert!(
        cache.prepare(&photo).is_some(),
        "queue cancellation is not an unsupported source"
    );
}

#[test]
fn malformed_or_oversized_uploads_are_refused_without_losing_existing_textures() {
    let (ctx, mut cache, _) = harness();
    let photo = entry("photo.png", 12, 4);
    let good = cache.prepare(&photo).unwrap();
    cache.accept(&ctx, ready(good.id, 2, 2));
    let other = entry("other.png", 12, 4);
    let bad = cache.prepare(&other).unwrap();
    cache.accept(
        &ctx,
        PreviewResult {
            id: bad.id,
            outcome: PreviewOutcome::Ready(2, 2, vec![0; 15]),
        },
    );
    assert!(cache.texture(&other).is_none());
    assert!(cache.texture(&photo).is_some());
    cache.requests = 0;
    let oversize = cache.prepare(&entry("oversize.png", 12, 4)).unwrap();
    cache.accept(
        &ctx,
        PreviewResult {
            id: oversize.id,
            outcome: PreviewOutcome::Ready(
                MAX_PX_MAX + 1,
                1,
                vec![0; ((MAX_PX_MAX + 1) * 4) as usize],
            ),
        },
    );
    assert_eq!(cache.bytes, 16);
}

#[test]
fn lru_residency_and_per_frame_admission_and_uploads_are_bounded() {
    let (ctx, mut cache, tx) = harness();
    cache.budget = 32;
    let first = entry("first.png", 12, 4);
    let second = entry("second.png", 12, 4);
    let a = cache.prepare(&first).unwrap();
    let b = cache.prepare(&second).unwrap();
    assert!(cache.prepare(&entry("third.png", 12, 4)).is_none());
    tx.send(ready(a.id, 2, 2)).unwrap();
    tx.send(ready(b.id, 2, 2)).unwrap();
    cache.begin_frame(&ctx, 2);
    assert_eq!(cache.cache.len(), UPLOADS_PER_FRAME);
    cache.begin_frame(&ctx, 3);
    assert_eq!(cache.cache.len(), 2);
    cache.begin_frame(&ctx, 4);
    cache.texture(&first);
    let third = entry("third.png", 12, 4);
    let c = cache.prepare(&third).unwrap();
    cache.accept(&ctx, ready(c.id, 2, 2));
    assert_eq!(cache.bytes, 32);
    assert!(cache.texture(&first).is_some());
    assert!(cache.texture(&second).is_none());
    assert!(cache.texture(&third).is_some());
}

#[test]
fn continuously_visible_budget_evictions_do_not_ping_pong_decodes() {
    let (ctx, mut cache, _) = harness();
    cache.budget = 16;
    let first = entry("first.png", 12, 4);
    let second = entry("second.png", 12, 4);
    let a = cache.prepare(&first).unwrap();
    cache.accept(&ctx, ready(a.id, 2, 2));
    let b = cache.prepare(&second).unwrap();
    cache.accept(&ctx, ready(b.id, 2, 2));
    assert!(cache.texture(&first).is_none());
    let slots = cache.next_slot;
    for frame in 2..=20 {
        cache.begin_frame(&ctx, frame);
        assert!(cache.prepare(&first).is_none());
        assert!(cache.prepare(&second).is_none());
    }
    assert_eq!(
        cache.next_slot, slots,
        "visible neighbors must not decode and evict each other indefinitely"
    );
    cache.begin_frame(&ctx, 21); // the first image leaves closeup
    cache.begin_frame(&ctx, 22);
    assert!(
        cache.prepare(&first).is_some(),
        "returning after leaving closeup permits a deliberate retry"
    );
}

#[test]
fn real_async_decode_replaces_the_thumbnail_tier_with_native_source_dimensions() {
    let folder = std::env::temp_dir().join(format!(
        "atlas-original-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&folder).unwrap();
    let path = folder.join("source.png");
    image::RgbaImage::from_pixel(768, 384, image::Rgba([45, 170, 210, 255]))
        .save(&path)
        .unwrap();
    let photo = FileEntry::from_abs(
        &folder,
        path.clone(),
        std::fs::metadata(&path).unwrap().len(),
        1,
        1,
        String::new(),
    )
    .unwrap();
    let ctx = egui::Context::default();
    let mut cache = ImagePreviews::new();
    cache.begin_frame(&ctx, 1);
    cache.request(&photo, &ctx);
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    let mut frame = 1;
    while cache.texture(&photo).is_none() {
        assert!(
            std::time::Instant::now() < deadline,
            "original image did not arrive asynchronously"
        );
        std::thread::sleep(Duration::from_millis(5));
        frame += 1;
        cache.begin_frame(&ctx, frame);
    }
    assert_eq!(cache.texture(&photo).unwrap().1, Vec2::new(768.0, 384.0));
    let slots = cache.next_slot;
    cache.request(&photo, &ctx);
    assert_eq!(
        cache.next_slot, slots,
        "closer zoom retains the source-resolution texture"
    );
    drop(cache);
    std::fs::remove_file(path).unwrap();
    std::fs::remove_dir(folder).unwrap();
}
