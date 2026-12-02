//! Explicit keyboard recovery uses the real Filters dashboard, including when
//! its icon is hidden or the primary bar is collapsed. Ordinary hidden settings
//! remain authoritative until the person invokes that command.
use super::*;

fn ctrl_f() -> Event {
    Event::Key {
        key: egui::Key::F,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers {
            ctrl: true,
            command: true,
            ..Default::default()
        },
    }
}

fn close_filters(h: &mut Harness, collapsed: bool) {
    h.settle();
    atlas_shell::dock::set_panel_open(&h.ctx, "file_atlas_tools", "filters", false);
    // Match the expected request state before the app's persistence observer
    // runs; a headless regression test must not write the person's preferences.
    h.app.dock_pins.clear();
    h.settle();
    atlas_shell::dock::set_bar_collapsed(&h.ctx, "file_atlas_tools", collapsed);
    h.app.dock_bar_collapsed = collapsed;
    h.app
        .active_chrome_mut()
        .set_tool(ToolPanel::BasicFilters, false);
    h.app.at_home = false;
    h.app.search.clear();
    h.app.search_popup_open = false;
    h.app.focus_search_field = false;
}

#[test]
fn ctrl_f_recovers_the_full_filters_dashboard_and_its_keyboard_focus() {
    for side in [DockSide::LeftCenter, DockSide::BottomCenter] {
        for collapsed in [false, true] {
            let mut h = Harness::new(side, "filters", &["*"]);
            close_filters(&mut h, collapsed);
            assert!(!atlas_shell::dock::panel_is_open(
                &h.ctx,
                "file_atlas_tools",
                "filters"
            ));

            // Exercise the registered Ctrl+F route before drawing. This checks
            // the command's real open request without substituting test UI.
            h.time += 0.05;
            let _ = h.ctx.run(
                egui::RawInput {
                    screen_rect: Some(h.app.canvas_rect),
                    time: Some(h.time),
                    events: vec![ctrl_f()],
                    ..Default::default()
                },
                |ctx| h.app.hotkeys(ctx),
            );
            assert!(h.app.active_chrome().tool(ToolPanel::BasicFilters));
            assert!(
                atlas_shell::dock::panel_is_open(&h.ctx, "file_atlas_tools", "filters"),
                "Ctrl+F must open the full Filters dashboard, not only its search fallback"
            );
            assert!(!h.app.search_popup_open);
            // Observe the command's verified pin/bar requests without saving
            // to live prefs from the headless test.
            h.app.dock_pins = vec!["filters".into()];
            h.app.dock_bar_collapsed = false;
            let shot = h.settle();
            shot.assert_labels(&[
                "Basic filters",
                "Search names…",
                "Filter by file types",
                "Filter by owner",
                "Filter by dates",
                "Zoom to matches",
            ]);
            assert!(h
                .ctx
                .memory(|memory| memory.has_focus(Id::new("atlas_filters_search"))));
            assert_eq!(
                atlas_shell::dock::bar_collapsed(&h.ctx, "file_atlas_tools"),
                Some(false),
                "explicit Ctrl+F must also recover the hidden primary icons"
            );

            h.frame(vec![Event::Text("diagram".into())]);
            assert_eq!(h.app.search, "diagram");
            h.frame(vec![Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }]);
            assert!(!h
                .ctx
                .memory(|memory| memory.has_focus(Id::new("atlas_filters_search"))));
            assert_eq!(h.app.search, "diagram");
            assert!(atlas_shell::dock::panel_is_open(
                &h.ctx,
                "file_atlas_tools",
                "filters"
            ));
            assert_eq!(h.app.edit_mode, EditMode::View);
        }
    }
}

#[test]
fn ordinary_frames_preserve_explicitly_hidden_filters_and_collapsed_bar() {
    for side in [DockSide::LeftCenter, DockSide::BottomCenter] {
        let mut h = Harness::new(side, "filters", &[]);
        close_filters(&mut h, true);
        let shot = h.settle();
        assert!(!h.app.active_chrome().tool(ToolPanel::BasicFilters));
        assert!(!atlas_shell::dock::panel_is_open(
            &h.ctx,
            "file_atlas_tools",
            "filters"
        ));
        assert!(!shot.text.iter().any(|(text, _)| text == "Basic filters"));
        assert_eq!(
            atlas_shell::dock::bar_collapsed(&h.ctx, "file_atlas_tools"),
            Some(true)
        );
        assert!(!h.app.search_popup_open);
    }
}
