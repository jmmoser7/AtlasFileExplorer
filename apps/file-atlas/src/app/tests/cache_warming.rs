use super::*;

#[test]
fn all_local_images_warm_while_the_camera_stays_zoomed_on_one_card() {
    let mut h = Harness::new("stationary_all_warm");
    let root = h._base.join("pictures");
    std::fs::create_dir(&root).unwrap();
    for index in 0..24 {
        image::RgbaImage::from_pixel(64, 48, image::Rgba([index * 7, 180, 90, 255]))
            .save(root.join(format!("photo-{index:02}.png")))
            .unwrap();
    }
    h.app.set_root(root);
    h.pump_until_idle();
    h.app.auto_zoom_matches = false;
    h.app.anim = None;
    // Isolate this replay's disk-cache namespace so earlier ordinary paints
    // cannot make its offscreen warm proof pass from pre-existing cache hits.
    h.app.new_epoch();
    h.app.key_prefix = format!("stationary-replay-{}/", now_nanos());
    let photo = h
        .app
        .tree
        .as_ref()
        .unwrap()
        .file_pos
        .iter()
        .find(|position| matches!(position.place, FilePlace::Grid))
        .unwrap()
        .rect();
    h.app.cam = Camera {
        z: 8.0,
        offset: h.app.canvas_rect.center().to_vec2() - photo.center().to_vec2() * 8.0,
    };
    let camera = h.app.cam;
    let keys: Vec<_> = h
        .app
        .entries
        .iter()
        .map(|entry| h.app.entry_key(entry))
        .collect();
    assert!(keys.iter().all(|key| !h.app.thumbs.has_local(key)));
    h.app.queue_cache_warming();
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        h.frame();
        assert_eq!(h.app.cam.z, camera.z);
        assert_eq!(h.app.cam.offset, camera.offset);
        if h.app.warm_plan_rx.is_none()
            && h.app.warm_pending == 0
            && keys.iter().all(|key| h.app.thumbs.has_local(key))
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "stationary offscreen warming did not finish: {} outstanding",
            h.app.warm_pending
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    let mut visible = Vec::new();
    h.app
        .tree
        .as_ref()
        .unwrap()
        .files_in_rect(h.app.view_world.unwrap(), &mut visible);
    assert!(
        visible.len() < h.app.entries.len(),
        "fixture must actually leave images offscreen"
    );
    assert_eq!(
        keys.iter()
            .filter(|key| h.app.thumbs.has_local(key))
            .count(),
        24
    );
    assert_eq!(h.app.warm_pending, 0);
    assert_eq!(h.app.warm_jobs.remaining(), 0);
}
