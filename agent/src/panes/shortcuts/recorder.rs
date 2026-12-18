//! Click-to-record: a shortcut's keys, pressed, listen for a new chord. The global hotkeys are
//! held off meanwhile (`host::set_shortcut_recording`), so the chord reaches the recorder rather
//! than moving windows. Esc on its own cancels, ⌫ unbinds, and a chord without ⌥, ⌃ or ⌘, or one
//! another shortcut uses (under either spelling of a Shift chord, `alt+shift+=` or `alt++`),
//! keeps listening and says why.

use rune::{Mods, PhysicalInput, PhysicalKeyCode};
use spaceman::{
    WorkspaceId,
    shortcuts::{self, Chord, Key, Modifiers, Shortcuts},
};

use super::catalog::{self, Action, Occupant};
use crate::Ui;

/// What Settings › Shortcuts' recorder is doing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Capture {
    #[default]
    Idle,
    /// Listening for `action`'s new chord, with the modifiers held so far and why the last
    /// chord was refused.
    Listening {
        action: &'static str,
        held: Modifiers,
        message: Option<String>,
    },
    /// `action` just took a new chord (or none).
    Saved { action: &'static str },
}

impl Capture {
    pub fn listening(&self) -> Option<&'static str> {
        match self {
            Self::Listening { action, .. } => Some(action),
            _ => None,
        }
    }
}

/// A key pressed while listening, before it is checked against `[shortcuts]`.
#[derive(Debug, PartialEq, Eq)]
pub enum Press {
    /// A modifier on its own: the held keys show it.
    Ignore,
    Cancel,
    Unbind,
    Chord(Chord),
    Refused(&'static str),
}

pub const NEEDS_MODIFIER: &str = "Add ⌥, ⌃ or ⌘";
pub const SHIFT_ALONE: &str = "⇧ alone isn't enough: add ⌥, ⌃ or ⌘";
const UNSUPPORTED: &str = "That key can't be a shortcut";
/// How long the saved checkmark stays beside a newly recorded shortcut before returning to idle.
pub(crate) const SAVED_HOLD_SECS: f64 = 2.0;

pub fn modifiers(mods: Mods) -> Modifiers {
    Modifiers {
        command: mods.logo || mods.cmd,
        control: mods.ctrl,
        option: mods.alt,
        shift: mods.shift,
    }
}

/// What pressing `key` with `mods` records. `character` names the character the active
/// keyboard layout types on a character key, so a binding follows the key's legend as
/// `config.toml`'s characters do.
pub fn press(
    key: PhysicalKeyCode,
    mods: Mods,
    character: impl Fn(PhysicalKeyCode) -> Option<char>,
) -> Press {
    use PhysicalKeyCode as K;
    let held = modifiers(mods);
    let name = match key {
        K::ShiftLeft
        | K::ShiftRight
        | K::ControlLeft
        | K::ControlRight
        | K::AltLeft
        | K::AltRight
        | K::SuperLeft
        | K::SuperRight
        | K::CapsLock
        | K::Fn => return Press::Ignore,
        K::Escape if !held.can_bind() => return Press::Cancel,
        K::Backspace | K::Delete if !held.can_bind() => return Press::Unbind,
        _ => match key_name(key, character) {
            Some(name) => name,
            None => return Press::Refused(UNSUPPORTED),
        },
    };
    if !held.can_bind() {
        return Press::Refused(if held.shift {
            SHIFT_ALONE
        } else {
            NEEDS_MODIFIER
        });
    }
    match shortcuts::parse_chord(&format!("{}+{name}", held.source())) {
        Ok(chord) => Press::Chord(chord),
        Err(_) => Press::Refused(UNSUPPORTED),
    }
}

/// The chord pressing `key` with `mods` spells on the active keyboard layout, if it could be a
/// shortcut.
pub fn pressed_chord(key: PhysicalKeyCode, mods: Mods) -> Option<Chord> {
    match press(key, mods, layout_character) {
        Press::Chord(chord) => Some(chord),
        _ => None,
    }
}

fn key_name(
    key: PhysicalKeyCode,
    character: impl Fn(PhysicalKeyCode) -> Option<char>,
) -> Option<String> {
    use PhysicalKeyCode as K;
    if is_keypad(key) {
        // `[shortcuts]` names no keypad key, so `return` or `1` would register on the main key.
        return None;
    }
    let named = match key {
        K::Digit0 => "0",
        K::Digit1 => "1",
        K::Digit2 => "2",
        K::Digit3 => "3",
        K::Digit4 => "4",
        K::Digit5 => "5",
        K::Digit6 => "6",
        K::Digit7 => "7",
        K::Digit8 => "8",
        K::Digit9 => "9",
        K::ArrowLeft => "left",
        K::ArrowRight => "right",
        K::ArrowUp => "up",
        K::ArrowDown => "down",
        K::Enter => "return",
        K::Tab => "tab",
        K::Space => "space",
        K::Escape => "escape",
        K::Backspace => "backspace",
        K::Delete => "forwarddelete",
        K::Home => "home",
        K::End => "end",
        K::PageUp => "pageup",
        K::PageDown => "pagedown",
        K::F1 => "f1",
        K::F2 => "f2",
        K::F3 => "f3",
        K::F4 => "f4",
        K::F5 => "f5",
        K::F6 => "f6",
        K::F7 => "f7",
        K::F8 => "f8",
        K::F9 => "f9",
        K::F10 => "f10",
        K::F11 => "f11",
        K::F12 => "f12",
        _ => {
            let typed = character(key).or_else(|| us_character(key))?;
            return Some(typed.to_lowercase().collect());
        }
    };
    Some(named.into())
}

/// Whether `key` is on the numeric keypad, which a shortcut can't name apart from its main twin.
fn is_keypad(key: PhysicalKeyCode) -> bool {
    use PhysicalKeyCode as K;
    matches!(
        key,
        K::Numpad0
            | K::Numpad1
            | K::Numpad2
            | K::Numpad3
            | K::Numpad4
            | K::Numpad5
            | K::Numpad6
            | K::Numpad7
            | K::Numpad8
            | K::Numpad9
            | K::NumpadAdd
            | K::NumpadBackspace
            | K::NumpadClear
            | K::NumpadClearEntry
            | K::NumpadComma
            | K::NumpadDecimal
            | K::NumpadDivide
            | K::NumpadEnter
            | K::NumpadEqual
            | K::NumpadHash
            | K::NumpadMemoryAdd
            | K::NumpadMemoryClear
            | K::NumpadMemoryRecall
            | K::NumpadMemoryStore
            | K::NumpadMemorySubtract
            | K::NumpadMultiply
            | K::NumpadParenLeft
            | K::NumpadParenRight
            | K::NumpadStar
            | K::NumpadSubtract
    )
}

/// The character a US layout types on a character key, when the active layout can't say.
pub fn us_character(key: PhysicalKeyCode) -> Option<char> {
    use PhysicalKeyCode as K;
    let letters = [
        K::KeyA,
        K::KeyB,
        K::KeyC,
        K::KeyD,
        K::KeyE,
        K::KeyF,
        K::KeyG,
        K::KeyH,
        K::KeyI,
        K::KeyJ,
        K::KeyK,
        K::KeyL,
        K::KeyM,
        K::KeyN,
        K::KeyO,
        K::KeyP,
        K::KeyQ,
        K::KeyR,
        K::KeyS,
        K::KeyT,
        K::KeyU,
        K::KeyV,
        K::KeyW,
        K::KeyX,
        K::KeyY,
        K::KeyZ,
    ];
    if let Some(index) = letters.iter().position(|letter| *letter == key) {
        return char::from_u32(u32::from(b'a') + u32::try_from(index).ok()?);
    }
    Some(match key {
        K::Minus => '-',
        K::Equal => '=',
        K::BracketLeft => '[',
        K::BracketRight => ']',
        K::Backslash => '\\',
        K::Semicolon => ';',
        K::Quote => '\'',
        K::Comma => ',',
        K::Period => '.',
        K::Slash => '/',
        K::Backquote => '`',
        _ => return None,
    })
}

/// The character the active keyboard layout types on `key`, as Rune labels its keycap.
fn layout_character(key: PhysicalKeyCode) -> Option<char> {
    let label = rune::Shortcut::from_physical_key(key, Mods::default())
        .ok()?
        .keycaps()
        .pop()?;
    let mut characters = label.chars();
    match (characters.next(), characters.next()) {
        (Some(character), None) => Some(character),
        _ => None,
    }
}

/// Named workspaces enabled in `config.toml` or active in the live agent snapshot.
pub fn enabled_named_workspaces(ui: &Ui) -> Vec<WorkspaceId> {
    let mut named = ui.doc.named_workspaces();
    if let Some(agent) = &ui.agent {
        for &workspace in &agent.active_workspaces {
            if workspace.letter().is_some() && !named.contains(&workspace) {
                named.push(workspace);
            }
        }
    }
    named.sort();
    named
}

/// Named workspaces whose shortcuts run in this session: the set the agent registered at
/// startup, or [`enabled_named_workspaces`] when no agent says. A workspace enabled by a config
/// edit since then doesn't take its letter from a built-in shortcut until the next start.
pub fn running_named_workspaces(ui: &Ui) -> Vec<WorkspaceId> {
    match ui
        .agent
        .as_ref()
        .and_then(|agent| agent.shortcut_workspaces.as_ref())
    {
        Some(registered) => {
            let mut named = registered
                .iter()
                .copied()
                .filter(|workspace| workspace.letter().is_some())
                .collect::<Vec<_>>();
            named.sort();
            named.dedup();
            named
        }
        None => enabled_named_workspaces(ui),
    }
}

/// Whether `action` may take `chord`: refused while another shortcut runs it, under this
/// spelling or under `twin`, the other spelling of the same keys.
pub fn check(
    shortcuts: &Shortcuts,
    named_workspaces: &[WorkspaceId],
    action: &Action,
    chord: Chord,
    twin: Option<Chord>,
) -> Result<(), String> {
    for spelling in std::iter::once(chord).chain(twin) {
        match catalog::occupant(shortcuts, named_workspaces, spelling) {
            Some(Occupant::Action(other)) if other.id == action.id => {}
            Some(occupant) => return Err(format!("Used by {}", occupant.title())),
            None => {}
        }
    }
    Ok(())
}

/// The other spelling of a Shift chord's keys: on a US layout Option+Shift+`=` types `+`, so
/// it is also `alt++`, and the hotkeys register both on the same key. `shifted` names what
/// a key types with Shift held. Letters and digits have no twin: `alt+H` is `alt+h`.
fn shifted_twin(chord: Chord, shifted: impl Fn(Key) -> Option<char>) -> Option<Chord> {
    if !chord.modifiers.shift {
        return None;
    }
    let typed = shifted(chord.key)?;
    if typed.is_alphanumeric() || typed.is_whitespace() {
        return None;
    }
    let modifiers = Modifiers {
        shift: false,
        ..chord.modifiers
    };
    if !modifiers.can_bind() {
        return None;
    }
    shortcuts::parse_chord(&format!("{}+{typed}", modifiers.source()))
        .ok()
        .filter(|twin| twin.key != chord.key)
}

pub fn begin(ui: &mut Ui, action: &'static str) {
    if ui.shortcut_capture.listening() == Some(action) {
        cancel(ui);
        return;
    }
    ui.shortcut_saved_at = None;
    ui.shortcut_capture = Capture::Listening {
        action,
        held: Modifiers::default(),
        message: None,
    };
    tell_agent(ui, true);
}

pub fn cancel(ui: &mut Ui) {
    let listening = ui.shortcut_capture.listening().is_some();
    if ui.shortcut_capture != Capture::Idle {
        ui.shortcut_capture = Capture::Idle;
        ui.shortcut_saved_at = None;
    }
    if listening {
        tell_agent(ui, false);
    }
}

/// Expires the transient `Capture::Saved` checkmark after `SAVED_HOLD_SECS` on live windows.
/// Fixture scenes keep `Capture::Saved` pinned so Playground stills stay deterministic.
pub fn poll(ui: &mut Ui, clock: f64, tx: &mut rune::Tx) -> bool {
    if ui.fixture || !matches!(ui.shortcut_capture, Capture::Saved { .. }) {
        ui.shortcut_saved_at = None;
        return false;
    }
    let started = *ui.shortcut_saved_at.get_or_insert(clock);
    let remaining = SAVED_HOLD_SECS - (clock - started).max(0.0);
    if remaining <= 0.0 {
        ui.shortcut_capture = Capture::Idle;
        ui.shortcut_saved_at = None;
        return true;
    }
    tx.wake_after(std::time::Duration::from_secs_f64(remaining));
    false
}

/// The recorder's physical input while it listens; everything else passes by.
pub fn on_input(ui: &mut Ui, event: &PhysicalInput) -> bool {
    let Some(id) = ui.shortcut_capture.listening() else {
        return false;
    };
    match *event {
        PhysicalInput::FocusLost => cancel(ui),
        PhysicalInput::Modifiers(mods) => {
            if let Capture::Listening { held, message, .. } = &mut ui.shortcut_capture {
                let before = *held;
                *held = modifiers(mods);
                // A refusal stays while the chord's keys come up, in any order; pressing a
                // modifier again starts the next attempt.
                if held.can_bind() && pressed_more(before, *held) {
                    *message = None;
                }
            }
        }
        PhysicalInput::Key {
            key,
            mods,
            pressed: true,
            repeat: false,
            ..
        } => {
            let outcome = press(key, mods, layout_character);
            record(ui, id, outcome);
        }
        PhysicalInput::Key { .. } => {}
    }
    true
}

/// Whether `after` holds a modifier `before` didn't.
fn pressed_more(before: Modifiers, after: Modifiers) -> bool {
    (after.command && !before.command)
        || (after.control && !before.control)
        || (after.option && !before.option)
        || (after.shift && !before.shift)
}

/// Saves what a press recorded, or keeps listening with why it was refused.
pub fn record(ui: &mut Ui, id: &'static str, outcome: Press) {
    record_with(ui, id, outcome, shortcuts::shifted_character);
}

/// [`record`], with `shifted` naming what a key types with Shift on the active layout.
fn record_with(
    ui: &mut Ui,
    id: &'static str,
    outcome: Press,
    shifted: impl Fn(Key) -> Option<char>,
) {
    let Some(action) = catalog::find(id) else {
        cancel(ui);
        return;
    };
    let shortcuts = ui.doc.shortcuts();
    // What the saved table replaces follows the config, so it stays right after a restart; what
    // occupies a chord follows the shortcuts that run now.
    let configured = enabled_named_workspaces(ui);
    let named = running_named_workspaces(ui);
    let default = action
        .default_chord(shortcuts.modifier)
        .filter(|chord| catalog::named_workspace_for_key(&configured, chord.key).is_none());
    let refused = match outcome {
        Press::Ignore => return,
        Press::Cancel => {
            cancel(ui);
            return;
        }
        Press::Unbind => {
            save(ui, id, |doc| {
                doc.set_shortcut(action.command, default, None)
            });
            return;
        }
        Press::Chord(chord) => match check(
            &shortcuts,
            &named,
            action,
            chord,
            shifted_twin(chord, shifted),
        ) {
            Ok(()) => {
                save(ui, id, |doc| {
                    doc.set_shortcut(action.command, default, Some(chord));
                });
                return;
            }
            Err(message) => message,
        },
        Press::Refused(message) => message.to_owned(),
    };
    if let Capture::Listening { message, .. } = &mut ui.shortcut_capture {
        *message = Some(refused);
    }
}

fn save(ui: &mut Ui, id: &'static str, edit: impl FnOnce(&mut crate::rules::Doc)) {
    edit_shortcuts(ui, edit);
    let listening = ui.shortcut_capture.listening().is_some();
    ui.shortcut_saved_at = None;
    ui.shortcut_capture = if ui.error.is_none() {
        Capture::Saved { action: id }
    } else {
        Capture::Idle
    };
    if listening {
        tell_agent(ui, false);
    }
}

/// Saves a `[shortcuts]` edit and hands the agent the new table, so it registers on the next
/// tick instead of when the config probe next looks.
pub fn edit_shortcuts(ui: &mut Ui, edit: impl FnOnce(&mut crate::rules::Doc)) {
    ui.edit(edit);
    #[cfg(target_os = "macos")]
    if ui.error.is_none() && !ui.fixture {
        crate::host::shortcuts_saved(ui.doc.shortcuts());
    }
}

fn tell_agent(ui: &Ui, recording: bool) {
    #[cfg(target_os = "macos")]
    if !ui.fixture {
        crate::host::set_shortcut_recording(recording);
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (ui, recording);
}

#[cfg(test)]
mod tests;
