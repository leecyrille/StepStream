//! The key hints ("START  Play") as buttons for the mouse (docs/SPEC.md
//! "Mouse").
//!
//! Whoever draws a hint says where it is ([`crate::ui::key_hint`] does both),
//! and the app loop turns a click on one into the presses it names before the
//! screen sees them ([`Clicks`]). So a click always does what the button on
//! the hint would do now, and a screen needs no mouse code for its hints.

use std::cell::{Cell, RefCell};

use stepcraft_config::bindings::Action;
use stepcraft_render::Rect;

use crate::app::{Input, Pointer};
use crate::ui::Cap;

/// How far back a click on a "HOLD" hint says the button went down: longer
/// than any hold, so it acts at once.
const HELD: f64 = 60.0;

/// What a click on a hint does.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Press {
    Tap(Action),
    /// Two taps, close enough for a double tap.
    Twice(Action),
    /// Held long enough for what holding it does.
    Hold(Action),
    /// As the right mouse button.
    RightClick,
    /// As a click somewhere else: on the button the hint is about.
    Click([f32; 2]),
    /// Closes the game.
    Quit,
}

impl Press {
    /// Only arrows go on while the mouse button is held.
    fn repeats(self) -> bool {
        use Action::{Down, Left, Right, Up};
        matches!(self, Press::Tap(Left | Right | Up | Down))
    }

    /// What the words on a key cap name; `None` for a key of the keyboard,
    /// whose hint has to say what it does itself.
    fn named(cap: &str) -> Option<Press> {
        Some(match cap {
            "START" => Press::Tap(Action::Start),
            "BACK" => Press::Tap(Action::Back),
            "HOLD START" => Press::Hold(Action::Start),
            "HOLD BACK" => Press::Hold(Action::Back),
            "START \u{d7}2" => Press::Twice(Action::Start),
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Hint {
    rect: Rect,
    press: Press,
    player: u8,
}

/// The hints on screen, from the last frame drawn.
#[derive(Debug)]
pub struct Hints {
    all: RefCell<Vec<Hint>>,
    /// Who presses (1-4).
    player: Cell<u8>,
}

impl Default for Hints {
    fn default() -> Self {
        Hints {
            all: RefCell::default(),
            player: Cell::new(1),
        }
    }
}

impl Hints {
    /// None yet: a new frame, or a card over the whole screen.
    pub fn clear(&self) {
        self.all.borrow_mut().clear();
        self.player.set(1);
    }

    /// The hints added from here on press `player`'s (1-4) buttons.
    pub fn set_player(&self, player: u8) {
        self.player.set(player);
    }

    pub fn add(&self, rect: Rect, press: Press) {
        self.all.borrow_mut().push(Hint {
            rect,
            press,
            player: self.player.get(),
        });
    }

    /// A key cap and `all`, the cap with its words. Of a pair of arrows each
    /// half is its own; the words go with the second (next, down).
    pub fn add_cap(&self, cap: Cap<'_>, key: Rect, all: Rect) {
        let pair = match cap {
            Cap::Text(t) => {
                if let Some(press) = Press::named(t) {
                    self.add(all, press);
                }
                return;
            }
            Cap::UpDown => [Action::Up, Action::Down],
            Cap::LeftRight => [Action::Left, Action::Right],
        };
        let mid = key.x + key.w * 0.5;
        let end = all.x + all.w;
        self.add(
            Rect::new(all.x, all.y, mid - all.x, all.h),
            Press::Tap(pair[0]),
        );
        self.add(Rect::new(mid, all.y, end - mid, all.h), Press::Tap(pair[1]));
    }

    fn at(&self, p: [f32; 2]) -> Option<Hint> {
        let all = self.all.borrow();
        all.iter().rev().find(|h| h.rect.contains(p)).copied()
    }
}

/// Turns clicks on hints into button presses.
#[derive(Debug, Default)]
pub struct Clicks {
    /// Buttons to let go in the next frame.
    held: Vec<Input>,
    /// What the mouse button went down on.
    on: Option<Press>,
}

impl Clicks {
    /// Takes this frame's click if it is on a hint, and adds what it presses
    /// to `inputs`. True: it closes the game.
    pub fn update(
        &mut self,
        hints: &Hints,
        ptr: &mut Pointer,
        inputs: &mut Vec<Input>,
        now: f64,
    ) -> bool {
        for i in self.held.drain(..) {
            inputs.push(Input { time: now, ..i });
        }
        let hint = if let Some(c) = ptr.click {
            let h = hints.at(c);
            self.on = h.map(|h| h.press);
            if h.is_some() {
                ptr.click = None;
            }
            h
        } else {
            // Held on an arrow. What is under the mouse now may be another
            // screen's: only the same hint goes on.
            let h = ptr.repeat.and_then(|c| hints.at(c));
            if h.is_some() || self.on.is_some() {
                ptr.repeat = None;
            }
            h.filter(|h| self.on == Some(h.press) && h.press.repeats())
        };
        let Some(Hint { press, player, .. }) = hint else {
            return false;
        };
        let button = |action, pressed, time| Input {
            player,
            side: 0,
            action,
            pressed,
            time,
            age: 0.0,
            mouse: true,
        };
        let tap = |a| [button(a, true, now), button(a, false, now)];
        match press {
            Press::Tap(a) => inputs.extend(tap(a)),
            Press::Twice(a) => inputs.extend(tap(a).into_iter().chain(tap(a))),
            Press::Hold(a) => {
                inputs.push(button(a, true, now - HELD));
                self.held.push(button(a, false, now));
            }
            Press::RightClick => ptr.right_click = true,
            Press::Click(at) => ptr.click = Some(at),
            Press::Quit => return true,
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use stepcraft_gameplay::flow::{FlowCommand, FlowConfig, FlowController, Screen};

    fn click(at: [f32; 2]) -> Pointer {
        Pointer {
            click: Some(at),
            ..Pointer::default()
        }
    }

    fn footer() -> Hints {
        let h = Hints::default();
        let r = |x, w| Rect::new(x, 0.0, w, 40.0);
        h.add_cap(Cap::LeftRight, r(0.0, 80.0), r(0.0, 160.0));
        h.add_cap(Cap::Text("START"), r(200.0, 80.0), r(200.0, 160.0));
        h.add_cap(Cap::Text("HOLD START"), r(400.0, 80.0), r(400.0, 160.0));
        h.add_cap(Cap::Text("START \u{d7}2"), r(600.0, 80.0), r(600.0, 160.0));
        h.add_cap(Cap::Text("BACK"), r(800.0, 80.0), r(800.0, 160.0));
        h.add_cap(Cap::Text("F"), r(1000.0, 80.0), r(1000.0, 160.0));
        h
    }

    /// The actions pressed by a click at `x`, and whether it was taken.
    fn pressed(x: f32) -> (Vec<Action>, bool) {
        let (mut p, mut inputs) = (click([x, 20.0]), Vec::new());
        Clicks::default().update(&footer(), &mut p, &mut inputs, 5.0);
        let v = inputs.iter().filter(|i| i.pressed).map(|i| i.action);
        (v.collect(), p.click.is_none())
    }

    #[test]
    fn a_click_presses_what_the_hint_names() {
        // Each arrow is its own, the words go with the second.
        assert_eq!(pressed(10.0), (vec![Action::Left], true));
        assert_eq!(pressed(70.0), (vec![Action::Right], true));
        assert_eq!(pressed(150.0), (vec![Action::Right], true));
        // The words count too.
        assert_eq!(pressed(350.0), (vec![Action::Start], true));
        assert_eq!(pressed(610.0), (vec![Action::Start, Action::Start], true));
        assert_eq!(pressed(810.0), (vec![Action::Back], true));
        // Beside them, and a key nobody named: the screen gets the click.
        assert_eq!(pressed(380.0), (vec![], false));
        assert_eq!(pressed(1010.0), (vec![], false));
    }

    #[test]
    fn a_hold_acts_at_once() {
        let mut flow = FlowController::new(FlowConfig {
            hold_menu_seconds: 0.5,
            ..FlowConfig::default()
        });
        let (hints, mut clicks) = (footer(), Clicks::default());
        let (mut p, mut inputs) = (click([410.0, 20.0]), Vec::new());
        clicks.update(&hints, &mut p, &mut inputs, 5.0);
        for i in inputs.drain(..) {
            let c = flow.input(Screen::Wheel, i.player, i.action, i.pressed, i.time);
            assert_eq!(c, None);
        }
        assert_eq!(flow.update(Screen::Wheel, 5.0), Some(FlowCommand::OpenMenu));
        // Let go in the next frame, which does nothing more.
        clicks.update(&hints, &mut Pointer::default(), &mut inputs, 5.1);
        assert_eq!(inputs.len(), 1);
        let i = inputs[0];
        assert!(!i.pressed);
        let c = flow.input(Screen::Wheel, i.player, i.action, i.pressed, i.time);
        assert_eq!(c, None);
    }

    #[test]
    fn only_a_held_arrow_repeats() {
        let hints = footer();
        let mut clicks = Clicks::default();
        let mut presses = |click: Option<f32>, repeat: Option<f32>| {
            let mut p = Pointer {
                click: click.map(|x| [x, 20.0]),
                repeat: repeat.map(|x| [x, 20.0]),
                ..Pointer::default()
            };
            let mut inputs = Vec::new();
            clicks.update(&hints, &mut p, &mut inputs, 5.0);
            (inputs.len(), p.repeat.is_some())
        };
        assert_eq!(presses(Some(10.0), None), (2, false));
        assert_eq!(presses(None, Some(10.0)), (2, false));
        // Slid onto the other arrow.
        assert_eq!(presses(None, Some(70.0)), (0, false));
        assert_eq!(presses(Some(210.0), None), (2, false));
        assert_eq!(presses(None, Some(210.0)), (0, false));
        // Down on something else: that keeps its repeats.
        assert_eq!(presses(Some(380.0), None), (0, false));
        assert_eq!(presses(None, Some(380.0)), (0, true));
    }

    #[test]
    fn a_card_covers_the_hints() {
        let hints = footer();
        hints.clear();
        let (mut p, mut inputs) = (click([10.0, 20.0]), Vec::new());
        Clicks::default().update(&hints, &mut p, &mut inputs, 5.0);
        assert!(inputs.is_empty() && p.click.is_some());
    }

    #[test]
    fn quit_and_back_need_no_button() {
        let hints = Hints::default();
        hints.set_player(3);
        hints.add(Rect::new(0.0, 0.0, 10.0, 10.0), Press::Quit);
        hints.add(Rect::new(20.0, 0.0, 10.0, 10.0), Press::RightClick);
        hints.add(Rect::new(40.0, 0.0, 10.0, 10.0), Press::Tap(Action::Start));
        let mut inputs = Vec::new();
        let mut c = Clicks::default();
        assert!(c.update(&hints, &mut click([5.0, 5.0]), &mut inputs, 1.0));
        let mut p = click([25.0, 5.0]);
        assert!(!c.update(&hints, &mut p, &mut inputs, 1.0));
        assert!(p.right_click && inputs.is_empty());
        hints.add(Rect::new(60.0, 0.0, 10.0, 10.0), Press::Click([7.0, 9.0]));
        let mut p = click([65.0, 5.0]);
        c.update(&hints, &mut p, &mut inputs, 1.0);
        assert!(p.click == Some([7.0, 9.0]) && inputs.is_empty());
        c.update(&hints, &mut click([45.0, 5.0]), &mut inputs, 1.0);
        assert!(inputs.iter().all(|i| i.player == 3));
    }
}
