//! Keys as a page hears of them.

pub const ALT: u8 = 1;
pub const CONTROL: u8 = 2;
pub const SUPER: u8 = 4;
pub const SHIFT: u8 = 8;

/// With Control these open something of the browser's own that no picture of the page shows.
pub const OF_THE_BROWSER: &[&str] =
    &["d", "e", "f", "g", "h", "j", "k", "n", "o", "p", "q", "s", "u", "tab", "0", "+", "-", "="];

#[derive(Debug, PartialEq)]
pub struct Key {
    pub key: String,
    pub code: String,
    /// The number Windows has for it, which pages still ask for.
    pub number: u32,
    /// What it writes.
    pub text: Option<String>,
}

pub fn modifier(name: &str) -> Option<u8> {
    Some(match name {
        "mod" | "ctrl" => CONTROL,
        "alt" => ALT,
        "shift" => SHIFT,
        "super" => SUPER,
        _ => return None,
    })
}

pub fn modifier_key(bit: u8) -> (&'static str, &'static str, u32) {
    match bit {
        ALT => ("Alt", "AltLeft", 18),
        CONTROL => ("Control", "ControlLeft", 17),
        SUPER => ("Meta", "MetaLeft", 91),
        _ => ("Shift", "ShiftLeft", 16),
    }
}

/// `None` for a key that a page has no use for.
pub fn key(name: &str, held: u8) -> Option<Key> {
    let named = |key: &str, number: u32, text: Option<&str>| {
        Some(Key { key: key.into(), code: key.into(), number, text: text.map(str::to_owned) })
    };
    let writes = |text: &'static str| (held & !SHIFT == 0).then_some(text);
    match name {
        "enter" => named("Enter", 13, writes("\r")),
        "tab" => named("Tab", 9, None),
        "escape" => named("Escape", 27, None),
        "space" => {
            Some(Key { key: " ".into(), code: "Space".into(), number: 32, text: writes(" ").map(str::to_owned) })
        }
        "backspace" => named("Backspace", 8, None),
        "delete" => named("Delete", 46, None),
        "insert" => named("Insert", 45, None),
        "up" => named("ArrowUp", 38, None),
        "down" => named("ArrowDown", 40, None),
        "left" => named("ArrowLeft", 37, None),
        "right" => named("ArrowRight", 39, None),
        "home" => named("Home", 36, None),
        "end" => named("End", 35, None),
        "page_up" => named("PageUp", 33, None),
        "page_down" => named("PageDown", 34, None),
        _ => {
            if let Some(n) = name.strip_prefix('f').and_then(|n| n.parse::<u32>().ok()).filter(|n| (1..=12).contains(n))
            {
                return named(&format!("F{n}"), 111 + n, None);
            }
            let mut chars = name.chars();
            let ch = chars.next().filter(|_| chars.next().is_none())?;
            let ch = if held & SHIFT != 0 { ch.to_uppercase().next().unwrap_or(ch) } else { ch };
            let mut key = character(ch);
            key.text = key.text.filter(|_| held & !SHIFT == 0);
            Some(key)
        }
    }
}

fn character(ch: char) -> Key {
    let (code, number) = match ch {
        'a'..='z' | 'A'..='Z' => (format!("Key{}", ch.to_ascii_uppercase()), u32::from(ch.to_ascii_uppercase())),
        '0'..='9' => (format!("Digit{ch}"), u32::from(ch)),
        ' ' => ("Space".into(), 32),
        _ => (String::new(), 0),
    };
    Key { key: ch.into(), code, number, text: Some(ch.into()) }
}

/// One grapheme as a key, if there is one for it. Everything else goes in as text. A list only listens to keys.
pub fn typed(grapheme: &str, in_list: bool) -> Option<Key> {
    let mut chars = grapheme.chars();
    let ch = chars.next().filter(|_| chars.next().is_none())?;
    match ch {
        '\n' | '\r' => key("enter", 0),
        '\t' => key("tab", 0),
        _ => (ch.is_ascii_graphic() || ch == ' ' || in_list).then(|| character(ch)),
    }
}

/// What the address bar makes of what is typed there. Scripts are not an address.
pub fn destination(typed: &str) -> Option<String> {
    let typed = typed.trim();
    if typed.is_empty() {
        return None;
    }
    let has_scheme = ["http://", "https://", "file://", "about:", "chrome://"]
        .iter()
        .any(|scheme| typed.get(..scheme.len()).is_some_and(|start| start.eq_ignore_ascii_case(scheme)));
    if has_scheme {
        return Some(typed.into());
    }
    let host = typed.split(['/', '?', '#']).next().unwrap_or_default();
    let name = host.split(':').next().unwrap_or_default();
    let is_host = !name.is_empty()
        && !typed.contains(char::is_whitespace)
        && name.chars().all(|ch| ch.is_alphanumeric() || ['-', '.'].contains(&ch));
    let is_local = name == "localhost" || name.parse::<std::net::Ipv4Addr>().is_ok();
    let has_port = host.split_once(':').is_some_and(|(_, port)| !port.is_empty() && port.parse::<u16>().is_ok());
    if is_host && (is_local || has_port) {
        return Some(format!("http://{typed}"));
    }
    let ending = name.rsplit_once('.').map(|(_, ending)| ending);
    if is_host && ending.is_some_and(|ending| ending.chars().count() >= 2 && !ending.chars().any(char::is_numeric)) {
        return Some(format!("https://{typed}"));
    }
    let words: String = typed.bytes().fold(String::new(), |mut words, byte| {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => words.push(byte.into()),
            b' ' => words.push('+'),
            _ => words.push_str(&format!("%{byte:02X}")),
        }
        words
    });
    Some(format!("https://www.google.com/search?q={words}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_address_bar_tells_addresses_from_searches() {
        let to = |typed: &str| destination(typed).unwrap_or_default();
        assert_eq!(to("example.org/a b"), "https://www.google.com/search?q=example.org%2Fa+b");
        assert_eq!(to(" example.org/a?b=c "), "https://example.org/a?b=c");
        assert_eq!(to("https://example.org"), "https://example.org");
        assert_eq!(
            (to("localhost:3000/x"), to("192.168.1.1")),
            ("http://localhost:3000/x".into(), "http://192.168.1.1".into())
        );
        assert_eq!(to("weather zürich"), "https://www.google.com/search?q=weather+z%C3%BCrich");
        assert_eq!(to("3.14"), "https://www.google.com/search?q=3.14");
        assert_eq!(to("javascript:alert(1)"), "https://www.google.com/search?q=javascript%3Aalert%281%29");
        assert_eq!(destination("  "), None);
    }

    #[test]
    fn keys_are_what_a_page_expects() {
        let named = |name: &str, held: u8| key(name, held).map(|key| (key.key, key.code, key.number, key.text));
        assert_eq!(named("enter", 0), Some(("Enter".into(), "Enter".into(), 13, Some("\r".into()))));
        assert_eq!(named("a", CONTROL), Some(("a".into(), "KeyA".into(), 65, None)));
        assert_eq!(named("a", SHIFT), Some(("A".into(), "KeyA".into(), 65, Some("A".into()))));
        assert_eq!(named("f5", 0), Some(("F5".into(), "F5".into(), 116, None)));
        assert_eq!((named("caps_lock", 0), named("menu", 0)), (None, None));
        assert_eq!(typed("a", false).unwrap().code, "KeyA");
        assert_eq!((typed("€", false), typed("👩‍💻", false)), (None, None));
        assert!(typed("é", true).is_some(), "a list has nothing else to go by");
        assert_eq!(modifier("mod"), Some(CONTROL));
    }
}
