//! Writing a layout's frames to its windows: the focused app first, and
//! across two or more apps on short-lived per-app lanes (#797).
//!
//! Accessibility serializes every request to one process, so lanes pay only
//! between apps: each app's windows are still written in order, on one lane.
//! A lane opens, uses and drops its own app's `AXUIElement` handles; only
//! window IDs, frames and [`ApplyResult`]s cross into or out of it, and every
//! lane joins before [`apply_managed`] returns, so one layout is still one
//! write pass of the worker. A lone app stays on the worker thread, where its
//! handles also refresh the worker's handle cache.

use std::collections::HashMap;

use objc2::rc::autoreleasepool;
use objc2_application_services::{AXError, AXUIElement};
use objc2_core_foundation::CFArray;

use crate::{AppInstanceId, PhysicalWindowId, Placement, Rect, Settings};

use super::{
    super::{
        ax::{
            application_element, attribute, cf_array_items, is_non_standard_window_element,
            physical_window_id, set_ax_timeout, window_frame,
        },
        mouse_down, process_incarnation_matches,
    },
    ApplyOutcome, ApplyResult, WindowAnimationGuard, cache_managed_window, evict_managed_window,
    frame::apply_element,
};

/// At most this many apps are written at once; more apps share the lanes in
/// turn. Bounds the threads one layout starts, and how many apps a burst of
/// writes reaches at the same moment.
const MAX_APPLY_LANES: usize = 6;

type Indexed<'a> = (&'a PhysicalWindowId, Rect);

/// Apply `placements`, the windows of `first_app` (the app the user is
/// looking at) before any other app's. Results come back in placement order;
/// a placement cut short by `should_continue` has none. An app that hangs
/// holds the return for at most one Accessibility timeout per pending write
/// on its lane, as it would on the worker.
pub fn apply_managed(
    placements: &[Placement],
    settings: &Settings,
    dragged: Option<&PhysicalWindowId>,
    first_app: Option<&AppInstanceId>,
    should_continue: impl Fn() -> bool + Sync,
) -> Vec<ApplyResult> {
    autoreleasepool(|_| {
        let placements: Vec<Indexed<'_>> = placements
            .iter()
            .take_while(|_| should_continue())
            .filter_map(|placement| {
                placement
                    .window
                    .as_ref()
                    .map(|window| (window, placement.frame))
            })
            .collect();
        if mouse_down() && dragged.is_none() {
            return placements
                .into_iter()
                .map(|(window, target)| ApplyResult {
                    window: window.clone(),
                    target,
                    actual: None,
                    outcome: ApplyOutcome::Deferred,
                })
                .collect();
        }
        let mut groups = group_placements_by_app(&placements);
        focus_first(&mut groups, first_app);
        let mut results: Vec<Option<ApplyResult>> = (0..placements.len()).map(|_| None).collect();
        let mut live = Vec::with_capacity(groups.len());
        for (app_id, indices) in groups {
            if process_incarnation_matches(&app_id) {
                live.push((app_id, indices));
            } else {
                evict_placed_windows(&placements, &indices);
                fill_missing_results(&placements, &indices, &mut results, ApplyOutcome::Gone);
            }
        }
        let job = Job {
            placements: &placements,
            settings,
            dragged,
            should_continue: &should_continue,
        };
        let applied = if live.len() < 2 {
            live.iter()
                .map(|(app, indices)| job.apply_app(app, indices, true))
                .collect()
        } else {
            job.run_lanes(&live)
        };
        for app in applied {
            if app.evict {
                evict_placed_windows(&placements, &app.indices);
            }
            for (index, result) in app.results {
                results[index] = Some(result);
            }
        }
        results.into_iter().flatten().collect()
    })
}

/// Move `first_app`'s group to the front, keeping the others in order.
pub(in crate::macos) fn focus_first<T>(
    groups: &mut [(AppInstanceId, T)],
    first_app: Option<&AppInstanceId>,
) {
    let Some(first) = first_app else {
        return;
    };
    if let Some(position) = groups.iter().position(|(app, _)| app.pid == first.pid) {
        groups[..=position].rotate_right(1);
    }
}

/// Spread `count` apps over at most `lanes` lanes, in turn: lane `n` takes
/// apps `n`, `n + lanes`, ..., so the first app leads the first lane.
pub(in crate::macos) fn lane_assignment(count: usize, lanes: usize) -> Vec<Vec<usize>> {
    let lanes = count.min(lanes).max(1);
    (0..lanes)
        .map(|lane| (lane..count).step_by(lanes).collect::<Vec<_>>())
        .filter(|apps| !apps.is_empty())
        .collect()
}

/// What writing one app's windows produced. Plain data, so it may leave a lane.
struct AppApplied {
    indices: Vec<usize>,
    results: Vec<(usize, ApplyResult)>,
    /// The app is gone: drop its windows' cached handles on the worker.
    evict: bool,
}

struct Job<'a, F> {
    placements: &'a [Indexed<'a>],
    settings: &'a Settings,
    dragged: Option<&'a PhysicalWindowId>,
    should_continue: &'a F,
}

impl<F: Fn() -> bool + Sync> Job<'_, F> {
    fn run_lanes(&self, groups: &[(AppInstanceId, Vec<usize>)]) -> Vec<AppApplied> {
        let lanes = lane_assignment(groups.len(), MAX_APPLY_LANES);
        let run_lane = |apps: &[usize]| {
            autoreleasepool(|_| {
                apps.iter()
                    .map(|app| {
                        let (app, indices) = &groups[*app];
                        self.apply_app(app, indices, false)
                    })
                    .collect::<Vec<_>>()
            })
        };
        let run_lane = &run_lane;
        std::thread::scope(|scope| {
            let mut inline = Vec::new();
            let mut spawned = Vec::new();
            for apps in &lanes {
                match std::thread::Builder::new()
                    .name("spaceman-apply".into())
                    .spawn_scoped(scope, move || run_lane(apps))
                {
                    Ok(lane) => spawned.push(lane),
                    // A lane that cannot start runs on the worker instead.
                    Err(_) => inline.push(apps),
                }
            }
            let mut applied: Vec<_> = inline.into_iter().flat_map(|apps| run_lane(apps)).collect();
            for lane in spawned {
                applied.extend(
                    lane.join()
                        .unwrap_or_else(|panic| std::panic::resume_unwind(panic)),
                );
            }
            applied
        })
    }

    /// Write one app's windows in its `AXWindows` order. `cache` keeps the
    /// handles in the calling thread's cache, which only the worker reads.
    fn apply_app(&self, app_id: &AppInstanceId, indices: &[usize], cache: bool) -> AppApplied {
        let mut applied = AppApplied {
            indices: indices.to_vec(),
            results: Vec::new(),
            evict: false,
        };
        if !(self.should_continue)() {
            return applied;
        }
        let app = application_element(app_id.pid);
        let windows = match attribute::<CFArray>(&app, "AXWindows") {
            Ok(windows) => windows,
            Err(error) => {
                applied.evict = error == AXError::InvalidUIElement;
                let outcome = if applied.evict {
                    ApplyOutcome::Gone
                } else {
                    ApplyOutcome::Unavailable
                };
                applied.results = self.missing(indices, outcome);
                return applied;
            }
        };
        let _animations = WindowAnimationGuard::new(app_id, &app);
        let mut pending = HashMap::<u32, Vec<usize>>::new();
        for index in indices {
            pending
                .entry(self.placements[*index].0.window_id)
                .or_default()
                .push(*index);
        }
        let mut lookup_failed = false;
        for window in cf_array_items::<AXUIElement>(&windows) {
            set_ax_timeout(window);
            let Some(window_id) = physical_window_id(app_id, window) else {
                if !is_non_standard_window_element(window) {
                    lookup_failed = true;
                }
                continue;
            };
            let Some(placement_indices) = pending.remove(&window_id.window_id) else {
                continue;
            };
            for placement_index in placement_indices {
                if !(self.should_continue)() {
                    return applied;
                }
                let (id, target) = self.placements[placement_index];
                if cache {
                    cache_managed_window(id, window);
                }
                let result = if self.dragged == Some(id) {
                    ApplyResult {
                        window: id.clone(),
                        target,
                        actual: window_frame(window),
                        outcome: ApplyOutcome::Deferred,
                    }
                } else {
                    apply_element(id, window, target, self.settings)
                };
                applied.results.push((placement_index, result));
            }
            if pending.is_empty() {
                break;
            }
        }
        // `AXWindows` lists only the showing desktop's windows, so a window
        // missing from it may live on another macOS desktop. Its cached
        // handle still reaches it: a rolled-back switch parks it again
        // through that handle (#775). A truly closed window's handle is
        // dropped the next time an operation on it fails.
        let missing: Vec<_> = pending.into_values().flatten().collect();
        applied.results.extend(self.missing(
            &missing,
            if lookup_failed {
                ApplyOutcome::Unavailable
            } else {
                ApplyOutcome::Gone
            },
        ));
        applied
    }

    fn missing(&self, indices: &[usize], outcome: ApplyOutcome) -> Vec<(usize, ApplyResult)> {
        indices
            .iter()
            .map(|index| {
                let (window, target) = self.placements[*index];
                (
                    *index,
                    ApplyResult {
                        window: window.clone(),
                        target,
                        actual: None,
                        outcome,
                    },
                )
            })
            .collect()
    }
}

pub(in crate::macos) fn group_placements_by_app(
    placements: &[Indexed<'_>],
) -> Vec<(AppInstanceId, Vec<usize>)> {
    let mut groups = Vec::<(AppInstanceId, Vec<usize>)>::new();
    let mut group_indices = HashMap::<AppInstanceId, usize>::new();
    for (index, (window, _)) in placements.iter().enumerate() {
        let group = *group_indices.entry(window.app.clone()).or_insert_with(|| {
            groups.push((window.app.clone(), Vec::new()));
            groups.len() - 1
        });
        groups[group].1.push(index);
    }
    groups
}

/// Drop the cached handles of windows whose app is gone or relaunched.
fn evict_placed_windows(placements: &[Indexed<'_>], indices: &[usize]) {
    for index in indices {
        evict_managed_window(placements[*index].0);
    }
}

fn fill_missing_results(
    placements: &[Indexed<'_>],
    indices: &[usize],
    results: &mut [Option<ApplyResult>],
    outcome: ApplyOutcome,
) {
    for index in indices {
        let (window, target) = placements[*index];
        results[*index] = Some(ApplyResult {
            window: window.clone(),
            target,
            actual: None,
            outcome,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{focus_first, lane_assignment};
    use crate::AppInstanceId;

    fn app(pid: i32) -> AppInstanceId {
        AppInstanceId {
            pid,
            launched_at: 1,
        }
    }

    /// #797: the window the user is looking at moves before hidden ones.
    #[test]
    fn the_frontmost_apps_windows_are_written_first() {
        let mut groups = vec![(app(1), 'a'), (app(2), 'b'), (app(3), 'c')];
        focus_first(&mut groups, Some(&app(3)));
        assert_eq!(
            groups.iter().map(|(_, tag)| *tag).collect::<String>(),
            "cab"
        );
        focus_first(&mut groups, None);
        focus_first(&mut groups, Some(&app(9)));
        assert_eq!(
            groups.iter().map(|(_, tag)| *tag).collect::<String>(),
            "cab"
        );
    }

    /// Each app has exactly one lane, so its windows stay in order; lanes
    /// are capped, and the first app leads the first lane.
    #[test]
    fn apps_share_a_bounded_number_of_lanes_in_turn() {
        assert_eq!(lane_assignment(2, 6), vec![vec![0], vec![1]]);
        assert_eq!(
            lane_assignment(8, 3),
            vec![vec![0, 3, 6], vec![1, 4, 7], vec![2, 5]]
        );
        let mut every: Vec<_> = lane_assignment(13, 6).into_iter().flatten().collect();
        every.sort_unstable();
        assert_eq!(every, (0..13).collect::<Vec<_>>());
        assert_eq!(lane_assignment(13, 6).len(), 6);
    }
}
