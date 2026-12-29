//! Binding resolution: raw device events → player actions.
//!
//! The [`Resolver`] indexes a [`BindingTable`] for the current [`PlayMode`]
//! and [`BindingLayer`], then turns each [`RawEvent`] into zero or more
//! [`ActionEvent`]s:
//!
//! * Each binding's mapping slot goes through [`PlayMode::route`] to get the
//!   player and pad side; slots unused by the mode are ignored.
//! * The menu layer falls back to game bindings per action
//!   ([`BindingTable::for_action`]).
//! * Several bindings can drive the same `(player, side, action)` (e.g. arrow
//!   key and D-pad, or every slot in SOLO). The action is pressed when the
//!   first of them goes down and released when the last one comes up.
//! * HID bindings without an `instance` match every device with that VID/PID,
//!   except a device that some binding names by instance ("pinned"): once a
//!   pad is pinned, generic bindings no longer apply to it. This is what keeps
//!   two identical pads apart in DOUBLES.
//! * A DirectInput gamepad (HID key, [`Control::Pad`] buttons) that no binding
//!   names by its VID/PID yet plays as the gamepad of the player the registry
//!   assigned it (P1, or the first player no dance pad holds), so a new pad
//!   works out of the box; once any binding names its VID/PID, only those
//!   apply.
//! * With one player any controller and the keyboard work (Lee, Dec 28, 2026).
//!   One that can't dance with the bindings it has (not all four arrows and
//!   Start; the keyboard or a gamepad) also has the default ones it lacks, and
//!   a pad whose twin is bound by USB port plays like the twin. In DOUBLES,
//!   where the slot says left or right, that is so in the menus, and every
//!   device's Start and Back work during a song.
//! * Once players have chosen their controllers ([`Seating`]), a device
//!   belongs to whoever has it: what it does is found as for one player, the
//!   mapping slot no longer says who. One that is nobody's helps player 1 in
//!   the menus, and in a song only its Start and Back do anything.
//! * A held control remembers what it pressed, so its release always undoes
//!   exactly that, even if the layer, mode or table changed in between.

use std::collections::{HashMap, HashSet};

use stepcraft_config::bindings::{
    Action, BindingLayer, BindingTable, Control, DeviceKey, PlayMode,
};

use crate::controllers::{is_letter, letter_action, Part, Seating};
use crate::event::{ActionEvent, RawEvent};
use crate::time::Timestamp;

/// Every action, for indexing. (Mirrors `stepcraft_config::bindings::Action`.)
pub const ALL_ACTIONS: [Action; 14] = [
    Action::Left,
    Action::Down,
    Action::Up,
    Action::Right,
    Action::Start,
    Action::Back,
    Action::PrevGroup,
    Action::NextGroup,
    Action::Random,
    Action::ToggleFilter,
    Action::RangeDown,
    Action::RangeUp,
    Action::Search,
    Action::Favorite,
];

/// Where a binding sends its input: a player, a pad side and an action.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Target {
    pub player: u8,
    pub side: u8,
    pub action: Action,
}

type ControlKey = (DeviceKey, Control);

/// Devices that share bindings: all keyboards, a gamepad slot, or everything
/// with the same VID/PID.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Family {
    Keyboard,
    XInput(u8),
    Hid(u16, u16),
}

impl Family {
    fn of(device: &DeviceKey) -> Family {
        match device {
            DeviceKey::Keyboard => Family::Keyboard,
            DeviceKey::XInput { slot } => Family::XInput(*slot),
            DeviceKey::Hid { vid, pid, .. } => Family::Hid(*vid, *pid),
        }
    }
}

/// What a device needs to play a song.
const NEEDED: [Action; 5] = [
    Action::Left,
    Action::Down,
    Action::Up,
    Action::Right,
    Action::Start,
];

/// Resolves raw events to action events. See the module docs.
#[derive(Debug, Clone)]
pub struct Resolver {
    table: BindingTable,
    mode: PlayMode,
    layer: BindingLayer,
    /// (device key as bound, control) → targets.
    index: HashMap<ControlKey, Vec<Target>>,
    /// HID keys named with an explicit instance somewhere in the table.
    pinned: HashSet<DeviceKey>,
    /// VID/PIDs named by any HID binding (bound DirectInput devices).
    bound_hid: HashSet<(u16, u16)>,
    /// The XInput binding slot each unbound DirectInput gamepad plays as
    /// (from [`crate::DeviceRegistry::gamepad_slots`]; default slot 0, P1).
    gamepad_slots: HashMap<DeviceKey, u8>,
    /// What each family is bound for, in any mapping slot.
    reach: HashMap<Family, HashSet<Action>>,
    /// The default keys and gamepad buttons, for devices that can't play with
    /// what they are bound for.
    stand_ins: HashMap<Control, Action>,
    /// Who has which controller, once they have chosen.
    seating: Option<Vec<Seating>>,
    /// Held control → the targets its press activated.
    held: HashMap<ControlKey, Vec<Target>>,
    /// How many held controls keep each target down.
    counts: HashMap<Target, u32>,
}

impl Resolver {
    pub fn new(table: BindingTable, mode: PlayMode) -> Self {
        let mut r = Resolver {
            table,
            mode,
            layer: BindingLayer::Game,
            index: HashMap::new(),
            pinned: HashSet::new(),
            bound_hid: HashSet::new(),
            gamepad_slots: HashMap::new(),
            reach: HashMap::new(),
            stand_ins: default_controls(),
            seating: None,
            held: HashMap::new(),
            counts: HashMap::new(),
        };
        r.rebuild();
        r
    }

    pub fn table(&self) -> &BindingTable {
        &self.table
    }

    pub fn mode(&self) -> PlayMode {
        self.mode
    }

    pub fn layer(&self) -> BindingLayer {
        self.layer
    }

    /// Replaces the bindings. Held controls still release what they pressed.
    pub fn set_table(&mut self, table: BindingTable) {
        self.table = table;
        self.rebuild();
    }

    pub fn set_mode(&mut self, mode: PlayMode) {
        if mode != self.mode {
            self.mode = mode;
            self.rebuild();
        }
    }

    /// Switches between menu and game bindings.
    pub fn set_layer(&mut self, layer: BindingLayer) {
        if layer != self.layer {
            self.layer = layer;
            self.rebuild();
        }
    }

    /// Which player's gamepad bindings each unbound DirectInput gamepad
    /// uses (as a 0-based XInput slot). Held controls still release what
    /// they pressed.
    pub fn set_gamepad_slots(&mut self, slots: &[(DeviceKey, u8)]) {
        if slots.len() == self.gamepad_slots.len()
            && slots
                .iter()
                .all(|(k, s)| self.gamepad_slots.get(k) == Some(s))
        {
            return;
        }
        self.gamepad_slots = slots.iter().cloned().collect();
    }

    /// Who has which controller; `None` goes by the mapping slots again.
    /// Held controls still release what they pressed.
    pub fn set_seating(&mut self, seating: Option<Vec<Seating>>) {
        let turned = seating.is_some() != self.seating.is_some();
        self.seating = seating;
        if turned {
            self.rebuild();
        }
    }

    /// The targets a control would drive right now (for binding UIs and the probe).
    pub fn targets(&self, device: &DeviceKey, control: &Control) -> Vec<Target> {
        let out = self.bound_targets(device, control);
        match &self.seating {
            Some(seats) => self.seated(seats, device, control, out),
            None => out,
        }
    }

    /// Sends what a control does (`hits`, where the player is the mapping
    /// slot) to whoever has it.
    fn seated(
        &self,
        seats: &[Seating],
        device: &DeviceKey,
        control: &Control,
        mut hits: Vec<Target>,
    ) -> Vec<Target> {
        let own: Vec<&Seating> = seats.iter().filter(|s| s.device == *device).collect();
        let shared = own.iter().any(|s| s.part == Part::Letters);
        if let (true, true, Some(action)) = (shared, hits.is_empty(), letter_action(control)) {
            hits.push(Target {
                player: 1,
                side: 0,
                action,
            });
        }
        let mut out: Vec<Target> = Vec::new();
        for t in hits {
            let part = match shared {
                true if is_letter(control) => Part::Letters,
                true => Part::ArrowKeys,
                false => Part::Slot(t.player),
            };
            let seat = own.iter().find(|s| s.part == part).or(own.first());
            let calm = matches!(t.action, Action::Start | Action::Back);
            let mut to = seat.and_then(|s| s.to);
            if calm {
                // Enter is also the Start of somebody alone on WASD.
                to = to.or_else(|| own.iter().find_map(|s| s.to));
            }
            if to.is_none() && (calm || self.layer == BindingLayer::Menu) {
                to = Some((1, 0));
            }
            let Some((player, side)) = to else { continue };
            let t = Target {
                player,
                side,
                action: t.action,
            };
            if !out.contains(&t) {
                out.push(t);
            }
        }
        out
    }

    fn bound_targets(&self, device: &DeviceKey, control: &Control) -> Vec<Target> {
        let mut out: Vec<Target> = Vec::new();
        let mut add = |key: &DeviceKey| {
            if let Some(ts) = self.index.get(&(key.clone(), control.clone())) {
                for t in ts {
                    if !out.contains(t) {
                        out.push(*t);
                    }
                }
            }
        };
        add(device);
        if let DeviceKey::Hid {
            vid,
            pid,
            instance: Some(_),
        } = device
        {
            if !self.pinned.contains(device) {
                add(&DeviceKey::Hid {
                    vid: *vid,
                    pid: *pid,
                    instance: None,
                });
            }
        }
        // An unbound DirectInput gamepad plays as its assigned player's
        // gamepad (P1 unless a pad holds it).
        if let (DeviceKey::Hid { vid, pid, .. }, Control::Pad(_)) = (device, control) {
            if !self.bound_hid.contains(&(*vid, *pid)) {
                let slot = self.gamepad_slots.get(device).copied().unwrap_or(0);
                add(&DeviceKey::XInput { slot });
            }
        }
        if out.is_empty() && self.takes_anything() {
            self.stand_in(device, control, &mut out);
        }
        out
    }

    /// One player, and no left or right pad to tell apart.
    fn takes_anything(&self) -> bool {
        match self.mode {
            _ if self.seating.is_some() => true,
            PlayMode::Solo => true,
            PlayMode::Doubles => self.layer == BindingLayer::Menu,
            _ => false,
        }
    }

    /// What a control without a binding does for a single player: see the
    /// module docs.
    fn stand_in(&self, device: &DeviceKey, control: &Control, out: &mut Vec<Target>) {
        let one = |action| Target {
            player: 1,
            side: 0,
            action,
        };
        if let (DeviceKey::Hid { vid, pid, .. }, false) = (device, self.pinned.contains(device)) {
            let twins = self.pinned.iter().filter(
                |d| matches!(d, DeviceKey::Hid { vid: v, pid: p, .. } if (v, p) == (vid, pid)),
            );
            for twin in twins {
                for t in self
                    .index
                    .get(&(twin.clone(), control.clone()))
                    .into_iter()
                    .flatten()
                {
                    if !out.contains(&one(t.action)) {
                        out.push(one(t.action));
                    }
                }
            }
            if !out.is_empty() {
                return;
            }
        }
        // A gamepad nobody bound plays as its player's.
        let family = match (device, control) {
            (DeviceKey::Hid { vid, pid, .. }, Control::Pad(_))
                if !self.bound_hid.contains(&(*vid, *pid)) =>
            {
                Family::XInput(self.gamepad_slots.get(device).copied().unwrap_or(0))
            }
            _ => Family::of(device),
        };
        let has = |a: &Action| self.reach.get(&family).is_some_and(|r| r.contains(a));
        if NEEDED.iter().all(has) {
            return;
        }
        if let Some(action) = self.stand_ins.get(control).filter(|a| !has(a)) {
            out.push(one(*action));
        }
    }

    /// Resolves one (debounced) raw event, appending action events to `out`.
    pub fn resolve(&mut self, ev: &RawEvent, out: &mut Vec<ActionEvent>) {
        let key = (ev.device.clone(), ev.control.clone());
        if ev.pressed {
            if self.held.contains_key(&key) {
                return; // already down
            }
            let targets = self.targets(&ev.device, &ev.control);
            for t in &targets {
                let n = self.counts.entry(*t).or_insert(0);
                *n += 1;
                if *n == 1 {
                    out.push(action_event(*t, true, ev.timestamp));
                }
            }
            self.held.insert(key, targets);
        } else if let Some(targets) = self.held.remove(&key) {
            self.release_targets(&targets, ev.timestamp, out);
        }
    }

    /// Releases everything held by one device (e.g. it was unplugged).
    pub fn release_device(
        &mut self,
        device: &DeviceKey,
        timestamp: Timestamp,
        out: &mut Vec<ActionEvent>,
    ) {
        let keys: Vec<ControlKey> = self
            .held
            .keys()
            .filter(|(d, _)| d == device)
            .cloned()
            .collect();
        for k in keys {
            if let Some(targets) = self.held.remove(&k) {
                self.release_targets(&targets, timestamp, out);
            }
        }
    }

    /// Releases everything (e.g. window lost focus).
    pub fn release_all(&mut self, timestamp: Timestamp, out: &mut Vec<ActionEvent>) {
        let mut targets: Vec<Target> = self.counts.keys().copied().collect();
        targets.sort();
        for t in targets {
            out.push(action_event(t, false, timestamp));
        }
        self.held.clear();
        self.counts.clear();
    }

    /// Whether an action is currently down for a player and side.
    pub fn is_down(&self, player: u8, side: u8, action: Action) -> bool {
        self.counts.contains_key(&Target {
            player,
            side,
            action,
        })
    }

    fn release_targets(
        &mut self,
        targets: &[Target],
        timestamp: Timestamp,
        out: &mut Vec<ActionEvent>,
    ) {
        for t in targets {
            if let Some(n) = self.counts.get_mut(t) {
                *n -= 1;
                if *n == 0 {
                    self.counts.remove(t);
                    out.push(action_event(*t, false, timestamp));
                }
            }
        }
    }

    fn rebuild(&mut self) {
        self.index.clear();
        self.pinned = self
            .table
            .bindings
            .iter()
            .map(|b| &b.binding.device)
            .filter(|d| {
                matches!(
                    d,
                    DeviceKey::Hid {
                        instance: Some(_),
                        ..
                    }
                )
            })
            .cloned()
            .collect();
        self.bound_hid = self
            .table
            .bindings
            .iter()
            .filter_map(|b| match &b.binding.device {
                DeviceKey::Hid { vid, pid, .. } => Some((*vid, *pid)),
                _ => None,
            })
            .collect();
        let mut slots: Vec<u8> = self.table.bindings.iter().map(|b| b.player).collect();
        slots.sort_unstable();
        slots.dedup();
        self.reach.clear();
        let one_player = self.mode.players() == 1;
        for slot in slots {
            // One player's DOUBLES has no arrows for the other slots.
            let seated = self.seating.is_some();
            let spare = !seated && self.mode.route(slot).is_none();
            let route = match seated {
                true => Some((slot, 0)),
                false => self.mode.route(slot).or(one_player.then_some((1, 0))),
            };
            for action in ALL_ACTIONS {
                for b in self.table.for_action(slot, self.layer, action) {
                    let family = Family::of(&b.device);
                    self.reach.entry(family).or_default().insert(action);
                    let Some((player, side)) = route else {
                        continue;
                    };
                    let calm = matches!(action, Action::Start | Action::Back);
                    if spare && self.layer == BindingLayer::Game && !calm {
                        continue;
                    }
                    let t = Target {
                        player,
                        side,
                        action,
                    };
                    let v = self
                        .index
                        .entry((b.device.clone(), b.control.clone()))
                        .or_default();
                    if !v.contains(&t) {
                        v.push(t);
                    }
                }
            }
        }
    }
}

/// The keys of the keyboard and the buttons of a gamepad in the default table.
fn default_controls() -> HashMap<Control, Action> {
    let defaults = BindingTable::defaults().bindings.into_iter();
    defaults
        .filter(|b| b.player == 1)
        .filter(|b| !matches!(b.binding.device, DeviceKey::Hid { .. }))
        .map(|b| (b.binding.control, b.action))
        .collect()
}

fn action_event(t: Target, pressed: bool, timestamp: Timestamp) -> ActionEvent {
    ActionEvent {
        player: t.player,
        side: t.side,
        action: t.action,
        pressed,
        timestamp,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use stepcraft_config::bindings::{Binding, PadButton};

    const LTEK: DeviceKey = DeviceKey::Hid {
        vid: 0x03EB,
        pid: 0x8041,
        instance: None,
    };

    fn ltek(inst: &str) -> DeviceKey {
        DeviceKey::Hid {
            vid: 0x03EB,
            pid: 0x8041,
            instance: Some(inst.into()),
        }
    }

    fn raw(device: &DeviceKey, control: Control, pressed: bool, ms: u64) -> RawEvent {
        RawEvent {
            device: device.clone(),
            control,
            pressed,
            timestamp: Timestamp::from_millis(ms),
        }
    }

    fn act(player: u8, side: u8, action: Action, pressed: bool, ms: u64) -> ActionEvent {
        ActionEvent {
            player,
            side,
            action,
            pressed,
            timestamp: Timestamp::from_millis(ms),
        }
    }

    fn run(r: &mut Resolver, evs: &[RawEvent]) -> Vec<ActionEvent> {
        let mut out = vec![];
        for e in evs {
            r.resolve(e, &mut out);
        }
        out
    }

    #[test]
    fn solo_defaults_ltek_keyboard_and_xinput_all_drive_p1() {
        let mut r = Resolver::new(BindingTable::defaults(), PlayMode::Solo);
        let x1 = DeviceKey::XInput { slot: 1 };
        let out = run(
            &mut r,
            &[
                raw(&ltek("SER1"), Control::Button(1), true, 0),
                raw(&DeviceKey::Keyboard, Control::Key("Up".into()), true, 1),
                raw(&x1, Control::Pad(PadButton::South), true, 2),
                raw(&x1, Control::Pad(PadButton::Start), true, 3),
            ],
        );
        assert_eq!(
            out,
            vec![
                act(1, 0, Action::Left, true, 0),
                act(1, 0, Action::Up, true, 1),
                act(1, 0, Action::Down, true, 2),
                act(1, 0, Action::Start, true, 3),
            ]
        );
    }

    #[test]
    fn seated_players_have_their_own_controllers() {
        let mut r = Resolver::new(BindingTable::defaults(), PlayMode::TwoPlayer);
        let seat = |device: &DeviceKey, part, to| Seating {
            device: device.clone(),
            part,
            to,
        };
        let kb = DeviceKey::Keyboard;
        let x = DeviceKey::XInput { slot: 7 };
        let key = |k: &str| Control::Key(k.into());
        // Two pads of one kind, both bound for P1: the first is P2 now. The
        // gamepad is past the four slots, and nobody has the keyboard.
        let mut seats = vec![
            seat(&ltek("A"), Part::Whole, Some((2, 0))),
            seat(&ltek("B"), Part::Whole, None),
            seat(&x, Part::Whole, Some((1, 0))),
            seat(&kb, Part::ArrowKeys, None),
            seat(&kb, Part::Letters, None),
        ];
        r.set_seating(Some(seats.clone()));
        assert_eq!(
            hits(&r, &ltek("A"), Control::Button(1)),
            [(2, Action::Left)]
        );
        assert_eq!(
            hits(&r, &x, Control::Pad(PadButton::South)),
            [(1, Action::Down)]
        );
        // In a song a spare device only pauses.
        assert_eq!(hits(&r, &ltek("B"), Control::Button(1)), []);
        assert_eq!(hits(&r, &kb, key("Escape")), [(1, Action::Back)]);
        r.set_layer(BindingLayer::Menu);
        assert_eq!(
            hits(&r, &ltek("B"), Control::Button(1)),
            [(1, Action::Left)]
        );
        r.set_layer(BindingLayer::Game);
        // WASD alone also has Enter; with somebody on the arrows it doesn't.
        seats[4].to = Some((2, 0));
        r.set_seating(Some(seats.clone()));
        assert_eq!(hits(&r, &kb, key("A")), [(2, Action::Left)]);
        assert_eq!(hits(&r, &kb, key("Left")), []);
        assert_eq!(hits(&r, &kb, key("Return")), [(2, Action::Start)]);
        seats[3].to = Some((1, 0));
        r.set_seating(Some(seats));
        assert_eq!(hits(&r, &kb, key("Return")), [(1, Action::Start)]);
        assert_eq!(hits(&r, &kb, key("Space")), [(2, Action::Start)]);
        assert_eq!(hits(&r, &kb, key("Q")), [(2, Action::Back)]);
        // Back to the bindings.
        r.set_seating(None);
        assert_eq!(
            hits(&r, &ltek("A"), Control::Button(1)),
            [(1, Action::Left)]
        );
        assert_eq!(hits(&r, &kb, key("Space")), []);
    }

    fn hits(r: &Resolver, d: &DeviceKey, c: Control) -> Vec<(u8, Action)> {
        let all = r.targets(d, &c);
        all.iter().map(|t| (t.player, t.action)).collect()
    }

    #[test]
    fn one_player_takes_a_keyboard_and_gamepads_without_bindings() {
        let mut t = BindingTable::defaults();
        // Only the L-TEK is left, and a gamepad that is bound for Start alone.
        t.bindings
            .retain(|b| matches!(b.binding.device, DeviceKey::Hid { .. }));
        let odd = DeviceKey::Hid {
            vid: 0x054C,
            pid: 0x0CE6,
            instance: None,
        };
        t.add(
            2,
            BindingLayer::Game,
            Action::Start,
            Binding {
                device: odd.clone(),
                control: Control::Pad(PadButton::North),
            },
        );
        let r = Resolver::new(t.clone(), PlayMode::Solo);
        let kb = DeviceKey::Keyboard;
        assert_eq!(
            hits(&r, &kb, Control::Key("Left".into())),
            [(1, Action::Left)]
        );
        assert_eq!(
            hits(&r, &kb, Control::Key("Return".into())),
            [(1, Action::Start)]
        );
        // Also one past the four slots.
        for slot in [0, 3, 6] {
            let x = DeviceKey::XInput { slot };
            assert_eq!(
                hits(&r, &x, Control::Pad(PadButton::South)),
                [(1, Action::Down)]
            );
        }
        let pad = |b| hits(&r, &odd, Control::Pad(b));
        assert_eq!(pad(PadButton::North), [(1, Action::Start)]);
        assert_eq!(pad(PadButton::DpadUp), [(1, Action::Up)]);
        // It has a Start of its own.
        assert_eq!(pad(PadButton::Start), []);
        // With more players the bindings say who is who.
        let r = Resolver::new(t, PlayMode::TwoPlayer);
        assert_eq!(hits(&r, &kb, Control::Key("Left".into())), []);
    }

    #[test]
    fn a_control_taken_away_stays_away_while_the_device_can_play() {
        let mut t = BindingTable::defaults();
        t.bindings.retain(|b| {
            b.binding.control != Control::Key("Escape".into())
                && b.binding.control != Control::Pad(PadButton::West)
        });
        let r = Resolver::new(t, PlayMode::Solo);
        assert_eq!(
            hits(&r, &DeviceKey::Keyboard, Control::Key("Escape".into())),
            []
        );
        let x = DeviceKey::XInput { slot: 1 };
        assert_eq!(hits(&r, &x, Control::Pad(PadButton::West)), []);
        assert_eq!(
            hits(&r, &x, Control::Pad(PadButton::DpadLeft)),
            [(1, Action::Left)]
        );
    }

    #[test]
    fn one_player_can_use_a_pad_that_moved_to_another_usb_port() {
        let mut t = BindingTable::defaults();
        for b in &mut t.bindings {
            if b.binding.device == LTEK {
                b.binding.device = ltek("PORT1");
            }
        }
        for (mode, want) in [
            (PlayMode::Solo, vec![(1, Action::Left)]),
            (PlayMode::TwoPlayer, vec![]),
        ] {
            let r = Resolver::new(t.clone(), mode);
            assert_eq!(hits(&r, &ltek("PORT2"), Control::Button(1)), want);
            assert_eq!(
                hits(&r, &ltek("PORT1"), Control::Button(1)),
                [(1, Action::Left)]
            );
        }
    }

    #[test]
    fn doubles_takes_every_device_in_the_menus_and_its_start_and_back_in_songs() {
        let mut r = Resolver::new(BindingTable::defaults(), PlayMode::Doubles);
        let x = DeviceKey::XInput { slot: 3 };
        assert_eq!(hits(&r, &x, Control::Pad(PadButton::South)), []);
        assert_eq!(
            hits(&r, &x, Control::Pad(PadButton::Start)),
            [(1, Action::Start)]
        );
        r.set_layer(BindingLayer::Menu);
        assert_eq!(
            hits(&r, &x, Control::Pad(PadButton::South)),
            [(1, Action::Down)]
        );
        // The right pad's arrows stay the right pad's.
        r.set_layer(BindingLayer::Game);
        let right = r.targets(
            &DeviceKey::XInput { slot: 1 },
            &Control::Pad(PadButton::South),
        );
        assert_eq!(right.len(), 1);
        assert_eq!(right[0].side, 1);
    }

    #[test]
    fn press_on_first_down_release_on_last_up() {
        let mut r = Resolver::new(BindingTable::defaults(), PlayMode::Solo);
        let kb = DeviceKey::Keyboard;
        let out = run(
            &mut r,
            &[
                raw(&kb, Control::Key("Left".into()), true, 0),
                raw(&kb, Control::Key("A".into()), true, 1),
                raw(&LTEK, Control::Button(1), true, 2),
                raw(&kb, Control::Key("Left".into()), false, 3),
                raw(&kb, Control::Key("Left".into()), true, 4),
                raw(&kb, Control::Key("A".into()), false, 5),
                raw(&LTEK, Control::Button(1), true, 6), // repeated press: ignored
                raw(&LTEK, Control::Button(1), false, 7),
                raw(&kb, Control::Key("Left".into()), false, 8),
                raw(&kb, Control::Key("Left".into()), false, 9), // stray release: ignored
            ],
        );
        assert_eq!(
            out,
            vec![
                act(1, 0, Action::Left, true, 0),
                act(1, 0, Action::Left, false, 8)
            ]
        );
        assert!(!r.is_down(1, 0, Action::Left));
    }

    #[test]
    fn two_player_routes_xinput_slots() {
        let mut r = Resolver::new(BindingTable::defaults(), PlayMode::TwoPlayer);
        let out = run(
            &mut r,
            &[
                raw(
                    &DeviceKey::XInput { slot: 0 },
                    Control::Pad(PadButton::DpadLeft),
                    true,
                    0,
                ),
                raw(
                    &DeviceKey::XInput { slot: 1 },
                    Control::Pad(PadButton::DpadLeft),
                    true,
                    1,
                ),
                // Slot 2 drives mapping P3, unused in 2P.
                raw(
                    &DeviceKey::XInput { slot: 2 },
                    Control::Pad(PadButton::DpadLeft),
                    true,
                    2,
                ),
            ],
        );
        assert_eq!(
            out,
            vec![
                act(1, 0, Action::Left, true, 0),
                act(2, 0, Action::Left, true, 1)
            ]
        );
    }

    fn doubles_table() -> BindingTable {
        // Two identical L-TEKs: P1 mapping = pad A (left), P2 mapping = pad B (right).
        let mut t = BindingTable::default();
        for (slot, inst) in [(1, "A"), (2, "B")] {
            for (a, n) in [
                (Action::Left, 1),
                (Action::Right, 2),
                (Action::Up, 3),
                (Action::Down, 4),
            ] {
                t.add(
                    slot,
                    BindingLayer::Game,
                    a,
                    Binding {
                        device: ltek(inst),
                        control: Control::Button(n),
                    },
                );
            }
        }
        // A generic (instance-less) binding as left by the defaults.
        t.add(
            1,
            BindingLayer::Game,
            Action::Start,
            Binding {
                device: LTEK,
                control: Control::Button(12),
            },
        );
        t
    }

    #[test]
    fn doubles_two_identical_pads() {
        let mut r = Resolver::new(doubles_table(), PlayMode::Doubles);
        let out = run(
            &mut r,
            &[
                raw(&ltek("A"), Control::Button(1), true, 0),
                raw(&ltek("B"), Control::Button(1), true, 1),
                raw(&ltek("B"), Control::Button(2), true, 2),
                // Pinned pads ignore the generic Start binding...
                raw(&ltek("B"), Control::Button(12), true, 3),
                // ...but an unpinned third pad gets it.
                raw(&ltek("C"), Control::Button(12), true, 4),
            ],
        );
        assert_eq!(
            out,
            vec![
                act(1, 0, Action::Left, true, 0),
                act(1, 1, Action::Left, true, 1),
                act(1, 1, Action::Right, true, 2),
                act(1, 0, Action::Start, true, 4),
            ]
        );
        assert_eq!(out[1].column(), Some(4));
        assert_eq!(out[2].column(), Some(7));
    }

    #[test]
    fn two_player_double_routes_four_slots() {
        let mut t = BindingTable::default();
        for slot in 1..=4u8 {
            t.add(
                slot,
                BindingLayer::Game,
                Action::Down,
                Binding {
                    device: DeviceKey::XInput { slot: slot - 1 },
                    control: Control::Pad(PadButton::South),
                },
            );
        }
        let mut r = Resolver::new(t, PlayMode::TwoPlayerDouble);
        let evs: Vec<_> = (0..4u8)
            .map(|s| {
                raw(
                    &DeviceKey::XInput { slot: s },
                    Control::Pad(PadButton::South),
                    true,
                    s.into(),
                )
            })
            .collect();
        let out = run(&mut r, &evs);
        assert_eq!(
            out,
            vec![
                act(1, 0, Action::Down, true, 0),
                act(1, 1, Action::Down, true, 1),
                act(2, 0, Action::Down, true, 2),
                act(2, 1, Action::Down, true, 3),
            ]
        );
    }

    #[test]
    fn menu_layer_overrides_and_falls_back() {
        let mut t = BindingTable::defaults();
        // In menus, Space is Start; Back has no menu binding and falls back.
        t.add(
            1,
            BindingLayer::Menu,
            Action::Start,
            Binding {
                device: DeviceKey::Keyboard,
                control: Control::Key("Space".into()),
            },
        );
        let mut r = Resolver::new(t, PlayMode::Solo);
        r.set_layer(BindingLayer::Menu);
        assert_eq!(r.layer(), BindingLayer::Menu);
        let kb = DeviceKey::Keyboard;
        let out = run(
            &mut r,
            &[
                raw(&kb, Control::Key("Return".into()), true, 0),
                raw(&kb, Control::Key("Space".into()), true, 1),
                raw(&kb, Control::Key("Escape".into()), true, 2),
            ],
        );
        assert_eq!(
            out,
            vec![
                act(1, 0, Action::Start, true, 1),
                act(1, 0, Action::Back, true, 2)
            ]
        );
    }

    #[test]
    fn release_survives_layer_and_mode_changes() {
        let mut r = Resolver::new(BindingTable::defaults(), PlayMode::TwoPlayer);
        let pad = DeviceKey::XInput { slot: 1 };
        let mut out = run(
            &mut r,
            &[raw(&pad, Control::Pad(PadButton::Start), true, 0)],
        );
        r.set_mode(PlayMode::Solo);
        r.set_layer(BindingLayer::Menu);
        r.resolve(
            &raw(&pad, Control::Pad(PadButton::Start), false, 5),
            &mut out,
        );
        assert_eq!(
            out,
            vec![
                act(2, 0, Action::Start, true, 0),
                act(2, 0, Action::Start, false, 5)
            ]
        );
    }

    #[test]
    fn release_device_and_all() {
        let mut r = Resolver::new(BindingTable::defaults(), PlayMode::Solo);
        let mut out = run(
            &mut r,
            &[
                raw(&LTEK, Control::Button(1), true, 0),
                raw(&LTEK, Control::Button(4), true, 0),
                raw(&DeviceKey::Keyboard, Control::Key("Left".into()), true, 0),
                raw(&DeviceKey::Keyboard, Control::Key("Up".into()), true, 0),
            ],
        );
        out.clear();
        r.release_device(&LTEK, Timestamp::from_millis(9), &mut out);
        assert_eq!(
            out,
            vec![act(1, 0, Action::Down, false, 9)],
            "Left still held by the keyboard"
        );
        out.clear();
        r.release_all(Timestamp::from_millis(10), &mut out);
        assert_eq!(
            out,
            vec![
                act(1, 0, Action::Left, false, 10),
                act(1, 0, Action::Up, false, 10)
            ]
        );
        assert!(!r.is_down(1, 0, Action::Left));
    }

    /// A DirectInput gamepad is matched by VID/PID: once bound, it drives
    /// its own player whatever its plug-in order, and unbound ones play P1.
    #[test]
    fn directinput_gamepads_by_vid_pid() {
        let ps = |inst: &str| DeviceKey::Hid {
            vid: 0x054C,
            pid: 0x09CC,
            instance: Some(inst.into()),
        };
        let other = DeviceKey::Hid {
            vid: 0x2DC8,
            pid: 0x6006,
            instance: None,
        };
        let mut t = BindingTable::defaults();
        t.add(
            3,
            BindingLayer::Game,
            Action::Left,
            Binding {
                device: DeviceKey::Hid {
                    vid: 0x054C,
                    pid: 0x09CC,
                    instance: None,
                },
                control: Control::Pad(PadButton::DpadLeft),
            },
        );
        let mut r = Resolver::new(t, PlayMode::FourPlayer);
        let out = run(
            &mut r,
            &[
                raw(&ps("A"), Control::Pad(PadButton::DpadLeft), true, 0),
                // Bound by VID/PID: its other buttons do nothing (not P1).
                raw(&ps("A"), Control::Pad(PadButton::DpadRight), true, 1),
                // Unbound DirectInput gamepad: plays as P1's gamepad.
                raw(&other, Control::Pad(PadButton::DpadRight), true, 2),
                // XInput slot 1 is still P2, untouched by DirectInput pads.
                raw(
                    &DeviceKey::XInput { slot: 1 },
                    Control::Pad(PadButton::DpadUp),
                    true,
                    3,
                ),
            ],
        );
        assert_eq!(
            out,
            vec![
                act(3, 0, Action::Left, true, 0),
                act(1, 0, Action::Right, true, 2),
                act(2, 0, Action::Up, true, 3),
            ]
        );
    }

    #[test]
    fn same_control_bound_twice_in_solo_is_one_target() {
        let mut t = BindingTable::default();
        let b = Binding {
            device: DeviceKey::Keyboard,
            control: Control::Key("J".into()),
        };
        t.add(1, BindingLayer::Game, Action::Left, b.clone());
        t.add(2, BindingLayer::Game, Action::Left, b);
        let r = Resolver::new(t, PlayMode::Solo);
        assert_eq!(
            r.targets(&DeviceKey::Keyboard, &Control::Key("J".into())),
            vec![Target {
                player: 1,
                side: 0,
                action: Action::Left
            }]
        );
    }
}
