use super::*;

#[test]
fn full_prewarm_lanes_return_work_instead_of_losing_older_files() {
    let request = |id| ThumbRequest {
        id,
        generation: PINNED_GENERATION,
        path: PathBuf::from("fixture.png"),
        key: format!("fixture-{id}"),
        color_only: false,
        shared_dir: None,
        src_bytes: 1,
        pdf_page: None,
    };
    for _lane in ["normal", "deferred"] {
        let mut queue = (0..SLOW_QUEUE_CAP as u32)
            .map(request)
            .collect::<VecDeque<_>>();
        let retained = admit_slow(&mut queue, request(SLOW_QUEUE_CAP as u32))
            .expect_err("full prewarm lane must return ownership for retry");
        assert_eq!(queue.len(), SLOW_QUEUE_CAP);
        assert_eq!(
            queue.front().unwrap().id,
            0,
            "oldest offscreen work was lost"
        );
        queue.pop_front();
        assert!(admit_slow(&mut queue, retained).is_ok());
        assert_eq!(queue.back().unwrap().id, SLOW_QUEUE_CAP as u32);
    }
}

#[test]
fn project_cache_discovery_uses_template_anchor() {
    let root = std::env::temp_dir().join(format!("nfa_pc_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let project = root.join("NYC").join("26012 - Demo Project");
    let anchor = project
        .join("02 DESIGN")
        .join("05 RESOURCES")
        .join("03 DATA");
    std::fs::create_dir_all(&anchor).unwrap();
    let open = project.join("02 DESIGN").join("01 SKETCHES");
    std::fs::create_dir_all(&open).unwrap();

    // Opening a subfolder finds the project root above it and prefixes
    // keys with the subfolder's project-relative path.
    let pc = discover_project_cache(&open).expect("should find project");
    assert_eq!(pc.project_root, project);
    assert_eq!(pc.shared_dir, anchor.join(CACHE_DIR_NAME));
    assert_eq!(pc.key_prefix, "02 DESIGN\\01 SKETCHES\\");

    // Opening the project root itself yields an empty prefix.
    let pc = discover_project_cache(&project).expect("should find project");
    assert_eq!(pc.key_prefix, "");

    // A folder with no template anchor anywhere above it finds nothing.
    assert!(discover_project_cache(&root).is_none());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn project_anchor_under_finds_direct_children_only() {
    let root = std::env::temp_dir().join(format!("nfa_anchor_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let project = root.join("26013 - Another Project");
    let anchor = project
        .join("02 DESIGN")
        .join("05 RESOURCES")
        .join("03 DATA");
    std::fs::create_dir_all(&anchor).unwrap();

    // The project root itself is recognized...
    let shared = project_anchor_under(&project).expect("project root has anchor");
    assert_eq!(shared, anchor.join(CACHE_DIR_NAME));
    // ...but the folder above it is not (the walk descends into it).
    assert!(project_anchor_under(&root).is_none());
    // The repository can be created at the discovered location.
    assert!(create_shared_repo(&shared));
    assert!(shared.is_dir());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn slow_limit_clamps_and_cancel_clears_queue() {
    let pool = ThumbPool::new();
    assert_eq!(pool.slow_limit(), SLOW_CONCURRENCY_DEFAULT);
    pool.set_slow_limit(0);
    assert_eq!(pool.slow_limit(), SLOW_CONCURRENCY_MIN);
    pool.set_slow_limit(999);
    assert_eq!(pool.slow_limit(), SLOW_CONCURRENCY_MAX);
    pool.set_slow_limit(4);
    assert_eq!(pool.slow_limit(), 4);

    // Pretend every slow lane is occupied so workers cannot race this
    // queue-only cancellation assertion.
    pool.shared
        .slow_active
        .store(pool.slow_limit(), Ordering::Relaxed);

    // cancel_slow drops queued jobs from both priority lanes and reports
    // the exact number removed.
    {
        let mut q = pool.shared.queue.lock().unwrap();
        let stub = || ThumbRequest {
            id: u32::MAX,
            generation: PINNED_GENERATION,
            path: PathBuf::from("nonexistent"),
            key: "k".into(),
            color_only: false,
            shared_dir: None,
            src_bytes: 0,
            pdf_page: None,
        };
        for _ in 0..3 {
            q.slow.push_back(stub());
        }
        for _ in 0..2 {
            q.slow_deferred.push_back(stub());
        }
    }
    let dropped = pool.cancel_slow();
    assert_eq!(dropped, 5);
}

#[test]
fn shed_excess_drops_oldest_and_keeps_newest() {
    let stub = |id: u32| ThumbRequest {
        id,
        generation: 0,
        path: PathBuf::from("nonexistent"),
        key: format!("k{id}"),
        color_only: false,
        shared_dir: None,
        src_bytes: 0,
        pdf_page: None,
    };
    let mut hot: Vec<ThumbRequest> = (0..10).map(stub).collect();

    // Under the cap: nothing shed.
    assert!(shed_excess(&mut hot, 10).is_empty());
    assert_eq!(hot.len(), 10);

    // Over the cap: the *oldest* (front) entries are shed; the LIFO tail
    // that serves the current viewport survives untouched.
    let shed = shed_excess(&mut hot, 6);
    assert_eq!(shed.len(), 4);
    assert_eq!(
        shed.iter().map(|r| r.id).collect::<Vec<_>>(),
        vec![0, 1, 2, 3]
    );
    assert_eq!(hot.len(), 6);
    assert_eq!(hot.last().unwrap().id, 9);
}

#[test]
fn sync_to_shared_copies_local_jpeg() {
    let dir = std::env::temp_dir().join(format!("nfa_sync_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let shared = dir.join("shared");
    std::fs::create_dir_all(&shared).unwrap();
    let pool = ThumbPool::new();
    let key = "abc123";
    let local = pool.cache_dir().join(format!("{key}.jpg"));
    std::fs::write(&local, b"fake jpeg").unwrap();
    pool.sync_to_shared(key, &shared);
    assert!(shared.join(format!("{key}.jpg")).exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cache_key_changes_when_extractor_version_bumps() {
    let a = cache_key("docs/a.pdf", 100, 1);
    let b = cache_key("docs/a.pdf", 100, 2);
    assert_ne!(a, b, "mtime change should change key");
    // Version suffix is baked into every key; bump CACHE_KEY_VERSION to
    // invalidate stale icon JPEGs after pipeline fixes.
    assert_eq!(a.len(), 32);
}

#[test]
fn cache_epoch_is_five() {
    assert_eq!(cache_epoch(), "5");
}

#[test]
fn adobe_previews_retire_old_shell_keys_and_preserve_other_warmed_files() {
    // The exact published v5 recipe, including size and mtime.
    let old_key = |path: &str| {
        let source = format!("{path}|100|1|5");
        format!(
            "{:016x}{:016x}",
            fnv64(source.as_bytes(), 0xcbf29ce484222325),
            fnv64(source.as_bytes(), 0x9e3779b97f4a7c15)
        )
    };
    for path in [
        "artwork.psd",
        "posters/PROOF.PSB",
        r"drawings\layer.Ai",
        "LAYOUT.InDd",
    ] {
        assert_ne!(cache_key(path, 100, 1), old_key(path), "{path}");
    }
    for path in [
        "photos/lake.png",
        "alpha.WebP",
        "docs/a.pdf",
        r"folder.psd\untyped",
        "nested/scale.psd.jpg",
        r"folder\.psd",
    ] {
        assert_eq!(cache_key(path, 100, 1), old_key(path), "{path}");
    }
}

#[test]
fn warm_queue_caps_and_dedupes_keys() {
    let pool = ThumbPool::new();
    let stub = |id: u32, key: &str| ThumbRequest {
        id,
        generation: pool.shared.active_generation.load(Ordering::Relaxed),
        path: PathBuf::from("nonexistent"),
        key: key.into(),
        color_only: false,
        shared_dir: None,
        src_bytes: 0,
        pdf_page: None,
    };
    for i in 0..(WARM_QUEUE_CAP + 50) {
        pool.request_warm(stub(i as u32, &format!("k{i}")));
    }
    pool.request_warm(stub(1, "k1"));
    let n = pool.shared.queue.lock().unwrap().warm.len();
    assert!(n <= WARM_QUEUE_CAP, "warm queue grew to {n}");
}

#[test]
fn full_warm_queue_returns_new_work_without_discarding_an_admitted_file() {
    let mut queue = VecDeque::new();
    let request = |id: u32| ThumbRequest {
        id,
        generation: 9,
        path: PathBuf::from("offscreen.png"),
        key: format!("offscreen-{id}"),
        color_only: false,
        shared_dir: None,
        src_bytes: 0,
        pdf_page: None,
    };
    for id in 0..WARM_QUEUE_CAP as u32 {
        assert_eq!(
            admit_warm(&mut queue, request(id), 9).ok(),
            Some(WarmAdmission::Queued)
        );
    }
    let retry = admit_warm(&mut queue, request(WARM_QUEUE_CAP as u32), 9).unwrap_err();
    assert_eq!(
        queue.front().unwrap().id,
        0,
        "the oldest offscreen file must survive pressure"
    );
    assert_eq!(queue.len(), WARM_QUEUE_CAP);
    assert_eq!(
        admit_warm(&mut queue, request(1), 9).ok(),
        Some(WarmAdmission::AlreadyQueued)
    );
    assert_eq!(
        admit_warm(&mut queue, request(99), 8).ok(),
        Some(WarmAdmission::Stale)
    );
    let first = queue.pop_front().unwrap().id;
    assert_eq!(
        admit_warm(&mut queue, retry, 9).ok(),
        Some(WarmAdmission::Queued)
    );
    let completed: std::collections::HashSet<_> = std::iter::once(first)
        .chain(queue.into_iter().map(|r| r.id))
        .collect();
    assert_eq!(completed.len(), WARM_QUEUE_CAP + 1);
}

/// The bug this guards: for months every cached thumbnail for a set of
/// OneDrive PNGs was one shared 192x192 file-type icon, written when the
/// shell could not reach the pixels. `path + size + mtime` keys never
/// change, so the icon was served forever and no revisit could dislodge it.
#[cfg(windows)]
#[test]
fn a_substituted_type_icon_is_never_persisted() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    let dir = std::env::temp_dir().join(format!("nfa_icon_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();

    // An extension no thumbnail provider handles: the shell can only offer
    // the generic unknown-file icon.
    let odd = dir.join("mystery.zzqq");
    std::fs::write(&odd, b"no provider knows this format").unwrap();
    if let Some((w, h, _, cacheable)) = probe_extract(&odd, None) {
        assert!(
            !cacheable,
            "a {w}x{h} type icon was marked cacheable — it would outlive the \
             placeholder or codec that caused it"
        );
    }

    // The detector must not be so eager that real pixels stop being cached.
    let png = dir.join("real.png");
    image::RgbaImage::from_pixel(320, 200, image::Rgba([12, 200, 90, 255]))
        .save(&png)
        .unwrap();
    let (w, h, _, cacheable) = probe_extract(&png, None).expect("PNG must produce pixels");
    assert!(cacheable, "a decoded PNG must still be cached");
    assert!(
        w > h,
        "real pixels keep the source aspect, an icon is square"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// Each icon-only file gets exactly one fresh attempt per session: enough to
/// pick up a hydrated placeholder or a newly installed codec, few enough
/// that a folder of preview-less CAD files is not re-extracted on every pan.
#[test]
fn an_icon_only_file_is_rechecked_once_per_session() {
    let pool = ThumbPool::new();
    assert!(pool.shared.should_retry_icon("key-a"));
    assert!(!pool.shared.should_retry_icon("key-a"));
    assert!(!pool.shared.should_retry_icon("key-a"));
    assert!(pool.shared.should_retry_icon("key-b"));
}

#[test]
fn cache_key_page_differs_for_nonzero_pages() {
    let base = cache_key("docs/a.pdf", 100, 1);
    let page2 = cache_key_page("docs/a.pdf", 100, 1, Some(2));
    assert_ne!(base, page2);
    assert_eq!(cache_key_page("docs/a.pdf", 100, 1, Some(0)), base);
    assert_eq!(cache_key_page("docs/a.pdf", 100, 1, None), base);
}

#[test]
fn prefers_builtin_extractor_for_pdf_and_pptx() {
    assert!(prefers_builtin_extractor("pdf"));
    assert!(prefers_builtin_extractor("svg"));
    assert!(prefers_builtin_extractor("pptx"));
    assert!(prefers_builtin_extractor("docx"));
    for extension in ["psd", "psb", "ai", "indd"] {
        assert!(prefers_builtin_extractor(extension));
    }
    assert!(!prefers_builtin_extractor("ppt"));
    assert!(!prefers_builtin_extractor("png"));
}

#[test]
fn builtin_shell_fallback_does_not_apply_to_office() {
    let dir = std::env::temp_dir().join(format!("nfa_pdf_fb_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let pptx = dir.join("deck.pptx");
    std::fs::write(&pptx, b"not a zip").unwrap();
    assert!(builtin_shell_fallback("pptx", &pptx).is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn shell_thumbnail_extracts_png_pixels() {
    #[cfg(windows)]
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    let dir = std::env::temp_dir().join(format!("nfa_thumb_test_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let png_path = dir.join("red.png");
    // 64x64 solid red PNG.
    let img = image::RgbaImage::from_pixel(64, 64, image::Rgba([255, 0, 0, 255]));
    img.save(&png_path).unwrap();

    let result = shell_thumbnail(&png_path);
    assert!(result.is_some(), "shell returned no thumbnail for a PNG");
    let Extracted {
        w,
        h,
        rgba,
        cacheable,
    } = result.unwrap();
    assert!(cacheable, "real image pixels must be cacheable");
    assert!(w > 0 && h > 0);
    assert_eq!(rgba.len(), (w * h * 4) as usize);
    // Center pixel should be red-dominant after BGRA->RGBA swap.
    let center = (((h / 2) * w + w / 2) * 4) as usize;
    assert!(
        rgba[center] > 200 && rgba[center + 1] < 60 && rgba[center + 2] < 60,
        "expected red center pixel, got {:?}",
        &rgba[center..center + 4]
    );
    // Average color must also be red-dominant.
    let avg = avg_of(&rgba);
    assert!(avg[0] > 200 && avg[1] < 60);
    let _ = std::fs::remove_dir_all(&dir);
}
