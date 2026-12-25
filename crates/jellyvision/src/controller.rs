//! Game controllers, turned into the keys the interface already understands.

use gilrs::{Axis, Button, EventType, Gilrs};
use jellyvision_ui::Ui;
use rune::{AppHandle, Key, MediaKey};
use std::time::{Duration, Instant};

/// How far the stick has to go to count, and how far back to stop counting.
const PRESSED: f32 = 0.6;
const RELEASED: f32 = 0.4;
const FIRST_REPEAT: Duration = Duration::from_millis(380);
const REPEAT: Duration = Duration::from_millis(110);

/// Listens for as long as the program runs. The thread sleeps until a controller does something.
pub fn listen(app: AppHandle<Ui>) {
    std::thread::spawn(move || {
        let Ok(mut gilrs) = Gilrs::new() else { return };
        let mut pad = Pad::default();
        loop {
            let event = gilrs.next_event_blocking(pad.wait(Instant::now()));
            if let Some(key) = pad.step(event.map(|e| e.event), Instant::now()) {
                app.update_if(move |ui, tx| {
                    ui.on_controller(key, tx);
                    false
                });
            }
        }
    });
}

#[derive(Default)]
struct Pad {
    x: f32,
    y: f32,
    stick: Option<Key>,
    /// The direction being held, and when it counts again.
    held: Option<(Key, Instant)>,
}

impl Pad {
    /// How long until something happens by itself; `None` for never.
    fn wait(&self, now: Instant) -> Option<Duration> {
        self.held.as_ref().map(|(_, at)| at.saturating_duration_since(now))
    }

    fn step(&mut self, event: Option<EventType>, now: Instant) -> Option<Key> {
        match event {
            Some(EventType::ButtonPressed(button, _)) => match direction(button) {
                Some(key) => self.hold(key, now),
                None => key(button),
            },
            Some(EventType::ButtonReleased(button, _)) => {
                let key = direction(button);
                if key.is_some() && self.held.as_ref().map(|h| &h.0) == key.as_ref() {
                    self.held = None;
                }
                None
            }
            Some(EventType::AxisChanged(axis, value, _)) => {
                match axis {
                    Axis::LeftStickX => self.x = value,
                    Axis::LeftStickY => self.y = value,
                    _ => return None,
                }
                self.stick_moved(now)
            }
            Some(EventType::Disconnected) => {
                *self = Self::default();
                None
            }
            Some(_) => None,
            None => {
                let (key, at) = self.held.as_mut().filter(|h| h.1 <= now)?;
                *at = now + REPEAT;
                Some(key.clone())
            }
        }
    }

    fn stick_moved(&mut self, now: Instant) -> Option<Key> {
        let far = self.x.abs().max(self.y.abs());
        let limit = if self.stick.is_some() { RELEASED } else { PRESSED };
        let points = (far > limit).then(|| match self.x.abs() > self.y.abs() {
            true if self.x > 0.0 => Key::Right,
            true => Key::Left,
            false if self.y > 0.0 => Key::Up,
            false => Key::Down,
        });
        if points == self.stick {
            return None;
        }
        self.stick.clone_from(&points);
        self.held = None;
        points.and_then(|key| self.hold(key, now))
    }

    fn hold(&mut self, key: Key, now: Instant) -> Option<Key> {
        self.held = Some((key.clone(), now + FIRST_REPEAT));
        Some(key)
    }
}

fn direction(button: Button) -> Option<Key> {
    Some(match button {
        Button::DPadUp => Key::Up,
        Button::DPadDown => Key::Down,
        Button::DPadLeft => Key::Left,
        Button::DPadRight => Key::Right,
        _ => return None,
    })
}

/// By where a button sits, not by its label, which differs between makers.
fn key(button: Button) -> Option<Key> {
    Some(match button {
        Button::South => Key::Enter,
        Button::East => Key::Escape,
        Button::North => Key::Text("/".into()),
        Button::Start => Key::Media(MediaKey::PlayPause),
        Button::LeftTrigger => Key::PageUp,
        Button::RightTrigger => Key::PageDown,
        Button::LeftTrigger2 => Key::Media(MediaKey::Rewind),
        Button::RightTrigger2 => Key::Media(MediaKey::FastForward),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tilted_stick_counts_once_then_repeats_until_let_go() {
        let mut pad = Pad::default();
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut tilt = |value: f32, ms| {
            // Codes only come from real devices, so the axis goes in directly.
            pad.x = value;
            pad.stick_moved(at(ms))
        };
        assert_eq!(tilt(0.5, 0), None);
        assert_eq!(tilt(0.7, 10), Some(Key::Right));
        assert_eq!(tilt(0.5, 20), None, "a little slack is not a second press");
        assert_eq!(pad.wait(at(20)), Some(Duration::from_millis(370)));
        assert_eq!(pad.step(None, at(200)), None);
        assert_eq!(pad.step(None, at(390)), Some(Key::Right));
        assert_eq!(pad.step(None, at(500)), Some(Key::Right));
        pad.x = 0.1;
        assert_eq!(pad.stick_moved(at(510)), None);
        assert_eq!(pad.wait(at(510)), None, "nothing held, nothing to wake up for");
        pad.y = -0.9;
        assert_eq!(pad.stick_moved(at(520)), Some(Key::Down));
    }
}
