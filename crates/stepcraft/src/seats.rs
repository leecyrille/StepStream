//! Who plays with which controller, for 2 to 4 players. They choose it in the
//! player select ([`crate::screens::menu`]), and it stays so in songs and
//! menus until they choose again.
//!
//! A *place* is a pad's spot: P1 to P4, or with two pads each P1's left and
//! right and P2's (the mapping slots of [`PlayMode::route`]). While they
//! choose, every controller presses as a "player" of its own, from [`FIRST`]
//! on.
//!
//! A controller unplugged after that leaves its place waiting: the song
//! pauses, and a card says that Start on a spare controller takes it. The
//! same one plugged in again has it back by itself.

use stepcraft_config::bindings::{Action, PlayMode};
use stepcraft_config::PlayStyle;
use stepcraft_input::{Controller, Kind, Part, Seating};
use stepcraft_render::{Align, Frame, Rect};

use crate::app::{Ctx, Input};
use crate::lights::pads_in;
use crate::theme::{pal, W};
use crate::ui;

/// The player number of the first controller while they choose.
pub const FIRST: u8 = 5;
/// Controllers that can take part (the flow controller follows as many).
const MOST: usize = 12;

/// A controller and the place it has.
#[derive(Debug, Clone, PartialEq)]
pub struct Seat {
    pub who: Controller,
    /// 0-based; `None` doesn't play.
    pub place: Option<u8>,
    /// Unplugged.
    pub gone: bool,
    /// The player select has given it a place to start from, or none.
    pub offered: bool,
    /// Somebody has pressed something on it in this player select.
    pub used: bool,
    /// The profile its person picked, while the place shows another's.
    pub pick: Option<usize>,
    /// When it came to its place, counted up.
    pub since: u32,
    /// Where it is drawn, in columns; it glides to its place.
    pub x: Option<f32>,
    /// 1 at a press, then fading: which one is mine?
    pub lit: f32,
}

impl Seat {
    pub fn new(who: Controller) -> Self {
        Seat {
            who,
            place: None,
            gone: false,
            offered: false,
            used: false,
            pick: None,
            since: 0,
            x: None,
            lit: 0.0,
        }
    }

    pub fn live_at(&self, place: u8) -> bool {
        !self.gone && self.place == Some(place)
    }
}

#[derive(Debug, Clone, Default)]
pub struct Seats {
    /// Never gets shorter while they choose: a press names one by its number.
    pub list: Vec<Seat>,
    /// The play mode they chose for.
    pub mode: Option<PlayMode>,
    /// They are choosing now.
    pub choosing: bool,
    /// A place lost its last controller in this frame.
    pub lost: bool,
    /// Controllers whose Back is down as P1's, a bit for each.
    backs: u16,
}

impl Seats {
    /// Whether these places count in `mode`.
    pub fn chosen_for(&self, mode: PlayMode) -> bool {
        self.mode == Some(mode) && mode.players() > 1
    }

    /// Takes over what is connected now.
    pub fn follow(&mut self, now: Vec<Controller>) {
        let same =
            |s: &Seat, c: &Controller| (s.who.backend_id, s.who.part) == (c.backend_id, c.part);
        self.lost = false;
        let before = self.waiting();
        for s in &mut self.list {
            s.gone = !now.iter().any(|c| same(s, c));
        }
        for c in now {
            if let Some(s) = self.list.iter_mut().find(|s| same(s, &c)) {
                s.who = c;
                continue;
            }
            // Plugged in again: it gets a new number from the system.
            let like = |s: &&mut Seat| {
                let id = |c: &Controller| (c.vid, c.pid, c.part, c.kind);
                s.gone && id(&s.who) == id(&c)
            };
            if let Some(s) = self.list.iter_mut().find(like) {
                log::info!("{:?} is back", c.key);
                s.who = c;
                s.gone = false;
            } else if self.list.len() < MOST {
                let mut new = Seat::new(c);
                // Plugged in during the game: for the player without one.
                if let (false, Some(mode)) = (self.choosing, self.mode) {
                    let mut all = 0..pads_in(mode) as u8;
                    new.place = all.find(|p| !self.list.iter().any(|s| s.live_at(*p)));
                }
                self.list.push(new);
            }
        }
        let waiting = self.waiting();
        self.lost = waiting.is_some() && waiting != before;
    }

    /// A place whose only controllers are unplugged.
    pub fn waiting(&self) -> Option<u8> {
        let gone = self.list.iter().filter(|s| s.gone);
        gone.filter_map(|s| s.place)
            .find(|p| !self.list.iter().any(|s| s.live_at(*p)))
    }

    /// Where every controller's presses go: `None` by the bindings.
    pub fn seating(&self, mode: PlayMode) -> Option<Vec<Seating>> {
        let seated = self.chosen_for(mode);
        if !self.choosing && !seated {
            return None;
        }
        let waiting = self.waiting().is_some();
        let live = self.list.iter().enumerate().filter(|(_, s)| !s.gone);
        let all = live.map(|(i, s)| {
            let itself = Some((FIRST + i as u8, 0));
            let to = match s.place {
                _ if self.choosing => itself,
                Some(p) => mode.route(p + 1),
                None if waiting => itself,
                None => None,
            };
            Seating {
                device: s.who.key.clone(),
                part: s.who.part,
                to,
            }
        });
        Some(all.collect())
    }

    /// The controller behind a player number, if it stands for one.
    pub fn index(&self, player: u8) -> Option<usize> {
        let i = usize::from(player.checked_sub(FIRST)?);
        (i < self.list.len()).then_some(i)
    }

    /// "Dance pad 2": what a controller is called.
    pub fn name(&self, i: usize) -> String {
        let word = |k: Kind| match k {
            Kind::Pad => "Dance pad",
            Kind::Encoder => "Arcade",
            Kind::Gamepad => "Controller",
            Kind::ArrowKeys => "Arrow keys",
            Kind::Letters => "WASD keys",
            Kind::Keyboard => "Keyboard",
        };
        let kind = self.list[i].who.kind;
        let like = |s: &&Seat| s.who.kind == kind;
        if self.list.iter().filter(like).count() < 2 {
            return word(kind).into();
        }
        let n = self.list[..=i].iter().filter(like).count();
        format!("{} {n}", word(kind))
    }

    /// The other half of a shared keyboard.
    pub fn other_half(&self, i: usize) -> Option<usize> {
        let s = &self.list[i];
        let part = match s.who.part {
            Part::ArrowKeys => Part::Letters,
            Part::Letters => Part::ArrowKeys,
            _ => return None,
        };
        let id = s.who.backend_id;
        let mut all = self.list.iter();
        all.position(|s| s.who.backend_id == id && s.who.part == part)
    }

    /// Leaves what the players press. Of a controller that presses for
    /// itself only Back stays, as P1's, and the release of a Start or Back
    /// from the player select: a screen that never sees it takes the button
    /// for held, and would quit.
    fn own_only(&mut self, inputs: &mut Vec<Input>) {
        inputs.retain_mut(|i| {
            if i.player < FIRST {
                return true;
            }
            let bit = 1 << (i.player - FIRST).min(15);
            if i.action == Action::Back {
                if i.pressed {
                    self.backs |= bit;
                }
                if self.backs & bit != 0 {
                    i.player = 1;
                }
                if !i.pressed {
                    self.backs &= !bit;
                }
                return true;
            }
            i.action == Action::Start && !i.pressed
        });
    }

    /// What each player plays on, for the sides of a profile.
    pub fn hands(&self, mode: PlayMode) -> [Option<PlayStyle>; 4] {
        let mut out = [None; 4];
        for s in self.list.iter().filter(|s| !s.gone) {
            let Some((player, _)) = s.place.and_then(|p| mode.route(p + 1)) else {
                continue;
            };
            out[usize::from(player) - 1] = Some(match s.who.kind {
                Kind::Pad => PlayStyle::Pad,
                _ => PlayStyle::Keyboard,
            });
        }
        out
    }
}

/// "P2", or with two pads each "P2's left".
fn whose(mode: PlayMode, place: u8) -> String {
    match mode.route(place + 1) {
        Some((p, side)) if mode.is_double() => {
            format!(
                "P{p}\u{2019}s {} pad",
                ["left", "right"][usize::from(side.min(1))]
            )
        }
        Some((p, _)) => format!("P{p}\u{2019}s controller"),
        None => "A controller".into(),
    }
}

impl Ctx {
    /// The place that waits for a controller, once a game is on.
    fn waiting_place(&self) -> Option<u8> {
        let on = !self.seats.choosing && self.seats.chosen_for(self.mode());
        self.seats.waiting().filter(|_| on)
    }

    /// The song has to pause: somebody's controller was just unplugged.
    pub fn controller_lost(&self) -> bool {
        self.seats.lost && self.waiting_place().is_some()
    }

    /// Start on a spare controller takes the place that waits for one. Its
    /// Back counts as P1's: Esc has to get out also then. Takes its other
    /// presses out of `inputs`, unless they choose.
    pub fn seat_input(&mut self, inputs: &mut Vec<Input>) {
        if self.seats.choosing {
            return;
        }
        if let Some(place) = self.waiting_place() {
            let start = |i: &&Input| i.pressed && i.action == Action::Start;
            let mut starts = inputs.iter().filter(start);
            if let Some(k) = starts.find_map(|i| self.seats.index(i.player)) {
                log::info!("{} takes place {}", self.seats.name(k), place + 1);
                for s in &mut self.seats.list {
                    if s.gone && s.place == Some(place) {
                        s.place = None;
                    }
                }
                self.seats.list[k].place = Some(place);
            }
        }
        self.seats.own_only(inputs);
    }

    /// The card about an unplugged controller, over any screen.
    pub fn draw_waiting(&self, frame: &mut Frame<'_>) {
        let Some(place) = self.waiting_place() else {
            return;
        };
        let f = &self.fonts;
        let title = format!("{} is unplugged", whose(self.mode(), place));
        let spare = self.seats.list.iter().any(|s| !s.gone && s.place.is_none());
        let what = if spare {
            "Press START on another controller, or plug it in again"
        } else {
            "Plug it in again"
        };
        let tw = frame.measure_text(f.bold, &title, 38.0)[0];
        let w = tw.max(frame.measure_text(f.body, what, 26.0)[0]) + 96.0;
        let r = Rect::new((W - w) * 0.5, 126.0, w, 132.0);
        ui::card(frame, r, 24.0, pal().card, pal().accent, 4.0);
        let (c, m) = (pal().text, Align::Center);
        ui::label(frame, f.bold, &title, W * 0.5, r.y + 46.0, 38.0, c, m);
        ui::label(frame, f.body, what, W * 0.5, r.y + 92.0, 26.0, c, m);
    }
}

/// Made-up controllers for `--controllers`, to try and picture the player
/// select without having them: `pad`, `xbox` or `arcade`.
pub fn made_up(kinds: &[String]) -> Vec<Controller> {
    let mut all = Vec::new();
    for (i, k) in (0u8..).zip(kinds) {
        let kind = match k.as_str() {
            "pad" => Kind::Pad,
            "arcade" => Kind::Encoder,
            _ => Kind::Gamepad,
        };
        all.push(Controller {
            backend_id: 1 << 40 | u64::from(i),
            key: stepcraft_config::bindings::DeviceKey::XInput { slot: 200 + i },
            part: Part::Whole,
            kind,
            vid: 0,
            pid: u16::from(i),
            home: Some(i + 1).filter(|p| *p <= 4),
        });
    }
    all
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use stepcraft_config::bindings::DeviceKey;

    /// `n` pads and the shared keyboard.
    pub fn connected(n: u8) -> Vec<Controller> {
        let mut all = made_up(&vec!["pad".to_string(); usize::from(n)]);
        for (part, kind) in [
            (Part::ArrowKeys, Kind::ArrowKeys),
            (Part::Letters, Kind::Letters),
        ] {
            all.push(Controller {
                backend_id: 0,
                key: DeviceKey::Keyboard,
                part,
                kind,
                vid: 0,
                pid: 0,
                home: None,
            });
        }
        all
    }

    #[test]
    fn a_place_waits_for_its_controller() {
        let mut s = Seats::default();
        s.follow(connected(2));
        s.mode = Some(PlayMode::TwoPlayer);
        s.list[0].place = Some(1);
        s.list[1].place = Some(0);
        let to = |s: &Seats| -> Vec<Option<(u8, u8)>> {
            let all = s.seating(PlayMode::TwoPlayer).unwrap();
            all.into_iter().map(|s| s.to).collect()
        };
        assert_eq!(to(&s), [Some((2, 0)), Some((1, 0)), None, None]);
        assert_eq!(s.seating(PlayMode::Solo), None);
        assert_eq!(s.name(1), "Dance pad 2");
        assert_eq!(s.name(2), "Arrow keys");
        // P2's pad is pulled out: spare controllers can be told apart.
        s.follow(connected(2)[1..].to_vec());
        assert!(s.lost);
        assert_eq!(s.waiting(), Some(1));
        assert_eq!(to(&s), [Some((1, 0)), Some((7, 0)), Some((8, 0))]);
        s.follow(connected(2)[1..].to_vec());
        assert!(!s.lost, "only once");
        // Back under a new number.
        let mut all = connected(2);
        all[0].backend_id = 99;
        s.follow(all);
        assert_eq!(s.waiting(), None);
        assert_eq!(s.list[0].place, Some(1));
        assert_eq!(s.list.len(), 4);
    }

    #[test]
    fn back_gets_out_and_is_let_go_again() {
        let press = |player, action, pressed| Input {
            player,
            side: 0,
            action,
            pressed,
            time: 0.0,
            age: 0.0,
            mouse: false,
        };
        let mut s = Seats::default();
        let mut left = |all: &[Input]| -> Vec<(u8, Action, bool)> {
            let mut all = all.to_vec();
            s.own_only(&mut all);
            all.iter()
                .map(|i| (i.player, i.action, i.pressed))
                .collect()
        };
        let (back, start) = (Action::Back, Action::Start);
        // Pressed in the player select, let go on the screen after it.
        let up = [press(6, back, false), press(6, start, false)];
        assert_eq!(left(&up), [(6, back, false), (6, start, false)]);
        // A spare one's, while a place waits.
        let down = [press(6, back, true), press(6, start, true)];
        assert_eq!(left(&down), [(1, back, true)]);
        assert_eq!(left(&up[..1]), [(1, back, false)]);
        let arrows = [press(7, Action::Left, true), press(2, Action::Left, true)];
        assert_eq!(left(&arrows), [(2, Action::Left, true)]);
    }

    #[test]
    fn two_pads_each_have_a_left_and_a_right() {
        let mut s = Seats::default();
        s.follow(connected(4));
        let mode = PlayMode::TwoPlayerDouble;
        s.mode = Some(mode);
        for (i, seat) in (0..4).zip(&mut s.list) {
            seat.place = Some(3 - i);
        }
        let all = s.seating(mode).unwrap();
        assert_eq!(all[0].to, Some((2, 1)));
        assert_eq!(all[3].to, Some((1, 0)));
        assert_eq!(whose(mode, 2), "P2\u{2019}s left pad");
        assert_eq!(s.hands(mode)[..2], [Some(PlayStyle::Pad); 2]);
    }
}
