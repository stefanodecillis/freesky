//! The screen in words: what stands where, and which controls there are.
//!
//! Applications tell all of it in a few hundredths of a second. A model reads that quicker than a
//! picture, and exactly. It also stays in the history when pictures have long gone. Where an
//! application tells too little, the picture stays.

use freesky_api::{
    Rect,
    platform::{Element, GOES_ON_ABOVE, GOES_ON_BELOW},
};

use crate::consent::readable;

/// Every listing begins with it, so that the history can shorten old ones.
pub(crate) const HEAD: &str = "[The screen as text";
const SHORTENED: &str = "[An earlier screen, shortened]";
const BETWEEN: &str = " · ";
const LONGEST: usize = 14_000;
const LONGEST_OLD: usize = 1_200;
/// What belongs to the browser frame and not to the page.
const FRAME: &str = "New Tab|Close|Minimize|Maximize|Restore|Search tabs|Forward|Bookmark this tab|You|Chromium";

pub(crate) struct Listing {
    pub text: String,
    /// Number 1 is the first.
    pub controls: Vec<Element>,
    /// The active window tells too little to go by without a screenshot.
    pub needs_picture: bool,
}

/// A window one can see.
pub(crate) struct Seen {
    pub title: String,
    /// Where it can be clicked.
    pub area: Rect,
    pub elements: Vec<Element>,
    /// It takes up most of the screen, so it is no dialog in front of something else.
    pub large: bool,
    /// Terminals draw text grids that accessibility trees rarely describe reliably.
    pub terminal: bool,
}

/// `windows`: the active one first. `None` if none of them tells anything.
pub(crate) fn listing(windows: &[Seen]) -> Option<Listing> {
    let (mut text, mut controls, mut needs_picture) = (String::new(), Vec::new(), false);
    for (n, window) in windows.iter().enumerate() {
        let before = controls.len();
        let told = if window.terminal { None } else { of_one(&window.elements, window.area, &mut controls) };
        let count = controls.len() - before;
        // A small dialog, a sparse canvas, or an application without words needs a screenshot too.
        needs_picture |= n == 0 && (told.is_none() || count < 3 || (!window.large && count < 5));
        if n > 0 {
            text.push_str(&format!("\n\nBeside it, in the window \"{}\":\n", readable(&window.title)));
        }
        text.push_str(told.as_deref().unwrap_or("(what is in this window is only in a screenshot)"));
        if told.is_some() {
            for note in [GOES_ON_ABOVE, GOES_ON_BELOW] {
                if window.elements.iter().any(|e| e.name == note) {
                    text.push_str(&format!("\n{note}"));
                }
            }
        }
    }
    (!controls.is_empty()).then_some(Listing { text, controls, needs_picture })
}

pub(crate) fn is_text(element: &Element) -> bool {
    matches!(element.role.as_str(), "heading" | "label" | "text")
}

fn in_words(element: &Element, n: usize) -> String {
    // Password fields never expose their contents, even if a platform were to populate state.
    let state = (element.role != "password_field")
        .then_some(element.state.as_deref())
        .flatten()
        .map(|state| format!(" ({})", state.replace('\n', " ⏎ ")))
        .unwrap_or_default();
    let off = if element.enabled { "" } else { " (disabled)" };
    let keyboard = if element.focused { " (has the keyboard)" } else { "" };
    format!("[{n}] {} {}{state}{off}{keyboard}", element.role.replace('_', " "), readable(&element.name))
}

/// `None` if the application tells too little to go by.
fn of_one(elements: &[Element], area: Rect, controls: &mut Vec<Element>) -> Option<String> {
    let framed = |e: &Element| FRAME.split('|').any(|name| name == e.name);
    let there = |e: &&Element| e.bounds.is_some_and(|b| b.w >= 2.0 && b.h >= 2.0 && area.contains(b.center()));
    let writes = |e: &Element| {
        matches!(
            e.role.as_str(),
            "text_field" | "text_area" | "search_field" | "password_field" | "combo_box" | "spin_button"
        )
    };
    let all: Vec<&Element> = elements.iter().filter(there).filter(|e| !framed(e)).collect();
    let nameless = all.iter().filter(|e| !is_text(e) && !writes(e) && e.name.trim().is_empty()).count();
    let mut shown: Vec<&Element> = all.into_iter().filter(|e| writes(e) || !e.name.trim().is_empty()).collect();
    // The words on a control are often a text of their own.
    let named: Vec<(String, Rect)> =
        shown.iter().filter(|e| !is_text(e)).map(|e| (e.name.trim().to_string(), e.bounds.unwrap())).collect();
    shown.retain(|e| {
        !is_text(e)
            || !named.iter().any(|(name, b)| b.contains(e.bounds.unwrap().center()) && name.contains(e.name.trim()))
    });
    let known = shown.iter().filter(|e| !is_text(e)).count();
    if known == 0 || nameless > 6 * known || elements.iter().any(|e| e.role == "terminal") {
        return None;
    }
    let middle = |e: &Element| e.bounds.unwrap().center();
    shown.sort_by(|a, b| middle(a).y.total_cmp(&middle(b).y));
    let mut rows: Vec<Vec<&Element>> = Vec::new();
    for element in shown {
        match rows.last_mut() {
            Some(row) if (middle(row[0]).y - middle(element).y).abs() < 9.0 => row.push(element),
            _ => rows.push(vec![element]),
        }
    }
    let mut lines = Vec::new();
    for mut row in rows {
        row.sort_by(|a, b| a.bounds.unwrap().x.total_cmp(&b.bounds.unwrap().x));
        let mut words: Vec<String> = Vec::new();
        for element in row {
            let text = if is_text(element) {
                element.name.split_whitespace().collect::<Vec<_>>().join(" ")
            } else {
                controls.push(element.clone());
                in_words(element, controls.len())
            };
            if words.last() != Some(&text) {
                words.push(text);
            }
        }
        lines.push(words.join(BETWEEN));
    }
    if nameless > 2 {
        lines.push(format!("({nameless} more controls have no name and are only in a screenshot)"));
    }
    let mut text = lines.join("\n");
    if text.len() > LONGEST {
        let end = (0..=LONGEST).rev().find(|at| text.is_char_boundary(*at)).unwrap_or(0);
        text.truncate(end);
        text.push_str("\n… there is more");
    }
    Some(text)
}

/// What was written on a screen that is long gone, without what one could do there.
pub(crate) fn shortened(listing: &str) -> String {
    let (head, rest) = listing.split_once('\n').unwrap_or((listing, ""));
    let window = head
        .split_once("Active window: ")
        .or_else(|| head.split_once(", inside "))
        .map_or("", |(_, window)| window.trim_end_matches(']'));
    let plain = |piece: &str| match piece.strip_prefix('[').and_then(|p| p.split_once("] ")) {
        Some((n, rest)) if n.chars().all(|c| c.is_ascii_digit()) => {
            rest.split_once(' ').map_or(rest, |(_, name)| name).to_string()
        }
        _ => piece.to_string(),
    };
    let text: Vec<_> =
        rest.lines().map(|line| line.split(BETWEEN).map(plain).collect::<Vec<_>>().join(BETWEEN)).collect();
    let text: String = text.join("\n").chars().take(LONGEST_OLD).collect();
    format!("{SHORTENED} {window}\n{text}")
}

/// Whether the screen says that it is not ready.
pub(crate) fn is_loading(text: &str) -> bool {
    const WORDS: [&str; 9] = [
        "loading",
        "please wait",
        "one moment",
        "caricamento",
        "attendere",
        "wird geladen",
        "bitte warten",
        "cargando",
        "chargement",
    ];
    let text = text.to_lowercase();
    WORDS.iter().any(|word| text.contains(word))
}

/// Where a control of an earlier listing is by now.
pub(crate) fn again<'a>(known: &Element, now: &'a [Element]) -> Option<&'a Element> {
    let (b, same) = (known.bounds?, |e: &&Element| e.role == known.role && e.name == known.name && e.bounds.is_some());
    now.iter().filter(same).min_by_key(|e| e.bounds.unwrap().center().distance(b.center()) as i64)
}

/// Whether what one would hit at the middle of a control is something else that lies over it.
pub(crate) fn covers(there: &Element, wanted: &Element) -> bool {
    let (Some(a), Some(b)) = (there.bounds, wanted.bounds) else { return false };
    let same = there.name.trim() == wanted.name.trim() && there.role == wanted.role;
    // Part of it, such as the words on it, or what it is part of.
    let within = |small: &Rect, large: &Rect| {
        small.x >= large.x - 2.0
            && small.y >= large.y - 2.0
            && small.x + small.w <= large.x + large.w + 2.0
            && small.y + small.h <= large.y + large.h + 2.0
    };
    let page = matches!(
        there.role.as_str(),
        "document" | "web_area" | "window" | "group" | "scroll_area" | "table" | "list" | "outline" | "menu"
    );
    !same && !within(&a, &b) && !(page && within(&b, &a))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn element(role: &str, name: &str, x: f64, y: f64, state: Option<&str>) -> Element {
        let bounds = Some(Rect::new(x, y, 60.0, 20.0));
        Element {
            role: role.into(),
            name: name.into(),
            bounds,
            enabled: true,
            state: state.map(String::from),
            ..Element::default()
        }
    }

    fn seen(title: &str, elements: &[Element], large: bool, terminal: bool) -> Seen {
        Seen {
            title: title.into(),
            area: Rect::new(0.0, 0.0, 800.0, 600.0),
            elements: elements.to_vec(),
            large,
            terminal,
        }
    }

    #[test]
    fn what_stands_side_by_side_stays_side_by_side() {
        let all = [
            element("button", "Save", 10.0, 90.0, None),
            element("label", "Save", 12.0, 91.0, None),
            element("text_field", "City", 90.0, 30.0, Some("\"Bern\"")),
            element("label", "City", 10.0, 32.0, None),
            element("button", "Close", 700.0, 0.0, None),
            element("check_box", "News", 10.0, 60.0, Some("off")),
        ];
        let listing = super::listing(&[
            seen("Form", &all, false, false),
            seen("Form", &all[..2], false, false),
            seen("Form", &[], false, false),
        ])
        .unwrap();
        let form = "City · [1] text field City (\"Bern\")\n[2] check box News (off)\n[3] button Save";
        let beside = "Beside it, in the window \"Form\":\n";
        assert_eq!(
            listing.text,
            format!("{form}\n\n{beside}[4] button Save\n\n{beside}(what is in this window is only in a screenshot)")
        );
        assert_eq!(listing.controls[1].name, "News");
        assert!(listing.needs_picture, "three controls in a small window may be a dialog");
        let old = shortened(&format!("{HEAD} now. Active window: \"Form\"]\n{form}"));
        assert_eq!(old, "[An earlier screen, shortened] \"Form\"\nCity · field City (\"Bern\")\nbox News (off)\nSave");
        assert!(super::listing(&[seen("Form", &[], false, false)]).is_none());
    }

    #[test]
    fn auto_screenshot_triggers_for_terminals_sparse_dialogs_and_unnamed_controls() {
        let rich = [
            element("button", "One", 10.0, 20.0, None),
            element("button", "Two", 10.0, 50.0, None),
            element("button", "Three", 10.0, 80.0, None),
        ];
        // A large window with at least 3 named controls needs no screenshot.
        let ok = super::listing(&[seen("App", &rich, true, false)]).unwrap();
        assert!(!ok.needs_picture);

        // Fewer than 3 controls even in a large window (e.g. a canvas or viewer) asks for a screenshot.
        let sparse = super::listing(&[seen("Viewer", &rich[..2], true, false)]).unwrap();
        assert!(sparse.needs_picture);

        // A small window with fewer than 5 controls asks for a screenshot.
        let dialog = super::listing(&[seen("Confirm", &rich, false, false)]).unwrap();
        assert!(dialog.needs_picture);

        // A terminal element or terminal window always falls back to screenshot.
        let mut with_term = rich.to_vec();
        with_term.push(element("terminal", "bash", 10.0, 120.0, None));
        assert!(super::listing(&[seen("Shell", &with_term, true, false)]).is_none());
        assert!(super::listing(&[seen("Terminal", &rich, true, true)]).is_none());
        // A terminal in front with a rich window behind still requests a screenshot.
        let behind =
            super::listing(&[seen("Terminal", &rich, true, true), seen("Browser", &rich, true, false)]).unwrap();
        assert!(behind.needs_picture);

        // Many unnamed visual controls (> 6 * known) trigger a screenshot.
        let mut visual = vec![element("button", "OK", 10.0, 20.0, None)];
        for i in 0..7 {
            visual.push(element("button", "", 10.0 + i as f64 * 20.0, 60.0, None));
        }
        assert!(super::listing(&[seen("Canvas", &visual, true, false)]).is_none());
    }

    #[test]
    fn handles_macos_roles_scroll_markers_and_never_prints_password_state() {
        let elements = [
            element("text", "Sign in", 10.0, 10.0, None),
            element("search_field", "Find", 10.0, 40.0, Some("\"rust\"")),
            element("checkbox", "Remember", 10.0, 70.0, Some("on")),
            element("password_field", "Password", 10.0, 100.0, Some("\"hunter2\"")),
            Element { role: "label".into(), name: GOES_ON_ABOVE.into(), ..Element::default() },
            Element { role: "label".into(), name: GOES_ON_BELOW.into(), ..Element::default() },
        ];
        let listed = super::listing(&[seen("Browser", &elements, true, false)]).unwrap();
        assert!(!listed.needs_picture);
        assert!(listed.text.contains("Sign in"));
        assert!(listed.text.contains("[1] search field Find (\"rust\")"));
        assert!(listed.text.contains("[2] checkbox Remember (on)"));
        assert!(listed.text.contains("[3] password field Password"));
        assert!(!listed.text.contains("hunter2"), "password state must never appear in text");
        assert!(listed.text.contains(GOES_ON_ABOVE));
        assert!(listed.text.contains(GOES_ON_BELOW));
        assert_eq!(listed.controls.len(), 3);
    }

    #[test]
    fn occlusion_and_loading_checks_work_across_platforms() {
        let button = element("button", "Submit", 100.0, 100.0, None);
        let container = Element {
            role: "web_area".into(),
            name: "Page".into(),
            bounds: Some(Rect::new(0.0, 0.0, 800.0, 600.0)),
            enabled: true,
            ..Element::default()
        };
        let popup = Element {
            role: "button".into(),
            name: "Accept cookies".into(),
            bounds: Some(Rect::new(50.0, 80.0, 300.0, 80.0)),
            enabled: true,
            ..Element::default()
        };
        assert!(!covers(&container, &button), "enclosing web area does not cover its button");
        assert!(covers(&popup, &button), "overlapping banner button covers target");
        assert!(is_loading("Page title · Loading..."));
        assert!(is_loading("Bitte warten"));
        assert!(!is_loading("Ready to submit"));
    }
}
