use std::path::Path;

use serde::Serialize;
use spaceman::{WorkspaceId, config::WorkspaceLaunch};

use super::{
    Outcome,
    document::{ConfigDoc, WorkspaceDoc, default_monitor_for, resolve_config_path, to_json_pretty},
    help,
};

#[derive(Serialize)]
struct WorkspaceEntry {
    workspace: WorkspaceId,
    monitor: String,
    default_monitor: &'static str,
    configured: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    launch: Option<WorkspaceLaunch>,
}

#[derive(Serialize)]
struct WorkspacesListOutput {
    path: String,
    workspaces: Vec<WorkspaceEntry>,
}

#[derive(Serialize)]
struct WorkspaceAssignOutput {
    path: String,
    workspace: WorkspaceId,
    monitor: String,
}

#[derive(Serialize)]
struct WorkspaceLaunchOutput {
    path: String,
    workspace: WorkspaceId,
    launch: Option<WorkspaceLaunch>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cleared: Option<bool>,
}

#[derive(Serialize)]
struct WorkspaceClearOutput {
    path: String,
    workspace: WorkspaceId,
    cleared: bool,
    monitor: &'static str,
}

pub(crate) fn run(executable: &str, args: &[&str], path_override: Option<&Path>) -> Outcome {
    let Some((&sub, rest)) = args.split_first() else {
        return Outcome::usage(help::workspaces_help(executable));
    };
    if help::is_help_flag(sub) || sub == "help" || rest.iter().any(|arg| help::is_help_flag(arg)) {
        return Outcome::ok(help::workspaces_help(executable));
    }

    let result = match sub {
        "list" => run_list(rest, path_override),
        "assign" => run_assign(rest, path_override),
        "launch" => run_launch(rest, path_override),
        "clear" => run_clear(rest, path_override),
        _ => {
            return Outcome::usage(format!(
                "unknown workspaces subcommand: {sub}\n\n{}",
                help::workspaces_help(executable)
            ));
        }
    };

    match result {
        Ok(output) => Outcome::ok(output),
        Err(error) => Outcome::err(error),
    }
}

pub(super) fn split_json_flag<'a>(args: &[&'a str]) -> Result<(bool, Vec<&'a str>), String> {
    let mut json = false;
    let mut positional = Vec::new();
    let mut after_double_dash = false;
    for &arg in args {
        if !after_double_dash && arg == "--" {
            after_double_dash = true;
            continue;
        }
        if !after_double_dash && arg == "--json" {
            json = true;
            continue;
        }
        if !after_double_dash && arg.starts_with('-') {
            return Err(format!("unknown option: {arg}"));
        }
        positional.push(arg);
    }
    Ok((json, positional))
}

fn run_list(args: &[&str], path_override: Option<&Path>) -> Result<String, String> {
    let (json, positional) = split_json_flag(args)?;
    if !positional.is_empty() {
        return Err(format!("unexpected argument: {}", positional[0]));
    }
    let path = resolve_config_path(path_override)?;
    let (doc, _) = ConfigDoc::load_or_default(&path)?;

    let entries = doc
        .active_workspaces()
        .into_iter()
        .map(|workspace| {
            let default_monitor = default_monitor_for(workspace);
            let configured = doc.workspace_monitor(workspace);
            let launch = doc.workspace_launch_spec(workspace).cloned();
            let is_configured = configured.is_some() || launch.is_some();
            WorkspaceEntry {
                workspace,
                monitor: configured.unwrap_or(default_monitor).to_owned(),
                default_monitor,
                configured: is_configured,
                launch,
            }
        })
        .collect::<Vec<_>>();

    if json {
        return to_json_pretty(&WorkspacesListOutput {
            path: path.display().to_string(),
            workspaces: entries,
        });
    }

    let lines = entries
        .iter()
        .map(|entry| {
            let workspace = entry.workspace.to_string();
            let note = if doc.workspace_monitor(entry.workspace).is_some() {
                format!("(configured; default: {})", entry.default_monitor)
            } else {
                "(default)".into()
            };
            match entry.launch.as_ref().map(WorkspaceLaunch::as_slice) {
                Some([only]) => {
                    format!("{workspace:<3} {:<12} {note}  launch={only}", entry.monitor)
                }
                Some(many) => format!(
                    "{workspace:<3} {:<12} {note}  launch=[{}]",
                    entry.monitor,
                    many.join(", ")
                ),
                None => format!("{workspace:<3} {:<12} {note}", entry.monitor),
            }
        })
        .collect::<Vec<_>>();
    Ok(lines.join("\n"))
}

fn run_assign(args: &[&str], path_override: Option<&Path>) -> Result<String, String> {
    let (json, positional) = split_json_flag(args)?;
    let [raw_workspace, raw_monitor] = positional.as_slice() else {
        return Err(
            "usage: spaceman workspaces assign <ws> <main|secondary|display-name-or-uuid> [--json]"
                .into(),
        );
    };
    let workspace = WorkspaceId::parse(raw_workspace)?;
    if raw_monitor.trim().is_empty() {
        return Err(format!("workspace {workspace} monitor cannot be empty"));
    }
    let monitor = (*raw_monitor).to_owned();

    let path = resolve_config_path(path_override)?;
    ConfigDoc::edit_locked(&path, |doc| {
        if let Some(existing) = doc
            .workspaces
            .iter_mut()
            .find(|entry| entry.workspace == workspace)
        {
            existing.monitor = Some(monitor.clone());
        } else {
            doc.workspaces.push(WorkspaceDoc {
                workspace,
                monitor: Some(monitor.clone()),
                launch: None,
            });
        }
        Ok(((), true))
    })?;

    if json {
        to_json_pretty(&WorkspaceAssignOutput {
            path: path.display().to_string(),
            workspace,
            monitor,
        })
    } else {
        Ok(format!("assigned workspace {workspace} -> {monitor}"))
    }
}

fn run_launch(args: &[&str], path_override: Option<&Path>) -> Result<String, String> {
    let mut json = false;
    let mut clear = false;
    let mut positional = Vec::new();
    let mut after_double_dash = false;
    for &arg in args {
        if !after_double_dash && arg == "--" {
            after_double_dash = true;
            continue;
        }
        if !after_double_dash && arg == "--json" {
            json = true;
            continue;
        }
        if !after_double_dash && arg == "--clear" {
            clear = true;
            continue;
        }
        if !after_double_dash && arg.starts_with('-') {
            return Err(format!("unknown option: {arg}"));
        }
        positional.push(arg);
    }
    let usage = "usage: spaceman workspaces launch <ws> (<bundle-id>... | --clear) [--json]";
    let (workspace, launch) = match (clear, positional.as_slice()) {
        (true, [raw_workspace]) => (WorkspaceId::parse(raw_workspace)?, None),
        (false, [raw_workspace, raw_bundles @ ..]) if !raw_bundles.is_empty() => {
            let workspace = WorkspaceId::parse(raw_workspace)?;
            let bundles = raw_bundles
                .iter()
                .map(|bundle| (*bundle).to_owned())
                .collect();
            (
                workspace,
                Some(WorkspaceLaunch::try_new(workspace, bundles)?),
            )
        }
        _ => return Err(usage.into()),
    };

    let path = resolve_config_path(path_override)?;
    let changed = ConfigDoc::edit_locked(&path, |doc| {
        let index = doc
            .workspaces
            .iter()
            .position(|entry| entry.workspace == workspace);
        let changed = match (index, &launch) {
            (Some(index), Some(launch)) => {
                let entry = &mut doc.workspaces[index];
                if entry.launch.as_ref() == Some(launch) {
                    false
                } else {
                    entry.launch = Some(launch.clone());
                    true
                }
            }
            (None, Some(launch)) => {
                doc.workspaces.push(WorkspaceDoc {
                    workspace,
                    monitor: None,
                    launch: Some(launch.clone()),
                });
                true
            }
            (Some(index), None) => {
                let referenced_by_rule = doc
                    .rules
                    .iter()
                    .any(|rule| rule.workspace == Some(workspace));
                if doc.workspaces[index].launch.is_none() {
                    false
                } else if doc.workspaces[index].monitor.is_some() {
                    doc.workspaces[index].launch = None;
                    true
                } else if workspace.letter().is_some() && !referenced_by_rule {
                    doc.workspaces[index].launch = None;
                    doc.workspaces[index].monitor = Some(default_monitor_for(workspace).into());
                    true
                } else {
                    doc.workspaces.remove(index);
                    true
                }
            }
            (None, None) => false,
        };
        Ok((changed, changed))
    })?;

    if json {
        to_json_pretty(&WorkspaceLaunchOutput {
            path: path.display().to_string(),
            workspace,
            launch,
            cleared: clear.then_some(changed),
        })
    } else if let Some(launch) = launch {
        Ok(format!(
            "set workspace {workspace} launch -> {}",
            launch.as_slice().join(", ")
        ))
    } else if changed {
        Ok(format!("cleared workspace {workspace} launch"))
    } else {
        Ok(format!(
            "workspace {workspace} has no launch app configured"
        ))
    }
}

fn run_clear(args: &[&str], path_override: Option<&Path>) -> Result<String, String> {
    let (json, positional) = split_json_flag(args)?;
    let [raw_workspace] = positional.as_slice() else {
        return Err("usage: spaceman workspaces clear <ws> [--json]".into());
    };
    let workspace = WorkspaceId::parse(raw_workspace)?;
    let default_monitor = default_monitor_for(workspace);

    let path = resolve_config_path(path_override)?;
    let cleared = ConfigDoc::edit_locked(&path, |doc| {
        let referenced_by_rule = doc
            .rules
            .iter()
            .any(|rule| rule.workspace == Some(workspace));
        let index = doc
            .workspaces
            .iter()
            .position(|entry| entry.workspace == workspace);
        let cleared = match index {
            Some(index) if doc.workspaces[index].launch.is_some() => {
                doc.workspaces[index].monitor.take().is_some()
            }
            Some(index) if workspace.number().is_some() || referenced_by_rule => {
                doc.workspaces.remove(index);
                true
            }
            Some(index) => {
                let existing = &mut doc.workspaces[index];
                if existing.monitor.as_deref() == Some(default_monitor) {
                    false
                } else {
                    existing.monitor = Some(default_monitor.to_owned());
                    true
                }
            }
            None => false,
        };
        Ok((cleared, cleared))
    })?;

    if json {
        to_json_pretty(&WorkspaceClearOutput {
            path: path.display().to_string(),
            workspace,
            cleared,
            monitor: default_monitor,
        })
    } else if cleared {
        Ok(format!(
            "cleared workspace {workspace} (default: {default_monitor})"
        ))
    } else {
        Ok(format!(
            "workspace {workspace} already uses default ({default_monitor})"
        ))
    }
}
