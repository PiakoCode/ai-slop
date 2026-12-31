/// Returns the pages in visual order, anchored at the given page.
pub fn spread(page: usize, total: usize, double: bool, rtl: bool) -> Vec<usize> {
    if page >= total {
        return Vec::new();
    }
    if double && page + 1 < total {
        if rtl {
            return vec![page + 1, page];
        }
        return vec![page, page + 1];
    }
    vec![page]
}

/// Moves the anchor by one spread. An empty book uses anchor zero.
pub fn turn(page: usize, total: usize, double: bool, forward: bool) -> usize {
    if total == 0 {
        return 0;
    }

    let step = if double { 2 } else { 1 };
    if forward {
        page.checked_add(step)
            .filter(|&next| next < total)
            .unwrap_or(page)
    } else {
        page.saturating_sub(step)
    }
}

/// Returns the last spread's anchor when pairing starts at page zero.
pub fn last(total: usize, double: bool) -> usize {
    let final_page = total.saturating_sub(1);
    if double {
        final_page / 2 * 2
    } else {
        final_page
    }
}

/// Computes a crop in source pixels from the physical viewport aspect ratio.
///
/// # Panics
///
/// Panics for zero page dimensions, a non-positive or non-finite aspect ratio,
/// a non-finite zoom or one below 1, or scroll positions outside `0.0..=1.0`.
pub fn crop(
    width: u32,
    height: u32,
    aspect: f64,
    fit_width: bool,
    zoom: f64,
    x: f64,
    y: f64,
) -> (u32, u32, u32, u32) {
    assert!(width > 0 && height > 0, "页面宽高必须为正整数");
    assert!(
        aspect.is_finite() && aspect > 0.0 && zoom.is_finite() && zoom >= 1.0,
        "视口宽高比必须为正数，缩放倍率必须大于或等于 1"
    );
    assert!(
        (0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y),
        "滚动位置必须在 0 到 1 之间"
    );

    let fit_by_height = !fit_width && f64::from(width) / f64::from(height) < aspect;
    let zoomed_width = f64::from(width) / zoom;
    let (visible_width, visible_height) = if fit_by_height {
        let visible_height = f64::from(height) / zoom;
        (visible_height * aspect, visible_height)
    } else {
        (zoomed_width, zoomed_width / aspect)
    };
    let crop_width = visible_width.round().clamp(1.0, f64::from(width)) as u32;
    let crop_height = visible_height.round().clamp(1.0, f64::from(height)) as u32;
    let left = (f64::from(width - crop_width) * x).round() as u32;
    let top = (f64::from(height - crop_height) * y).round() as u32;

    (left, top, crop_width, crop_height)
}

#[cfg(test)]
mod tests {
    use super::{crop, last, spread, turn};

    #[test]
    fn spread_starts_at_the_anchor_and_orders_pages_visually() {
        assert_eq!(spread(0, 5, true, false), [0, 1]);
        assert_eq!(spread(1, 5, true, false), [1, 2]);
        assert_eq!(spread(1, 5, true, true), [2, 1]);
        assert_eq!(spread(1, 5, false, true), [1]);
        assert_eq!(spread(4, 5, true, true), [4]);
        assert!(spread(0, 0, true, false).is_empty());
        assert!(spread(5, 5, true, true).is_empty());
    }

    #[test]
    fn turn_advances_by_the_spread_size_and_stays_at_the_end() {
        assert_eq!(turn(0, 5, true, true), 2);
        assert_eq!(turn(1, 5, true, true), 3);
        assert_eq!(turn(2, 5, true, true), 4);
        assert_eq!(turn(3, 5, true, true), 3);
        assert_eq!(turn(4, 5, true, true), 4);
        assert_eq!(turn(3, 5, false, true), 4);
        assert_eq!(turn(4, 5, false, true), 4);
        assert_eq!(turn(usize::MAX - 1, usize::MAX, true, true), usize::MAX - 1);
    }

    #[test]
    fn turn_back_saturates_at_zero() {
        assert_eq!(turn(3, 5, true, false), 1);
        assert_eq!(turn(1, 5, true, false), 0);
        assert_eq!(turn(0, 5, true, false), 0);
        assert_eq!(turn(3, 5, false, false), 2);
        assert_eq!(turn(0, 0, true, true), 0);
        assert_eq!(turn(0, 0, true, false), 0);
    }

    #[test]
    fn last_uses_pairing_from_the_first_page() {
        assert_eq!(last(0, false), 0);
        assert_eq!(last(0, true), 0);
        assert_eq!(last(1, true), 0);
        assert_eq!(last(4, true), 2);
        assert_eq!(last(5, true), 4);
        assert_eq!(last(4, false), 3);
    }

    #[test]
    fn base_fit_shows_the_whole_page() {
        assert_eq!(
            crop(600, 1200, 1.5, false, 1.0, 1.0, 1.0),
            (0, 0, 600, 1200)
        );
        assert_eq!(
            crop(1200, 600, 0.5, false, 1.0, 0.0, 0.0),
            (0, 0, 1200, 600)
        );
    }

    #[test]
    fn fit_zoom_accounts_for_unused_viewport_space() {
        assert_eq!(
            crop(600, 1200, 1.5, false, 2.0, 1.0, 0.5),
            (0, 300, 600, 600)
        );
        assert_eq!(
            crop(1200, 600, 0.5, false, 2.0, 0.5, 1.0),
            (300, 0, 600, 600)
        );
        assert_eq!(
            crop(600, 1200, 1.5, false, 4.0, 1.0, 1.0),
            (150, 900, 450, 300)
        );
    }

    #[test]
    fn fit_width_shows_short_pages_and_scrolls_tall_pages() {
        assert_eq!(crop(1200, 300, 2.0, true, 1.0, 1.0, 1.0), (0, 0, 1200, 300));
        assert_eq!(
            crop(1200, 900, 2.0, true, 1.0, 1.0, 1.0),
            (0, 300, 1200, 600)
        );
    }

    #[test]
    fn width_zoom_maps_scroll_positions_to_source_pixels() {
        assert_eq!(crop(1200, 900, 2.0, true, 2.0, 0.0, 0.0), (0, 0, 600, 300));
        assert_eq!(
            crop(1200, 900, 2.0, true, 2.0, 0.25, 0.75),
            (150, 450, 600, 300)
        );
        assert_eq!(
            crop(1200, 900, 2.0, true, 2.0, 1.0, 1.0),
            (600, 600, 600, 300)
        );
    }

    #[test]
    fn crop_rounds_to_pixels_and_keeps_at_least_one_pixel() {
        assert_eq!(crop(7, 5, 1.0, true, 2.0, 0.5, 0.5), (2, 1, 4, 4));
        assert_eq!(crop(3, 5, 2.0, false, 100.0, 1.0, 1.0), (2, 4, 1, 1));
    }

    #[test]
    #[should_panic(expected = "页面宽高必须为正整数")]
    fn crop_rejects_empty_image_dimensions() {
        crop(0, 20, 1.0, false, 1.0, 0.0, 0.0);
    }
}
