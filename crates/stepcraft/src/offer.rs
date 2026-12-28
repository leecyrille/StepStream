//! A question over the menus with two answers: what the game suggests, and
//! no. The visualizer benchmark (`visualizer/offer.rs`), little memory
//! (`memory.rs`) and automatic updates (`update.rs`) ask with it.

use stepcraft_config::bindings::Action;
use stepcraft_render::{Align, Frame, Rect};

use crate::app::{Input, Pointer};
use crate::theme::{pal, Fonts, H, W};
use crate::ui;

/// The words on the card.
#[derive(Debug, Clone, PartialEq)]
pub struct Words {
    pub title: String,
    pub body: String,
    /// Yes, no.
    pub buttons: [&'static str; 2],
}

/// The buttons: yes, no.
pub fn buttons() -> [Rect; 2] {
    let bw = 340.0;
    let y = H * 0.5 + 90.0;
    [
        Rect::new(W * 0.5 - bw - 15.0, y, bw, 72.0),
        Rect::new(W * 0.5 + 15.0, y, bw, 72.0),
    ]
}

/// Moves `focus` (0 yes, 1 no) and returns the answer once there is one.
/// Back is a no.
pub fn input(focus: &mut usize, inputs: &[Input], pointer: &mut Pointer) -> Option<bool> {
    let mut answer = None;
    for i in inputs.iter().filter(|i| i.pressed) {
        match i.action {
            Action::Left | Action::Up => *focus = 0,
            Action::Right | Action::Down => *focus = 1,
            Action::Start => answer = Some(*focus == 0),
            Action::Back => answer = Some(false),
            _ => {}
        }
    }
    if let Some(p) = pointer.take_click() {
        let [yes, no] = buttons();
        if ui::hit(Some(p), yes) {
            answer = Some(true);
        } else if ui::hit(Some(p), no) {
            answer = Some(false);
        }
    }
    answer
}

/// Draws the card over the current screen.
pub fn draw(
    fonts: &Fonts,
    pointer: Option<[f32; 2]>,
    focus: usize,
    words: &Words,
    frame: &mut Frame<'_>,
) {
    frame.rect(Rect::new(0.0, 0.0, W, H), pal().background.with_alpha(0.8));
    let cw = 900.0;
    let card = Rect::new((W - cw) * 0.5, H * 0.5 - 230.0, cw, 420.0);
    ui::card(frame, card, 36.0, pal().card, pal().accent, 4.0);
    ui::label(
        frame,
        fonts.bold,
        &words.title,
        W * 0.5,
        card.y + 70.0,
        40.0,
        pal().text,
        Align::Center,
    );
    for (i, line) in ui::wrap(frame, fonts.body, &words.body, 26.0, cw - 140.0)
        .iter()
        .enumerate()
    {
        ui::label(
            frame,
            fonts.body,
            line,
            W * 0.5,
            card.y + 140.0 + i as f32 * 38.0,
            26.0,
            pal().text,
            Align::Center,
        );
    }
    for (i, r) in buttons().into_iter().enumerate() {
        ui::text_button(
            frame,
            fonts,
            r,
            words.buttons[i],
            28.0,
            i == 0,
            focus == i,
            ui::hit(pointer, r),
        );
    }
}
