use objc2_service_management::{SMAppService, SMAppServiceStatus};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Status {
    Disabled,
    Enabled,
    RequiresApproval,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ToggleAction {
    Register,
    Unregister,
    OpenSettings,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum SetAction {
    Noop,
    Register,
    Unregister,
}

const fn toggle_action(status: Status) -> ToggleAction {
    match status {
        Status::Disabled => ToggleAction::Register,
        Status::Enabled => ToggleAction::Unregister,
        Status::RequiresApproval => ToggleAction::OpenSettings,
    }
}

const fn set_action(status: Status, enabled: bool) -> SetAction {
    match (status, enabled) {
        (Status::Disabled, true) => SetAction::Register,
        (Status::Enabled | Status::RequiresApproval, false) => SetAction::Unregister,
        (Status::Enabled | Status::RequiresApproval, true) | (Status::Disabled, false) => {
            SetAction::Noop
        }
    }
}

pub(crate) fn status() -> Result<Status, String> {
    // SAFETY: mainAppService and status do not retain caller-owned pointers.
    let status = unsafe { SMAppService::mainAppService().status() };
    match status {
        SMAppServiceStatus::NotRegistered | SMAppServiceStatus::NotFound => Ok(Status::Disabled),
        SMAppServiceStatus::Enabled => Ok(Status::Enabled),
        SMAppServiceStatus::RequiresApproval => Ok(Status::RequiresApproval),
        _ => Err("macOS returned an unknown login item status".into()),
    }
}

pub(crate) fn toggle() -> Result<Status, String> {
    let current = status()?;
    // SAFETY: SMAppService owns NSError values produced by its synchronous APIs.
    let service = unsafe { SMAppService::mainAppService() };
    match toggle_action(current) {
        ToggleAction::Register => {
            // SAFETY: Synchronous registration call on `mainAppService` with autoreleased NSError.
            unsafe { service.registerAndReturnError() }.map_err(|error| error.to_string())?
        }
        ToggleAction::Unregister => {
            // SAFETY: Synchronous unregistration call on `mainAppService` with autoreleased NSError.
            unsafe { service.unregisterAndReturnError() }.map_err(|error| error.to_string())?
        }
        ToggleAction::OpenSettings => {
            open_settings();
            return Ok(current);
        }
    }
    status()
}

pub(crate) fn set(enabled: bool) -> Result<Status, String> {
    let current = status()?;
    let action = set_action(current, enabled);
    if action == SetAction::Noop {
        return Ok(current);
    }
    // SAFETY: SMAppService owns NSError values produced by its synchronous APIs.
    let service = unsafe { SMAppService::mainAppService() };
    match action {
        SetAction::Noop => unreachable!(),
        SetAction::Register => {
            // SAFETY: Synchronous registration call on `mainAppService` with autoreleased NSError.
            unsafe { service.registerAndReturnError() }.map_err(|error| error.to_string())?
        }
        SetAction::Unregister => {
            // SAFETY: Synchronous unregistration call on `mainAppService` with autoreleased NSError.
            unsafe { service.unregisterAndReturnError() }.map_err(|error| error.to_string())?
        }
    }
    status()
}

fn open_settings() {
    // SAFETY: This asks macOS to open the Login Items settings pane.
    unsafe { SMAppService::openSystemSettingsLoginItems() };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_registers() {
        assert_eq!(toggle_action(Status::Disabled), ToggleAction::Register);
    }

    #[test]
    fn enabled_unregisters() {
        assert_eq!(toggle_action(Status::Enabled), ToggleAction::Unregister);
    }

    #[test]
    fn approval_opens_settings() {
        assert_eq!(
            toggle_action(Status::RequiresApproval),
            ToggleAction::OpenSettings
        );
    }

    #[test]
    fn set_action_is_idempotent_and_never_opens_settings() {
        assert_eq!(set_action(Status::Disabled, true), SetAction::Register);
        assert_eq!(set_action(Status::Disabled, false), SetAction::Noop);
        assert_eq!(set_action(Status::Enabled, true), SetAction::Noop);
        assert_eq!(set_action(Status::Enabled, false), SetAction::Unregister);
        assert_eq!(set_action(Status::RequiresApproval, true), SetAction::Noop);
        assert_eq!(
            set_action(Status::RequiresApproval, false),
            SetAction::Unregister
        );
    }
}
