use super::{contained_image, image_closeup, MapMedia, PaintArgs};
use crate::canvas_scale;
use atlas_core::pack_sheet::{PackedSheet, SheetTile};
use eframe::egui::{Color32, CornerRadius, Painter, Pos2, Rect, Stroke, StrokeKind, Vec2};

/// Flush image tiles: no card fill, no fillet, no default border.
pub fn paint_sheet<M: MapMedia>(
    painter: &Painter,
    sheet: &PackedSheet,
    args: &mut PaintArgs<'_>,
    media: &mut M,
) {
    let view = Rect::from_min_max(args.cam.s2w(args.canvas.min), args.cam.s2w(args.canvas.max));
    for (_i, world, tile) in sheet.visible_cells(view) {
        paint_sheet_tile(painter, args, media, tile, world);
    }
}

pub(super) fn paint_sheet_tile<M: MapMedia>(
    painter: &Painter,
    args: &mut PaintArgs<'_>,
    media: &mut M,
    tile: SheetTile,
    world: Rect,
) {
    let p = args.palette;
    let f = tile.cover();
    let Some(e) = args.entries.get(f as usize) else {
        return;
    };
    let sr = args.cam.w2s_rect(world);
    if sr.width() < 0.5 || sr.height() < 0.5 {
        return;
    }
    let selected = args.selection.contains(&f);
    let hovered = match tile {
        SheetTile::File(id) => args.hover.file == Some(id),
        SheetTile::Stack { dir, .. } => args.hover.dir == Some(dir),
    };
    let fam_color = e.family.color();
    let closeup = matches!(tile, SheetTile::File(_)) && image_closeup(e.family, sr, args.canvas);

    if args.lod == 0 && !closeup && !atlas_core::types::wants_thumb(e.family) {
        media.request_color(f);
        let c = media
            .avg_color(f)
            .map(|[r, g, b]| Color32::from_rgb(r, g, b))
            .unwrap_or(fam_color.gamma_multiply(0.5));
        painter.rect_filled(sr, CornerRadius::ZERO, c);
    } else {
        if closeup {
            media.request_full_resolution(f);
        } else {
            media.request_preview(f);
        }
        let mut drew = false;
        if let Some((tex, size)) = media.texture(f) {
            let (image_rect, uv) = if closeup {
                (
                    contained_image(size, sr),
                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                )
            } else {
                (sr, cover_uv(size, sr.size()))
            };
            painter.image(tex, image_rect, uv, Color32::WHITE);
            drew = true;
        }
        if !drew {
            media.request_color(f);
            let c = media
                .avg_color(f)
                .map(|[r, g, b]| Color32::from_rgb(r, g, b))
                .unwrap_or(fam_color.gamma_multiply(0.28));
            painter.rect_filled(sr, CornerRadius::ZERO, c);
        }
        if hovered && !selected {
            painter.rect_filled(
                sr,
                CornerRadius::ZERO,
                Color32::from_rgba_unmultiplied(255, 255, 255, 28),
            );
        }
    }
    if selected {
        painter.rect_stroke(
            sr,
            CornerRadius::ZERO,
            Stroke::new(canvas_scale::px(2.0, args.cam.z), p.select),
            StrokeKind::Inside,
        );
    }
}

pub(super) fn cover_uv(tex_size: Vec2, cell: Vec2) -> Rect {
    if tex_size.x <= 0.0 || tex_size.y <= 0.0 || cell.x <= 0.0 || cell.y <= 0.0 {
        return Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
    }
    let tex_aspect = tex_size.x / tex_size.y;
    let cell_aspect = cell.x / cell.y;
    if tex_aspect > cell_aspect {
        let frac = cell_aspect / tex_aspect;
        let x0 = (1.0 - frac) / 2.0;
        Rect::from_min_max(Pos2::new(x0, 0.0), Pos2::new(x0 + frac, 1.0))
    } else {
        let frac = tex_aspect / cell_aspect;
        let y0 = (1.0 - frac) / 2.0;
        Rect::from_min_max(Pos2::new(0.0, y0), Pos2::new(1.0, y0 + frac))
    }
}
