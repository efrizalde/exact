//! The keys of a display's keyboard (LLP 1231 D4, D10). A device with no keyboard to type
//! on, such as a handheld or a remote control, sends its D-pad and its other keys as
//! ordinary keyboard keys, and the app says which code is which key; any other display has
//! a keyboard to type on. Either way the host names each key as the web names it, so that a
//! page's `keydown` handlers and `aria-keyshortcuts` read the same words here as on any
//! host.

use crate::remote::Direction;

/// Which keys the display's keyboard is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keys {
    /// A keyboard to type on.
    Keyboard,
    /// A D-pad and a few keys, and no keyboard to type on: each key code the device sends,
    /// with the key it is.
    Keypad(&'static [(u32, Key)]),
}

/// The modifier keys held with a key.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Held {
    pub shift: bool,
    pub control: bool,
    pub alt: bool,
    pub meta: bool,
}

/// The modifier keys' Linux key codes, left then right: Shift, Control, Alt and Meta.
const MODIFIERS: [u32; 8] = [42, 54, 29, 97, 56, 100, 125, 126];

impl Held {
    /// The bit `code` has in a set of held modifier keys, if it is one. Each side has its
    /// own bit, so that lifting one Shift with the other still down leaves Shift held.
    pub fn bit(code: u32) -> Option<u8> {
        let at = MODIFIERS.iter().position(|&modifier| modifier == code)?;
        Some(1 << at)
    }

    /// The modifiers a set of held modifier keys is.
    pub fn of(bits: u8) -> Self {
        Self {
            shift: bits & 0b0000_0011 != 0,
            control: bits & 0b0000_1100 != 0,
            alt: bits & 0b0011_0000 != 0,
            meta: bits & 0b1100_0000 != 0,
        }
    }

    /// No modifier but Shift, which types a key's other character.
    pub fn types(self) -> bool {
        !(self.control || self.alt || self.meta)
    }
}

/// A key of a keypad.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// The D-pad's four directions.
    Arrow(Direction),
    /// The D-pad's centre.
    Ok,
    /// One step back.
    Back,
    /// Any other key, by its name as UI Events names it (`KeyboardEvent.key`), such as
    /// `Escape` or the letter a soft key sends.
    Named(&'static str),
}

impl Key {
    /// The key's name as UI Events names it: what a `keydown` handler is given and what a
    /// chord of `aria-keyshortcuts` ends in. Back is the system's and has no name.
    pub fn name(self) -> Option<&'static str> {
        Some(match self {
            Self::Arrow(Direction::Up) => "ArrowUp",
            Self::Arrow(Direction::Down) => "ArrowDown",
            Self::Arrow(Direction::Left) => "ArrowLeft",
            Self::Arrow(Direction::Right) => "ArrowRight",
            Self::Ok => "Enter",
            Self::Named(name) => name,
            Self::Back => return None,
        })
    }
}

/// The named keys a chord may end in, beside a single character and F1 to F35.
const NAMED: [&str; 14] = [
    "Enter",
    "Tab",
    "Escape",
    "Backspace",
    "Delete",
    "Insert",
    "ArrowUp",
    "ArrowDown",
    "ArrowLeft",
    "ArrowRight",
    "Home",
    "End",
    "PageUp",
    "PageDown",
];

/// Whether one chord as ARIA spells it (`K`, `Control+Plus`, `Meta++`, `F13`,
/// `Meta+Shift+K`) is the key `name` (`KeyboardEvent.key`) with exactly the modifiers
/// `held`. The key is compared without case. A keypad's keys hold no modifier.
pub fn chord_matches(chord: &str, name: &str, held: Held) -> bool {
    parse_chord(chord).is_some_and(|(key, modifiers)| {
        modifiers == held && key.to_lowercase() == name.to_lowercase()
    })
}

pub(crate) fn parse_chord(chord: &str) -> Option<(&str, Held)> {
    let mut parts: Vec<&str> = chord.split('+').collect();
    // A chord that ends in the plus key is spelt with `Plus` or with a second `+`.
    let key = if chord == "+" {
        parts.clear();
        "Plus"
    } else if parts.len() >= 3 && parts[parts.len() - 2..].iter().all(|p| p.is_empty()) {
        parts.truncate(parts.len() - 2);
        "Plus"
    } else {
        parts.pop().unwrap_or("")
    };
    let key = match key {
        "Plus" => "+",
        "Space" => " ",
        key => key,
    };
    let function = key
        .strip_prefix('F')
        .and_then(|n| n.parse::<u8>().ok())
        .is_some_and(|n| (1..=35).contains(&n) && key == format!("F{n}"));
    if key.chars().count() != 1 && !NAMED.contains(&key) && !function {
        return None;
    }
    let modifier = |part: &&str| matches!(*part, "Meta" | "Control" | "Alt" | "Shift");
    if !parts.iter().all(modifier) {
        return None;
    }
    let has = |modifier: &str| parts.contains(&modifier);
    Some((
        key,
        Held {
            meta: has("Meta"),
            control: has("Control"),
            alt: has("Alt"),
            shift: has("Shift"),
        },
    ))
}
