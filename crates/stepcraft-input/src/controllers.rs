//! What each person can hold or stand on: a connected device, or a part of
//! one that two people share. The player select gives every one of them a
//! place ([`Seating`]), whatever player its bindings are for.
//!
//! * The keyboard with the default keys is two: the arrow keys (Enter is
//!   Start, Esc is Back) and WASD (Space is Start, Q is Back).
//! * A device with full sets of arrows for several players (an encoder board
//!   or a keyboard bound for two) is one for each of them.

use std::collections::HashSet;

use stepcraft_config::bindings::{Action, BindingLayer, BindingTable, Control, DeviceKey};

use crate::registry::{BackendId, DeviceInfo, Role};

const ARROWS: [Action; 4] = [Action::Left, Action::Down, Action::Up, Action::Right];
/// The default keys, in the order of [`ARROWS`].
const ARROW_KEYS: [&str; 4] = ["Left", "Down", "Up", "Right"];
const LETTERS: [&str; 4] = ["A", "S", "W", "D"];
/// Start and Back for whoever plays on WASD, unless they are bound.
const LETTER_START: &str = "Space";
const LETTER_BACK: &str = "Q";

/// How much of a device it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Part {
    Whole,
    /// What is bound for this mapping slot (1-4).
    Slot(u8),
    /// The keyboard without the next one.
    ArrowKeys,
    /// WASD, Space and Q.
    Letters,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Pad,
    Encoder,
    Gamepad,
    ArrowKeys,
    Letters,
    Keyboard,
}

/// Something one person can play with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Controller {
    pub backend_id: BackendId,
    pub key: DeviceKey,
    pub part: Part,
    pub kind: Kind,
    pub vid: u16,
    pub pid: u16,
    /// The player (1-4) it is without anybody choosing.
    pub home: Option<u8>,
}

/// Where the presses of a controller go.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seating {
    pub device: DeviceKey,
    pub part: Part,
    /// The player and the pad side. `None`: nobody's. In the menus it helps
    /// player 1, in a song only its Start and Back do anything.
    pub to: Option<(u8, u8)>,
}

/// What a key of the shared keyboard without a binding does.
pub(crate) fn letter_action(control: &Control) -> Option<Action> {
    match control {
        Control::Key(k) if k == LETTER_START => Some(Action::Start),
        Control::Key(k) if k == LETTER_BACK => Some(Action::Back),
        _ => None,
    }
}

/// Whether a key belongs to [`Part::Letters`].
pub(crate) fn is_letter(control: &Control) -> bool {
    matches!(control, Control::Key(k) if LETTERS.contains(&k.as_str())
        || k == LETTER_START || k == LETTER_BACK)
}

/// The arrows bound for `device` in each mapping slot, in the order of
/// [`ARROWS`]; and whether they name this very one of several like it.
fn arrows(table: &BindingTable, device: &DeviceKey) -> ([[Vec<Control>; 4]; 4], bool) {
    let same = |d: &DeviceKey| match (d, device) {
        (DeviceKey::Hid { vid, pid, .. }, DeviceKey::Hid { vid: v, pid: p, .. }) => {
            (vid, pid) == (v, p)
        }
        (a, b) => a == b,
    };
    let any = |d: &DeviceKey| matches!(d, DeviceKey::Hid { instance: None, .. });
    let all = || table.bindings.iter().map(|b| &b.binding.device);
    let pinned = matches!(
        device,
        DeviceKey::Hid {
            instance: Some(_),
            ..
        }
    ) && all().any(|d| d == device);
    let general = all().any(|d| same(d) && any(d));
    let mut out: [[Vec<Control>; 4]; 4] = Default::default();
    for (slot, sets) in (1..).zip(&mut out) {
        for (action, set) in ARROWS.iter().zip(sets) {
            for b in table.for_action(slot, BindingLayer::Game, *action) {
                let mine = match pinned {
                    true => b.device == *device,
                    false => same(&b.device) && (!general || any(&b.device)),
                };
                if mine {
                    set.push(b.control.clone());
                }
            }
        }
    }
    (out, pinned)
}

fn has_key(set: &[Control], key: &str) -> bool {
    set.iter().any(|c| matches!(c, Control::Key(k) if k == key))
}

/// What people can play with among the connected devices. One without arrows
/// isn't (a joystick nothing is bound for).
pub fn controllers<'a>(
    table: &BindingTable,
    devices: impl Iterator<Item = &'a DeviceInfo>,
) -> Vec<Controller> {
    let mut out = Vec::new();
    for d in devices {
        let (sets, pinned) = arrows(table, &d.key);
        // The players it has all four arrows for, none of them shared.
        let mut full: Vec<u8> = Vec::new();
        let mut used: HashSet<&Control> = HashSet::new();
        for (slot, set) in (1u8..).zip(&sets) {
            let own = |c: &Control| !used.contains(c);
            if set.iter().all(|s| !s.is_empty() && s.iter().all(own)) {
                used.extend(set.iter().flatten());
                full.push(slot);
            }
        }
        let keyboard = d.key == DeviceKey::Keyboard;
        let bound = sets.iter().flatten().any(|s| !s.is_empty());
        let shared = keyboard
            && full.len() < 2
            && (!bound
                || full.first().is_some_and(|slot| {
                    let set = &sets[usize::from(*slot) - 1];
                    (0..4).all(|i| has_key(&set[i], ARROW_KEYS[i]) && has_key(&set[i], LETTERS[i]))
                }));
        let kind = match d.role {
            _ if keyboard => Kind::Keyboard,
            Role::Pad => Kind::Pad,
            Role::Encoder => Kind::Encoder,
            Role::Gamepad | Role::Bindings => Kind::Gamepad,
        };
        let mut add = |part, kind, home| {
            out.push(Controller {
                backend_id: d.backend_id,
                key: d.key.clone(),
                part,
                kind,
                vid: d.vid,
                pid: d.pid,
                home,
            });
        };
        if shared {
            add(Part::ArrowKeys, Kind::ArrowKeys, None);
            add(Part::Letters, Kind::Letters, None);
            continue;
        }
        if full.len() > 1 {
            for slot in full {
                add(Part::Slot(slot), kind, Some(slot));
            }
            continue;
        }
        let works = keyboard
            || d.gamepad
            || matches!(d.key, DeviceKey::XInput { .. })
            || (0..4).all(|i| sets.iter().any(|s| !s[i].is_empty()));
        if works {
            let first = full.first().copied();
            let named = first.filter(|_| pinned);
            let home = named.or(d.player).or(first).filter(|_| !keyboard);
            add(Part::Whole, kind, home.filter(|p| *p <= 4));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::{DescriptorKind, DeviceDescriptor, DeviceRegistry};
    use stepcraft_config::bindings::Binding;

    fn hid(id: BackendId, vid: u16, pid: u16, serial: &str) -> DeviceDescriptor {
        DeviceDescriptor {
            backend_id: id,
            name: "Pad".into(),
            vid,
            pid,
            serial: Some(serial.into()),
            path: None,
            kind: DescriptorKind::Hid { is_xinput: false },
        }
    }

    fn found(t: &BindingTable, r: &DeviceRegistry) -> Vec<(Kind, Part, Option<u8>)> {
        let all = controllers(t, r.devices());
        all.iter().map(|c| (c.kind, c.part, c.home)).collect()
    }

    #[test]
    fn the_default_keyboard_is_for_two() {
        let mut r = DeviceRegistry::new();
        r.connect(DeviceDescriptor::keyboard(0));
        let two = [
            (Kind::ArrowKeys, Part::ArrowKeys, None),
            (Kind::Letters, Part::Letters, None),
        ];
        assert_eq!(found(&BindingTable::defaults(), &r), two);
        assert_eq!(found(&BindingTable::default(), &r), two);
        // Without WASD it is one person's.
        let mut t = BindingTable::defaults();
        t.bindings.retain(
            |b| !matches!(&b.binding.control, Control::Key(k) if LETTERS.contains(&k.as_str())),
        );
        assert_eq!(found(&t, &r), [(Kind::Keyboard, Part::Whole, None)]);
        // Bound for two players it is theirs.
        for (a, k) in ARROWS.into_iter().zip(["J", "K", "I", "L"]) {
            let control = Control::Key(k.into());
            let device = DeviceKey::Keyboard;
            t.add(2, BindingLayer::Game, a, Binding { device, control });
        }
        assert_eq!(
            found(&t, &r),
            [
                (Kind::Keyboard, Part::Slot(1), Some(1)),
                (Kind::Keyboard, Part::Slot(2), Some(2)),
            ]
        );
    }

    #[test]
    fn twin_pads_start_as_different_players() {
        let mut r = DeviceRegistry::new();
        r.connect(hid(1, 0x03EB, 0x8041, "A"));
        r.connect(hid(2, 0x03EB, 0x8041, "B"));
        // Nothing is bound for this one.
        r.connect(hid(3, 0x1234, 0x5678, "C"));
        let t = BindingTable::defaults();
        assert_eq!(
            found(&t, &r),
            [
                (Kind::Pad, Part::Whole, Some(1)),
                (Kind::Pad, Part::Whole, Some(2)),
            ]
        );
    }

    #[test]
    fn one_board_for_two_players_is_two() {
        let mut r = DeviceRegistry::new();
        r.connect(hid(1, 0x1234, 0x5678, "A"));
        let device = DeviceKey::Hid {
            vid: 0x1234,
            pid: 0x5678,
            instance: None,
        };
        let mut t = BindingTable::default();
        for slot in [1u8, 2] {
            for (n, a) in (0u16..).zip(ARROWS) {
                let control = Control::Button(u16::from(slot) * 10 + n);
                let device = device.clone();
                t.add(slot, BindingLayer::Game, a, Binding { device, control });
            }
        }
        assert_eq!(
            found(&t, &r),
            [
                (Kind::Gamepad, Part::Slot(1), Some(1)),
                (Kind::Gamepad, Part::Slot(2), Some(2)),
            ]
        );
        // The same buttons for both players: one person's.
        for b in &mut t.bindings {
            if let Control::Button(n) = &mut b.binding.control {
                *n %= 10;
            }
        }
        assert_eq!(found(&t, &r).len(), 1);
    }
}
