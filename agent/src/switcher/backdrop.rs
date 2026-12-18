//! The Playground's stand-in desktop behind the Desk Switcher: a dusk wallpaper, a dark code
//! editor and a bright white page with a colourful photo, so the glass meets both contrast
//! extremes and the seam between them.

use rune::{El, col, el, oklch, row};

use super::look;

/// A macOS dusk: deep indigo to warm coral, with soft glows for the glass to bend.
pub(super) fn wallpaper() -> El {
    let glow = |key: &str, at: [f32; 2], radii: [f32; 2], color: rune::Color| {
        el().key(key)
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .radial_gradient(at, radii, [(0.0, color), (1.0, color.alpha(0.0))])
    };
    el().key("switcher-wallpaper")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .fill(oklch(0.42, 0.12, 300.0))
        .gradient(oklch(0.30, 0.10, 268.0), oklch(0.62, 0.15, 35.0))
        .child(glow(
            "switcher-glow-magenta",
            [0.5, 0.62],
            [520.0, 380.0],
            oklch(0.62, 0.22, 345.0).alpha(0.75),
        ))
        .child(glow(
            "switcher-glow-amber",
            [0.92, 0.96],
            [520.0, 300.0],
            oklch(0.82, 0.16, 70.0).alpha(0.8),
        ))
        .child(glow(
            "switcher-glow-teal",
            [0.06, 0.08],
            [520.0, 360.0],
            oklch(0.62, 0.12, 215.0).alpha(0.7),
        ))
}

/// A dark code editor and a bright white page with a colourful photo, a wallpaper seam between
/// them under the pills, so glass, rims, shadows and ink meet both contrast extremes.
pub(super) fn mock_desktop(hair: f32) -> El {
    row()
        .key("switcher-mock-desktop")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .pt(40.0)
        .px(36.0)
        .pb(56.0)
        .gap(64.0)
        .child(editor(hair))
        .child(page(hair))
}

fn title_bar(key: &str, fill: rune::Color) -> El {
    let lights = [
        oklch(0.68, 0.19, 25.0),
        oklch(0.82, 0.16, 85.0),
        oklch(0.75, 0.19, 145.0),
    ];
    row()
        .key(format!("{key}-bar"))
        .h(32.0)
        .px(12.0)
        .gap(7.0)
        .center_y()
        .fill(fill)
        .children(lights.into_iter().enumerate().map(|(i, color)| {
            el().key(format!("{key}-l{i}"))
                .size(10.0, 10.0)
                .radius(5.0)
                .fill(color)
        }))
}

fn mock_window(key: &str, hair: f32, light: bool) -> El {
    let (fill, bar, rim) = if light {
        (
            oklch(0.99, 0.0, 0.0),
            oklch(0.94, 0.004, 262.0),
            look::black(0.16),
        )
    } else {
        (
            oklch(0.17, 0.008, 262.0),
            oklch(0.22, 0.008, 262.0),
            look::white(0.12),
        )
    };
    col()
        .key(key)
        .grow(1.0)
        .h_full()
        .radius(12.0)
        .continuous_corners()
        .clip_rounded(12.0)
        .fill(fill)
        .border(hair, rim)
        .box_shadow(rune::Shadow::core_animation(
            0.0,
            10.0,
            24.0,
            look::black(0.35),
        ))
        .a11y_hidden()
        .child(title_bar(key, bar))
}

/// Syntax-coloured lines of code.
fn editor(hair: f32) -> El {
    let colors = [
        oklch(0.72, 0.17, 350.0),
        oklch(0.80, 0.15, 150.0),
        oklch(0.74, 0.13, 250.0),
        oklch(0.82, 0.14, 70.0),
        oklch(0.70, 0.01, 262.0),
    ];
    let lines = (0..30).map(move |i: usize| {
        let indent = [0.0, 24.0, 48.0, 48.0, 24.0, 72.0][i % 6];
        let widths = [
            [64.0, 120.0, 90.0],
            [40.0, 180.0, 60.0],
            [96.0, 72.0, 140.0],
        ][i % 3];
        row()
            .key(format!("code-{i}"))
            .h(8.0)
            .pl(indent)
            .gap(8.0)
            .children(widths.iter().enumerate().map(move |(j, w)| {
                el().key(format!("code-{i}-{j}"))
                    .size(*w * (1.0 - 0.15 * ((i + j) % 3) as f32), 8.0)
                    .radius(2.0)
                    .fill(colors[(i * 2 + j) % colors.len()].alpha(0.85))
            }))
    });
    mock_window("mock-dark", hair, false).child(
        col()
            .key("mock-dark-body")
            .padding(22.0)
            .gap(12.0)
            .children(lines),
    )
}

/// A white article: a headline, a few lines, a big colourful photo and a blue button.
fn page(hair: f32) -> El {
    let ink = oklch(0.26, 0.01, 262.0);
    let line = |i: usize, w: f32, strong: bool| {
        el().key(format!("page-line-{i}"))
            .h(7.0)
            .w(w)
            .radius(2.0)
            .fill(ink.alpha(if strong { 0.82 } else { 0.38 }))
    };
    let photo = el()
        .key("page-photo")
        .w_full()
        .h(250.0)
        .radius(10.0)
        .continuous_corners()
        .fill(oklch(0.70, 0.16, 40.0))
        .gradient(oklch(0.80, 0.15, 75.0), oklch(0.55, 0.20, 320.0))
        .radial_gradient(
            [0.25, 0.35],
            [220.0, 160.0],
            [
                (0.0, oklch(0.75, 0.14, 200.0)),
                (1.0, oklch(0.75, 0.14, 200.0).alpha(0.0)),
            ],
        );
    let button = row()
        .key("page-button")
        .size(120.0, 30.0)
        .radius(15.0)
        .fill(oklch(0.58, 0.20, 255.0));
    mock_window("mock-light", hair, true).child(
        col()
            .key("mock-light-body")
            .padding(24.0)
            .gap(12.0)
            .child(
                el().key("page-headline")
                    .h(16.0)
                    .w(300.0)
                    .radius(3.0)
                    .fill(ink.alpha(0.9)),
            )
            .children((0..5).map(move |i| line(i, [420.0, 380.0, 400.0, 300.0, 360.0][i], false)))
            .child(photo)
            .children((5..12).map(move |i| {
                line(
                    i,
                    [400.0, 360.0, 420.0, 280.0, 380.0, 330.0, 410.0][i - 5],
                    i % 4 == 0,
                )
            }))
            .child(button),
    )
}
