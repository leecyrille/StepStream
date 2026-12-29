//! 2-4 players choosing their places and profiles at the same time (Lee, Dec
//! 29, 2026: "Left right to choose player position, up/down to scroll through
//! profiles"). Every controller has a row on the screen; the rules are here,
//! the drawing in [`super::lanes`].
//!
//! A profile belongs to the person: it moves along with their controller.
//! Several controllers may share a place, as a dance pad and the keyboard of
//! one player do; the place then shows the pick of the one there longest.

use stepcraft_config::bindings::PlayMode;

use crate::lights::pads_in;
use crate::seats::{Seat, Seats};
use stepcraft_input::Kind;

/// Who pressed: a controller, or somebody who speaks for a player directly
/// (the mouse).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum By {
    Seat(usize),
    Player(usize),
}

/// What Back did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Undo {
    /// A player is picking again.
    Undone,
    /// Nobody was ready: back to the play mode.
    Leave,
    /// Only somebody else is ready (0-based).
    Other(usize),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Versus {
    pub mode: PlayMode,
    /// Profile index per player.
    pub cursors: Vec<usize>,
    pub ready: Vec<bool>,
    /// Locked in, oldest first: the player, and who did it.
    locks: Vec<(usize, By)>,
    /// Players the mouse has picked for.
    own: Vec<bool>,
    /// How far each reel still has to turn, in names.
    pub turn: Vec<f32>,
    /// When the last player got ready.
    pub done: Option<f64>,
    clock: u32,
    /// The controller pressed last: the one the mouse moves.
    pub last: usize,
}

/// The columns from left to right: places, and the one for who doesn't play.
/// With two players that is in the middle, so each side is one press away.
pub fn stops(mode: PlayMode) -> Vec<Option<u8>> {
    let n = pads_in(mode) as u8;
    let middle = if mode.players() == 2 { n / 2 } else { 0 };
    let (a, b) = ((0..middle).map(Some), (middle..n).map(Some));
    a.chain([None]).chain(b).collect()
}

/// The player (0-based) of a place.
pub fn player_of(mode: PlayMode, place: u8) -> usize {
    mode.route(place + 1).map_or(0, |r| usize::from(r.0) - 1)
}

impl Versus {
    /// Starts with everybody where they were; new controllers on the player
    /// they are bound for, if nobody has that place.
    pub fn new(mode: PlayMode, cursors: Vec<usize>, seats: &mut Seats) -> Self {
        let n = cursors.len();
        let v = Versus {
            mode,
            cursors,
            ready: vec![false; n],
            locks: Vec::new(),
            own: vec![false; n],
            turn: vec![0.0; n],
            done: None,
            clock: 0,
            last: 0,
        };
        seats.list.retain(|s| !s.gone);
        let keep = seats
            .mode
            .is_some_and(|m| m.is_double() == mode.is_double());
        let same = seats.mode == Some(mode);
        for s in &mut seats.list {
            let fits = s.place.is_some_and(|p| usize::from(p) < pads_in(mode));
            if !keep || !fits {
                s.place = None;
            }
            *s = Seat {
                place: s.place,
                offered: s.offered && (same || s.place.is_some()),
                ..Seat::new(s.who.clone())
            };
        }
        v.settle(seats);
        // Nothing but a keyboard: its two halves face each other.
        if seats.list.iter().all(|s| s.place.is_none()) && !same {
            for s in &mut seats.list {
                s.place = match s.who.kind {
                    Kind::ArrowKeys | Kind::Keyboard => Some(0),
                    Kind::Letters => Some(1),
                    _ => None,
                };
            }
        }
        seats.choosing = true;
        v
    }

    /// Gives controllers seen for the first time a place to start from.
    fn settle(&self, seats: &mut Seats) {
        for i in 0..seats.list.len() {
            let s = &seats.list[i];
            if s.offered || s.gone {
                continue;
            }
            let home = s.who.home.map(|h| h - 1).filter(|h| {
                usize::from(*h) < pads_in(self.mode)
                    && !self.ready[player_of(self.mode, *h)]
                    && !seats.list.iter().any(|s| s.live_at(*h))
            });
            let s = &mut seats.list[i];
            s.offered = true;
            s.place = s.place.or(home);
        }
    }

    /// Every frame: controllers that were plugged in or unplugged.
    pub fn follow(&mut self, seats: &mut Seats) {
        self.settle(seats);
        for p in 0..self.players() {
            let mine = |s: &&Seat| s.place.is_some_and(|k| player_of(self.mode, k) == p);
            let mut all = seats.list.iter().filter(mine).peekable();
            // A player nobody presses for may be ready all the same (the
            // mouse did it), but not one whose controller is pulled out.
            if self.ready[p] && all.peek().is_some() && all.all(|s| s.gone) {
                self.unlock(p);
            }
        }
    }

    pub fn players(&self) -> usize {
        self.cursors.len()
    }

    /// The player a controller presses for.
    pub fn player(&self, seats: &Seats, i: usize) -> Option<usize> {
        let s = seats.list.get(i).filter(|s| !s.gone)?;
        s.place.map(|p| player_of(self.mode, p))
    }

    /// Controllers of player `p`, the one there longest first.
    fn controllers(&self, seats: &Seats, p: usize) -> Vec<usize> {
        let n = seats.list.len();
        let mut all: Vec<usize> = (0..n)
            .filter(|&i| self.player(seats, i) == Some(p))
            .collect();
        all.sort_by_key(|&i| seats.list[i].since);
        all
    }

    fn touched(&self, seats: &Seats, p: usize) -> bool {
        let all = self.controllers(seats, p);
        self.own[p] || all.iter().any(|&i| seats.list[i].used)
    }

    /// Whose pick the buttons change: their own player's, or once that is
    /// locked in, the first player's nobody has pressed anything for (so a
    /// single keyboard can seat everybody).
    pub fn seat(&self, seats: &Seats, by: By) -> Option<usize> {
        let p = match by {
            By::Seat(i) => self.player(seats, i)?,
            By::Player(p) => p,
        };
        if !*self.ready.get(p)? {
            return Some(p);
        }
        (0..self.players()).find(|&q| !self.ready[q] && !self.touched(seats, q))
    }

    /// Somebody presses for themselves.
    pub fn touch(&mut self, seats: &mut Seats, by: By) {
        match by {
            By::Seat(i) => {
                let s = &mut seats.list[i];
                s.used = true;
                s.lit = 1.0;
                self.last = i;
            }
            By::Player(p) => {
                if let Some(o) = self.own.get_mut(p).filter(|_| !self.ready[p]) {
                    *o = true;
                }
            }
        }
    }

    /// Moves a controller one column to the left (-1) or right (1). Not once
    /// its player is ready.
    pub fn shift(&mut self, seats: &mut Seats, i: usize, by: i32) {
        let stops = stops(self.mode);
        let at = stops.iter().position(|s| *s == seats.list[i].place);
        let to = at.unwrap_or(0) as i32 + by;
        if let Some(to) = usize::try_from(to).ok().and_then(|k| stops.get(k)) {
            self.go(seats, i, *to);
        }
    }

    fn go(&mut self, seats: &mut Seats, i: usize, to: Option<u8>) {
        let from = self.player(seats, i);
        if from.is_some_and(|p| self.ready[p]) {
            return;
        }
        let dest = to.map(|p| player_of(self.mode, p));
        self.clock += 1;
        if dest == from {
            seats.list[i].place = to;
            return;
        }
        if let Some(a) = from {
            // The person's pick goes along; who stays behind has their own.
            let all = self.controllers(seats, a);
            if all.first() == Some(&i) {
                seats.list[i].pick = Some(self.cursors[a]);
                if let Some(o) = all.get(1).and_then(|&k| seats.list[k].pick) {
                    self.cursors[a] = o;
                }
            }
        }
        if let Some(b) = dest.filter(|&b| self.controllers(seats, b).is_empty()) {
            if let (Some(pick), false) = (seats.list[i].pick, self.ready[b]) {
                let old = std::mem::replace(&mut self.cursors[b], pick);
                // Not twice the same: a place without anybody takes the
                // pick this one had.
                seats.list[i].place = None;
                for q in (0..self.players()).filter(|&q| q != b) {
                    let free = !self.ready[q] && self.controllers(seats, q).is_empty();
                    if free && self.cursors[q] == pick {
                        self.cursors[q] = old;
                    }
                }
            }
            // An unplugged one loses its place.
            for s in seats.list.iter_mut().filter(|s| s.gone && s.place == to) {
                s.place = None;
            }
        }
        let s = &mut seats.list[i];
        s.place = to;
        s.since = self.clock;
    }

    /// Start on a controller that has no place: the first free one.
    pub fn join(&mut self, seats: &mut Seats, i: usize) {
        let mut all = stops(self.mode).into_iter().flatten();
        let free = all.find(|p| !seats.list.iter().any(|s| s.live_at(*p)));
        if free.is_some() {
            self.go(seats, i, free);
        }
    }

    /// Turns `p`'s reel by `by` profiles of `n` (up = harder).
    pub fn step(&mut self, p: usize, by: i32, n: usize) {
        if n == 0 || self.ready[p] {
            return;
        }
        let c = self.cursors[p] as i32 + by;
        self.cursors[p] = c.rem_euclid(n as i32) as usize;
        self.turn[p] = (self.turn[p] + by as f32).clamp(-1.0, 1.0);
    }

    pub fn lock(&mut self, p: usize, by: By, now: f64) {
        if self.ready[p] {
            return;
        }
        self.ready[p] = true;
        self.locks.push((p, by));
        if self.ready.iter().all(|r| *r) {
            self.done = Some(now);
        }
    }

    pub fn unlock(&mut self, p: usize) {
        self.ready[p] = false;
        self.locks.retain(|l| l.0 != p);
        self.done = None;
    }

    /// Back undoes the last lock-in that was the player's own or made with
    /// their buttons. The right mouse button (`None`) undoes the last one.
    pub fn back(&mut self, seats: &Seats, by: Option<By>) -> Undo {
        let p = match by {
            Some(By::Seat(i)) => self.player(seats, i),
            Some(By::Player(p)) => Some(p),
            None => None,
        };
        let mine = |l: &&(usize, By)| by.is_none() || Some(l.0) == p || Some(l.1) == by;
        if let Some(&(p, _)) = self.locks.iter().rev().find(mine) {
            self.unlock(p);
            return Undo::Undone;
        }
        match self.locks.last() {
            Some(l) => Undo::Other(l.0),
            None => Undo::Leave,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seats::tests::connected;

    fn versus(mode: PlayMode, pads: u8) -> (Versus, Seats) {
        let mut s = Seats::default();
        s.follow(connected(pads));
        let n = usize::from(mode.players());
        (Versus::new(mode, (0..n).collect(), &mut s), s)
    }

    fn places(s: &Seats) -> Vec<Option<u8>> {
        s.list.iter().map(|s| s.place).collect()
    }

    #[test]
    fn columns_from_left_to_right() {
        assert_eq!(stops(PlayMode::TwoPlayer), [Some(0), None, Some(1)]);
        assert_eq!(
            stops(PlayMode::TwoPlayerDouble),
            [Some(0), Some(1), None, Some(2), Some(3)]
        );
        assert_eq!(
            stops(PlayMode::ThreePlayer),
            [None, Some(0), Some(1), Some(2)]
        );
    }

    #[test]
    fn pads_start_in_order_and_a_keyboard_alone_is_two_players() {
        let (_, s) = versus(PlayMode::TwoPlayer, 1);
        assert_eq!(places(&s), [Some(0), None, None]);
        let (_, s) = versus(PlayMode::TwoPlayer, 3);
        assert_eq!(places(&s), [Some(0), Some(1), None, None, None]);
        let (v, mut s) = versus(PlayMode::FourPlayer, 0);
        assert_eq!(places(&s), [Some(0), Some(1)]);
        // Next time everybody is where they were.
        s.mode = Some(v.mode);
        s.list[0].place = None;
        s.list[1].place = Some(3);
        Versus::new(v.mode, vec![0; 4], &mut s);
        assert_eq!(places(&s), [None, Some(3)]);
    }

    #[test]
    fn people_swap_and_keep_their_profiles() {
        let (mut v, mut s) = versus(PlayMode::TwoPlayer, 2);
        v.step(0, 5, 9);
        assert_eq!(v.cursors, [5, 1]);
        // P1 goes across: through the middle, then onto P2's place.
        v.shift(&mut s, 0, 1);
        assert_eq!(s.list[0].place, None);
        v.shift(&mut s, 0, 1);
        assert_eq!(v.cursors[1], 1, "the one who was there first");
        // The other one leaves, and both have their own again.
        v.shift(&mut s, 1, -1);
        assert_eq!(v.cursors[1], 5);
        v.shift(&mut s, 1, -1);
        assert_eq!(
            (places(&s)[..2].to_vec(), &v.cursors[..]),
            (vec![Some(1), Some(0)], &[1, 5][..])
        );
        // The edge is the end.
        v.shift(&mut s, 1, -1);
        assert_eq!(s.list[1].place, Some(0));
        // Nobody walks off once they are ready.
        v.lock(0, By::Seat(1), 0.0);
        v.shift(&mut s, 1, 1);
        assert_eq!(s.list[1].place, Some(0));
    }

    #[test]
    fn an_empty_place_takes_the_pick_that_was_replaced() {
        let (mut v, mut s) = versus(PlayMode::ThreePlayer, 1);
        v.shift(&mut s, 0, 1);
        assert_eq!(s.list[0].place, Some(1));
        assert_eq!(v.cursors, [1, 0, 2]);
    }

    #[test]
    fn everyone_picks_at_the_same_time() {
        let (mut v, mut s) = versus(PlayMode::ThreePlayer, 3);
        for i in 0..3 {
            assert_eq!(v.seat(&s, By::Seat(i)), Some(i));
            v.touch(&mut s, By::Seat(i));
        }
        v.step(1, 1, 3);
        v.step(2, 1, 3);
        assert_eq!(v.cursors, [0, 2, 0]);
        v.lock(1, By::Seat(1), 1.0);
        // P2 is done; the others use their own controls, so P2's buttons
        // leave them alone.
        assert_eq!(v.seat(&s, By::Seat(1)), None);
        v.step(1, 1, 3);
        assert_eq!(v.cursors[1], 2);
        v.lock(0, By::Seat(0), 2.0);
        assert_eq!(v.done, None);
        v.lock(2, By::Seat(2), 3.0);
        assert_eq!(v.done, Some(3.0));
        // Back undoes your own pick only.
        assert_eq!(v.back(&s, Some(By::Seat(0))), Undo::Undone);
        assert_eq!((v.ready.clone(), v.done), (vec![false, true, true], None));
        assert_eq!(v.back(&s, Some(By::Seat(0))), Undo::Other(2));
        // One without a place can't pick, only take a free place.
        assert_eq!(v.seat(&s, By::Seat(3)), None);
        v.join(&mut s, 3);
        assert_eq!(s.list[3].place, None);
    }

    #[test]
    fn one_keyboard_seats_everybody() {
        let (mut v, mut s) = versus(PlayMode::FourPlayer, 0);
        let me = By::Seat(0);
        for p in 0..4 {
            assert_eq!(v.seat(&s, me), Some(p));
            v.touch(&mut s, me);
            v.lock(p, me, 0.0);
        }
        assert!(v.done.is_some());
        // Back walks the same way back, then leaves.
        for left in (0..4).rev() {
            assert_eq!(v.back(&s, Some(me)), Undo::Undone);
            assert_eq!(v.seat(&s, me), Some(left));
        }
        assert_eq!(v.back(&s, Some(me)), Undo::Leave);
    }

    #[test]
    fn the_mouse_undoes_the_last_pick() {
        let (mut v, s) = versus(PlayMode::TwoPlayer, 0);
        v.lock(1, By::Player(1), 0.0);
        assert_eq!(v.back(&s, None), Undo::Undone);
        assert_eq!(v.back(&s, None), Undo::Leave);
    }

    #[test]
    fn an_unplugged_player_is_not_ready_and_the_place_is_free() {
        let (mut v, mut s) = versus(PlayMode::TwoPlayer, 2);
        v.lock(1, By::Seat(1), 0.0);
        let all = connected(2);
        s.follow([&all[..1], &all[2..]].concat());
        v.follow(&mut s);
        assert_eq!(v.ready, [false, false]);
        assert_eq!(s.waiting(), Some(1));
        // Start on the arrow keys takes it.
        v.join(&mut s, 2);
        assert_eq!(s.list[2].place, Some(1));
        assert_eq!((s.waiting(), s.list[1].place), (None, None));
    }
}
