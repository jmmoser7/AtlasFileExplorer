use super::sheet::paint_sheet_tile;
use super::*;
use atlas_core::pack_sheet::SheetTile;
use eframe::egui::{self, LayerId};

#[derive(Default)]
struct Media {
    previews: Vec<u32>,
    originals: Vec<u32>,
}

impl MapMedia for Media {
    fn texture(&mut self, _: u32) -> Option<(TextureId, Vec2)> {
        Some((TextureId::User(123), Vec2::new(4096.0, 2048.0)))
    }
    fn avg_color(&self, _: u32) -> Option<[u8; 3]> {
        None
    }
    fn request_preview(&mut self, file: u32) {
        self.previews.push(file);
    }
    fn request_full_resolution(&mut self, file: u32) {
        self.originals.push(file);
    }
    fn request_color(&mut self, _: u32) {}
    fn folder_heat(&self, _: usize) -> Option<f32> {
        None
    }
    fn is_staged(&self, _: &str) -> bool {
        false
    }
}

fn paint(z: f32, packed: bool, ext: &str) -> (Media, egui::FullOutput) {
    paint_tile(z, packed, ext, SheetTile::File(0))
}

fn paint_tile(z: f32, packed: bool, ext: &str, tile: SheetTile) -> (Media, egui::FullOutput) {
    paint_fixture(z, packed, ext, tile, 3)
}

fn paint_fixture(
    z: f32,
    packed: bool,
    ext: &str,
    tile: SheetTile,
    lod: u8,
) -> (Media, egui::FullOutput) {
    let root = Path::new("C:/closeup-fixture");
    let entries = vec![FileEntry::from_rel(
        root,
        format!("image.{ext}"),
        1000,
        0,
        0,
        String::new(),
    )];
    let ctx = egui::Context::default();
    let canvas = Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 800.0));
    let mut media = Media::default();
    let out = ctx.run(
        egui::RawInput {
            screen_rect: Some(canvas),
            ..Default::default()
        },
        |ctx| {
            let mut args = PaintArgs {
                canvas,
                cam: FolderCam {
                    z,
                    offset: Vec2::ZERO,
                },
                palette: Palette::light(),
                style: MapStyle::default(),
                hover: MapHover::default(),
                selection: &HashSet::new(),
                entries: &entries,
                file_match: &[true],
                root,
                lod,
            };
            let painter = ctx
                .layer_painter(LayerId::background())
                .with_clip_rect(canvas);
            let world = Rect::from_min_size(Pos2::ZERO, Vec2::new(150.0, 118.0));
            if packed {
                paint_sheet_tile(&painter, &mut args, &mut media, tile, world);
            } else {
                paint_file_card(&painter, &mut args, &mut media, 0, world, false, None);
            }
        },
    );
    (media, out)
}

#[test]
fn closeup_tree_and_packed_images_request_originals() {
    for packed in [false, true] {
        let (media, _) = paint(12.0, packed, "png");
        assert_eq!(
            media.originals,
            [0],
            "packed={packed}: close-up still only requests a thumbnail"
        );
        let (media, _) = paint(1.0, packed, "png");
        assert!(
            media.originals.is_empty(),
            "overview must retain cheap thumbnails"
        );
        assert_eq!(media.previews, [0]);
        let (media, _) = paint(12.0, packed, "pdf");
        assert!(
            media.originals.is_empty(),
            "the requested image mode must not change document cards"
        );
    }
}

#[test]
fn closeup_threshold_is_strict_half_area_and_independent_of_pan() {
    let canvas = Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 800.0));
    let half = Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 400.0));
    assert!(!image_closeup(Family::Image, half, canvas));
    let enlarged = Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 401.0));
    assert!(image_closeup(Family::Image, enlarged, canvas));
    assert!(image_closeup(
        Family::Image,
        enlarged.translate(Vec2::splat(-900.0)),
        canvas
    ));
    assert!(image_closeup(
        Family::Image,
        Rect::from_min_size(Pos2::ZERO, enlarged.size() * 2.0),
        canvas
    ));
    assert!(!image_closeup(Family::Doc, enlarged, canvas));
    assert!(!image_closeup(Family::Image, Rect::NOTHING, canvas));
    assert!(!image_closeup(Family::Image, enlarged, Rect::NOTHING));
}

#[test]
fn image_metadata_hides_only_during_closeup_and_returns_on_zoom_out() {
    let has_text = |out: &egui::FullOutput| {
        out.shapes
            .iter()
            .any(|s| matches!(&s.shape, egui::Shape::Text(_)))
    };
    assert!(has_text(&paint(1.0, false, "png").1));
    assert!(
        !has_text(&paint(12.0, false, "png").1),
        "image information still overlays the close-up"
    );
    assert!(has_text(&paint(12.0, false, "pdf").1));
    assert!(has_text(&paint(1.0, false, "png").1));
}

#[test]
fn enlarged_folder_stack_keeps_its_thumbnail_recipe() {
    let (media, _) = paint_tile(
        12.0,
        true,
        "png",
        SheetTile::Stack {
            dir: 0,
            cover: 0,
            count: 12,
        },
    );
    assert!(media.originals.is_empty());
    assert_eq!(media.previews, [0]);
}

#[test]
fn closeup_shows_the_complete_image_at_its_original_aspect() {
    for packed in [false, true] {
        let (_, output) = paint(12.0, packed, "png");
        let image = output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Mesh(mesh) if mesh.texture_id == TextureId::User(123) => Some(mesh),
                _ => None,
            })
            .expect("image was painted");
        let uv = image.vertices.iter().fold(Rect::NOTHING, |r, v| {
            r.union(Rect::from_min_max(v.uv, v.uv))
        });
        assert_eq!(uv, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)));
        let bounds = image.calc_bounds();
        assert!((bounds.width() / bounds.height() - 2.0).abs() < 0.001);
    }
}

#[test]
fn individual_thumbnails_survive_every_zoom_lod() {
    for packed in [false, true] {
        for lod in 0..=3 {
            for ext in ["png", "psd", "pdf"] {
                let (media, output) = paint_fixture(0.02, packed, ext, SheetTile::File(0), lod);
                assert!(
                    output.shapes.iter().any(|s| matches!(&s.shape,
                    egui::Shape::Mesh(m) if m.texture_id == TextureId::User(123))),
                    "{ext} packed={packed} lod={lod}: a ready thumbnail became a color swatch"
                );
                assert_eq!(
                    media.previews,
                    [0],
                    "visible thumbnails must be requested even at distant zoom"
                );
                assert!(
                    media.originals.is_empty(),
                    "distant zoom does not need an original-image decode"
                );
            }
        }
    }
}
