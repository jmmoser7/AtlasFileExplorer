use super::*;

#[test]
fn closeup_host_keeps_thumbnail_until_matching_preview_is_ready() {
    let ctx = egui::Context::default();
    let root = PathBuf::from("atlas-closeup-fixture");
    let mut entries =
        vec![FileEntry::from_abs(&root, root.join("photo.png"), 10, 1, 0, String::new()).unwrap()];
    let key = cache_key(&entries[0].path.to_string_lossy(), 10, 1);
    let pixels = egui::ColorImage::from_rgba_unmultiplied([2, 2], &[255; 16]);
    let thumb = ctx.load_texture("atlas-thumb", pixels.clone(), egui::TextureOptions::LINEAR);
    let sharp = ctx.load_texture(
        "atlas-preview",
        pixels.clone(),
        egui::TextureOptions::LINEAR,
    );
    let (thumb_id, sharp_id) = (thumb.id(), sharp.id());
    let textures = HashMap::from([(key.clone(), ThumbState::Ready(thumb))]);
    let highlighted = HashSet::new();
    let mut previews = HashMap::new();
    let mut pending = Vec::new();
    let mut full_resolution = Vec::new();
    {
        let mut host = SlateMapHost {
            textures: &textures,
            previews: &mut previews,
            entries: &entries,
            highlighted: &highlighted,
            pending: &mut pending,
            full_resolution: &mut full_resolution,
            frame_no: 41,
        };
        host.request_full_resolution(0);
        assert_eq!(host.texture(0).unwrap().0, thumb_id);
        assert_eq!(host.full_resolution.len(), 1);
        assert!(host.pending.is_empty(), "the existing thumb stays resident");
    }
    previews.insert(
        key.clone(),
        super::super::preview::PreviewEntry {
            tex: sharp,
            pixels: pixels.into(),
            px: super::super::preview::PX_EXACT,
            bytes: 16,
            last_used: 0,
        },
    );
    {
        let mut host = SlateMapHost {
            textures: &textures,
            previews: &mut previews,
            entries: &entries,
            highlighted: &highlighted,
            pending: &mut pending,
            full_resolution: &mut full_resolution,
            frame_no: 42,
        };
        assert_eq!(host.texture(0).unwrap().0, sharp_id);
    }
    assert_eq!(previews[&key].last_used, 42);
    entries[0].size += 1;
    let mut host = SlateMapHost {
        textures: &textures,
        previews: &mut previews,
        entries: &entries,
        highlighted: &highlighted,
        pending: &mut pending,
        full_resolution: &mut full_resolution,
        frame_no: 43,
    };
    assert!(
        host.texture(0).is_none(),
        "a changed source cannot reuse old pixels by file ID"
    );
}
