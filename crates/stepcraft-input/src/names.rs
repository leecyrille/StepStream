//! Human-readable names for keys, buttons and controls.

use stepcraft_config::bindings::{Control, DeviceKey, PadButton};

use crate::known::known_device;

/// Short display name for an SDL key name: "Escape" → "Esc", "Return" → "Enter".
pub fn key_display_name(key: &str) -> &str {
    match key {
        "Escape" => "Esc",
        "Return" => "Enter",
        "Backspace" => "Bksp",
        other => other,
    }
}

/// Xbox-layout name of a gamepad button ("A", "View", "Menu", ...).
pub fn pad_button_name(button: PadButton) -> &'static str {
    use PadButton::*;
    match button {
        DpadLeft => "D-pad Left",
        DpadDown => "D-pad Down",
        DpadUp => "D-pad Up",
        DpadRight => "D-pad Right",
        West => "X",
        South => "A",
        East => "B",
        North => "Y",
        Start => "Menu",
        Back => "View",
        LeftShoulder => "LB",
        RightShoulder => "RB",
        LeftTrigger => "LT",
        RightTrigger => "RT",
        LeftStick => "LS",
        RightStick => "RS",
        Guide => "Xbox",
    }
}

/// A direction of a joystick's hat (an old controller's D-pad).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HatWay {
    Left,
    Down,
    Up,
    Right,
}

/// Hats count as buttons from here on; HID numbers are far below.
const HATS: u16 = 1001;

/// The button number of a direction of hat `hat` (0-based).
pub fn hat_button(hat: u8, way: HatWay) -> u16 {
    HATS + u16::from(hat) * 4 + way as u16
}

fn hat_name(button: u16) -> Option<String> {
    let n = button.checked_sub(HATS)?;
    let way = ["Left", "Down", "Up", "Right"][usize::from(n % 4)];
    Some(match n / 4 {
        0 => format!("D-pad {way}"),
        k => format!("D-pad {} {way}", k + 1),
    })
}

/// Name of a control as the player sees it: key names for the keyboard, Xbox
/// names for gamepads, known-device labels for HID pads, else "Button N".
pub fn control_name(device: &DeviceKey, control: &Control) -> String {
    match control {
        Control::Key(k) => key_display_name(k).to_string(),
        Control::Pad(b) => pad_button_name(*b).to_string(),
        Control::Button(n) => {
            let known = match device {
                DeviceKey::Hid { vid, pid, .. } => known_device(*vid, *pid),
                _ => None,
            };
            match known.and_then(|d| d.button_name(*n)) {
                Some(name) => name.to_string(),
                None => hat_name(*n).unwrap_or_else(|| format!("Button {n}")),
            }
        }
    }
}

/// Technical description of a control, e.g. "button 1", "key Escape", "pad A".
pub fn control_id(control: &Control) -> String {
    match control {
        Control::Key(k) => format!("key {k}"),
        Control::Button(n) => format!("button {n}"),
        Control::Pad(b) => format!("pad {}", pad_button_name(*b)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        let ltek = DeviceKey::Hid {
            vid: 0x03EB,
            pid: 0x8041,
            instance: None,
        };
        let other = DeviceKey::Hid {
            vid: 0x1234,
            pid: 0x5678,
            instance: None,
        };
        assert_eq!(control_name(&ltek, &Control::Button(11)), "Back");
        assert_eq!(control_name(&other, &Control::Button(11)), "Button 11");
        assert_eq!(
            control_name(
                &DeviceKey::XInput { slot: 0 },
                &Control::Pad(PadButton::Back)
            ),
            "View"
        );
        assert_eq!(
            control_name(&DeviceKey::Keyboard, &Control::Key("Escape".into())),
            "Esc"
        );
        assert_eq!(control_id(&Control::Button(3)), "button 3");
        let hat = |h, way| control_name(&other, &Control::Button(hat_button(h, way)));
        assert_eq!(hat(0, HatWay::Left), "D-pad Left");
        assert_eq!(hat(1, HatWay::Up), "D-pad 2 Up");
    }
}
