//! "New controller": a pad or joystick that nothing is bound for, and that SDL
//! doesn't know as a gamepad, says only "button 7". The first press on it in a
//! menu brings up a card that asks for its arrows, Start and Back one after
//! the other, so that it works from then on (Lee, Dec 28, 2026: "any
//! controller or keyboard will work"). Then it asks whether it is a dance pad,
//! which decides the side of a profile its results go to ([`crate::sides`]).

use serde_json::json;
use stepcraft_config::bindings::{
    Action, Binding, BindingLayer, BindingTable, Control, DeviceKey, PlayerBinding,
};
use stepcraft_config::{DeviceRole, DeviceRule};
use stepcraft_input::DeviceInfo;
use stepcraft_render::{Align, Frame, Rect};

use crate::app::{Ctx, Input, RawPress, Request};
use crate::theme::{pal, H, W};
use crate::ui::{self, Dir};

/// What it asks for, in this order.
const ASKED: [(Action, &str); 6] = [
    (Action::Left, "LEFT"),
    (Action::Down, "DOWN"),
    (Action::Up, "UP"),
    (Action::Right, "RIGHT"),
    (Action::Start, "START"),
    (Action::Back, "BACK"),
];
/// The first of them that a device can do without.
const ARROWS: usize = 4;
/// Without a press for this long it goes on without Start or Back, or gives
/// up on the arrows.
const PATIENCE: f64 = 15.0;
/// The last seconds are counted down.
const COUNTED: f64 = 9.0;

/// Teaching one device.
#[derive(Debug, Clone, PartialEq)]
struct Lesson {
    device: DeviceKey,
    name: String,
    /// The mapping slot it is saved to (1-4).
    slot: u8,
    /// Its button for each of [`ASKED`] so far; `None` for one it hasn't got.
    got: Vec<Option<Control>>,
    /// The last press.
    since: f64,
    /// It was a button that already has a meaning.
    twice: bool,
}

/// How a lesson goes on.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Step {
    Asking,
    /// Everything is there.
    Learned,
    /// No arrows, no use.
    GivenUp,
}

impl Lesson {
    fn press(&mut self, control: &Control, now: f64) -> Step {
        self.since = now;
        self.twice = self.got.iter().flatten().any(|c| c == control);
        if !self.twice {
            self.got.push(Some(control.clone()));
        }
        self.step()
    }

    fn wait(&mut self, now: f64) -> Step {
        if now - self.since < PATIENCE {
            return Step::Asking;
        }
        if self.got.len() < ARROWS {
            return Step::GivenUp;
        }
        self.since = now;
        self.got.push(None);
        self.step()
    }

    fn step(&self) -> Step {
        if self.got.len() < ASKED.len() {
            Step::Asking
        } else {
            Step::Learned
        }
    }

    fn bindings(&self) -> Vec<PlayerBinding> {
        let pairs = ASKED.iter().zip(&self.got);
        pairs
            .filter_map(|((action, _), control)| {
                Some(PlayerBinding {
                    player: self.slot,
                    layer: BindingLayer::Game,
                    action: *action,
                    binding: Binding {
                        device: self.device.clone(),
                        control: control.clone()?,
                    },
                })
            })
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Card {
    Teach(Lesson),
    /// It works; is it a dance pad?
    Kind {
        vid: u16,
        pid: u16,
        name: String,
        focus: usize,
    },
}

/// The card, and which devices it has asked about.
#[derive(Debug, Default)]
pub struct NewPad {
    card: Option<Card>,
    /// Not again until the game is started again.
    asked: Vec<DeviceKey>,
}

/// USB ids of a button device.
fn ids(device: &DeviceKey) -> Option<(u16, u16)> {
    match device {
        DeviceKey::Hid { vid, pid, .. } => Some((*vid, *pid)),
        _ => None,
    }
}

/// Nothing is bound for this device, or for one just like it.
fn unknown(press: &RawPress, table: &BindingTable) -> bool {
    let bound = |b: &PlayerBinding| ids(&b.binding.device) == ids(&press.device);
    matches!(press.control, Control::Button(_))
        && ids(&press.device).is_some()
        && !table.bindings.iter().any(bound)
}

/// The first player without a pad among the connected `devices`.
fn free_slot(table: &BindingTable, devices: &[DeviceInfo]) -> u8 {
    let here = |d: &DeviceKey| ids(d).is_some() && devices.iter().any(|i| ids(&i.key) == ids(d));
    let taken = |slot: u8| {
        let mut all = table.bindings.iter().filter(|b| b.player == slot);
        all.any(|b| here(&b.binding.device))
    };
    (1..=4).find(|s| !taken(*s)).unwrap_or(1)
}

impl Ctx {
    /// Follows the card on the menus (`menu`); true when it took the input.
    pub fn new_pad_input(&mut self, menu: bool, inputs: &[Input]) -> bool {
        if !menu {
            self.new_pad.card = None;
            return false;
        }
        match self.new_pad.card.take() {
            None => {
                let table = self.store.bindings();
                let new = self
                    .raw
                    .iter()
                    .find(|p| unknown(p, table) && !self.new_pad.asked.contains(&p.device));
                let Some(device) = new.map(|p| p.device.clone()) else {
                    return false;
                };
                let slot = free_slot(table, &self.devices);
                let info = self.devices.iter().find(|d| ids(&d.key) == ids(&device));
                let name = info.map_or("Controller".to_string(), |d| d.name.clone());
                log::info!("new controller: {name}");
                self.new_pad.asked.push(device.clone());
                self.new_pad.card = Some(Card::Teach(Lesson {
                    device,
                    name,
                    slot,
                    got: Vec::new(),
                    since: self.now,
                    twice: false,
                }));
            }
            Some(Card::Teach(lesson)) => self.teach(lesson, inputs),
            Some(Card::Kind {
                vid,
                pid,
                name,
                mut focus,
            }) => match crate::offer::input(&mut focus, inputs, &mut self.pointer) {
                Some(true) => self.is_dance_pad(vid, pid),
                Some(false) => {}
                None => {
                    self.new_pad.card = Some(Card::Kind {
                        vid,
                        pid,
                        name,
                        focus,
                    });
                }
            },
        }
        true
    }

    fn teach(&mut self, mut lesson: Lesson, inputs: &[Input]) {
        // Another controller's Back, Esc or the right mouse button.
        let back = |i: &Input| i.pressed && i.action == Action::Back;
        self.pointer.take_click();
        if self.pointer.take_right_click() || inputs.iter().any(back) {
            return;
        }
        let mut step = lesson.wait(self.now);
        for p in &self.raw {
            if step == Step::Asking && p.device == lesson.device {
                step = lesson.press(&p.control, self.now);
            }
        }
        match step {
            Step::Asking => self.new_pad.card = Some(Card::Teach(lesson)),
            Step::GivenUp => {}
            Step::Learned => {
                for b in lesson.bindings() {
                    if let Err(e) = self.store.binding_add(b) {
                        log::warn!("{}: {e}", lesson.name);
                    }
                }
                self.requests.push(Request::Bindings);
                let rules = &self.store.settings().input.devices;
                if let Some((vid, pid)) = ids(&lesson.device) {
                    // Settings > Controllers & mice may have said it already.
                    if !rules.iter().any(|r| (r.vid, r.pid) == (vid, pid)) {
                        self.new_pad.card = Some(Card::Kind {
                            vid,
                            pid,
                            name: lesson.name,
                            focus: 0,
                        });
                    }
                }
            }
        }
    }

    fn is_dance_pad(&mut self, vid: u16, pid: u16) {
        let mut rules = self.store.settings().input.devices.clone();
        rules.push(DeviceRule {
            vid,
            pid,
            name: String::new(),
            role: DeviceRole::Pad,
            player: None,
        });
        if let Err(e) = self.store.set("settings.input.devices", json!(rules)) {
            log::warn!("dance pad {vid:04X}:{pid:04X}: {e}");
        }
    }

    pub fn draw_new_pad(&self, frame: &mut Frame<'_>) {
        match &self.new_pad.card {
            None => {}
            Some(Card::Teach(lesson)) => self.draw_lesson(lesson, frame),
            Some(Card::Kind { name, focus, .. }) => {
                self.hints.clear();
                let words = crate::offer::Words {
                    title: "Is it a dance pad?".into(),
                    body: format!(
                        "{name} is ready. Results on a dance pad and on a controller are kept \
                         apart. Settings > Controllers & mice can change this."
                    ),
                    buttons: ["Dance pad", "Controller"],
                };
                crate::offer::draw(&self.fonts, self.pointer.pos, *focus, &words, frame);
            }
        }
    }

    fn draw_lesson(&self, lesson: &Lesson, frame: &mut Frame<'_>) {
        self.hints.clear();
        let f = &self.fonts;
        let at = lesson.got.len().min(ASKED.len() - 1);
        frame.rect(Rect::new(0.0, 0.0, W, H), pal().background.with_alpha(0.85));
        let card = Rect::new((W - 900.0) * 0.5, H * 0.5 - 360.0, 900.0, 720.0);
        ui::card(frame, card, 36.0, pal().card, pal().accent, 4.0);
        let mut line = |font, text: &str, y: f32, px: f32, color| {
            let px = px * (780.0 / frame.measure_text(font, text, px)[0]).min(1.0);
            ui::label(frame, font, text, W * 0.5, y, px, color, Align::Center);
        };
        line(f.bold, "New controller", card.y + 64.0, 40.0, pal().text);
        line(f.body, &lesson.name, card.y + 112.0, 26.0, pal().text_dim);
        let press = format!("Press {}", ASKED[at].1);
        line(f.bold, &press, card.y + 540.0, 56.0, pal().text);
        let left = PATIENCE - (self.now - lesson.since);
        let count = left.clamp(1.0, PATIENCE).ceil();
        let word = ASKED[at].1;
        let note = if left < COUNTED && at >= ARROWS {
            format!("No {word} button? Going on without it in {count}")
        } else if left < COUNTED {
            format!("Closes in {count}")
        } else if lesson.twice {
            "That button already has a meaning. Press another one.".into()
        } else {
            "On the new controller".into()
        };
        line(f.body, &note, card.y + 600.0, 26.0, pal().text);
        let stop = "Back on another controller, or Esc, stops this";
        line(f.body, stop, card.y + 664.0, 24.0, pal().text_dim);
        // The pad, from above: what is known, and what to press.
        let (cx, cy, size, step) = (W * 0.5, card.y + 315.0, 104.0, 114.0);
        let box_at = |x: f32, y: f32, w: f32| Rect::new(x - w * 0.5, y - size * 0.5, w, size);
        let shade = |k: usize| match k {
            _ if k == at => (pal().accent, pal().text),
            _ if matches!(lesson.got.get(k), Some(Some(_))) => (pal().text, pal().card),
            _ => (pal().field, pal().text_dim),
        };
        for (k, (dx, dy, dir)) in [
            (-1.0, 0.0, Dir::Left),
            (0.0, 1.0, Dir::Down),
            (0.0, -1.0, Dir::Up),
            (1.0, 0.0, Dir::Right),
        ]
        .into_iter()
        .enumerate()
        {
            let (fill, ink) = shade(k);
            let c = [cx + dx * step, cy + dy * step];
            frame.round_rect(box_at(c[0], c[1], size), 16.0, fill);
            ui::block_arrow(frame, c, 62.0, dir, ink);
        }
        // Back is left of the arrows and Start right, as on most pads.
        for (k, x) in [(4, cx + 310.0), (5, cx - 310.0)] {
            let (fill, ink) = shade(k);
            frame.round_rect(box_at(x, cy, 190.0), 16.0, fill);
            ui::label(frame, f.bold, ASKED[k].1, x, cy, 34.0, ink, Align::Center);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NEW: DeviceKey = DeviceKey::Hid {
        vid: 0x1234,
        pid: 0x5678,
        instance: None,
    };

    fn lesson() -> Lesson {
        Lesson {
            device: NEW,
            name: "Pad".into(),
            slot: 2,
            got: Vec::new(),
            since: 0.0,
            twice: false,
        }
    }

    fn press(device: DeviceKey, control: Control) -> RawPress {
        RawPress {
            device,
            control,
            label: String::new(),
            stamp: stepcraft_input::Stamp::Frame,
            players: Vec::new(),
        }
    }

    #[test]
    fn six_presses_teach_a_pad() {
        let mut l = lesson();
        for n in 1..=5 {
            assert_eq!(l.press(&Control::Button(n), 1.0), Step::Asking);
        }
        // The same button can't mean two things.
        assert_eq!(l.press(&Control::Button(3), 2.0), Step::Asking);
        assert!(l.twice);
        assert_eq!(l.press(&Control::Button(9), 3.0), Step::Learned);
        let b = l.bindings();
        assert_eq!(b.len(), 6);
        assert!(b.iter().all(|b| b.player == 2 && b.binding.device == NEW));
        assert_eq!(b[5].action, Action::Back);
        assert_eq!(b[5].binding.control, Control::Button(9));
    }

    #[test]
    fn a_pad_without_start_or_back_is_fine_and_one_without_arrows_is_not() {
        let mut l = lesson();
        l.press(&Control::Button(1), 1.0);
        assert_eq!(l.wait(PATIENCE), Step::Asking);
        assert_eq!(l.clone().wait(PATIENCE + 1.0), Step::GivenUp);
        for n in 2..=4 {
            l.press(&Control::Button(n), 10.0);
        }
        assert_eq!(l.wait(10.0 + PATIENCE), Step::Asking);
        assert_eq!(l.wait(11.0 + PATIENCE), Step::Asking);
        assert_eq!(l.wait(10.0 + 2.0 * PATIENCE), Step::Learned);
        assert_eq!(l.bindings().len(), 4);
    }

    #[test]
    fn only_devices_nothing_is_bound_for_are_new() {
        let mut table = BindingTable::defaults();
        assert!(unknown(&press(NEW, Control::Button(3)), &table));
        // The L-TEK and the keyboard are known, and a gamepad says what its
        // buttons are.
        let ltek = DeviceKey::Hid {
            vid: 0x03EB,
            pid: 0x8041,
            instance: Some("X".into()),
        };
        assert!(!unknown(&press(ltek, Control::Button(9)), &table));
        let key = Control::Key("Q".into());
        assert!(!unknown(&press(DeviceKey::Keyboard, key), &table));
        let a = Control::Pad(stepcraft_config::bindings::PadButton::South);
        assert!(!unknown(&press(NEW, a), &table));
        for b in lesson_done().bindings() {
            table.add(b.player, b.layer, b.action, b.binding);
        }
        assert!(!unknown(&press(NEW, Control::Button(20)), &table));
        assert_eq!(free_slot(&table, &[]), 1);
    }

    fn lesson_done() -> Lesson {
        let mut l = lesson();
        for n in 1..=6 {
            l.press(&Control::Button(n), 1.0);
        }
        l
    }
}
