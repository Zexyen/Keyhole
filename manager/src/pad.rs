//! Controller input. It moves egui's keyboard focus, so everything the keyboard reaches works.
use eframe::egui::{Context, FocusDirection};
use gilrs::{Axis, Button, EventType, Gamepad, Gilrs};
use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::{Duration, Instant};

pub enum Pad {
    Move(FocusDirection),
    Select,
    Back,
}

fn direction(p: &Gamepad) -> Option<FocusDirection> {
    let stick = |axis, sign: f32| p.value(axis) * sign > 0.5;
    if p.is_pressed(Button::DPadUp) || stick(Axis::LeftStickY, 1.0) {
        Some(FocusDirection::Up)
    } else if p.is_pressed(Button::DPadDown) || stick(Axis::LeftStickY, -1.0) {
        Some(FocusDirection::Down)
    } else if p.is_pressed(Button::DPadLeft) || stick(Axis::LeftStickX, -1.0) {
        Some(FocusDirection::Left)
    } else if p.is_pressed(Button::DPadRight) || stick(Axis::LeftStickX, 1.0) {
        Some(FocusDirection::Right)
    } else {
        None
    }
}

/// Listens on its own thread, because the window sleeps until something wakes it.
pub fn listen(ctx: Context) -> Receiver<Pad> {
    let (tx, rx) = channel();
    thread::spawn(move || {
        let Ok(mut gilrs) = Gilrs::new() else { return };
        // The direction being held, and when it repeats.
        let mut held: Option<(FocusDirection, Instant)> = None;
        loop {
            let wait = held.map(|(_, at)| at.saturating_duration_since(Instant::now()));
            let button = match gilrs.next_event_blocking(wait).map(|e| e.event) {
                Some(EventType::ButtonPressed(Button::South, _)) => Some(Pad::Select),
                Some(EventType::ButtonPressed(Button::East, _)) => Some(Pad::Back),
                _ => None,
            };
            let now = Instant::now();
            let dir = gilrs.gamepads().find_map(|(_, p)| direction(&p));
            let step = match (dir, held) {
                (Some(d), Some((h, at))) if d == h => (now >= at).then_some((d, 120)),
                (Some(d), _) => Some((d, 400)),
                (None, _) => {
                    held = None;
                    None
                }
            };
            if let Some((d, ms)) = step {
                held = Some((d, now + Duration::from_millis(ms)));
            }
            // Presses meant for the game must not reach a manager left open behind it.
            if !ctx.input(|i| i.raw.focused) {
                continue;
            }
            for p in button.into_iter().chain(step.map(|(d, _)| Pad::Move(d))) {
                if tx.send(p).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
        }
    });
    rx
}
