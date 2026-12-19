//! Mock macOS desktop backdrop for Ghost Slots Playground & headless `--snap` scenes: atmospheric
//! Dark and Light wallpapers, a native-proportioned macOS menu bar with Spaceman's `1  2  [3]  4`
//! status strip, and a sleek live tiled Rust editor + terminal window so ghost slots can be judged
//! directly beside a solid elevated macOS window.

use rune::{Color, El, LineCap, Path, Shadow, Shape, TextStyle, col, el, oklch, row, text};
use spaceman::Rect;

use super::{HUE, RADIUS};

pub const MENU_BAR_H: i32 = 28;

/// Atmospheric macOS desktop wallpaper in Dark (cool twilight slate) and Light (mist daylight),
/// giving `.backdrop_blur` real tonal depth to bend without loud saturation.
pub(super) fn wallpaper(dark: bool) -> El {
    let stops = |color: Color, strength: f32| {
        [
            (0.0, color.alpha(strength)),
            (0.32, color.alpha(strength * 0.68)),
            (0.62, color.alpha(strength * 0.25)),
            (0.84, color.alpha(strength * 0.06)),
            (1.0, color.alpha(0.0)),
        ]
    };
    let glow = |key: &str, at: [f32; 2], radii: [f32; 2], color: Color, strength: f32| {
        el().key(key)
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .radial_gradient(at, radii, stops(color, strength))
    };

    if dark {
        el().key("ghost-wallpaper")
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .fill(oklch(0.245, 0.042, 256.0))
            .gradient(oklch(0.285, 0.048, 252.0), oklch(0.195, 0.036, 272.0))
            .child(glow(
                "glow-ridge",
                [0.56, 0.38],
                [760.0, 420.0],
                oklch(0.42, 0.082, 250.0),
                0.50,
            ))
            .child(glow(
                "glow-indigo",
                [0.12, 0.88],
                [620.0, 380.0],
                oklch(0.35, 0.075, 280.0),
                0.44,
            ))
            .child(glow(
                "glow-dusk",
                [0.92, 0.94],
                [560.0, 320.0],
                oklch(0.42, 0.062, 46.0),
                0.25,
            ))
            .a11y_hidden()
    } else {
        el().key("ghost-wallpaper")
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .fill(oklch(0.905, 0.016, 248.0))
            .gradient(oklch(0.935, 0.014, 242.0), oklch(0.875, 0.020, 258.0))
            .child(glow(
                "glow-sky",
                [0.24, 0.18],
                [680.0, 360.0],
                oklch(0.975, 0.010, 232.0),
                0.65,
            ))
            .child(glow(
                "glow-slate",
                [0.74, 0.50],
                [660.0, 380.0],
                oklch(0.845, 0.026, 256.0),
                0.40,
            ))
            .child(glow(
                "glow-warm",
                [0.90, 0.94],
                [560.0, 320.0],
                oklch(0.935, 0.020, 74.0),
                0.34,
            ))
            .a11y_hidden()
    }
}

/// Translucent macOS menu bar with Spaceman's status mark and `1  2  [3]  4` workspace strip.
pub(super) fn menu_bar(
    screen_w: f32,
    app_name: &str,
    menus: &[&str],
    active_workspace: u8,
    hair: f32,
    dark: bool,
) -> El {
    let (ink_strong, ink_menu, ink_dim, bar_fill, bar_border) = if dark {
        (
            Color::WHITE.alpha(0.92),
            Color::WHITE.alpha(0.80),
            Color::WHITE.alpha(0.50),
            Color::BLACK.alpha(0.28),
            Color::WHITE.alpha(0.08),
        )
    } else {
        (
            oklch(0.18, 0.010, HUE).alpha(0.92),
            oklch(0.22, 0.010, HUE).alpha(0.82),
            oklch(0.28, 0.010, HUE).alpha(0.54),
            Color::WHITE.alpha(0.50),
            oklch(0.20, 0.010, HUE).alpha(0.09),
        )
    };

    let app_font = TextStyle::new(13.0, 650.0).lh(16.0);
    let menu_font = TextStyle::new(13.0, 460.0).lh(16.0);
    let tabular_menu = TextStyle {
        features: "'tnum' 1",
        ..TextStyle::new(12.5, 500.0).lh(16.0)
    };

    let mut left = row()
        .key("menubar-left")
        .gap(18.0)
        .center_y()
        .child(apple_glyph(13.5, ink_strong).mt(-0.5))
        .child(
            text(app_name.to_owned())
                .key("active-app")
                .font(app_font)
                .color(ink_strong),
        );
    for (idx, item) in menus.iter().enumerate() {
        left = left.child(
            text((*item).to_owned())
                .key(format!("menu-{idx}"))
                .font(menu_font)
                .color(ink_menu),
        );
    }

    let right = row()
        .key("menubar-right")
        .gap(14.0)
        .center_y()
        .child(workspace_status_strip(
            active_workspace,
            hair,
            dark,
            ink_strong,
            ink_dim,
        ))
        .child(wifi_glyph(ink_menu))
        .child(battery_glyph(ink_menu))
        .child(control_center_glyph(ink_menu))
        .child(
            text("Tue 2:14 PM")
                .key("clock")
                .font(tabular_menu)
                .color(ink_strong),
        );

    row()
        .key("macos-menubar")
        .absolute(0.0, 0.0)
        .size(screen_w, MENU_BAR_H as f32)
        .px(16.0)
        .center_y()
        .backdrop_blur(18.0)
        .fill(bar_fill)
        .border_sides([0.0, 0.0, hair, 0.0], bar_border)
        .a11y_hidden()
        .child(left)
        .child(el().key("menubar-spacer").grow(1.0))
        .child(right)
}

fn workspace_status_strip(
    active_workspace: u8,
    hair: f32,
    dark: bool,
    ink_strong: Color,
    ink_dim: Color,
) -> El {
    let (active_fill, active_rim) = if dark {
        (Color::WHITE.alpha(0.16), Color::WHITE.alpha(0.22))
    } else {
        (
            oklch(0.20, 0.010, HUE).alpha(0.12),
            oklch(0.20, 0.010, HUE).alpha(0.18),
        )
    };

    let mut strip = row()
        .key("spaceman-status")
        .gap(3.0)
        .center_y()
        .mr(4.0)
        .child(spaceman_grid_glyph(ink_strong).mr(5.0));

    for n in 1..=4_u8 {
        let active = n == active_workspace;
        let num_font = TextStyle {
            features: "'tnum' 1",
            ..TextStyle::new(11.5, if active { 650.0 } else { 520.0 }).lh(14.0)
        };
        let mut cell = row()
            .key(format!("mb-ws-{n}"))
            .h(19.0)
            .px(if active { 6.5 } else { 5.0 })
            .center()
            .radius(5.0)
            .continuous_corners()
            .child(
                text(n.to_string())
                    .key(format!("mb-ws-num-{n}"))
                    .font(num_font)
                    .color(if active { ink_strong } else { ink_dim }),
            );
        if active {
            cell = cell.fill(active_fill).border(hair, active_rim);
        }
        strip = strip.child(cell);
    }
    strip
}

/// Sleek live tiled terminal / Rust editor window on the left half of `ghost-slots`.
pub(super) fn live_editor_window(f: Rect, hair: f32, dark: bool) -> El {
    let (bg, bar_bg, gutter_ink, text_ink, dim_ink, kw, ty, ok_c, sep, rim_top, rim_bot) = if dark {
        (
            oklch(0.168, 0.008, HUE),
            oklch(0.196, 0.008, HUE),
            oklch(0.44, 0.009, HUE),
            oklch(0.87, 0.006, HUE),
            oklch(0.56, 0.009, HUE),
            oklch(0.75, 0.095, 250.0),
            oklch(0.80, 0.075, 210.0),
            oklch(0.76, 0.125, 152.0),
            Color::WHITE.alpha(0.07),
            Color::WHITE.alpha(0.22),
            Color::WHITE.alpha(0.08),
        )
    } else {
        (
            oklch(0.988, 0.003, HUE),
            oklch(0.955, 0.005, HUE),
            oklch(0.62, 0.009, HUE),
            oklch(0.24, 0.010, HUE),
            oklch(0.50, 0.010, HUE),
            oklch(0.46, 0.145, 254.0),
            oklch(0.44, 0.105, 215.0),
            oklch(0.46, 0.135, 150.0),
            oklch(0.20, 0.010, HUE).alpha(0.08),
            Color::WHITE.alpha(0.90),
            oklch(0.20, 0.010, HUE).alpha(0.14),
        )
    };

    let lights = [
        oklch(0.66, 0.19, 26.0),
        oklch(0.81, 0.15, 84.0),
        oklch(0.73, 0.18, 145.0),
    ];
    let traffic = row().key("traffic-lights").gap(8.0).center_y().children(
        lights.into_iter().enumerate().map(|(i, color)| {
            el().key(format!("tl-{i}"))
                .size(12.0, 12.0)
                .radius(6.0)
                .fill(color)
                .border(0.5, Color::BLACK.alpha(0.18))
        }),
    );

    let title_bar = row()
        .key("live-titlebar")
        .w_full()
        .h(38.0)
        .px(14.0)
        .center_y()
        .fill(bar_bg)
        .border_sides([0.0, 0.0, hair, 0.0], sep)
        .child(traffic)
        .child(el().key("tb-lead").grow(1.0))
        .child(
            text("spaceman — src/app/switching/launch.rs")
                .key("tb-title")
                .font(TextStyle::new(12.0, 520.0).lh(16.0))
                .color(dim_ink),
        )
        .child(el().key("tb-trail").grow(1.0))
        .child(el().key("tb-balance").w(52.0));

    let code_font = TextStyle::new(12.0, 450.0).lh(20.0).mono();
    let code_bold = TextStyle::new(12.0, 600.0).lh(20.0).mono();
    let num_font = TextStyle {
        features: "'tnum' 1",
        ..TextStyle::new(11.5, 430.0).lh(20.0).mono()
    };

    let code_lines: &[&[(&str, Color, bool)]] = &[
        &[(
            "// Reserve tiled ghost slots while workspace apps finish launching.",
            dim_ink,
            false,
        )],
        &[
            ("pub", kw, true),
            ("(in crate::app) ", dim_ink, false),
            ("struct ", kw, true),
            ("PendingLaunch ", ty, true),
            ("{", text_ink, false),
        ],
        &[
            ("    pub workspace: ", text_ink, false),
            ("WorkspaceId", ty, false),
            (",", dim_ink, false),
        ],
        &[
            ("    pub slot: ", text_ink, false),
            ("SlotId", ty, false),
            (",", dim_ink, false),
        ],
        &[
            ("    pub launched_at: ", text_ink, false),
            ("Instant", ty, false),
            (",", dim_ink, false),
        ],
        &[
            ("    pub claimant: ", text_ink, false),
            ("Option", ty, false),
            ("<", dim_ink, false),
            ("PhysicalWindowId", ty, false),
            (">,", dim_ink, false),
        ],
        &[("}", text_ink, false)],
        &[],
        &[
            ("impl", kw, true),
            ("<B: ", dim_ink, false),
            ("WorkspaceBackend", ty, false),
            ("> ", dim_ink, false),
            ("WorkspaceRuntime", ty, true),
            ("<B> {", text_ink, false),
        ],
        &[
            ("    fn ", kw, true),
            ("reserve_ghost_slots", text_ink, true),
            ("(&mut self, ws: ", text_ink, false),
            ("WorkspaceId", ty, false),
            (") -> ", dim_ink, false),
            ("Vec", ty, false),
            ("<", dim_ink, false),
            ("GhostSlot", ty, false),
            ("> {", text_ink, false),
        ],
        &[
            ("        let ", kw, false),
            ("tree = self.workspaces.layout_tree(ws);", text_ink, false),
        ],
        &[("        self.pending_launches", text_ink, false)],
        &[("            .iter()", text_ink, false)],
        &[(
            "            .filter(|(_, p)| p.workspace == ws && !p.satisfied)",
            text_ink,
            false,
        )],
        &[("            .filter_map(|(bundle, p)| {", text_ink, false)],
        &[
            ("                let ", kw, false),
            ("frame = tree.frame_of(p.slot)?;", text_ink, false),
        ],
        &[
            ("                Some", ty, false),
            ("(", dim_ink, false),
            ("GhostSlot::launching", text_ink, false),
            ("(p.slot, bundle, frame))", text_ink, false),
        ],
        &[("            })", text_ink, false)],
        &[("            .collect()", text_ink, false)],
        &[("    }", text_ink, false)],
        &[("}", text_ink, false)],
    ];

    let mut editor_body = col()
        .key("code-body")
        .w_full()
        .grow(1.0)
        .px(16.0)
        .pt(14.0)
        .gap(1.0);
    for (idx, spans) in code_lines.iter().enumerate() {
        let mut line = row()
            .key(format!("ed-line-{idx}"))
            .w_full()
            .h(20.0)
            .center_y()
            .child(
                row().key("ln-box").w(28.0).mr(14.0).justify_end().child(
                    text(format!("{}", idx + 18))
                        .key("ln")
                        .font(num_font)
                        .color(gutter_ink),
                ),
            );
        for (s_idx, (chunk, color, bold)) in spans.iter().enumerate() {
            line = line.child(
                text((*chunk).to_owned())
                    .key(format!("sp-{s_idx}"))
                    .font(if *bold { code_bold } else { code_font })
                    .color(*color),
            );
        }
        editor_body = editor_body.child(line);
    }

    let term_bg = if dark {
        oklch(0.148, 0.008, HUE)
    } else {
        oklch(0.968, 0.004, HUE)
    };
    let terminal_pane = col()
        .key("term-pane")
        .w_full()
        .h(148.0)
        .px(18.0)
        .py(12.0)
        .gap(4.0)
        .fill(term_bg)
        .border_sides([hair, 0.0, 0.0, 0.0], sep)
        .child(
            row()
                .key("term-l1")
                .gap(8.0)
                .center_y()
                .child(text("❯").key("p1").font(code_bold).color(ok_c))
                .child(
                    text("spaceman ctl switch 3")
                        .key("c1")
                        .font(code_font)
                        .color(text_ink),
                ),
        )
        .child(
            text("  workspace 3 · 1 tiled window, 3 ghost slots reserved (Notes, Brave, Slack)")
                .key("term-l2")
                .font(code_font)
                .color(dim_ink),
        )
        .child(
            row()
                .key("term-l3")
                .mt(4.0)
                .gap(8.0)
                .center_y()
                .child(text("❯").key("p2").font(code_bold).color(ok_c))
                .child(
                    text("cargo check --locked -p spaceman-agent")
                        .key("c2")
                        .font(code_font)
                        .color(text_ink),
                ),
        )
        .child(
            row()
                .key("term-l4")
                .gap(8.0)
                .center_y()
                .child(text("    Finished").key("fin").font(code_bold).color(ok_c))
                .child(
                    text("`dev` profile [unoptimized + debuginfo] in 0.82s")
                        .key("fin-rest")
                        .font(code_font)
                        .color(dim_ink),
                ),
        )
        .child(
            row()
                .key("term-l5")
                .mt(2.0)
                .gap(8.0)
                .center_y()
                .child(text("❯").key("p3").font(code_bold).color(ok_c))
                .child(
                    el().key("cursor")
                        .size(7.0, 14.0)
                        .radius(1.5)
                        .fill(text_ink.alpha(0.75)),
                ),
        );

    let mut win = col()
        .key("live-tiled-window")
        .absolute(f.x as f32, f.y as f32)
        .size(f.width as f32, f.height as f32)
        .radius(RADIUS)
        .continuous_corners()
        .clip_rounded(RADIUS)
        .fill(bg)
        .border_gradient(hair, rim_top, rim_bot)
        .box_shadow(Shadow::core_animation(
            0.0,
            1.0,
            2.5,
            Color::BLACK.alpha(if dark { 0.36 } else { 0.12 }),
        ))
        .box_shadow(Shadow::core_animation(
            0.0,
            12.0,
            28.0,
            Color::BLACK.alpha(if dark { 0.42 } else { 0.16 }),
        ))
        .a11y_hidden()
        .child(title_bar)
        .child(editor_body)
        .child(terminal_pane);

    if !dark {
        win = win.outline(hair, 0.0, oklch(0.20, 0.010, HUE).alpha(0.10));
    }
    win
}

fn spaceman_grid_glyph(color: Color) -> El {
    let shape = Shape::new()
        .stroke_with(
            rounded_poly(0.8, 1.2, 12.4, 10.6, 2.4),
            true,
            1.15,
            LineCap::Round,
            color,
        )
        .line([6.8, 1.4], [6.8, 11.6], 1.05, LineCap::Butt, color)
        .line([6.8, 6.5], [13.0, 6.5], 1.05, LineCap::Butt, color);
    el().key("spaceman-glyph").size(14.0, 13.0).shape(shape)
}

fn wifi_glyph(color: Color) -> El {
    let c = [7.5, 11.2];
    let mut wedge = vec![c];
    wedge.extend(arc_poly(c, 2.9, 225.0, 315.0));
    let shape = Shape::new()
        .stroke(arc_poly(c, 8.6, 225.0, 315.0), 1.35, color)
        .stroke(arc_poly(c, 5.7, 225.0, 315.0), 1.35, color)
        .fill(wedge, color);
    el().key("mb-wifi").size(15.0, 12.0).shape(shape)
}

fn battery_glyph(color: Color) -> El {
    let rim = color.alpha(color.a * 0.52);
    let shape = Shape::new()
        .stroke_with(
            rounded_poly(0.7, 1.0, 18.0, 9.0, 2.6),
            true,
            1.1,
            LineCap::Round,
            rim,
        )
        .fill(rounded_poly(2.4, 2.6, 12.6, 5.8, 1.3), color)
        .fill(rounded_poly(19.6, 3.8, 1.5, 3.4, 0.7), rim);
    el().key("mb-battery").size(22.0, 11.0).shape(shape)
}

fn control_center_glyph(color: Color) -> El {
    let shape = Shape::new()
        .stroke_with(
            rounded_poly(0.8, 0.8, 12.4, 4.6, 2.3),
            true,
            1.1,
            LineCap::Round,
            color,
        )
        .fill(arc_poly([10.4, 3.1], 1.45, 0.0, 360.0), color)
        .stroke_with(
            rounded_poly(0.8, 6.8, 12.4, 4.6, 2.3),
            true,
            1.1,
            LineCap::Round,
            color,
        )
        .fill(arc_poly([3.6, 9.1], 1.45, 0.0, 360.0), color);
    el().key("mb-cc").size(14.0, 12.2).shape(shape)
}

fn apple_glyph(h: f32, color: Color) -> El {
    let k = h / 24.0;
    let pt = |x: f32, y: f32| [x * k, y * k];
    let body = Path::new()
        .move_to(pt(12.152, 6.896))
        .cubic_to(pt(11.204, 6.896), pt(9.737, 5.818), pt(8.192, 5.856))
        .cubic_to(pt(6.152, 5.883), pt(4.282, 7.039), pt(3.231, 8.87))
        .cubic_to(pt(1.114, 12.545), pt(2.685, 17.973), pt(4.75, 20.96))
        .cubic_to(pt(5.763, 22.414), pt(6.958, 24.05), pt(8.542, 23.999))
        .cubic_to(pt(10.062, 23.934), pt(10.632, 23.012), pt(12.477, 23.012))
        .cubic_to(pt(14.308, 23.012), pt(14.827, 23.999), pt(16.437, 23.96))
        .cubic_to(pt(18.074, 23.934), pt(19.113, 22.48), pt(20.113, 21.012))
        .cubic_to(pt(21.269, 19.324), pt(21.749, 17.687), pt(21.775, 17.597))
        .cubic_to(pt(21.736, 17.584), pt(18.593, 16.376), pt(18.555, 12.74))
        .cubic_to(pt(18.529, 9.7), pt(21.035, 8.246), pt(21.152, 8.181))
        .cubic_to(pt(19.723, 6.091), pt(17.529, 5.857), pt(16.762, 5.805))
        .cubic_to(pt(14.762, 5.649), pt(13.087, 6.895), pt(12.152, 6.895))
        .close();
    let leaf = Path::new()
        .move_to(pt(15.53, 3.83))
        .cubic_to(pt(16.373, 2.818), pt(16.93, 1.403), pt(16.775, 0.0))
        .cubic_to(pt(15.568, 0.052), pt(14.113, 0.805), pt(13.243, 1.818))
        .cubic_to(pt(12.463, 2.714), pt(11.789, 4.156), pt(11.97, 5.532))
        .cubic_to(pt(13.308, 5.636), pt(14.685, 4.844), pt(15.53, 3.83))
        .close();
    let shape = Shape::new().fill_path(&body, color).fill_path(&leaf, color);
    el().key("mb-apple").size(22.0 * k, h).shape(shape)
}

fn arc_poly(c: [f32; 2], r: f32, from_deg: f32, to_deg: f32) -> Vec<[f32; 2]> {
    let steps = (((to_deg - from_deg).abs() / 12.0).ceil() as usize).max(3);
    (0..=steps)
        .map(|i| {
            let a = (from_deg + (to_deg - from_deg) * i as f32 / steps as f32).to_radians();
            [c[0] + r * a.cos(), c[1] + r * a.sin()]
        })
        .collect()
}

fn rounded_poly(x: f32, y: f32, w: f32, h: f32, r: f32) -> Vec<[f32; 2]> {
    let r = r.min(w / 2.0).min(h / 2.0);
    let mut pts = arc_poly([x + r, y + r], r, 180.0, 270.0);
    pts.extend(arc_poly([x + w - r, y + r], r, 270.0, 360.0));
    pts.extend(arc_poly([x + w - r, y + h - r], r, 0.0, 90.0));
    pts.extend(arc_poly([x + r, y + h - r], r, 90.0, 180.0));
    pts
}
