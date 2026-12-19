//! `[shortcuts]`: user-defined global shortcuts, parsed here without touching Carbon so the config
//! stays platform-neutral. `hotkeys.rs` turns each binding into a registration.

use std::collections::BTreeMap;

use serde::Deserialize;

use crate::{
    Axis, Direction, DisplaySelector, DisplayTarget, ResizeDirection, WorkspaceId, WorkspaceStep,
};

/// The parsed `[shortcuts]` table.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Shortcuts {
    /// Keep the built-in shortcuts that no binding overrides.
    pub defaults: bool,
    /// The modifiers every built-in shortcut holds (`modifier`, Option by default). The
    /// built-in Move shortcuts add Shift to it. Switch to space 1–10 stays on Control while
    /// this is Option, so Option+number can still type a character.
    pub modifier: Modifiers,
    /// Keep the current application visible when Option-clicking another app's window
    /// (`option_click_keep_visible`, true by default).
    pub option_click_keep_visible: bool,
    /// User bindings in chord order. Each claims its chord before any built-in shortcut.
    pub bindings: Vec<Binding>,
    /// Register the Scratchpad Lab's shortcuts. Set from `[labs] scratchpad`, not this table.
    pub scratchpad: bool,
}

impl Default for Shortcuts {
    fn default() -> Self {
        Self {
            defaults: true,
            modifier: Modifiers::OPTION,
            option_click_keep_visible: true,
            bindings: Vec::new(),
            scratchpad: false,
        }
    }
}

impl Shortcuts {
    /// How many `[shortcuts]` bindings stop working while Secure Event Input is held.
    #[must_use]
    pub fn bindings_paused_by_secure_input(&self) -> usize {
        self.bindings
            .iter()
            .filter(|binding| {
                binding.command.is_some() && !binding.chord.modifiers.works_during_secure_input()
            })
            .count()
    }

    /// Whether `other` registers different hotkeys: the same chords and commands spelled
    /// another way (`alt+h` or `option+H`), in another order, or changing
    /// `option_click_keep_visible` (which applies live without re-registering Carbon
    /// hotkeys) are no change.
    #[must_use]
    pub fn differs_from(&self, other: &Self) -> bool {
        fn meaning(shortcuts: &Shortcuts) -> Vec<(Chord, Option<String>)> {
            let mut bindings = shortcuts
                .bindings
                .iter()
                .map(|binding| {
                    (
                        binding.chord,
                        binding.command.as_ref().map(Command::description),
                    )
                })
                .collect::<Vec<_>>();
            bindings.sort();
            bindings
        }
        self.defaults != other.defaults
            || self.modifier != other.modifier
            || self.scratchpad != other.scratchpad
            || meaning(self) != meaning(other)
    }

    /// The command a binding gives `chord`: `Some(None)` when it is unbound with `none`.
    #[must_use]
    pub fn binding(&self, chord: Chord) -> Option<Option<&Command>> {
        self.bindings
            .iter()
            .find(|binding| binding.chord == chord)
            .map(|binding| binding.command.as_ref())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Binding {
    pub chord: Chord,
    /// `None` unbinds the chord, so no built-in shortcut claims it either.
    pub command: Option<Command>,
    /// The chord as written, for log messages.
    pub source: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, PartialOrd, Ord)]
pub struct Chord {
    pub modifiers: Modifiers,
    pub key: Key,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, PartialOrd, Ord)]
pub struct Modifiers {
    pub command: bool,
    pub control: bool,
    pub option: bool,
    pub shift: bool,
}

impl Modifiers {
    pub const OPTION: Self = Self {
        command: false,
        control: false,
        option: true,
        shift: false,
    };

    pub const CONTROL: Self = Self {
        command: false,
        control: true,
        option: false,
        shift: false,
    };

    /// These modifiers with Shift held too.
    #[must_use]
    pub const fn with_shift(self) -> Self {
        Self {
            shift: true,
            ..self
        }
    }

    /// Whether a shortcut holding these keeps working while Secure Event Input is held (a
    /// password field has focus): macOS skips every chord without ⌘ or ⌃ then.
    #[must_use]
    pub const fn works_during_secure_input(self) -> bool {
        self.command || self.control
    }

    /// Whether a chord holding these can be a global shortcut: one of ⌥, ⌘ or ⌃.
    #[must_use]
    pub const fn can_bind(self) -> bool {
        self.option || self.command || self.control
    }

    /// In `config.toml` spelling, `ctrl+alt+shift+cmd`, without a trailing `+`.
    #[must_use]
    pub fn source(self) -> String {
        [
            (self.control, "ctrl"),
            (self.option, "alt"),
            (self.shift, "shift"),
            (self.command, "cmd"),
        ]
        .into_iter()
        .filter_map(|(held, name)| held.then_some(name))
        .collect::<Vec<_>>()
        .join("+")
    }

    /// The keycaps macOS prints for them, in its order: ⌃ ⌥ ⇧ ⌘.
    #[must_use]
    pub fn keycaps(self) -> Vec<String> {
        [
            (self.control, "⌃"),
            (self.option, "⌥"),
            (self.shift, "⇧"),
            (self.command, "⌘"),
        ]
        .into_iter()
        .filter(|(held, _)| *held)
        .map(|(_, glyph)| glyph.to_owned())
        .collect()
    }
}

impl Chord {
    /// The chord in `config.toml` spelling, which [`parse_chord`] reads back as the same chord.
    #[must_use]
    pub fn source(self) -> String {
        let key = match self.key {
            Key::Character(character) => character.to_string(),
            Key::Number(10) => "0".into(),
            Key::Number(number) => number.to_string(),
            Key::Code(code) => code_name(code).unwrap_or_else(|| format!("{code}")),
        };
        format!("{}+{key}", self.modifiers.source())
    }

    /// The chord's keycaps, modifiers first: `⌃ ⌥ H`, `⌥ ⇧ Space`, `⌘ ←`.
    #[must_use]
    pub fn keycaps(self) -> Vec<String> {
        let mut caps = self.modifiers.keycaps();
        caps.push(match self.key {
            Key::Character(character) => character.to_uppercase().collect(),
            Key::Number(10) => "0".into(),
            Key::Number(number) => number.to_string(),
            Key::Code(code) => code_keycap(code),
        });
        caps
    }
}

/// The name `config.toml` uses for a key that types no character.
fn code_name(code: u16) -> Option<String> {
    if let Some(index) = FUNCTION_KEY_CODES.iter().position(|known| *known == code) {
        return Some(format!("f{}", index + 1));
    }
    NAMED_KEY_CODES
        .iter()
        .find(|(_, known)| *known == code)
        .map(|(names, _)| names[0].to_owned())
}

fn code_keycap(code: u16) -> String {
    let glyph = match code_name(code).as_deref() {
        Some("left") => "←",
        Some("right") => "→",
        Some("down") => "↓",
        Some("up") => "↑",
        Some("return") => "↩",
        Some("tab") => "Tab",
        Some("space") => "Space",
        Some("backspace") => "⌫",
        Some("escape") => "esc",
        Some("forwarddelete") => "⌦",
        Some("home") => "↖",
        Some("end") => "↘",
        Some("pageup") => "⇞",
        Some("pagedown") => "⇟",
        Some(function) => return function.to_uppercase(),
        None => return format!("#{code}"),
    };
    glyph.into()
}

/// Parses `[shortcuts] modifier`: `alt`, `ctrl+alt` or `ctrl+alt+cmd`. Shift is left for the
/// built-in Move shortcuts, which add it.
pub fn parse_modifier(source: &str) -> Result<Modifiers, String> {
    let chord = parse_chord(&format!("{source}+a"))
        .map_err(|error| format!("modifier {source:?} {error}"))?;
    if chord.modifiers.shift {
        return Err(format!(
            "modifier {source:?} can't include shift; the built-in Move shortcuts add it"
        ));
    }
    Ok(chord.modifiers)
}

/// Modifiers for the built-in Switch to space 1–10 shortcuts under `base`.
///
/// The Option base leaves them on Control, so Option+number stays free to type a character
/// (`@` is Option+2 on a Portuguese layout). Any other base moves them with the rest of the
/// built-ins.
#[must_use]
pub fn numbered_switch_modifiers(base: Modifiers) -> Modifiers {
    if base == Modifiers::OPTION {
        Modifiers::CONTROL
    } else {
        base
    }
}

/// Where a built-in chord moves when `[shortcuts] modifier` changes from `old` to `new`.
/// Switch to space follows [`numbered_switch_modifiers`]; everything else swaps in `new`
/// and keeps Shift.
#[must_use]
pub fn retarget_built_in(chord: Chord, old: Modifiers, new: Modifiers) -> Chord {
    if matches!(chord.key, Key::Number(1..=10))
        && !chord.modifiers.shift
        && chord.modifiers == numbered_switch_modifiers(old)
    {
        return Chord {
            modifiers: numbered_switch_modifiers(new),
            ..chord
        };
    }
    let modifiers = if chord.modifiers.shift {
        new.with_shift()
    } else {
        new
    };
    Chord { modifiers, ..chord }
}

/// Single source of truth for non-workspace built-in default shortcuts: `(command, shift, key)`.
///
/// Used by both [`is_built_in_chord`] and the Settings Shortcuts catalog so default chords never
/// drift between the engine and the UI.
pub const BUILT_IN_ACTION_DEFAULTS: &[(&str, bool, Key)] = &[
    ("back-and-forth", false, Key::Code(0x30)),
    ("move-workspace next", true, Key::Code(0x30)),
    ("focus next", false, Key::Character('`')),
    ("focus prev", true, Key::Character('`')),
    ("focus left", false, Key::Character('h')),
    ("focus down", false, Key::Character('j')),
    ("focus up", false, Key::Character('k')),
    ("focus right", false, Key::Character('l')),
    ("move-direction left", true, Key::Character('h')),
    ("move-direction down", true, Key::Character('j')),
    ("move-direction up", true, Key::Character('k')),
    ("move-direction right", true, Key::Character('l')),
    ("layout", false, Key::Character('/')),
    ("resize shrink", false, Key::Character('-')),
    ("resize grow", false, Key::Character('=')),
    ("float", true, Key::Code(0x31)),
    ("fullscreen", true, Key::Character('f')),
];

/// Returns the built-in `(shift, Key)` default for `command`, if any.
#[must_use]
pub const fn built_in_action_default(command: &str) -> Option<(bool, Key)> {
    let mut index = 0;
    while index < BUILT_IN_ACTION_DEFAULTS.len() {
        let (candidate, shift, key) = BUILT_IN_ACTION_DEFAULTS[index];
        if str_eq(candidate, command) {
            return Some((shift, key));
        }
        index += 1;
    }
    None
}

const fn str_eq(left: &str, right: &str) -> bool {
    let a = left.as_bytes();
    let b = right.as_bytes();
    if a.len() != b.len() {
        return false;
    }
    let mut index = 0;
    while index < a.len() {
        if a[index] != b[index] {
            return false;
        }
        index += 1;
    }
    true
}

/// Whether `chord` is a built-in default shortcut under `base` (with `named_workspaces`
/// enabled) — i.e. a shortcut that moves when `[shortcuts] modifier` changes.
///
/// Fixed Lab chords such as Scratchpad's `alt+\` and `alt+shift+\` do not follow
/// `[shortcuts] modifier` and return `false`. Switch to space 1–10 is a built-in on
/// Control while `base` is Option, and on `base` otherwise.
#[must_use]
pub fn is_built_in_chord(chord: Chord, base: Modifiers, named_workspaces: &[WorkspaceId]) -> bool {
    if matches!(chord.key, Key::Number(1..=10))
        && !chord.modifiers.shift
        && chord.modifiers == numbered_switch_modifiers(base)
    {
        return true;
    }
    let shift = if chord.modifiers == base {
        false
    } else if chord.modifiers == base.with_shift() {
        true
    } else {
        return false;
    };
    // Unshifted digits are Switch to space, handled above.
    if matches!(chord.key, Key::Number(1..=10)) {
        return shift;
    }
    if let Key::Character(character) = chord.key
        && named_workspaces.iter().any(|workspace| {
            workspace
                .letter()
                .is_some_and(|letter| letter.eq_ignore_ascii_case(&character))
        })
    {
        return true;
    }
    BUILT_IN_ACTION_DEFAULTS
        .iter()
        .any(|&(_, default_shift, default_key)| default_shift == shift && default_key == chord.key)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, PartialOrd, Ord)]
pub enum Key {
    /// A character, found on whatever key types it in the active keyboard layout.
    Character(char),
    /// A number-row key, 1 through 10 (the `0` key), by physical position.
    Number(u8),
    /// A key that types no character (arrows, Return, F-keys), by macOS virtual key code.
    Code(u16),
}

/// What a binding does. The vocabulary is `spaceman ctl`'s.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Command {
    Switch(WorkspaceId),
    Move(WorkspaceId),
    MoveFollow(WorkspaceId),
    /// Show the next or previous workspace of the focused display (the Workspace Steps Lab).
    SwitchStep(WorkspaceStep),
    /// Send the focused window one workspace along its display (the Workspace Steps Lab).
    MoveStep(WorkspaceStep),
    MoveStepFollow(WorkspaceStep),
    /// Send the focused window's active tab to a workspace (`move-tab`).
    MoveTab(WorkspaceId),
    MoveTabFollow(WorkspaceId),
    BackAndForth,
    MoveWorkspace(DisplayTarget),
    Focus(Direction),
    FocusNext,
    FocusPrev,
    /// Focus the most recently focused other window on the focused workspace.
    FocusRecent,
    MoveDirection(Direction),
    Layout,
    Fullscreen,
    Float,
    /// Pin the focused window on every workspace of its display, or unpin it.
    Pin,
    Resize(ResizeDirection),
    /// Resize the focused window to this width (`Horizontal`) or height (`Vertical`) in points.
    ResizeTo(Axis, i32),
    Balance,
    Retile,
}

pub const COMMAND_USAGE: &str = "switch WORKSPACE|switch next|prev|move WORKSPACE [--follow]|move next|prev [--follow]|move-tab WORKSPACE [--follow]|back-and-forth|move-workspace [next|prev|DISPLAY]|focus DIR|focus next|focus prev|focus recent|move-direction DIR|layout|fullscreen|float|pin|resize shrink|resize grow|resize width|height POINTS|balance|retile|none";

/// `[shortcuts]` as written.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawShortcuts {
    #[serde(default = "default_true")]
    defaults: bool,
    #[serde(default)]
    modifier: Option<String>,
    #[serde(default = "default_true")]
    option_click_keep_visible: bool,
    #[serde(default)]
    bindings: BTreeMap<String, String>,
}

const fn default_true() -> bool {
    true
}

impl Default for RawShortcuts {
    fn default() -> Self {
        Self {
            defaults: true,
            modifier: None,
            option_click_keep_visible: true,
            bindings: BTreeMap::new(),
        }
    }
}

impl RawShortcuts {
    pub(crate) fn parse(self) -> Result<Shortcuts, String> {
        let modifier = match &self.modifier {
            Some(source) => parse_modifier(source).map_err(|error| format!("shortcuts.{error}"))?,
            None => Modifiers::OPTION,
        };
        let mut bindings: Vec<Binding> = Vec::with_capacity(self.bindings.len());
        for (chord_source, command_source) in self.bindings {
            let chord = parse_chord(&chord_source)
                .map_err(|error| format!("shortcut {chord_source:?}: {error}"))?;
            if let Some(existing) = bindings.iter().find(|binding| binding.chord == chord) {
                return Err(format!(
                    "shortcuts {:?} and {chord_source:?} are the same chord",
                    existing.source
                ));
            }
            let command = parse_command(&command_source)
                .map_err(|error| format!("shortcut {chord_source:?}: {error}"))?;
            bindings.push(Binding {
                chord,
                command,
                source: chord_source,
            });
        }
        // Automatic tiling needs at least one shortcut, so an empty keymap is a config error
        // rather than a silently paused agent.
        if !self.defaults && bindings.iter().all(|binding| binding.command.is_none()) {
            return Err(
                "shortcuts.defaults = false needs at least one binding with a command".into(),
            );
        }
        Ok(Shortcuts {
            defaults: self.defaults,
            modifier,
            option_click_keep_visible: self.option_click_keep_visible,
            bindings,
            scratchpad: false,
        })
    }
}

/// What the key `key` names types with Shift held on the active keyboard layout: `+` for `=`
/// on a US layout. `None` when it types nothing else, the layout can't say, or off macOS.
#[must_use]
pub fn shifted_character(key: Key) -> Option<char> {
    #[cfg(target_os = "macos")]
    {
        use crate::keyboard_layout::{LayoutSnapshot, LogicalKey, SemanticKey};
        let logical = match key {
            Key::Character(character) => LogicalKey::Character(character),
            Key::Number(number) => LogicalKey::Semantic(SemanticKey::Workspace(number)),
            Key::Code(_) => return None,
        };
        LayoutSnapshot::current().ok()?.shifted(logical)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = key;
        None
    }
}

/// Parses `alt+shift+left`, `cmd+ctrl+1`, `alt+-`, or `option+=`: modifiers and one key,
/// joined by `+`. A trailing `++` is the `+` key.
pub fn parse_chord(source: &str) -> Result<Chord, String> {
    let compact = source.split_whitespace().collect::<String>().to_lowercase();
    let (modifier_part, key_part) = if let Some(prefix) = compact.strip_suffix("++") {
        (prefix, "+")
    } else {
        match compact.rsplit_once('+') {
            Some((prefix, key)) => (prefix, key),
            None => ("", compact.as_str()),
        }
    };
    let mut modifiers = Modifiers::default();
    for name in modifier_part.split('+').filter(|name| !name.is_empty()) {
        let slot = match name {
            "alt" | "opt" | "option" => &mut modifiers.option,
            "cmd" | "command" => &mut modifiers.command,
            "ctrl" | "control" => &mut modifiers.control,
            "shift" => &mut modifiers.shift,
            other => {
                return Err(format!(
                    "unknown modifier {other:?}; expected alt, cmd, ctrl, or shift"
                ));
            }
        };
        if *slot {
            return Err(format!("modifier {name:?} appears twice"));
        }
        *slot = true;
    }
    if !modifiers.can_bind() {
        return Err("needs at least one of alt, cmd, or ctrl".into());
    }
    Ok(Chord {
        modifiers,
        key: parse_key(key_part)?,
    })
}

fn parse_key(name: &str) -> Result<Key, String> {
    if name.is_empty() {
        return Err("is missing a key".into());
    }
    let mut characters = name.chars();
    if let (Some(character), None) = (characters.next(), characters.next()) {
        return Ok(match character.to_digit(10).map(u8::try_from) {
            Some(Ok(0)) => Key::Number(10),
            Some(Ok(digit)) => Key::Number(digit),
            _ => Key::Character(character),
        });
    }
    if let Some(number) = name
        .strip_prefix('f')
        .and_then(|rest| rest.parse::<usize>().ok())
        && let Some(code) = number
            .checked_sub(1)
            .and_then(|index| FUNCTION_KEY_CODES.get(index))
    {
        return Ok(Key::Code(*code));
    }
    NAMED_KEY_CODES
        .iter()
        .find(|(names, _)| names.contains(&name))
        .map(|(_, code)| Key::Code(*code))
        .ok_or_else(|| format!("unknown key {name:?}"))
}

/// macOS virtual key codes (`kVK_*`) of the keys that type no character.
const NAMED_KEY_CODES: [(&[&str], u16); 14] = [
    (&["left"], 0x7b),
    (&["right"], 0x7c),
    (&["down"], 0x7d),
    (&["up"], 0x7e),
    (&["return", "enter"], 0x24),
    (&["tab"], 0x30),
    (&["space"], 0x31),
    (&["backspace", "delete"], 0x33),
    (&["escape", "esc"], 0x35),
    (&["forwarddelete"], 0x75),
    (&["home"], 0x73),
    (&["end"], 0x77),
    (&["pageup"], 0x74),
    (&["pagedown"], 0x79),
];

const FUNCTION_KEY_CODES: [u16; 12] = [
    0x7a, 0x78, 0x63, 0x76, 0x60, 0x61, 0x62, 0x64, 0x65, 0x6d, 0x67, 0x6f,
];

/// Parses a command in `spaceman ctl` syntax, or `none` to unbind.
pub fn parse_command(source: &str) -> Result<Option<Command>, String> {
    let trimmed = source.trim();
    if let Some(rest) = trimmed
        .strip_prefix("move-workspace")
        .filter(|rest| rest.is_empty() || rest.starts_with(char::is_whitespace))
    {
        let target = match rest.trim() {
            "" | "next" => DisplayTarget::Next,
            "prev" => DisplayTarget::Prev,
            display => DisplayTarget::Selector(DisplaySelector::parse(display)),
        };
        return Ok(Some(Command::MoveWorkspace(target)));
    }
    let parts = trimmed.split_whitespace().collect::<Vec<_>>();
    let command = match parts.as_slice() {
        ["none"] => return Ok(None),
        ["switch", target] => match WorkspaceStep::parse(target) {
            Some(step) => Command::SwitchStep(step),
            None => Command::Switch(WorkspaceId::parse(target)?),
        },
        ["move", target] => match WorkspaceStep::parse(target) {
            Some(step) => Command::MoveStep(step),
            None => Command::Move(WorkspaceId::parse(target)?),
        },
        ["move", target, "--follow"] | ["move", "--follow", target] => {
            match WorkspaceStep::parse(target) {
                Some(step) => Command::MoveStepFollow(step),
                None => Command::MoveFollow(WorkspaceId::parse(target)?),
            }
        }
        ["move-tab", workspace] => Command::MoveTab(WorkspaceId::parse(workspace)?),
        ["move-tab", workspace, "--follow"] | ["move-tab", "--follow", workspace] => {
            Command::MoveTabFollow(WorkspaceId::parse(workspace)?)
        }
        ["back-and-forth"] => Command::BackAndForth,
        ["focus", "next"] => Command::FocusNext,
        ["focus", "prev"] => Command::FocusPrev,
        ["focus", "recent"] => Command::FocusRecent,
        ["focus", direction] => Command::Focus(direction.parse()?),
        ["move-direction", direction] => Command::MoveDirection(direction.parse()?),
        ["layout"] => Command::Layout,
        ["fullscreen"] => Command::Fullscreen,
        ["float"] => Command::Float,
        ["pin"] => Command::Pin,
        ["resize", "shrink"] => Command::Resize(ResizeDirection::Shrink),
        ["resize", "grow"] => Command::Resize(ResizeDirection::Grow),
        ["resize", dimension, points] => {
            let (axis, points) = crate::parse_resize_to(dimension, points)?;
            Command::ResizeTo(axis, points)
        }
        ["balance"] => Command::Balance,
        ["retile"] => Command::Retile,
        _ => {
            return Err(format!(
                "unknown command {trimmed:?}; expected {COMMAND_USAGE}"
            ));
        }
    };
    Ok(Some(command))
}

impl Command {
    /// The workspace this command needs enabled, if any.
    #[must_use]
    pub const fn workspace(&self) -> Option<WorkspaceId> {
        match self {
            Self::Switch(workspace)
            | Self::Move(workspace)
            | Self::MoveFollow(workspace)
            | Self::MoveTab(workspace)
            | Self::MoveTabFollow(workspace) => Some(*workspace),
            _ => None,
        }
    }

    /// A short description for logs, matching the built-in shortcuts' wording.
    #[must_use]
    pub fn description(&self) -> String {
        match self {
            Self::Switch(workspace) => format!("switch workspace {workspace}"),
            Self::Move(workspace) => format!("move window to workspace {workspace}"),
            Self::MoveFollow(workspace) => {
                format!("move window to workspace {workspace} and follow")
            }
            Self::SwitchStep(WorkspaceStep::Next) => "switch to next workspace on display".into(),
            Self::SwitchStep(WorkspaceStep::Prev) => {
                "switch to previous workspace on display".into()
            }
            Self::MoveStep(WorkspaceStep::Next) => {
                "move window to next workspace on display".into()
            }
            Self::MoveStep(WorkspaceStep::Prev) => {
                "move window to previous workspace on display".into()
            }
            Self::MoveStepFollow(WorkspaceStep::Next) => {
                "move window to next workspace on display and follow".into()
            }
            Self::MoveStepFollow(WorkspaceStep::Prev) => {
                "move window to previous workspace on display and follow".into()
            }
            Self::MoveTab(workspace) => format!("move tab to workspace {workspace}"),
            Self::MoveTabFollow(workspace) => {
                format!("move tab to workspace {workspace} and follow")
            }
            Self::BackAndForth => "workspace back-and-forth".into(),
            Self::MoveWorkspace(DisplayTarget::Next) => "move workspace to next display".into(),
            Self::MoveWorkspace(DisplayTarget::Prev) => "move workspace to previous display".into(),
            Self::MoveWorkspace(DisplayTarget::Selector(selector)) => {
                format!("move workspace to display {}", selector.as_str())
            }
            Self::Focus(direction) => format!("focus {direction}"),
            Self::FocusNext => "cycle workspace windows".into(),
            Self::FocusPrev => "cycle workspace windows backward".into(),
            Self::FocusRecent => "focus the last used window".into(),
            Self::MoveDirection(direction) => format!("move window {direction}"),
            Self::Layout => "toggle layout".into(),
            Self::Fullscreen => "toggle fullscreen layout".into(),
            Self::Float => "toggle floating window".into(),
            Self::Pin => "toggle pinned window".into(),
            Self::Resize(ResizeDirection::Shrink) => "shrink layout".into(),
            Self::Resize(ResizeDirection::Grow) => "grow layout".into(),
            Self::ResizeTo(Axis::Horizontal, points) => {
                format!("resize focused window to {points} wide")
            }
            Self::ResizeTo(Axis::Vertical, points) => {
                format!("resize focused window to {points} tall")
            }
            Self::Balance => "balance layout".into(),
            Self::Retile => "retile".into(),
        }
    }
}

/// ANSI virtual key codes for the physical number row, 1 through 0. Shortcut planning uses
/// the same row, so a warning lines up with the key Carbon would register.
const NUMBER_ROW: [u16; 10] = [0x12, 0x13, 0x14, 0x15, 0x17, 0x16, 0x1a, 0x1c, 0x19, 0x1d];

/// One character a keyboard layout produces on a physical key.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LayoutGlyph {
    pub key_code: u16,
    /// Produced while Option is held.
    pub option: bool,
    pub shift: bool,
    pub character: char,
    pub dead: bool,
}

/// An enabled macOS Mission Control shortcut Spaceman must not take over.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SystemChord {
    pub key_code: u16,
    pub modifiers: Modifiers,
    /// What macOS calls it, such as `Switch to Desktop 2`.
    pub name: String,
}

/// One row of `com.apple.symbolichotkeys`, before it is filtered to Mission Control.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SymbolicHotkey {
    pub id: u16,
    pub enabled: bool,
    pub key_code: u16,
    /// `NSEvent` modifier flags: Shift `1 << 17`, Control `1 << 18`, Option `1 << 19`,
    /// Command `1 << 20`.
    pub modifier_flags: u32,
}

/// Enabled Mission Control shortcuts from `hotkeys`. Anything else in the symbolic-hotkey
/// table is left out, and a disabled row does not reserve its chord.
#[must_use]
pub fn mission_control_chords(hotkeys: &[SymbolicHotkey]) -> Vec<SystemChord> {
    hotkeys
        .iter()
        .filter(|hotkey| hotkey.enabled && hotkey.key_code != 0 && hotkey.key_code != u16::MAX)
        .filter_map(|hotkey| {
            Some(SystemChord {
                key_code: hotkey.key_code,
                modifiers: modifiers_from_symbolic_flags(hotkey.modifier_flags),
                name: mission_control_name(hotkey.id)?,
            })
        })
        .collect()
}

fn modifiers_from_symbolic_flags(flags: u32) -> Modifiers {
    Modifiers {
        shift: flags & (1 << 17) != 0,
        control: flags & (1 << 18) != 0,
        option: flags & (1 << 19) != 0,
        command: flags & (1 << 20) != 0,
    }
}

fn mission_control_name(id: u16) -> Option<String> {
    Some(match id {
        32 => "Mission Control".to_owned(),
        33 => "Application windows".to_owned(),
        36 | 37 => "Show Desktop".to_owned(),
        79 => "Move left a space".to_owned(),
        81 => "Move right a space".to_owned(),
        118..=133 => format!("Switch to Desktop {}", id - 117),
        _ => return None,
    })
}

/// Why `chord` is a poor Switch to space shortcut: it types a character on this layout, or
/// an enabled Mission Control shortcut already owns it. `None` when Spaceman can take it.
#[must_use]
pub fn switch_shortcut_warning(
    chord: Chord,
    glyphs: &[LayoutGlyph],
    system: &[SystemChord],
) -> Option<String> {
    let mut parts = Vec::new();
    if let Some(text) = layout_warning(chord, glyphs) {
        parts.push(text);
    }
    if let Some(text) = system_warning(chord, glyphs, system) {
        parts.push(text);
    }
    match parts.as_slice() {
        [] => None,
        [one] => Some(one.clone()),
        _ => Some(parts.join(". ")),
    }
}

fn layout_warning(chord: Chord, glyphs: &[LayoutGlyph]) -> Option<String> {
    // Control and Command chords do not insert a character. Option (and Option+Shift) does.
    if chord.modifiers.command || chord.modifiers.control || !chord.modifiers.option {
        return None;
    }
    let key_code = resolved_key_code(chord, glyphs)?;
    let shift = chord.modifiers.shift;
    let produced = glyphs
        .iter()
        .find(|glyph| glyph.key_code == key_code && glyph.option && glyph.shift == shift)?;
    if produced.dead {
        return Some("Starts a character on this keyboard".to_owned());
    }
    let plain = glyphs.iter().find(|glyph| {
        glyph.key_code == key_code && !glyph.option && !glyph.dead && glyph.shift == shift
    });
    if plain.is_some_and(|plain| plain.character == produced.character)
        || produced.character.is_control()
    {
        return None;
    }
    Some(format!("Types \"{}\" on this keyboard", produced.character))
}

fn system_warning(chord: Chord, glyphs: &[LayoutGlyph], system: &[SystemChord]) -> Option<String> {
    let key_code = resolved_key_code(chord, glyphs)?;
    let owner = system
        .iter()
        .find(|entry| entry.key_code == key_code && entry.modifiers == chord.modifiers)?;
    Some(format!(
        "{} uses this shortcut, so Spaceman leaves it alone",
        owner.name
    ))
}

fn resolved_key_code(chord: Chord, glyphs: &[LayoutGlyph]) -> Option<u16> {
    match chord.key {
        Key::Number(number @ 1..=10) => Some(NUMBER_ROW[usize::from(number - 1)]),
        Key::Number(_) => None,
        Key::Code(code) => Some(code),
        Key::Character(character) => glyphs.iter().find_map(|glyph| {
            (!glyph.option
                && !glyph.shift
                && !glyph.dead
                && glyph.character.eq_ignore_ascii_case(&character))
            .then_some(glyph.key_code)
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chord(option: bool, shift: bool, control: bool, command: bool, key: Key) -> Chord {
        Chord {
            modifiers: Modifiers {
                command,
                control,
                option,
                shift,
            },
            key,
        }
    }

    #[test]
    fn chords_parse_modifiers_in_any_order_and_spelling() {
        assert_eq!(
            parse_chord("alt+left").unwrap(),
            chord(true, false, false, false, Key::Code(0x7b))
        );
        assert_eq!(
            parse_chord("Shift + Option + Ctrl + Down").unwrap(),
            chord(true, true, true, false, Key::Code(0x7d))
        );
        assert_eq!(
            parse_chord("cmd+ctrl+J").unwrap(),
            chord(false, false, true, true, Key::Character('j'))
        );
        assert_eq!(
            parse_chord("alt+shift+0").unwrap(),
            chord(true, true, false, false, Key::Number(10))
        );
        assert_eq!(
            parse_chord("alt+-").unwrap(),
            chord(true, false, false, false, Key::Character('-'))
        );
        assert_eq!(
            parse_chord("alt++").unwrap(),
            chord(true, false, false, false, Key::Character('+'))
        );
        assert_eq!(
            parse_chord("ctrl+f12").unwrap(),
            chord(false, false, true, false, Key::Code(0x6f))
        );
        assert_eq!(
            parse_chord("alt+return").unwrap(),
            parse_chord("alt+enter").unwrap()
        );
    }

    #[test]
    fn chords_reject_unknown_names_and_shift_only_chords() {
        for (source, message) in [
            ("super+q", "unknown modifier"),
            ("alt+banana", "unknown key"),
            ("shift+left", "needs at least one"),
            ("left", "needs at least one"),
            ("alt+alt+left", "appears twice"),
            ("alt+", "missing a key"),
            ("alt+f13", "unknown key"),
        ] {
            let error = parse_chord(source).unwrap_err();
            assert!(error.contains(message), "{source}: {error}");
        }
    }

    #[test]
    fn commands_use_the_ctl_vocabulary() {
        let three = WorkspaceId::new(3).unwrap();
        let s = WorkspaceId::named('S').unwrap();
        for (source, expected) in [
            ("switch 3", Some(Command::Switch(three))),
            ("move S", Some(Command::Move(s))),
            ("move S --follow", Some(Command::MoveFollow(s))),
            ("move --follow 3", Some(Command::MoveFollow(three))),
            ("move-tab 3", Some(Command::MoveTab(three))),
            ("move-tab S --follow", Some(Command::MoveTabFollow(s))),
            ("move-tab --follow 3", Some(Command::MoveTabFollow(three))),
            ("focus left", Some(Command::Focus(Direction::Left))),
            ("focus next", Some(Command::FocusNext)),
            ("focus prev", Some(Command::FocusPrev)),
            ("focus recent", Some(Command::FocusRecent)),
            (
                "switch next",
                Some(Command::SwitchStep(WorkspaceStep::Next)),
            ),
            (
                "switch prev",
                Some(Command::SwitchStep(WorkspaceStep::Prev)),
            ),
            ("move next", Some(Command::MoveStep(WorkspaceStep::Next))),
            (
                "move prev --follow",
                Some(Command::MoveStepFollow(WorkspaceStep::Prev)),
            ),
            (
                "move --follow next",
                Some(Command::MoveStepFollow(WorkspaceStep::Next)),
            ),
            (
                "move-direction up",
                Some(Command::MoveDirection(Direction::Up)),
            ),
            ("layout", Some(Command::Layout)),
            ("float", Some(Command::Float)),
            ("pin", Some(Command::Pin)),
            ("balance", Some(Command::Balance)),
            (
                "resize width 1200",
                Some(Command::ResizeTo(Axis::Horizontal, 1200)),
            ),
            (
                "resize  height   480",
                Some(Command::ResizeTo(Axis::Vertical, 480)),
            ),
            (
                "move-workspace",
                Some(Command::MoveWorkspace(DisplayTarget::Next)),
            ),
            (
                "move-workspace prev",
                Some(Command::MoveWorkspace(DisplayTarget::Prev)),
            ),
            ("resize grow", Some(Command::Resize(ResizeDirection::Grow))),
            ("none", None),
        ] {
            assert_eq!(parse_command(source).unwrap(), expected, "{source}");
        }
        assert!(parse_command("explode").is_err());
        assert!(parse_command("switch 11").is_err());
        assert!(parse_command("switch previous").is_err());
        assert!(parse_command("move-tab next").is_err());
        assert!(parse_command("focus sideways").is_err());
        for invalid in [
            "resize width",
            "resize width -5",
            "resize width 99999",
            "balance now",
        ] {
            assert!(parse_command(invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn table_rejects_two_spellings_of_one_chord() {
        let raw: RawShortcuts = toml::from_str(
            r#"
            [bindings]
            "alt+v" = "float"
            "option+V" = "layout"
            "#,
        )
        .unwrap();
        let error = raw.parse().unwrap_err();
        assert!(error.contains("same chord"), "{error}");
    }

    #[test]
    fn table_defaults_to_keeping_built_in_shortcuts() {
        let raw: RawShortcuts = toml::from_str(
            r#"
            [bindings]
            "alt+j" = "layout"
            "alt+h" = "none"
            "#,
        )
        .unwrap();
        let shortcuts = raw.parse().unwrap();
        assert!(shortcuts.defaults);
        assert_eq!(shortcuts.bindings.len(), 2);
        assert!(
            shortcuts
                .bindings
                .iter()
                .any(|binding| binding.source == "alt+h" && binding.command.is_none())
        );
    }

    #[test]
    fn chord_source_reads_back_as_the_same_chord() {
        for source in [
            "alt+h",
            "ctrl+alt+shift+cmd+left",
            "alt+0",
            "alt+7",
            "ctrl+f12",
            "alt+shift+space",
            "alt+-",
            "alt++",
            "cmd+alt+return",
            "alt+`",
        ] {
            let chord = parse_chord(source).unwrap();
            assert_eq!(parse_chord(&chord.source()).unwrap(), chord, "{source}");
        }
        assert_eq!(
            parse_chord("Shift+Option+H").unwrap().source(),
            "alt+shift+h"
        );
        assert_eq!(parse_chord("option+enter").unwrap().source(), "alt+return");
    }

    #[test]
    fn chord_keycaps_follow_macos_order_and_glyphs() {
        let caps = |source: &str| parse_chord(source).unwrap().keycaps();
        assert_eq!(caps("cmd+shift+alt+ctrl+h"), ["⌃", "⌥", "⇧", "⌘", "H"]);
        assert_eq!(caps("alt+shift+space"), ["⌥", "⇧", "Space"]);
        assert_eq!(caps("alt+left"), ["⌥", "←"]);
        assert_eq!(caps("alt+0"), ["⌥", "0"]);
        assert_eq!(caps("ctrl+f5"), ["⌃", "F5"]);
        assert_eq!(caps("alt+/"), ["⌥", "/"]);
    }

    #[test]
    fn modifier_names_the_built_in_shortcuts_base_and_refuses_shift() {
        let parse = |source: &str| {
            let raw: RawShortcuts = toml::from_str(source).unwrap();
            raw.parse()
        };
        assert_eq!(parse("").unwrap().modifier, Modifiers::OPTION);
        let hyper = parse(r#"modifier = "ctrl+alt+cmd""#).unwrap().modifier;
        assert!(hyper.control && hyper.option && hyper.command && !hyper.shift);
        for (source, message) in [
            (r#"modifier = "ctrl+shift""#, "can't include shift"),
            (r#"modifier = "shift""#, "needs at least one"),
            (r#"modifier = "hyper""#, "unknown modifier"),
        ] {
            let error = parse(source).unwrap_err();
            assert!(error.contains(message), "{source}: {error}");
        }
    }

    #[test]
    fn shortcuts_differ_only_when_they_register_something_else() {
        let parse = |source: &str| {
            let raw: RawShortcuts = toml::from_str(source).unwrap();
            raw.parse().unwrap()
        };
        let base = parse("[bindings]\n\"alt+h\" = \"none\"\n\"alt+v\" = \"float\"");
        let respelled = parse("[bindings]\n\"option+V\" = \"float\"\n\"alt+H\" = \"none\"");
        assert!(!base.differs_from(&respelled));
        assert!(!base.differs_from(&base.clone()));
        let rebound = parse("[bindings]\n\"alt+h\" = \"none\"\n\"alt+v\" = \"layout\"");
        assert!(base.differs_from(&rebound));
        let moved = parse("[bindings]\n\"alt+h\" = \"none\"\n\"ctrl+alt+v\" = \"float\"");
        assert!(base.differs_from(&moved));
        let modifier = parse(
            "modifier = \"ctrl+alt\"\n[bindings]\n\"alt+h\" = \"none\"\n\"alt+v\" = \"float\"",
        );
        assert!(base.differs_from(&modifier));
        assert!(Shortcuts::default().differs_from(&base));
        let scratchpad = Shortcuts {
            scratchpad: true,
            ..base.clone()
        };
        assert!(base.differs_from(&scratchpad));
        let keep_visible_off = Shortcuts {
            option_click_keep_visible: false,
            ..base.clone()
        };
        assert!(!base.differs_from(&keep_visible_off));
    }

    #[test]
    fn option_click_keep_visible_defaults_true_and_parses_explicit_bool() {
        let parse = |source: &str| {
            let raw: RawShortcuts = toml::from_str(source).unwrap();
            raw.parse().unwrap()
        };
        assert!(Shortcuts::default().option_click_keep_visible);
        assert!(parse("").option_click_keep_visible);
        assert!(parse("option_click_keep_visible = true").option_click_keep_visible);
        assert!(!parse("option_click_keep_visible = false").option_click_keep_visible);
        assert!(toml::from_str::<RawShortcuts>(r#"option_click_keep_visible = "no""#).is_err());
    }

    #[test]
    fn is_built_in_chord_matches_base_shortcuts_and_excludes_fixed_scratchpad_chords() {
        let base = Modifiers::OPTION;
        let named = [
            WorkspaceId::named('A').unwrap(),
            WorkspaceId::named('F').unwrap(),
        ];
        for source in [
            "ctrl+1",
            "ctrl+0",
            "alt+shift+0",
            "alt+h",
            "alt+shift+l",
            "alt+shift+f",
            "alt+shift+space",
            "alt+tab",
            "alt+shift+tab",
            "alt+/",
            "alt+`",
            "alt+shift+`",
            "alt+-",
            "alt+=",
            "alt+a",
            "alt+shift+a",
            "alt+f",
        ] {
            assert!(
                is_built_in_chord(parse_chord(source).unwrap(), base, &named),
                "{source} should follow the base modifier"
            );
        }
        for source in [
            "alt+1",
            "alt+0",
            "alt+\\",
            "alt+shift+\\",
            "alt+space",
            "alt+shift+/",
            "alt+b",
            "ctrl+alt+h",
        ] {
            assert!(
                !is_built_in_chord(parse_chord(source).unwrap(), base, &named),
                "{source} should not follow the base modifier"
            );
        }
        // Without workspace F enabled, plain Option+F is not a built-in (only Option+Shift+F is).
        assert!(!is_built_in_chord(parse_chord("alt+f").unwrap(), base, &[]));
        assert!(is_built_in_chord(
            parse_chord("alt+shift+f").unwrap(),
            base,
            &[]
        ));
        let ctrl_alt = Modifiers {
            control: true,
            option: true,
            ..Modifiers::default()
        };
        assert!(is_built_in_chord(
            parse_chord("ctrl+alt+1").unwrap(),
            ctrl_alt,
            &[]
        ));
        assert!(!is_built_in_chord(
            parse_chord("ctrl+1").unwrap(),
            ctrl_alt,
            &[]
        ));
        assert_eq!(
            retarget_built_in(parse_chord("ctrl+2").unwrap(), base, ctrl_alt),
            parse_chord("ctrl+alt+2").unwrap()
        );
        assert_eq!(
            retarget_built_in(parse_chord("ctrl+alt+2").unwrap(), ctrl_alt, base),
            parse_chord("ctrl+2").unwrap()
        );
    }

    #[test]
    fn option_number_warns_when_the_layout_types_a_character() {
        let at = LayoutGlyph {
            key_code: 0x13,
            option: true,
            shift: false,
            character: '@',
            dead: false,
        };
        let plain = LayoutGlyph {
            key_code: 0x13,
            option: false,
            shift: false,
            character: '2',
            dead: false,
        };
        let glyphs = [plain, at];
        assert_eq!(
            switch_shortcut_warning(parse_chord("alt+2").unwrap(), &glyphs, &[]).as_deref(),
            Some("Types \"@\" on this keyboard")
        );
        // Control+2 is the default and does not insert @.
        assert_eq!(
            switch_shortcut_warning(parse_chord("ctrl+2").unwrap(), &glyphs, &[]),
            None
        );
        let plain_e = LayoutGlyph {
            key_code: 0x0e,
            option: false,
            shift: false,
            character: 'e',
            dead: false,
        };
        let dead = LayoutGlyph {
            key_code: 0x0e,
            option: true,
            shift: false,
            character: 'e',
            dead: true,
        };
        assert_eq!(
            switch_shortcut_warning(parse_chord("alt+e").unwrap(), &[plain_e, dead], &[])
                .as_deref(),
            Some("Starts a character on this keyboard")
        );
    }

    #[test]
    fn enabled_mission_control_shortcut_is_reserved_and_a_disabled_one_is_not() {
        let hotkeys = [
            SymbolicHotkey {
                id: 118,
                enabled: true,
                key_code: 0x12,
                modifier_flags: 1 << 18,
            },
            SymbolicHotkey {
                id: 119,
                enabled: false,
                key_code: 0x13,
                modifier_flags: 1 << 18,
            },
            SymbolicHotkey {
                id: 64,
                enabled: true,
                key_code: 0x31,
                modifier_flags: 1 << 20,
            },
        ];
        let reserved = mission_control_chords(&hotkeys);
        assert_eq!(reserved.len(), 1);
        assert_eq!(reserved[0].name, "Switch to Desktop 1");
        assert_eq!(reserved[0].modifiers, Modifiers::CONTROL);
        assert_eq!(
            switch_shortcut_warning(parse_chord("ctrl+1").unwrap(), &[], &reserved).as_deref(),
            Some("Switch to Desktop 1 uses this shortcut, so Spaceman leaves it alone")
        );
        assert_eq!(
            switch_shortcut_warning(parse_chord("ctrl+2").unwrap(), &[], &reserved),
            None
        );
    }
}
