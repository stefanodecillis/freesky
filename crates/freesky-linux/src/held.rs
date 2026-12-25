//! What FreeSky is holding down, so that it can always let go.

use crate::{
    error::Result,
    keys::{self, Stroke},
};

#[derive(Default)]
pub struct Held {
    /// The name a key was pressed by, and the code it was. The layout may change in between.
    keys: Vec<(String, Vec<u32>)>,
    buttons: Vec<u32>,
}

impl Held {
    /// The codes to send for a key going down or up, in order.
    pub fn key(&mut self, name: &str, down: bool, find: impl FnOnce() -> Result<Stroke>) -> Result<Vec<u32>> {
        let position = self.keys.iter().position(|(held, _)| held == name);
        match (down, position) {
            (true, None) => {
                let mut codes: Vec<u32> = find()?.codes().collect();
                // `shift` and then `?` must not press Shift twice.
                codes.retain(|code| !self.codes().any(|held| held == *code));
                self.keys.push((name.to_owned(), codes.clone()));
                Ok(codes)
            }
            (false, Some(position)) => {
                let (_, mut codes) = self.keys.remove(position);
                codes.reverse();
                Ok(codes)
            }
            // Already in the wanted state.
            _ => Ok(Vec::new()),
        }
    }

    pub fn button(&mut self, code: u32, down: bool) {
        self.buttons.retain(|held| *held != code);
        if down {
            self.buttons.push(code);
        }
    }

    pub fn modifiers(&self) -> u32 {
        self.codes().fold(0, |mask, code| mask | keys::modifier(code))
    }

    /// Everything still down, in the order to release it: keys, then buttons.
    pub fn take(&mut self) -> (Vec<u32>, Vec<u32>) {
        let codes = self.keys.drain(..).flat_map(|(_, codes)| codes).rev().collect();
        (codes, std::mem::take(&mut self.buttons))
    }

    fn codes(&self) -> impl Iterator<Item = u32> {
        self.keys.iter().flat_map(|(_, codes)| codes.iter().copied())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::{KEY_LEFTCTRL, KEY_LEFTSHIFT, MOD_CTRL, MOD_SHIFT};

    fn press(held: &mut Held, name: &str, stroke: Stroke) -> Vec<u32> {
        held.key(name, true, || Ok(stroke)).unwrap()
    }

    #[test]
    fn everything_pressed_is_released_in_reverse() {
        let mut held = Held::default();
        press(&mut held, "ctrl", Stroke::plain(KEY_LEFTCTRL));
        assert_eq!(press(&mut held, "+", Stroke { code: 13, shift: true, altgr: false }), [KEY_LEFTSHIFT, 13]);
        assert_eq!(held.modifiers(), MOD_CTRL | MOD_SHIFT);
        held.button(0x110, true);
        assert_eq!(held.take(), (vec![13, KEY_LEFTSHIFT, KEY_LEFTCTRL], vec![0x110]));
        assert_eq!(held.take(), (vec![], vec![]));
        assert_eq!(held.modifiers(), 0);
    }

    #[test]
    fn a_modifier_is_not_pressed_twice() {
        let mut held = Held::default();
        press(&mut held, "shift", Stroke::plain(KEY_LEFTSHIFT));
        assert_eq!(press(&mut held, "?", Stroke { code: 53, shift: true, altgr: false }), [53]);
        assert_eq!(held.key("?", false, || unreachable!()).unwrap(), [53]);
        assert_eq!(held.modifiers(), MOD_SHIFT, "the user's own Shift stays down");
    }

    #[test]
    fn repeated_and_unmatched_events_do_nothing() {
        let mut held = Held::default();
        assert_eq!(press(&mut held, "a", Stroke::plain(30)), [30]);
        assert_eq!(press(&mut held, "a", Stroke::plain(30)), [0u32; 0]);
        assert_eq!(held.key("b", false, || unreachable!()).unwrap(), [0u32; 0]);
    }
}
