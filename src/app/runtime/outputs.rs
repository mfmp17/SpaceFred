use super::super::*;

pub(in crate::app) fn output_for(
    workspaces: &Workspaces,
    workspace: WorkspaceId,
    outputs: &macos::DisplayOutputs,
) -> crate::Rect {
    outputs.resolve(workspaces.assignment(workspace)).frame
}

pub(super) fn selector_available(
    selector: &DisplaySelector,
    outputs: &macos::DisplayOutputs,
) -> bool {
    outputs.resolve_exact(selector).is_some()
}

pub(in crate::app) fn failed_results(results: &[macos::ApplyResult]) -> usize {
    results
        .iter()
        .filter(|r| r.outcome != macos::ApplyOutcome::Applied)
        .count()
}
