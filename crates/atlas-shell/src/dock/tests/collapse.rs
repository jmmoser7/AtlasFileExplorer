//! Real pointer replay: nearby canvas clicks may reveal the visible handle,
//! but only that handle may collapse the primary icon bar.
use super::super::*;

struct Harness {
    ctx: egui::Context,
    side: DockSide,
    time: f64,
    canvas: Rect,
    restore_collapsed: bool,
    pins: Vec<String>,
    canvas_clicked: bool,
}

impl Harness {
    fn new(side: DockSide, collapsed: bool, pinned: bool) -> Self {
        let mut harness = Self::unpainted(side, collapsed, pinned);
        for _ in 0..8 {
            harness.frame(vec![]);
        }
        harness
    }

    fn unpainted(side: DockSide, collapsed: bool, pinned: bool) -> Self {
        Self {
            ctx: egui::Context::default(),
            side,
            time: 0.0,
            canvas: Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 700.0)),
            restore_collapsed: collapsed,
            pins: if pinned {
                vec!["filters".into()]
            } else {
                vec![]
            },
            canvas_clicked: false,
        }
    }

    fn frame(&mut self, events: Vec<egui::Event>) {
        self.time += 0.05;
        let items = [
            ("filters", "Filters", DockIcon::Filters),
            ("display", "Display", DockIcon::Display),
            ("mode", "Mode", DockIcon::Mode),
            ("workflow", "Workflow", DockIcon::Workflow),
            ("ai", "AI", DockIcon::Ai),
        ]
        .map(|(id, label, icon)| DockItem {
            id,
            label,
            description: "Portable dashboard",
            icon,
            kind: DockItemKind::Dashboard,
            active: false,
            visible: true,
            gap_before: false,
        });
        let ctx = self.ctx.clone();
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 760.0))),
                time: Some(self.time),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::new())
                    .show(ctx, |ui| {
                        self.canvas_clicked |=
                            ui.allocate_rect(self.canvas, Sense::click()).clicked();
                    });
                floating_dock(
                    ctx,
                    "collapse_pointer_replay",
                    self.canvas,
                    &Palette::light(),
                    self.side,
                    &items,
                    &self.pins,
                    &[],
                    &[],
                    &[],
                    self.restore_collapsed,
                    |ui, _| {
                        ui.label("Search names…");
                        ui.label("Filter by file types");
                    },
                );
            },
        );
    }

    fn click(&mut self, point: Pos2) {
        self.frame(vec![egui::Event::PointerMoved(point)]);
        for pressed in [true, false] {
            self.frame(vec![egui::Event::PointerButton {
                pos: point,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }]);
        }
    }

    fn collapsed(&self) -> bool {
        bar_collapsed(&self.ctx, "collapse_pointer_replay").unwrap()
    }
}

#[test]
fn nearby_canvas_clicks_do_not_hide_the_primary_icon_bar() {
    for side in [DockSide::LeftCenter, DockSide::BottomCenter] {
        for zone in 0..3 {
            let mut h = Harness::new(side, false, false);
            let bar = last_bar_rect(&h.ctx).expect("real primary bar must render");
            let tokens = crate::tokens::current().dock.clone();
            let area = collapse_zone_rects(side, bar, h.canvas, tokens.palette.collapse_zone)[zone]
                .intersect(h.ctx.screen_rect())
                .shrink(1.0);
            let anchor = blister_anchor_x(side, h.canvas, &tokens, bar);
            let p = &tokens.palette;
            // Nearby canvas is distinct from the explicit handle's stable hit
            // rect at the readout seam, even for the bottom-adjacent zone.
            let handle_guard = Rect::from_min_max(
                Pos2::new(
                    anchor - p.blister_width * 0.5,
                    h.canvas.bottom() - p.blister_height,
                ),
                Pos2::new(
                    anchor + p.blister_width * 0.5,
                    h.canvas.bottom() + p.blister_height + p.blister_sink,
                ),
            );
            let point = [area.center(), area.left_top(), area.right_bottom()]
                .into_iter()
                .find(|point| !handle_guard.contains(*point))
                .expect("a neighboring canvas point must remain outside the visible handle");
            assert!(h.ctx.screen_rect().contains(point));
            assert!(!bar.contains(point));
            h.click(point);
            assert!(
                !h.collapsed(),
                "a canvas click in {side:?} neighboring zone {zone} hid the whole icon bar"
            );
            assert!(
                h.canvas_clicked,
                "the neighboring region must not steal canvas clicks"
            );
        }
    }
}

#[test]
fn visible_blister_still_collapses_and_restores_icons_without_closing_pins() {
    for side in [DockSide::LeftCenter, DockSide::BottomCenter] {
        let mut h = Harness::new(side, false, true);
        let tokens = crate::tokens::current().dock.clone();
        let bar = last_bar_rect(&h.ctx).unwrap();
        let anchor = blister_anchor_x(side, h.canvas, &tokens, bar);
        // The expanded handle paints downward into the available readout strip.
        h.click(Pos2::new(
            anchor,
            h.canvas.bottom() + tokens.palette.blister_height * 0.5,
        ));
        assert!(
            h.collapsed(),
            "the visible handle must still collapse the bar"
        );
        assert!(panel_is_open(&h.ctx, "collapse_pointer_replay", "filters"));
        // The collapsed handle paints upward into the canvas.
        h.click(Pos2::new(
            anchor,
            h.canvas.bottom() - tokens.palette.blister_height * 0.5,
        ));
        assert!(
            !h.collapsed(),
            "the same visible handle must restore the bar"
        );
        assert!(panel_is_open(&h.ctx, "collapse_pointer_replay", "filters"));
    }
}

#[test]
fn ordinary_frames_keep_an_explicitly_restored_collapsed_bar() {
    for side in [DockSide::LeftCenter, DockSide::BottomCenter] {
        let mut h = Harness::new(side, true, true);
        h.frame(vec![egui::Event::PointerMoved(Pos2::new(800.0, 200.0))]);
        assert!(h.collapsed());
        assert!(panel_is_open(&h.ctx, "collapse_pointer_replay", "filters"));
    }
}

#[test]
fn explicit_bar_recovery_before_first_paint_overrides_saved_collapse() {
    for side in [DockSide::LeftCenter, DockSide::BottomCenter] {
        for panel_request in [false, true] {
            let mut h = Harness::unpainted(side, true, true);
            if panel_request {
                set_panel_open(&h.ctx, "collapse_pointer_replay", "filters", true);
            }
            set_bar_collapsed(&h.ctx, "collapse_pointer_replay", false);
            for _ in 0..8 {
                h.frame(vec![]);
            }
            assert!(
                !h.collapsed(),
                "explicit bar recovery must survive first-paint preference restore"
            );
            assert!(panel_is_open(&h.ctx, "collapse_pointer_replay", "filters"));
        }
    }
}
