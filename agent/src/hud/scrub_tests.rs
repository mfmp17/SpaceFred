//! Unit and 120 Hz motion tests for interactive finger-tracked HUD scrubbing
//! (`[labs] swipe_scrub`, #831).

use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

use rune::{Env, Runtime, motion_gate::Run};
use spaceman::{
    Rect, WorkspaceId,
    app::{UiHudDisplay, UiHudTile, UiHudWorkspace},
    config::{HudPosition, HudStyle},
};

use crate::controls::Paint;

use super::{
    HOLD_MS, HudFlow, HudOverlay, HudTick, HudTransition, Icons, LEAVE_MS, NoopHudSink,
    OVERLAY_SIZE, RESUME_HOLD_MS, SCRUB_DISMISS_MS, grow, icons, overlay_view,
};

const HZ: f64 = 120.0;

fn ws(number: u8) -> WorkspaceId {
    WorkspaceId::new(number).unwrap()
}

fn workspace(number: u8, apps: &[&str]) -> UiHudWorkspace {
    let count = apps.len().max(1) as i32;
    UiHudWorkspace {
        workspace: ws(number),
        fullscreen: false,
        front_tile: None,
        tiles: apps
            .iter()
            .zip(0..)
            .map(|(bundle, index)| UiHudTile {
                key: u64::from(number) * 100 + index as u64,
                rect: Rect {
                    x: index * 1500 / count,
                    y: 0,
                    width: 1500 / count,
                    height: 1100,
                },
                bundle: Some((*bundle).to_owned()),
            })
            .collect(),
        floating: Vec::new(),
    }
}

fn sample_row(visible: u8) -> UiHudDisplay {
    UiHudDisplay {
        id: "main".to_owned(),
        visible: Some(ws(visible)),
        from: None,
        workspaces: vec![
            workspace(1, &["a"]),
            workspace(2, &["b", "c", "d"]),
            workspace(3, &["e", "f"]),
        ],
        order: Vec::new(),
        portrait: false,
    }
}

#[test]
fn icons_and_layouts_interpolate_marker_continuously_and_clamp_edges_inside_capsule() {
    let row = sample_row(1);
    let entries = &row.workspaces;
    let map = Icons::new();
    let paint = Paint::new(true, 2.0);

    // --- Icons style ---
    let m0 = icons::track_with_mode(entries, Some(ws(1)), None, &map, paint, false)
        .marker
        .unwrap();
    let m1 = icons::track_with_mode(entries, Some(ws(2)), None, &map, paint, false)
        .marker
        .unwrap();
    let m2 = icons::track_with_mode(entries, Some(ws(3)), None, &map, paint, false)
        .marker
        .unwrap();
    // Workspace 2 has 3 icons vs workspace 1's 1 icon, so its marker is wider.
    assert!(m1[2] > m0[2]);

    for &(pos, sel, t) in &[
        (0.0, ws(1), 0.0),
        (0.25, ws(1), 0.25),
        (0.50, ws(2), 0.50),
        (0.75, ws(2), 0.75),
        (1.0, ws(2), 1.0),
    ] {
        let track =
            icons::track_with_mode(entries, Some(sel), Some((entries, pos)), &map, paint, false);
        let got = track.marker.unwrap();
        let expected_x = m0[0] + (m1[0] - m0[0]) * t;
        let expected_w = m0[2] + (m1[2] - m0[2]) * t;
        assert!(
            (got[0] - expected_x).abs() < 1e-4,
            "icons x at {pos}: got={}, expected={expected_x}",
            got[0]
        );
        assert!(
            (got[2] - expected_w).abs() < 1e-4,
            "icons w at {pos}: got={}, expected={expected_w}",
            got[2]
        );
    }

    // Soft edge rubber-band past left and right ends stays strictly inside capsule bounds.
    let left_over = icons::track_with_mode(
        entries,
        Some(ws(1)),
        Some((entries, -0.28)),
        &map,
        paint,
        false,
    );
    let lm = left_over.marker.unwrap();
    assert!(lm[0] < m0[0] && lm[0] > 0.0, "left rubber-band: {lm:?}");

    let right_over = icons::track_with_mode(
        entries,
        Some(ws(3)),
        Some((entries, 2.28)),
        &map,
        paint,
        false,
    );
    let rm = right_over.marker.unwrap();
    assert!(
        rm[0] > m2[0] && rm[0] + rm[2] < right_over.width,
        "right rubber-band: {rm:?} vs width={}",
        right_over.width
    );

    // --- Layouts style ---
    let g0 = grow::track_with_mode(entries, Some(ws(1)), None, false, &map, paint, false)
        .marker
        .unwrap();
    let g1 = grow::track_with_mode(entries, Some(ws(2)), None, false, &map, paint, false)
        .marker
        .unwrap();
    let g2 = grow::track_with_mode(entries, Some(ws(3)), None, false, &map, paint, false)
        .marker
        .unwrap();

    // Marker x must increase strictly monotonically across the 0.5 focus flip (zero jump!).
    let mut prev_x = f32::NEG_INFINITY;
    for step in 0..=20 {
        let pos = step as f32 / 10.0; // 0.0 ..= 2.0
        let sel = entries[(pos.round() as usize).min(2)].workspace;
        let track = grow::track_with_mode(
            entries,
            Some(sel),
            Some((entries, pos)),
            false,
            &map,
            paint,
            false,
        );
        let m = track.marker.unwrap();
        assert!(
            m[0] > prev_x,
            "layouts marker jumped backwards at pos={pos}: prev={prev_x}, now={}",
            m[0]
        );
        assert!((m[2] - g0[2]).abs() < 1e-4, "constant marker width");
        prev_x = m[0];
    }
    let at_mid = grow::track_with_mode(
        entries,
        Some(ws(2)),
        Some((entries, 0.5)),
        false,
        &map,
        paint,
        false,
    )
    .marker
    .unwrap();
    assert!((at_mid[0] - (g0[0] + g1[0]) / 2.0).abs() < 1e-4);

    let g_right = grow::track_with_mode(
        entries,
        Some(ws(3)),
        Some((entries, 2.28)),
        false,
        &map,
        paint,
        false,
    );
    let grm = g_right.marker.unwrap();
    assert!(
        grm[0] > g2[0] && grm[0] + grm[2] < g_right.width,
        "layouts right rubber-band: {grm:?} vs width={}",
        g_right.width
    );
}

#[test]
fn scrub_holds_hud_open_until_commit_or_cancel_and_works_when_passive_hud_is_off() {
    let mut flow = HudFlow::new(true);
    assert_eq!(
        flow.scrub_update(sample_row(1), 0.3, ws(1), 1_000),
        HudTransition::Show
    );
    flow.mark_drawn();
    assert!(flow.is_held());
    assert!(flow.is_scrubbing());

    // First tick past FRESH_MS clears fresh; even well past HOLD_MS, auto-hide stays
    // suspended while scrubbing.
    assert_eq!(flow.tick(1_020), HudTick::Arrive);
    assert_eq!(flow.tick(1_000 + HOLD_MS * 5), HudTick::Idle);
    assert!(flow.view(false).unwrap().shown);

    // Committing switches focus to target, clears scrub, and resumes HOLD_MS auto-hide.
    assert!(flow.scrub_commit(ws(3), 8_000));
    assert!(!flow.is_scrubbing());
    assert!(!flow.is_held());
    assert_eq!(flow.view(false).unwrap().focus, Some(ws(3)));
    assert_eq!(flow.tick(8_000 + HOLD_MS - 1), HudTick::Idle);
    assert_eq!(flow.tick(8_000 + HOLD_MS), HudTick::Leave);
    assert_eq!(flow.tick(8_000 + HOLD_MS + LEAVE_MS), HudTick::Gone);

    // With passive HUD disabled, scrub still shows while fingers are down and dismisses
    // cleanly after SCRUB_DISMISS_MS on cancel and commit — even when redundant
    // set_enabled(false, ...) snapshot refreshes arrive during the snap hold.
    let mut off = HudFlow::new(false);
    assert_eq!(
        off.scrub_update(sample_row(1), 0.2, ws(1), 10_000),
        HudTransition::Show
    );
    assert!(off.view(false).unwrap().shown);
    assert!(off.scrub_cancel(10_500));
    assert!(!off.is_scrubbing());
    assert!(!off.set_enabled(false, 10_510));
    assert_eq!(off.tick(10_500 + SCRUB_DISMISS_MS - 1), HudTick::Idle);
    assert_eq!(off.tick(10_500 + SCRUB_DISMISS_MS), HudTick::Leave);

    let mut off_commit = HudFlow::new(false);
    off_commit.scrub_update(sample_row(1), 0.65, ws(2), 15_000);
    off_commit.mark_drawn();
    assert!(off_commit.scrub_commit(ws(2), 15_200));
    assert!(!off_commit.set_enabled(false, 15_220));
    assert!(off_commit.view(false).unwrap().shown);
    assert_eq!(
        off_commit.tick(15_200 + SCRUB_DISMISS_MS - 1),
        HudTick::Idle
    );
    assert_eq!(off_commit.tick(15_200 + SCRUB_DISMISS_MS), HudTick::Leave);

    // With passive HUD enabled, cancel holds for RESUME_HOLD_MS before fading out.
    let mut on = HudFlow::new(true);
    on.scrub_update(sample_row(1), 0.2, ws(1), 20_000);
    assert!(on.scrub_cancel(20_200));
    assert_eq!(on.tick(20_200 + RESUME_HOLD_MS - 1), HudTick::Idle);
    assert_eq!(on.tick(20_200 + RESUME_HOLD_MS), HudTick::Leave);
}

#[test]
fn scrub_preserves_visited_empty_workspace_without_wobbling_capsule_width() {
    let mut flow = HudFlow::new(true);
    let mut empty_row = sample_row(4);
    empty_row.workspaces.push(workspace(4, &[]));
    flow.scrub_update(empty_row, 3.0, ws(4), 1_000);
    flow.mark_drawn();

    // Commit to workspace 2; worker's subsequent row omits empty workspace 4, yet
    // HudView::entries keeps workspace 4 until the HUD hides so the capsule never wobbles.
    assert!(flow.scrub_commit(ws(2), 1_200));
    flow.trigger(sample_row(2), 1_230);
    let entries = flow.view(false).unwrap().entries();
    assert_eq!(
        entries.iter().map(|e| e.workspace).collect::<Vec<_>>(),
        vec![ws(1), ws(2), ws(3), ws(4)]
    );

    // Starting a new scrub while the HUD is still shown prunes stale ghost empty cells
    // (workspace 4 is no longer in sample_row(2)) so drawn entries stay 1:1 with the scrub row.
    flow.scrub_update(sample_row(2), 1.0, ws(2), 1_300);
    let scrubbed_entries = flow.view(false).unwrap().entries();
    assert_eq!(
        scrubbed_entries
            .iter()
            .map(|e| e.workspace)
            .collect::<Vec<_>>(),
        vec![ws(1), ws(2), ws(3)]
    );
}

fn last_rect(run: &Run<HudOverlay>, path: &str) -> [f32; 4] {
    let suffix = format!("/{path}");
    let track = run
        .rec
        .tracks
        .iter()
        .rfind(|track| track.path == path || track.path.ends_with(&suffix))
        .unwrap_or_else(|| panic!("nothing drawn at {path}"));
    track.frames.last().unwrap().1.rect
}

fn step_hud(run: &mut Run<HudOverlay>, clock: &Arc<AtomicU64>, frame: &mut u64) -> HudTick {
    *frame += 1;
    let now_ms = (*frame as f64 * 1_000.0 / HZ).round() as u64;
    clock.store(now_ms, Ordering::Relaxed);
    let mut tick = HudTick::Idle;
    run.rt.update_if(|overlay, _| {
        tick = overlay.flow.tick(now_ms);
        matches!(tick, HudTick::Arrive | HudTick::Leave)
    });
    run.step();
    tick
}

#[test]
fn motion_tracks_finger_directly_without_lag_and_springs_on_release_in_both_styles() {
    for style in [HudStyle::Icons, HudStyle::Layouts] {
        let clock = Arc::new(AtomicU64::new(0));
        let mut overlay = HudOverlay::new(true, style, HudPosition::Bottom, Arc::new(NoopHudSink));
        overlay.virtual_clock = Some(Arc::clone(&clock));
        overlay.flow.scrub_update(sample_row(1), 0.0, ws(1), 0);
        let rt = Runtime::new(overlay, overlay_view, OVERLAY_SIZE, Env::new(true, 2.0));
        let mut run = Run::new(rt, HZ);
        let mut frame = 0u64;
        run.step();
        let rest_ws1 = last_rect(&run, "hud-marker");

        // Advance past fresh frame, then move finger directly to 0.65 (selecting ws 2).
        for _ in 0..4 {
            step_hud(&mut run, &clock, &mut frame);
        }
        let now_ms = clock.load(Ordering::Relaxed);
        run.rt.update(move |overlay, _| {
            overlay
                .flow
                .scrub_update(sample_row(1), 0.65, ws(2), now_ms);
        });
        step_hud(&mut run, &clock, &mut frame);
        let at_65 = last_rect(&run, "hud-marker");
        // Direct manipulation: must move substantially on the VERY FIRST frame, and stay
        // exact on the next frame (zero residual spring drift while finger holds still).
        assert!(
            at_65[0] > rest_ws1[0] + 10.0,
            "{style:?}: marker should move immediately with finger (rest={}, now={})",
            rest_ws1[0],
            at_65[0]
        );
        step_hud(&mut run, &clock, &mut frame);
        let held_65 = last_rect(&run, "hud-marker");
        assert!(
            (held_65[0] - at_65[0]).abs() < 0.01,
            "{style:?}: marker should not drift while finger is held still ({} vs {})",
            at_65[0],
            held_65[0]
        );

        // Lift & commit ws(2): marker should now spring smoothly from 0.65 onto ws(2) (1.0).
        let lift_ms = clock.load(Ordering::Relaxed);
        run.rt.update(move |overlay, _| {
            overlay.flow.scrub_commit(ws(2), lift_ms);
        });
        step_hud(&mut run, &clock, &mut frame);
        let after_1_frame = last_rect(&run, "hud-marker");
        for _ in 0..40 {
            step_hud(&mut run, &clock, &mut frame);
        }
        let settled_ws2 = last_rect(&run, "hud-marker");
        assert!(
            settled_ws2[0] > held_65[0] + 5.0,
            "{style:?}: committed ws(2) should sit further right than 0.65"
        );
        assert!(
            after_1_frame[0] < settled_ws2[0] - 1.0,
            "{style:?}: commit should spring onto ws(2) rather than teleporting in 1 frame"
        );
    }
}

#[test]
fn reduce_motion_snaps_discretely_slot_to_slot_with_no_fractional_glide() {
    for style in [HudStyle::Icons, HudStyle::Layouts] {
        let clock = Arc::new(AtomicU64::new(0));
        let mut overlay = HudOverlay::new(true, style, HudPosition::Bottom, Arc::new(NoopHudSink));
        overlay.reduce_motion = true;
        overlay.virtual_clock = Some(Arc::clone(&clock));
        overlay.flow.scrub_update(sample_row(1), 0.0, ws(1), 0);
        let rt = Runtime::new(overlay, overlay_view, OVERLAY_SIZE, Env::new(true, 2.0));
        let mut run = Run::new(rt, HZ);
        let mut frame = 0u64;
        run.step();
        let at_zero = last_rect(&run, "hud-marker-1");

        // Fractional 0.40 still selects ws(1): under Reduce Motion the marker must not glide!
        let now_ms = clock.load(Ordering::Relaxed);
        run.rt.update(move |overlay, _| {
            overlay
                .flow
                .scrub_update(sample_row(1), 0.40, ws(1), now_ms);
        });
        step_hud(&mut run, &clock, &mut frame);
        let at_040 = last_rect(&run, "hud-marker-1");
        assert!(
            (at_040[0] - at_zero[0]).abs() < 1e-4,
            "{style:?}: Reduce Motion must not glide fractionally ({} vs {})",
            at_zero[0],
            at_040[0]
        );

        // Crossing 0.50 selects ws(2): discrete marker jumps directly to ws(2)'s key.
        let now_ms = clock.load(Ordering::Relaxed);
        run.rt.update(move |overlay, _| {
            overlay
                .flow
                .scrub_update(sample_row(1), 0.60, ws(2), now_ms);
        });
        step_hud(&mut run, &clock, &mut frame);
        let at_ws2 = last_rect(&run, "hud-marker-2");
        assert!(at_ws2[0] > at_zero[0] + 10.0);
    }
}
