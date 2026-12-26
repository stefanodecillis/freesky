//! Styling, libadwaita colour tokens, and embedded application icon registration.

use std::path::PathBuf;

use gtk4::gdk;

const APP_ICON_SVG: &[u8] = include_bytes!("../data/icons/hicolor/scalable/apps/io.github.freesky.FreeSky.svg");
const SYMBOLIC_ICON_SVG: &[u8] =
    include_bytes!("../data/icons/hicolor/symbolic/apps/io.github.freesky.FreeSky-symbolic.svg");

const APP_CSS: &str = r#"
/* Transparent window hosts for floating surfaces */
window.freesky-floating,
window.freesky-overlay-surface,
window.freesky-indicator-window,
window.freesky-confirm-window,
window.freesky-canvas-window {
    background-color: transparent;
    background-image: none;
    box-shadow: none;
}

/* The bar: dark in both themes, because it lies on whatever the user is looking at. */
.bar {
    min-width: 278px;
    min-height: 30px;
    padding: 4px 5px 4px 14px;
    border-radius: 21px;
    color: #ffffff;
    background-color: rgba(28, 28, 32, 0.96);
    border: 1px solid rgba(255, 255, 255, 0.20);
    box-shadow: 0 3px 10px rgba(0, 0, 0, 0.35);
    transition: min-width 230ms cubic-bezier(0.2, 0.9, 0.3, 1.1), min-height 230ms ease-out,
        opacity 180ms ease-out, border-color 220ms ease-out;
}
.bar > * { transition: opacity 160ms ease-out 60ms; }
/* It opens out of a dot and closes into one. */
.closed .bar { min-width: 14px; opacity: 0; }
.closed .bar > * { opacity: 0; transition-delay: 0ms; }
.bar:focus-within { border-color: rgba(167, 139, 250, 0.75); }
.bar.listening { border-color: #a78bfa; }
.bar.paused, .bar.asking { border-color: #f0b040; }
/* While it works. */
.bar.small {
    min-width: 104px;
    min-height: 22px;
    padding: 3px 4px 3px 12px;
    border-color: rgba(255, 255, 255, 0.20);
}
.bar.small .bar-hint {
    font-size: 13px;
    font-weight: 600;
    color: #ffffff;
    animation: bar-works 2400ms ease-in-out infinite;
}
@keyframes bar-works { from { color: #ffffff; } 50% { color: rgba(255, 255, 255, 0.62); } to { color: #ffffff; } }
.bar.small button.bar-button { min-width: 22px; min-height: 22px; -gtk-icon-size: 11px; }
.bar-body { transition: transform 260ms cubic-bezier(0.2, 0.9, 0.3, 1); }
.bar-body.lifted { transform: translateY(40px); }
.bar-motion {
    opacity: 0;
    transform: scale(0.5);
    transition: opacity 220ms ease-out, transform 260ms cubic-bezier(0.2, 0.9, 0.3, 1.2);
}
.bar-motion.shown { opacity: 1; transform: none; }
.animation-choice { padding: 10px 6px 8px 6px; border-radius: 12px; }
.animation-choice:checked { background-color: alpha(var(--accent-bg-color), 0.18); box-shadow: inset 0 0 0 2px var(--accent-bg-color); }

.bar-live {
    min-width: 7px;
    min-height: 7px;
    border-radius: 999px;
    background-color: rgba(255, 255, 255, 0.28);
    transition: background-color 180ms ease-out;
}
.bar-live.lit { background-color: #ff6159; }
.bar-input, .bar-input text { background: transparent; color: #ffffff; caret-color: #c4a5ff; font-size: 14px; }
scrolledwindow.bar-scroll,
scrolledwindow.bar-scroll > scrollbar.vertical,
scrolledwindow.bar-scroll > scrollbar.vertical slider { min-height: 0; background: transparent; }
.bar-hint { font-size: 14px; color: rgba(255, 255, 255, 0.66); }
.bar-hint.new-a { animation: bar-hint-a 200ms ease-out; }
.bar-hint.new-b { animation: bar-hint-b 200ms ease-out; }
@keyframes bar-hint-a { from { opacity: 0; transform: translateY(5px); } to { opacity: 1; transform: none; } }
@keyframes bar-hint-b { from { opacity: 0; transform: translateY(5px); } to { opacity: 1; transform: none; } }

button.bar-button {
    min-width: 28px;
    min-height: 28px;
    padding: 0;
    border: none;
    border-radius: 999px;
    box-shadow: none;
    color: #ffffff;
    background: transparent;
    -gtk-icon-size: 15px;
    transition: background-color 180ms ease-out, color 180ms ease-out;
}
button.bar-button:hover { background-color: rgba(255, 255, 255, 0.14); }
button.bar-button.filled { background-color: #ffffff; color: #1c1c20; }
button.bar-button.filled:hover { background-color: #e6e0fb; }

button.bar-button.muted { color: rgba(255, 255, 255, 0.6); }

button.bar-corner {
    min-width: 18px;
    min-height: 18px;
    padding: 0;
    border-radius: 999px;
    -gtk-icon-size: 10px;
}
button.bar-corner {
    color: #ffffff;
    background: rgb(66, 66, 72);
    border: 1px solid rgba(255, 255, 255, 0.22);
    box-shadow: none;
}
button.bar-corner:hover { background: rgb(96, 96, 104); }
.bar-corner { opacity: 0; transition: opacity 160ms ease-out 80ms; }
.bar-top:hover .bar-corner, .canvas-layers:hover .bar-corner, .bar-corner:focus-visible { opacity: 1; }
.bar-top.closed .bar-corner { opacity: 0; }

/* What there is to say, in a label below. */
.bar-caption {
    margin: 7px 24px 8px 24px;
    padding: 5px 11px;
    border-radius: 13px;
    color: #ffffff;
    background-color: rgba(28, 28, 32, 0.94);
    border: 1px solid rgba(255, 255, 255, 0.14);
}
.bar-caption-text { font-size: 13px; }
.bar-caption-detail { font-size: 12px; color: rgba(255, 255, 255, 0.72); }
.bar-caption.problem { border-color: #ff7b72; }
button.bar-caption-close {
    min-width: 18px;
    min-height: 18px;
    padding: 0;
    border-radius: 999px;
    color: #ffffff;
    background: transparent;
    box-shadow: none;
    -gtk-icon-size: 10px;
}
button.bar-caption-close:hover { background: rgba(255, 255, 255, 0.16); }

/* While the bar is put away and something is still being recorded */
.freesky-capture-pill {
    margin: 10px;
    border-radius: 999px;
    color: #ffffff;
    background-color: rgba(28, 28, 32, 0.96);
    border: 1px solid #ff6159;
    box-shadow: 0 3px 10px rgba(0, 0, 0, 0.35);
}
.freesky-capture-pill button { color: #ffffff; background: transparent; }
/* The room around the words belongs to the button, or a click there would do nothing. */
.freesky-capture-pill button.flat { padding: 8px 10px 8px 22px; border-radius: 999px; }
.freesky-live-dot {
    min-width: 7px;
    min-height: 7px;
    border-radius: 999px;
    background-color: rgba(255, 255, 255, 0.28);
    transition: background-color 180ms ease-out;
}
.freesky-live-dot.lit { background-color: #ff6159; }
.freesky-capture-label { font-size: 13px; }
button.freesky-capture-stop {
    margin: 3px 4px 3px 0;
    padding: 2px 10px;
    min-height: 22px;
    border-radius: 999px;
    font-size: 12px;
    font-weight: 600;
    color: #1c1c20;
    background: #ffffff;
}

/* A question before something that matters: hangs from the bar */
.freesky-confirm-card {
    margin: 22px;
    padding: 14px 16px;
    border-radius: 18px;
    color: #ffffff;
    background-color: rgba(28, 28, 32, 0.97);
    border: 1.5px solid #f0b040;
    box-shadow: 0 6px 18px rgba(0, 0, 0, 0.40);
    animation: confirm-in 220ms cubic-bezier(0.2, 0.9, 0.3, 1.1);
}
@keyframes confirm-in { from { opacity: 0; transform: translateY(-10px) scale(0.96); } to { opacity: 1; transform: none; } }
.freesky-confirm-card button {
    min-height: 24px;
    padding: 3px 14px;
    border-radius: 999px;
    color: #ffffff;
    background: rgba(255, 255, 255, 0.12);
    border: 1px solid rgba(255, 255, 255, 0.22);
    box-shadow: none;
    font-size: 13px;
    font-weight: 600;
}
.freesky-confirm-card button:hover { background: rgba(255, 255, 255, 0.22); }
.freesky-confirm-card button.suggested-action { color: #1c1c20; background: #ffffff; border-color: #ffffff; }

/* Written on the desktop, on a haze that is drawn. */
.freesky-canvas {
    margin: 90px;
    background: none;
    color: #ffffff;
}
.canvas-haze { animation: canvas-in 200ms ease-out; }
.freesky-canvas.canvas-1 { font-size: 46px; }
.freesky-canvas.canvas-2 { font-size: 39px; }
.freesky-canvas.canvas-3 { font-size: 33px; }
.freesky-canvas.canvas-4 { font-size: 28px; }
.freesky-canvas.canvas-5 { font-size: 24px; }
.freesky-canvas.canvas-6 { font-size: 21px; }
.canvas-title { font-weight: 700; font-size: 1.22em; margin-bottom: 0.45em; }
.canvas-text { margin-bottom: 0.5em; }
.canvas-point { margin-bottom: 0.5em; }
.canvas-source { font-size: 0.62em; margin-bottom: 0.4em; color: rgba(255, 255, 255, 0.78); }
.canvas-mark { color: #c4a5ff; font-weight: 700; margin-right: 0.55em; }
.canvas-title, .canvas-text, .canvas-point, .canvas-source { animation: canvas-in 260ms ease-out both; }
.canvas-d1 { animation-delay: 50ms; }
.canvas-d2 { animation-delay: 100ms; }
.canvas-d3 { animation-delay: 150ms; }
.canvas-d4 { animation-delay: 200ms; }
.canvas-d5 { animation-delay: 250ms; }
.canvas-d6 { animation-delay: 300ms; }
.canvas-d7 { animation-delay: 350ms; }
@keyframes canvas-in { from { opacity: 0; } to { opacity: 1; } }
.canvas-layers { transition: opacity 240ms ease-in; }
.leaving .canvas-layers { opacity: 0; }

.freesky-confirm-card.high-risk { border-color: #ff6159; }
.freesky-risk-badge { font-size: 12px; font-weight: 600; color: #f0b040; }
.freesky-risk-badge.high-risk { color: #ff7b72; }
.freesky-confirm-message { font-size: 15px; font-weight: 600; }
.freesky-confirm-sub { font-size: 12.5px; color: rgba(255, 255, 255, 0.76); }

/* Overlay note close button */
button.freesky-overlay-close {
    min-width: 24px;
    min-height: 24px;
    padding: 0;
    border-radius: 999px;
    background-color: var(--window-bg-color);
    color: var(--window-fg-color);
    border: 1px solid color-mix(in srgb, var(--window-fg-color) 22%, transparent);
}

button.freesky-overlay-close:hover {
    background-color: var(--card-bg-color);
}

/* In line with the text around it */
button.freesky-link { padding-left: 0; padding-right: 0; }

/* Code snippet box in Shortcuts settings */
.freesky-code-box {
    background-color: var(--card-bg-color);
    border: 1px solid color-mix(in srgb, var(--window-fg-color) 14%, transparent);
    border-radius: 8px;
    padding: 10px 12px;
    font-family: monospace;
    font-size: 0.86rem;
}

/* Custom instructions editor */
.freesky-instructions-frame {
    background-color: var(--view-bg-color);
    border: 1px solid color-mix(in srgb, var(--window-fg-color) 18%, transparent);
    border-radius: 10px;
    padding: 8px;
}

/* Safety legend card */
.freesky-legend-box {
    background-color: var(--card-bg-color);
    border: 1px solid color-mix(in srgb, var(--window-fg-color) 12%, transparent);
    border-radius: 10px;
    padding: 10px 14px;
}

/* Clear visible focus outline on every interactive control */
button.bar-button:focus-visible,
button.bar-corner:focus-visible,
.freesky-confirm-card button:focus-visible,
.freesky-capture-pill button:focus-visible,
button.freesky-overlay-close:focus-visible {
    outline: 2px solid var(--accent-color);
    outline-offset: 2px;
}
"#;

/// Installs the application CSS provider and registers embedded application SVG icons.
pub fn init_styling() {
    let Some(display) = gdk::Display::default() else {
        return;
    };

    let provider = gtk4::CssProvider::new();
    provider.load_from_string(APP_CSS);
    gtk4::style_context_add_provider_for_display(&display, &provider, gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION);

    if let Some(icon_dir) = ensure_runtime_icon_theme() {
        let theme = gtk4::IconTheme::for_display(&display);
        if !theme.search_path().iter().any(|p| p == &icon_dir) {
            theme.add_search_path(&icon_dir);
        }
    }
}

/// Where our icons are for the rest of the desktop, too.
pub fn icon_directory() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("freesky-icons")
}

fn ensure_runtime_icon_theme() -> Option<PathBuf> {
    let base = icon_directory();

    // Remove any stale fallback directories so the system icon themes remain untouched.
    let _ = std::fs::remove_dir_all(base.join("Adwaita"));
    let _ = std::fs::remove_file(base.join("hicolor/index.theme"));

    let scalable = base.join("hicolor/scalable/apps");
    let symbolic = base.join("hicolor/symbolic/apps");
    std::fs::create_dir_all(&scalable).ok()?;
    std::fs::create_dir_all(&symbolic).ok()?;

    let _ = std::fs::write(scalable.join("io.github.freesky.FreeSky.svg"), APP_ICON_SVG);
    let _ = std::fs::write(symbolic.join("io.github.freesky.FreeSky-symbolic.svg"), SYMBOLIC_ICON_SVG);

    Some(base)
}

/// Returns whether animations are enabled in GTK settings (honouring reduced motion).
pub fn animations_enabled() -> bool {
    gtk4::Settings::default().map(|s| s.is_gtk_enable_animations()).unwrap_or(true)
}
