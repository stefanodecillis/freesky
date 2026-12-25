//! Key names, key codes, and the keymap FreeSky types with on wlroots.

use std::collections::HashMap;

use xkbcommon::xkb;

/// Linux input event codes (`linux/input-event-codes.h`).
pub const KEY_ENTER: u32 = 28;
pub const KEY_LEFTCTRL: u32 = 29;
pub const KEY_LEFTSHIFT: u32 = 42;
pub const KEY_LEFTALT: u32 = 56;
pub const KEY_CAPSLOCK: u32 = 58;
pub const KEY_TAB: u32 = 15;
pub const KEY_RIGHTALT: u32 = 100;
pub const KEY_LEFTMETA: u32 = 125;
pub const KEY_ESC: u32 = 1;

/// XKB key codes are evdev codes plus this.
pub const XKB_OFFSET: u32 = 8;

/// Real modifier bits, in the order X11 fixed them.
pub const MOD_SHIFT: u32 = 1;
pub const MOD_LOCK: u32 = 1 << 1;
pub const MOD_CTRL: u32 = 1 << 2;
pub const MOD_ALT: u32 = 1 << 3;
pub const MOD_SUPER: u32 = 1 << 6;

/// A key and the modifiers that must be down for it to give the wanted character.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Stroke {
    pub code: u32,
    pub shift: bool,
    pub altgr: bool,
}

impl Stroke {
    pub const fn plain(code: u32) -> Self {
        Self { code, shift: false, altgr: false }
    }

    /// Everything to press, in order. Released in reverse.
    pub fn codes(self) -> impl DoubleEndedIterator<Item = u32> {
        let modifiers = [(self.shift, KEY_LEFTSHIFT), (self.altgr, KEY_RIGHTALT)];
        modifiers.into_iter().filter(|(on, _)| *on).map(|(_, code)| code).chain([self.code])
    }
}

/// Position of a key that has a name. These do not move between layouts.
pub fn named(key: &str) -> Option<u32> {
    Some(match key {
        "mod" | "ctrl" => KEY_LEFTCTRL,
        "alt" => KEY_LEFTALT,
        "shift" => KEY_LEFTSHIFT,
        "super" => KEY_LEFTMETA,
        "enter" => KEY_ENTER,
        "tab" => KEY_TAB,
        "escape" => KEY_ESC,
        "space" | " " => 57,
        "backspace" => 14,
        "delete" => 111,
        "insert" => 110,
        "up" => 103,
        "down" => 108,
        "left" => 105,
        "right" => 106,
        "home" => 102,
        "end" => 107,
        "page_up" => 104,
        "page_down" => 109,
        "caps_lock" => KEY_CAPSLOCK,
        "print_screen" => 99,
        "menu" => 127,
        "f11" => 87,
        "f12" => 88,
        _ => {
            let n: u32 = key.strip_prefix('f')?.parse().ok()?;
            return (1..=10).contains(&n).then_some(58 + n);
        }
    })
}

/// The modifier bit a key code holds down.
pub fn modifier(code: u32) -> u32 {
    match code {
        KEY_LEFTSHIFT => MOD_SHIFT,
        KEY_LEFTCTRL => MOD_CTRL,
        KEY_LEFTALT => MOD_ALT,
        KEY_LEFTMETA => MOD_SUPER,
        _ => 0,
    }
}

/// The character keys of a US keyboard: code, plain, shifted. FreeSky's own keymap
/// keeps this arrangement because many applications match shortcuts by position.
const US: &[(u32, char, char)] = &[
    (2, '1', '!'),
    (3, '2', '@'),
    (4, '3', '#'),
    (5, '4', '$'),
    (6, '5', '%'),
    (7, '6', '^'),
    (8, '7', '&'),
    (9, '8', '*'),
    (10, '9', '('),
    (11, '0', ')'),
    (12, '-', '_'),
    (13, '=', '+'),
    (16, 'q', 'Q'),
    (17, 'w', 'W'),
    (18, 'e', 'E'),
    (19, 'r', 'R'),
    (20, 't', 'T'),
    (21, 'y', 'Y'),
    (22, 'u', 'U'),
    (23, 'i', 'I'),
    (24, 'o', 'O'),
    (25, 'p', 'P'),
    (26, '[', '{'),
    (27, ']', '}'),
    (30, 'a', 'A'),
    (31, 's', 'S'),
    (32, 'd', 'D'),
    (33, 'f', 'F'),
    (34, 'g', 'G'),
    (35, 'h', 'H'),
    (36, 'j', 'J'),
    (37, 'k', 'K'),
    (38, 'l', 'L'),
    (39, ';', ':'),
    (40, '\'', '"'),
    (41, '`', '~'),
    (43, '\\', '|'),
    (44, 'z', 'Z'),
    (45, 'x', 'X'),
    (46, 'c', 'C'),
    (47, 'v', 'V'),
    (48, 'b', 'B'),
    (49, 'n', 'N'),
    (50, 'm', 'M'),
    (51, ',', '<'),
    (52, '.', '>'),
    (53, '/', '?'),
    (57, ' ', ' '),
];

/// Where a character sits on a US keyboard, or on every keyboard for controls.
pub fn us(ch: char) -> Option<Stroke> {
    match ch {
        '\n' | '\r' => return Some(Stroke::plain(KEY_ENTER)),
        '\t' => return Some(Stroke::plain(KEY_TAB)),
        _ => {}
    }
    US.iter().find_map(|&(code, plain, shifted)| {
        if plain == ch {
            Some(Stroke::plain(code))
        } else {
            (shifted == ch).then_some(Stroke { code, shift: true, altgr: false })
        }
    })
}

/// A grapheme as single characters, with the line endings of every system as one Enter.
pub fn characters(grapheme: &str) -> Vec<char> {
    grapheme.replace("\r\n", "\n").chars().collect()
}

/// `C` in a shortcut means the C key: Shift has to be asked for by name.
pub fn shortcut_char(key: &str) -> Option<char> {
    let mut chars = key.chars();
    let ch = chars.next()?;
    (chars.next().is_none() && !ch.is_control()).then(|| ch.to_ascii_lowercase())
}

const NAMED_SYMS: &[(u32, &str)] = &[
    (KEY_ESC, "Escape"),
    (14, "BackSpace"),
    (KEY_TAB, "Tab, ISO_Left_Tab"),
    (KEY_ENTER, "Return"),
    (KEY_LEFTCTRL, "Control_L"),
    (KEY_LEFTSHIFT, "Shift_L"),
    (KEY_LEFTALT, "Alt_L"),
    (KEY_CAPSLOCK, "Caps_Lock"),
    (87, "F11"),
    (88, "F12"),
    (99, "Print"),
    (102, "Home"),
    (103, "Up"),
    (104, "Prior"),
    (105, "Left"),
    (106, "Right"),
    (107, "End"),
    (108, "Down"),
    (109, "Next"),
    (110, "Insert"),
    (111, "Delete"),
    (KEY_LEFTMETA, "Super_L"),
    (127, "Menu"),
];

/// Likely enough to have ready, so that ordinary European text never needs a new keymap.
const PRELOADED: &str = "àáâãäåæçèéêëìíîïñòóôõöøùúûüýÿßœÀÁÂÃÄÅÆÇÈÉÊËÌÍÎÏÑÒÓÔÕÖØÙÚÛÜ€£¥°§«»…–—‘’“”•·×¿¡";

/// Codes no US keyboard uses. X11 programs cannot see codes above 247.
fn spare_codes() -> impl Iterator<Item = u32> {
    (183..=247).chain(130..=182)
}

/// FreeSky's keyboard on compositors that let a client bring its own keymap: a US
/// board, plus spare keys that are given whatever character is needed next.
pub struct Keymap {
    slots: Vec<Slot>,
    clock: u64,
}

struct Slot {
    code: u32,
    ch: Option<char>,
    used: u64,
}

impl Default for Keymap {
    fn default() -> Self {
        let mut chars = PRELOADED.chars();
        Self { slots: spare_codes().map(|code| Slot { code, ch: chars.next(), used: 0 }).collect(), clock: 0 }
    }
}

impl Keymap {
    /// How to type `ch`, and whether the keymap had to change for it.
    pub fn stroke(&mut self, ch: char) -> (Stroke, bool) {
        if let Some(stroke) = us(ch) {
            return (stroke, false);
        }
        self.clock += 1;
        let clock = self.clock;
        if let Some(slot) = self.slots.iter_mut().find(|slot| slot.ch == Some(ch)) {
            slot.used = clock;
            return (Stroke::plain(slot.code), false);
        }
        // Reusing the key that has been idle longest leaves slow X11 clients the most
        // time to have finished with its old meaning.
        let slot =
            self.slots.iter_mut().min_by_key(|slot| (slot.ch.is_some(), slot.used)).expect("there are spare keys");
        (slot.ch, slot.used) = (Some(ch), clock);
        (Stroke::plain(slot.code), true)
    }

    /// The keymap in XKB text form, compiled once to be sure every client can read it.
    pub fn text(&self) -> Option<String> {
        let mut codes = String::new();
        let mut symbols = String::new();
        let mut key = |code: u32, syms: &str| {
            codes += &format!("<K{code}> = {};\n", code + XKB_OFFSET);
            symbols += &format!("key <K{code}> {{ [ {syms} ] }};\n");
        };
        for &(code, syms) in NAMED_SYMS {
            key(code, syms);
        }
        for n in 1..=10 {
            key(58 + n, &format!("F{n}"));
        }
        for &(code, plain, shifted) in US {
            key(code, &format!("{}, {}", sym(plain), sym(shifted)));
        }
        for slot in &self.slots {
            key(slot.code, &slot.ch.map_or("NoSymbol".into(), sym));
        }
        let source = format!(
            "xkb_keymap {{\n\
             xkb_keycodes \"freesky\" {{ minimum = 8; maximum = 255;\n{codes}}};\n\
             xkb_types \"freesky\" {{ include \"complete\" }};\n\
             xkb_compat \"freesky\" {{ include \"complete\" }};\n\
             xkb_symbols \"freesky\" {{\n{symbols}\
             modifier_map Shift {{ <K{KEY_LEFTSHIFT}> }};\n\
             modifier_map Lock {{ <K{KEY_CAPSLOCK}> }};\n\
             modifier_map Control {{ <K{KEY_LEFTCTRL}> }};\n\
             modifier_map Mod1 {{ <K{KEY_LEFTALT}> }};\n\
             modifier_map Mod4 {{ <K{KEY_LEFTMETA}> }};\n\
             }};\n}};\n"
        );
        compile(&source).map(|keymap| keymap.get_as_string(xkb::KEYMAP_FORMAT_TEXT_V1))
    }
}

fn sym(ch: char) -> String {
    format!("{:#x}", xkb::utf32_to_keysym(ch.into()).raw())
}

fn compile(source: &str) -> Option<xkb::Keymap> {
    xkb::Keymap::new_from_string(
        &quiet_context(),
        source.to_owned(),
        xkb::KEYMAP_FORMAT_TEXT_V1,
        xkb::KEYMAP_COMPILE_NO_FLAGS,
    )
}

/// libxkbcommon prints to stderr by default, and some messages quote the keymap.
fn quiet_context() -> xkb::Context {
    let mut context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
    context.set_log_level(xkb::LogLevel::Critical);
    context
}

/// The user's own keyboard layouts, for desktops where FreeSky has to use them.
pub struct UserLayout {
    groups: Vec<Group>,
}

struct Group {
    name: String,
    /// The plainest way to type each character, with Caps Lock off and on.
    strokes: [HashMap<char, Stroke>; 2],
}

impl UserLayout {
    pub fn parse(text: &str) -> Option<Self> {
        Some(Self::from_keymap(&compile(text)?))
    }

    fn from_keymap(keymap: &xkb::Keymap) -> Self {
        let groups = (0..keymap.num_layouts()).map(|group| Group {
            name: keymap.layout_get_name(group).to_owned(),
            strokes: [strokes(keymap, group, false), strokes(keymap, group, true)],
        });
        Self { groups: groups.collect() }
    }

    pub fn group_count(&self) -> u32 {
        self.groups.len() as u32
    }

    /// The position in this keymap of a layout given by its XKB names, `it` or `us`+`intl`.
    pub fn group_of(&self, layout: &str, variant: &str) -> Option<u32> {
        let flags = xkb::KEYMAP_COMPILE_NO_FLAGS;
        let alone = xkb::Keymap::new_from_names(&quiet_context(), "", "", layout, variant, None, flags)?;
        self.groups.iter().position(|group| group.name == alone.layout_get_name(0)).map(|index| index as u32)
    }

    /// How to type `ch`. With `group` unknown, only an answer that is right for every
    /// layout counts. `caps` is the state of the user's Caps Lock.
    pub fn stroke(&self, ch: char, group: Option<u32>, caps: bool) -> Option<Stroke> {
        if matches!(ch, '\n' | '\r' | '\t') {
            return us(ch);
        }
        let typed_in = |group: &Group| group.strokes[usize::from(caps)].get(&ch).copied();
        match group {
            Some(group) => typed_in(self.groups.get(group as usize)?),
            None => {
                let first = typed_in(self.groups.first()?)?;
                self.groups.iter().all(|group| typed_in(group) == Some(first)).then_some(first)
            }
        }
    }

    /// Finds a key for a shortcut. On a Cyrillic or Greek layout applications look up
    /// the Latin letter in the other layouts, and by position after that.
    pub fn shortcut(&self, ch: char, group: Option<u32>) -> Option<Stroke> {
        (group.into_iter().chain(0..self.group_count()))
            .find_map(|group| self.stroke(ch, Some(group), false))
            .or_else(|| us(ch))
    }
}

fn strokes(keymap: &xkb::Keymap, group: u32, caps: bool) -> HashMap<char, Stroke> {
    let bit = |name: &str| match keymap.mod_get_index(name) {
        xkb::MOD_INVALID => 0,
        index => 1u32 << index,
    };
    let (with_shift, with_altgr) = (bit(xkb::MOD_NAME_SHIFT), bit(xkb::MOD_NAME_ISO_LEVEL3_SHIFT));
    let locked = if caps { bit(xkb::MOD_NAME_CAPS) } else { 0 };
    let mut state = xkb::State::new(keymap);
    let mut found = HashMap::new();
    for (shift, altgr) in [(false, false), (true, false), (false, true), (true, true)] {
        let held = if shift { with_shift } else { 0 } | if altgr { with_altgr } else { 0 };
        state.update_mask(held, 0, locked, 0, 0, group);
        // Not the keypad: it has digits too, but only while Num Lock is on.
        for code in (1..=53).chain([57, 86]) {
            let sym = state.key_get_one_sym((code + XKB_OFFSET).into());
            if let Some(ch) = char::from_u32(xkb::keysym_to_utf32(sym)).filter(|ch| !ch.is_control()) {
                found.entry(ch).or_insert(Stroke { code, shift, altgr });
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use freesky_api::platform::KEY_NAMES;

    /// Types through a compiled keymap the way a client would.
    fn typed(text: &str, stroke: Stroke) -> String {
        let keymap = compile(text).expect("the keymap compiles");
        let mut state = xkb::State::new(&keymap);
        state.update_mask(if stroke.shift { MOD_SHIFT } else { 0 }, 0, 0, 0, 0, 0);
        state.key_get_utf8((stroke.code + XKB_OFFSET).into())
    }

    fn layout(names: &str, variants: &str) -> UserLayout {
        let context = quiet_context();
        let keymap =
            xkb::Keymap::new_from_names(&context, "", "", names, variants, None, xkb::KEYMAP_COMPILE_NO_FLAGS).unwrap();
        UserLayout::from_keymap(&keymap)
    }

    #[test]
    fn every_named_key_has_a_position() {
        for name in KEY_NAMES {
            assert!(named(name).is_some(), "{name}");
        }
        assert_eq!(named("f1"), Some(59));
        assert_eq!(named("f13"), None);
        assert_eq!(named("f"), None);
    }

    #[test]
    fn any_character_can_be_typed() {
        let mut keymap = Keymap::default();
        for ch in "aZ9 ~\"\\é€你好🙂ßЖ".chars() {
            let (stroke, _) = keymap.stroke(ch);
            assert_eq!(typed(&keymap.text().unwrap(), stroke), ch.to_string());
        }
    }

    #[test]
    fn european_text_never_changes_the_keymap() {
        let mut keymap = Keymap::default();
        assert!("Perché 100€? “Größe” ça où ñandú".chars().all(|ch| !keymap.stroke(ch).1));
        assert!(keymap.stroke('你').1);
        assert!(!keymap.stroke('你').1);
    }

    #[test]
    fn spare_keys_are_reused_oldest_first() {
        let mut keymap = Keymap::default();
        let spare = spare_codes().count() as u32;
        let first = keymap.stroke('\u{4e00}').0;
        for n in 1..spare {
            keymap.stroke(char::from_u32(0x4e00 + n).unwrap());
        }
        assert_eq!(keymap.stroke('\u{4e00}'), (first, false), "still there after filling every spare key");
        assert_ne!(keymap.stroke('\u{5e00}').0, first, "and safe because it was used last");
        assert!(keymap.text().is_some());
    }

    #[test]
    fn modifiers_reach_applications() {
        let compiled = compile(&Keymap::default().text().unwrap()).unwrap();
        for (code, bit) in
            [(KEY_LEFTSHIFT, MOD_SHIFT), (KEY_LEFTCTRL, MOD_CTRL), (KEY_LEFTALT, MOD_ALT), (KEY_LEFTMETA, MOD_SUPER)]
        {
            let mut state = xkb::State::new(&compiled);
            state.update_key((code + XKB_OFFSET).into(), xkb::KeyDirection::Down);
            assert_eq!(state.serialize_mods(xkb::STATE_MODS_DEPRESSED) & 0xff, bit, "{code}");
            assert_eq!(modifier(code), bit);
        }
    }

    #[test]
    fn strokes_follow_the_users_layout() {
        let us = layout("us", "");
        assert_eq!(us.stroke('a', Some(0), false), Some(Stroke::plain(30)));
        assert_eq!(us.stroke('é', Some(0), false), None);
        let it = layout("it", "");
        assert_eq!(it.stroke('é', Some(0), false), Some(Stroke { code: 26, shift: true, altgr: false }));
        assert_eq!(it.stroke('€', Some(0), false), Some(Stroke { code: 18, shift: false, altgr: true }));
        assert_eq!(it.stroke('{', Some(0), false), Some(Stroke { code: 8, shift: false, altgr: true }));
    }

    #[test]
    fn caps_lock_does_not_invert_text() {
        let us = layout("us", "");
        assert_eq!(us.stroke('a', Some(0), true), Some(Stroke { code: 30, shift: true, altgr: false }));
        assert_eq!(us.stroke('A', Some(0), true), Some(Stroke::plain(30)));
        assert_eq!(us.stroke('1', Some(0), true), Some(Stroke::plain(2)));
    }

    #[test]
    fn an_unknown_active_layout_only_allows_common_keys() {
        let both = layout("us,it", ",");
        assert_eq!(both.stroke('a', None, false), Some(Stroke::plain(30)));
        assert_eq!(both.stroke('/', None, false), None, "another key on each layout");
        assert_eq!(both.stroke('/', Some(1), false), Some(Stroke { code: 8, shift: true, altgr: false }));
        assert_eq!(both.group_of("it", ""), Some(1));
        assert_eq!(both.group_of("fr", ""), None);
    }

    #[test]
    fn shortcuts_work_on_non_latin_layouts() {
        assert_eq!(layout("ru,us", ",").shortcut('c', Some(0)), Some(Stroke::plain(46)));
        assert_eq!(layout("ru", "").shortcut('c', Some(0)), Some(Stroke::plain(46)));
        assert_eq!(shortcut_char("C"), Some('c'));
        assert_eq!(shortcut_char("ctrl"), None);
    }
}
