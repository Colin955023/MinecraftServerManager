use msm_win32::{
    DisplayMetrics, RectPx, center_within, compute_initial_window_bounds, is_title_bar_visible,
    resolve_restore_bounds, screen_to_workspace_rect, to_pixels, workspace_origin_offset,
    workspace_to_screen_rect,
};

fn single_display() -> DisplayMetrics {
    DisplayMetrics {
        outer_bounds: RectPx {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
        },
        work_area: RectPx {
            x: 0,
            y: 0,
            width: 1920,
            height: 1040,
        },
        scale: 1.0,
    }
}

#[test]
fn converts_dip_to_pixels_and_centers_within_work_area() {
    assert_eq!(to_pixels(1350.0, 1.25), 1688);
    assert_eq!(to_pixels(820.0, 0.0), 820);

    let area = single_display().work_area;
    let (x, y) = center_within(area, area, 1350, 820);
    assert_eq!((x, y), (285, 110));

    // 超大視窗需夾限至工作區左上角
    let (cx, cy) = center_within(area, area, 2400, 1400);
    assert_eq!((cx, cy), (0, 0));
}

#[test]
fn validates_title_bar_visibility_and_clamps_restored_bounds() {
    let display = single_display();
    let visible = RectPx {
        x: 100,
        y: 80,
        width: 1200,
        height: 800,
    };
    assert!(is_title_bar_visible(visible, display.work_area, 1.0));

    let above_top = RectPx { y: -10, ..visible };
    assert!(!is_title_bar_visible(above_top, display.work_area, 1.0));

    let slight_top_clip = RectPx { y: -8, ..visible };
    assert!(is_title_bar_visible(
        slight_top_clip,
        display.work_area,
        1.0
    ));
    let restored_clip = resolve_restore_bounds(&[display], 100, -8, 1200, 800).unwrap();
    assert_eq!(restored_clip.0, RectPx { y: 0, ..visible });

    // 正常座標直接還原
    let restored = resolve_restore_bounds(&[display], 100, 80, 1200, 800).unwrap();
    assert_eq!(restored.0, visible);

    // 尺寸超出螢幕時夾限在工作區內
    let clamped = resolve_restore_bounds(&[display], 0, 0, 3000, 2000).unwrap();
    assert_eq!(clamped.0.width, 1920);
    assert_eq!(clamped.0.height, 1040);

    // 找不到螢幕（例如外接螢幕拔除）回傳 None
    assert!(resolve_restore_bounds(&[display], 2500, 100, 1200, 800).is_none());
}

#[test]
fn computes_initial_bounds_and_converts_workspace_coordinates() {
    let display = DisplayMetrics {
        outer_bounds: RectPx {
            x: 1920,
            y: 0,
            width: 1920,
            height: 1080,
        },
        work_area: RectPx {
            x: 1920,
            y: 40,
            width: 1920,
            height: 1040,
        },
        scale: 1.25,
    };

    let offset = workspace_origin_offset(display);
    assert_eq!(offset, (0, 40));
    let screen = RectPx {
        x: 2020,
        y: 80,
        width: 1200,
        height: 800,
    };
    let ws = screen_to_workspace_rect(screen, offset);
    assert_eq!(
        ws,
        RectPx {
            x: 2020,
            y: 40,
            width: 1200,
            height: 800
        }
    );
    assert_eq!(workspace_to_screen_rect(ws, offset), screen);

    let (restored, scale, used_saved) =
        compute_initial_window_bounds(&[display], display, Some(2020), Some(80), 1000, 600);
    assert!(used_saved);
    assert_eq!(scale, 1.25);
    assert_eq!(restored.width, 1250);
    assert_eq!(restored.height, 750);

    let (centered, _, used_saved_missing) =
        compute_initial_window_bounds(&[display], display, Some(9999), Some(9999), 1000, 600);
    assert!(!used_saved_missing);
    assert!(centered.x >= display.work_area.x);
    assert!(centered.y >= display.work_area.y);
}
