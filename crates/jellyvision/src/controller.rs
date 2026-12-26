//! Game controllers: their events turned into what the interface knows of them.

use gilrs::{Axis, Button, EventType, Gilrs};
use jellyvision_ui::{Pad, Ui};
use rune::AppHandle;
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
        let mut hands = Hands::default();
        loop {
            let event = gilrs.next_event_blocking(hands.wait(Instant::now()));
            if let Some((pad, again)) = hands.step(event.map(|e| e.event), Instant::now()) {
                app.update_if(move |ui, tx| {
                    ui.on_pad(pad, again, tx);
                    false
                });
            }
        }
    });
}

/// A stick, as the four directions it can point in.
#[derive(Default)]
struct Stick {
    x: f32,
    y: f32,
    points: Option<usize>,
}

/// Up, down, left and right.
const LEFT: [Pad; 4] = [Pad::Up, Pad::Down, Pad::Left, Pad::Right];
const RIGHT: [Pad; 4] = [Pad::LookUp, Pad::LookDown, Pad::LookLeft, Pad::LookRight];

impl Stick {
    /// Whether it points somewhere else than before.
    fn moved(&mut self) -> bool {
        let far = self.x.abs().max(self.y.abs());
        let limit = if self.points.is_some() { RELEASED } else { PRESSED };
        let points = (far > limit).then(|| match self.x.abs() > self.y.abs() {
            true if self.x > 0.0 => 3,
            true => 2,
            false if self.y > 0.0 => 0,
            false => 1,
        });
        std::mem::replace(&mut self.points, points) != points
    }
}

#[derive(Default)]
struct Hands {
    left: Stick,
    right: Stick,
    /// What is being held, and when it counts again.
    held: Option<(Pad, Instant)>,
}

impl Hands {
    /// How long until something happens by itself; `None` for never.
    fn wait(&self, now: Instant) -> Option<Duration> {
        self.held.as_ref().map(|(_, at)| at.saturating_duration_since(now))
    }

    /// What this comes to, and whether it only is still held.
    fn step(&mut self, event: Option<EventType>, now: Instant) -> Option<(Pad, bool)> {
        match event {
            Some(EventType::ButtonPressed(button, _)) => pad(button).map(|pad| self.hold(pad, now)),
            Some(EventType::ButtonReleased(button, _)) => {
                if self.held.map(|h| h.0) == pad(button) {
                    self.held = None;
                }
                None
            }
            Some(EventType::AxisChanged(axis, value, _)) => {
                match axis {
                    Axis::LeftStickX => self.left.x = value,
                    Axis::LeftStickY => self.left.y = value,
                    Axis::RightStickX => self.right.x = value,
                    Axis::RightStickY => self.right.y = value,
                    _ => return None,
                }
                self.sticks_moved(now)
            }
            Some(EventType::Disconnected) => {
                *self = Self::default();
                None
            }
            Some(_) => None,
            None => {
                let (pad, at) = self.held.as_mut().filter(|h| h.1 <= now)?;
                *at = now + REPEAT;
                Some((*pad, true))
            }
        }
    }

    fn sticks_moved(&mut self, now: Instant) -> Option<(Pad, bool)> {
        for (n, directions) in [LEFT, RIGHT].into_iter().enumerate() {
            let stick = if n == 0 { &mut self.left } else { &mut self.right };
            if !stick.moved() {
                continue;
            }
            let points = stick.points.map(|n| directions[n]);
            // Letting go of one stick says nothing about a button that is held meanwhile.
            if self.held.is_some_and(|h| directions.contains(&h.0)) {
                self.held = None;
            }
            return points.map(|pad| self.hold(pad, now));
        }
        None
    }

    fn hold(&mut self, pad: Pad, now: Instant) -> (Pad, bool) {
        self.held = Some((pad, now + FIRST_REPEAT));
        (pad, false)
    }
}

fn pad(button: Button) -> Option<Pad> {
    Some(match button {
        Button::DPadUp => Pad::Up,
        Button::DPadDown => Pad::Down,
        Button::DPadLeft => Pad::Left,
        Button::DPadRight => Pad::Right,
        Button::South => Pad::South,
        Button::East => Pad::East,
        Button::West => Pad::West,
        Button::North => Pad::North,
        Button::LeftTrigger => Pad::LeftShoulder,
        Button::RightTrigger => Pad::RightShoulder,
        Button::LeftTrigger2 => Pad::LeftTrigger,
        Button::RightTrigger2 => Pad::RightTrigger,
        Button::Start => Pad::Start,
        Button::Select => Pad::Select,
        Button::LeftThumb => Pad::LeftStick,
        Button::RightThumb => Pad::RightStick,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    // Codes only come from real devices, so the axes go in directly.
    #[test]
    fn a_tilted_stick_counts_once_then_repeats_until_let_go() {
        let mut hands = Hands::default();
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut tilt = |value: f32, ms| {
            hands.left.x = value;
            hands.sticks_moved(at(ms))
        };
        assert_eq!(tilt(0.5, 0), None);
        assert_eq!(tilt(0.7, 10), Some((Pad::Right, false)));
        assert_eq!(tilt(0.5, 20), None, "a little slack is not a second press");
        assert_eq!(hands.wait(at(20)), Some(Duration::from_millis(370)));
        assert_eq!(hands.step(None, at(200)), None);
        assert_eq!(hands.step(None, at(390)), Some((Pad::Right, true)));
        assert_eq!(hands.step(None, at(500)), Some((Pad::Right, true)));
        hands.left.x = 0.1;
        assert_eq!(hands.sticks_moved(at(510)), None);
        assert_eq!(hands.wait(at(510)), None, "nothing held, nothing to wake up for");
        hands.left.y = -0.9;
        assert_eq!(hands.sticks_moved(at(520)), Some((Pad::Down, false)));
    }

    #[test]
    fn the_right_stick_is_a_stick_of_its_own() {
        let mut hands = Hands::default();
        let now = Instant::now();
        hands.right.y = 0.9;
        assert_eq!(hands.sticks_moved(now), Some((Pad::LookUp, false)));
        hands.left.x = -0.9;
        assert_eq!(hands.sticks_moved(now), Some((Pad::Left, false)));
        hands.right.y = 0.0;
        assert_eq!(hands.sticks_moved(now), None);
        assert_eq!(hands.held.map(|h| h.0), Some(Pad::Left), "the other one is still held");
    }
}
