//! Turns the state of a controller into presses.

// The bits XInput has them in.
pub const UP: u16 = 0x1;
pub const DOWN: u16 = 0x2;
pub const LEFT: u16 = 0x4;
pub const RIGHT: u16 = 0x8;
const A: u16 = 0x1000;
const B: u16 = 0x2000;
const X: u16 = 0x4000;
const SIDE: u16 = LEFT | RIGHT;
const MOVE: u16 = UP | DOWN | SIDE;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Press {
    Up,
    Down,
    Left,
    Right,
    /// The buttons by their place, as the settings say which one confirms.
    Bottom,
    Side,
    Settings,
}

pub struct Pad {
    held: u16,
    /// When a held direction counts again.
    repeat: u64,
}

impl Pad {
    pub const fn new() -> Self {
        // Everything counts as held, as the button that closed a game can still be down when the menu opens.
        Self { held: !0, repeat: 0 }
    }

    pub fn press(&mut self, now: u16, ms: u64) -> Option<Press> {
        let new = now & !self.held;
        self.held = now;
        let button = [(A, Press::Bottom), (B, Press::Side), (X, Press::Settings)].into_iter().find(|b| new & b.0 != 0);
        if let Some((_, press)) = button {
            return Some(press);
        }
        if now & MOVE == 0 || new & MOVE == 0 && ms < self.repeat {
            return None;
        }
        // Brightness has a hundred steps, so left and right repeat faster.
        let again = if now & SIDE != 0 { 40 } else { 120 };
        self.repeat = ms + if new & MOVE != 0 { 400 } else { again };
        let directions = [(UP, Press::Up), (DOWN, Press::Down), (LEFT, Press::Left), (RIGHT, Press::Right)];
        directions.into_iter().find(|d| now & d.0 != 0).map(|d| d.1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_press_counts_once_and_a_held_direction_repeats() {
        let mut pad = Pad::new();
        assert_eq!(pad.press(A, 0), None, "still down from the game");
        assert_eq!(pad.press(0, 30), None);
        assert_eq!(pad.press(A, 60), Some(Press::Bottom));
        assert_eq!(pad.press(A, 90), None);
        assert_eq!(pad.press(B, 120), Some(Press::Side));
        for (direction, press, again) in [(DOWN, Press::Down, 120), (RIGHT, Press::Right, 40)] {
            assert_eq!(pad.press(direction, 1000), Some(press));
            assert_eq!(pad.press(direction, 1399), None);
            assert_eq!(pad.press(direction, 1400), Some(press));
            assert_eq!(pad.press(direction, 1399 + again), None);
            assert_eq!(pad.press(direction, 1400 + again), Some(press));
            assert_eq!(pad.press(0, 1600), None);
        }
        assert_eq!(pad.press(UP, 1610), Some(Press::Up), "a new press doesn't wait");
    }
}
