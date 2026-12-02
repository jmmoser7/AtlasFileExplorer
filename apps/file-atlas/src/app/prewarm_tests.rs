use super::*;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Mutex;

#[test]
fn prewarm_retries_the_same_file_under_backpressure_and_honors_cancel() {
    let request = || ThumbRequest {
        id: 7,
        generation: atlas_core::thumbs::PINNED_GENERATION,
        path: PathBuf::from("offscreen.png"),
        key: "offscreen".into(),
        color_only: false,
        shared_dir: None,
        src_bytes: 12,
        pdf_page: None,
    };
    let cancel = AtomicBool::new(false);
    let attempts = std::cell::Cell::new(0);
    enqueue_prewarm(request(), &cancel, |req| {
        assert_eq!(req.key, "offscreen");
        attempts.set(attempts.get() + 1);
        if attempts.get() < 3 {
            Err(req)
        } else {
            Ok(())
        }
    });
    assert_eq!(attempts.get(), 3);
    attempts.set(0);
    enqueue_prewarm(request(), &cancel, |req| {
        attempts.set(attempts.get() + 1);
        cancel.store(true, Ordering::Relaxed);
        Err(req)
    });
    assert_eq!(
        attempts.get(),
        1,
        "cancellation must release a waiting discovery worker"
    );
}

fn make_project(root: &std::path::Path, name: &str) -> PathBuf {
    let project = root.join(name);
    let anchor = project
        .join("02 DESIGN")
        .join("05 RESOURCES")
        .join("03 DATA");
    std::fs::create_dir_all(&anchor).unwrap();
    project
}

fn run_walk(dir: PathBuf) -> (Vec<ThumbRequest>, usize, usize, u64) {
    run_walk_opts(
        dir,
        PrewarmWalkOpts {
            portal_mode: PrewarmPortalMode::Normal,
            portal_threshold: 100,
        },
    )
}

fn run_walk_opts(dir: PathBuf, opts: PrewarmWalkOpts) -> (Vec<ThumbRequest>, usize, usize, u64) {
    let reqs = Mutex::new(Vec::new());
    let queued = AtomicUsize::new(0);
    let bytes = AtomicU64::new(0);
    let repos = AtomicUsize::new(0);
    let cancel = AtomicBool::new(false);
    prewarm_walk(
        dir,
        &|r| reqs.lock().unwrap().push(r),
        &|r| reqs.lock().unwrap().push(r),
        opts,
        PrewarmTally {
            queued: &queued,
            bytes_queued: &bytes,
            repos: &repos,
            cancel: &cancel,
        },
    );
    (
        reqs.into_inner().unwrap(),
        queued.load(Ordering::Relaxed),
        repos.load(Ordering::Relaxed),
        bytes.load(Ordering::Relaxed),
    )
}

fn run_walk_lanes(
    dir: PathBuf,
    opts: PrewarmWalkOpts,
) -> (Vec<ThumbRequest>, Vec<ThumbRequest>, usize) {
    let normal = Mutex::new(Vec::new());
    let deferred = Mutex::new(Vec::new());
    let queued = AtomicUsize::new(0);
    let bytes = AtomicU64::new(0);
    let repos = AtomicUsize::new(0);
    let cancel = AtomicBool::new(false);
    prewarm_walk(
        dir,
        &|r| normal.lock().unwrap().push(r),
        &|r| deferred.lock().unwrap().push(r),
        opts,
        PrewarmTally {
            queued: &queued,
            bytes_queued: &bytes,
            repos: &repos,
            cancel: &cancel,
        },
    );
    (
        normal.into_inner().unwrap(),
        deferred.into_inner().unwrap(),
        queued.load(Ordering::Relaxed),
    )
}

#[test]
fn prewarm_creates_repositories_for_projects_below_picked_folder() {
    let root = std::env::temp_dir().join(format!("nfa_pw_below_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let office = root.join("NYC");
    let p1 = make_project(&office, "26001 - Tower");
    let p2 = make_project(&office, "26002 - Museum");
    std::fs::write(p1.join("a.png"), b"x").unwrap();
    std::fs::write(p2.join("02 DESIGN").join("b.jpg"), b"xy").unwrap();
    // A file outside any project has no shared repository.
    std::fs::write(office.join("loose.png"), b"xyz").unwrap();

    let (reqs, queued, repos, bytes) = run_walk(office.clone());
    assert_eq!(queued, 3);
    assert_eq!(
        repos, 2,
        "one repository per project found while descending"
    );
    assert_eq!(bytes, 6);
    let cache1 = p1
        .join("02 DESIGN")
        .join("05 RESOURCES")
        .join("03 DATA")
        .join(atlas_core::thumbs::CACHE_DIR_NAME);
    let cache2 = p2
        .join("02 DESIGN")
        .join("05 RESOURCES")
        .join("03 DATA")
        .join(atlas_core::thumbs::CACHE_DIR_NAME);
    assert!(cache1.is_dir(), "repository created for project 1");
    assert!(cache2.is_dir(), "repository created for project 2");

    // Each queued file carries its own project's repository (or none),
    // and keys are project-root-relative so any machine agrees.
    for r in &reqs {
        let name = r.path.file_name().unwrap().to_string_lossy().into_owned();
        match name.as_str() {
            "a.png" => {
                assert_eq!(r.shared_dir.as_deref(), Some(&cache1));
                assert_eq!(r.key, cache_key("a.png", 1, mtime_of_file(&r.path)));
            }
            "b.jpg" => {
                assert_eq!(r.shared_dir.as_deref(), Some(&cache2));
                // `rel` (and therefore cache keys) are backslash-separated
                // on every platform so machines agree on shared keys.
                assert_eq!(
                    r.key,
                    cache_key("02 DESIGN\\b.jpg", 2, mtime_of_file(&r.path))
                );
            }
            "loose.png" => assert!(r.shared_dir.is_none()),
            other => panic!("unexpected file {other}"),
        }
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn prewarm_from_subfolder_finds_repository_above() {
    let root = std::env::temp_dir().join(format!("nfa_pw_above_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let project = make_project(&root, "26003 - Bridge");
    let sketches = project.join("02 DESIGN").join("01 SKETCHES");
    std::fs::create_dir_all(&sketches).unwrap();
    std::fs::write(sketches.join("c.png"), b"x").unwrap();

    let (reqs, queued, repos, _) = run_walk(sketches.clone());
    assert_eq!(queued, 1);
    assert_eq!(repos, 1, "repository discovered by walking up");
    let cache = project
        .join("02 DESIGN")
        .join("05 RESOURCES")
        .join("03 DATA")
        .join(atlas_core::thumbs::CACHE_DIR_NAME);
    assert!(cache.is_dir());
    assert_eq!(reqs[0].shared_dir.as_deref(), Some(&cache));
    // Key is project-root-relative even though a subfolder was picked;
    // keys use backslashes on every platform so machines agree.
    let rel = "02 DESIGN\\01 SKETCHES\\c.png";
    assert_eq!(reqs[0].key, cache_key(rel, 1, mtime_of_file(&reqs[0].path)));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn prewarm_cancel_stops_the_walk() {
    let root = std::env::temp_dir().join(format!("nfa_pw_cancel_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("d.png"), b"x").unwrap();
    let reqs = Mutex::new(Vec::new());
    let queued = AtomicUsize::new(0);
    let bytes = AtomicU64::new(0);
    let repos = AtomicUsize::new(0);
    let cancel = AtomicBool::new(true); // cancelled before it starts
    prewarm_walk(
        root.clone(),
        &|r| reqs.lock().unwrap().push(r),
        &|r| reqs.lock().unwrap().push(r),
        PrewarmWalkOpts {
            portal_mode: PrewarmPortalMode::Normal,
            portal_threshold: 100,
        },
        PrewarmTally {
            queued: &queued,
            bytes_queued: &bytes,
            repos: &repos,
            cancel: &cancel,
        },
    );
    assert_eq!(queued.load(Ordering::Relaxed), 0);
    assert!(reqs.into_inner().unwrap().is_empty());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn prewarm_deprioritizes_portal_sized_folders() {
    let root = std::env::temp_dir().join(format!("nfa_pw_portal_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let small = root.join("sketches");
    std::fs::create_dir_all(&small).unwrap();
    std::fs::write(small.join("a.png"), b"x").unwrap();
    let frames = root.join("frames");
    std::fs::create_dir_all(&frames).unwrap();
    for i in 0..101 {
        std::fs::write(frames.join(format!("f{i:03}.png")), b"x").unwrap();
    }

    let (normal, deferred, queued) = run_walk_lanes(
        root.clone(),
        PrewarmWalkOpts {
            portal_mode: PrewarmPortalMode::Defer,
            portal_threshold: 100,
        },
    );
    assert_eq!(queued, 102);
    assert_eq!(normal.len(), 1, "small folder stays on the normal lane");
    assert_eq!(deferred.len(), 101, "portal-sized folder is deferred");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn prewarm_skip_mode_omits_portal_folders_but_walks_below_them() {
    let root = std::env::temp_dir().join(format!("nfa_pw_skip_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let small = root.join("sketches");
    std::fs::create_dir_all(&small).unwrap();
    std::fs::write(small.join("a.png"), b"x").unwrap();
    // Portal-sized frame dump with a normal-sized subfolder inside it.
    let frames = root.join("frames");
    let nested = frames.join("selects");
    std::fs::create_dir_all(&nested).unwrap();
    for i in 0..101 {
        std::fs::write(frames.join(format!("f{i:03}.png")), b"x").unwrap();
    }
    std::fs::write(nested.join("pick.png"), b"x").unwrap();

    let (normal, deferred, queued) = run_walk_lanes(
        root.clone(),
        PrewarmWalkOpts {
            portal_mode: PrewarmPortalMode::Skip,
            portal_threshold: 100,
        },
    );
    assert_eq!(deferred.len(), 0, "skip mode never uses the deferred lane");
    let names: Vec<String> = normal
        .iter()
        .map(|r| r.path.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(queued, 2, "dump files are skipped, not deferred");
    assert!(names.contains(&"a.png".to_string()));
    assert!(
        names.contains(&"pick.png".to_string()),
        "subfolders inside a skipped dump are still walked"
    );
    let _ = std::fs::remove_dir_all(&root);
}

fn mtime_of_file(p: &std::path::Path) -> i64 {
    scanner::mtime_of(&std::fs::metadata(p).unwrap())
}
