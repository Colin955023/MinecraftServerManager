use msm_win32::{
    DisplayMetrics, RectPx, center_within, is_title_bar_visible, resolve_restore_bounds, to_pixels,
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
