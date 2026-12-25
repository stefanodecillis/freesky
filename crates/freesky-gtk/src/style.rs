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

/* Main floating command bar (margin lets elevation shadow fade cleanly) */
.freesky-panel-card {
    margin: 16px;
    background-color: var(--window-bg-color);
    color: var(--window-fg-color);
    border-radius: 14px;
    border: 1px solid color-mix(in srgb, var(--window-fg-color) 16%, transparent);
    box-shadow: 0 6px 16px rgba(0, 0, 0, 0.22), 0 1px 4px rgba(0, 0, 0, 0.12);
}

.freesky-panel-header {
    padding: 8px 8px 6px 10px;
}

.freesky-status-label {
    font-weight: 600;
    font-size: 0.88rem;
    color: var(--window-fg-color);
}

.freesky-status-idle {
    color: color-mix(in srgb, var(--window-fg-color) 72%, transparent);
}

.freesky-status-dot {
    min-width: 8px;
    min-height: 8px;
    border-radius: 999px;
    background-color: color-mix(in srgb, var(--window-fg-color) 36%, transparent);
}

.freesky-status-dot.active {
    background-color: var(--accent-bg-color);
}

.freesky-status-dot.warning {
    background-color: var(--warning-color);
}

.freesky-status-dot.listening {
    background-color: var(--error-color);
}

/* Inline capture badge shown inside the open panel so only one Stop button is on screen */
.freesky-inline-capture {
    padding: 2px 7px;
    border-radius: 999px;
    border: 1px solid color-mix(in srgb, var(--error-color) 65%, transparent);
    background-color: color-mix(in srgb, var(--error-color) 12%, transparent);
    color: var(--window-fg-color);
}

.freesky-inline-dot {
    min-width: 7px;
    min-height: 7px;
    border-radius: 999px;
    background-color: var(--error-color);
}

/* Compact stop and resume controls */
button.freesky-stop-btn {
    padding: 2px 8px;
    min-height: 26px;
    border-radius: 999px;
    font-weight: 600;
    font-size: 0.84rem;
}

button.freesky-resume-btn {
    padding: 2px 9px;
    min-height: 24px;
    border-radius: 999px;
    font-weight: 600;
    font-size: 0.82rem;
}

button.freesky-icon-btn {
    min-width: 26px;
    min-height: 26px;
    padding: 3px;
    border-radius: 8px;
}

button.freesky-chip {
    padding: 2px 9px;
    min-height: 22px;
    border-radius: 999px;
    font-size: 0.80rem;
    font-weight: 500;
}

/* Compact activity area (latest request, latest reply, hold/outcome row, Earlier toggle) */
.freesky-activity-box {
    border-top: 1px solid color-mix(in srgb, var(--window-fg-color) 10%, transparent);
    padding: 7px 12px 8px 12px;
}

.freesky-latest-request {
    font-size: 0.82rem;
    color: color-mix(in srgb, var(--window-fg-color) 62%, transparent);
}

.freesky-latest-reply {
    font-size: 0.90rem;
    color: var(--window-fg-color);
}

button.freesky-earlier-btn {
    padding: 1px 6px;
    min-height: 20px;
    font-size: 0.78rem;
    color: color-mix(in srgb, var(--window-fg-color) 68%, transparent);
}

.freesky-earlier-box {
    padding: 6px 8px;
    border-radius: 8px;
    background-color: color-mix(in srgb, var(--window-fg-color) 5%, transparent);
}

.freesky-earlier-user {
    font-size: 0.80rem;
    color: color-mix(in srgb, var(--window-fg-color) 62%, transparent);
}

.freesky-earlier-agent {
    font-size: 0.84rem;
    color: var(--window-fg-color);
}

.freesky-hold-strip {
    padding: 6px 9px;
    border-radius: 8px;
    background-color: color-mix(in srgb, var(--warning-color) 12%, transparent);
    border: 1px solid color-mix(in srgb, var(--warning-color) 36%, transparent);
}

.freesky-action-strip {
    padding: 6px 9px;
    border-radius: 8px;
    background-color: color-mix(in srgb, var(--window-fg-color) 6%, transparent);
    border: 1px solid color-mix(in srgb, var(--window-fg-color) 16%, transparent);
}

.freesky-action-strip.failed {
    background-color: color-mix(in srgb, var(--error-color) 12%, transparent);
    border-color: color-mix(in srgb, var(--error-color) 38%, transparent);
}

/* Problem and GNOME fallback notices */
.freesky-notice-banner {
    margin: 0 10px 6px 10px;
    padding: 8px 10px;
    border-radius: 8px;
    background-color: color-mix(in srgb, var(--warning-color) 14%, transparent);
    border: 1px solid color-mix(in srgb, var(--warning-color) 40%, transparent);
}

.freesky-problem-banner {
    margin: 0 10px 6px 10px;
    padding: 8px 10px;
    border-radius: 8px;
    background-color: color-mix(in srgb, var(--error-color) 12%, transparent);
    border: 1px solid color-mix(in srgb, var(--error-color) 38%, transparent);
}

.freesky-note-row {
    margin: 0 10px 6px 10px;
    padding: 6px 8px;
    border-radius: 8px;
    background-color: var(--card-bg-color);
    border: 1px solid color-mix(in srgb, var(--window-fg-color) 14%, transparent);
}

/* Compact composer bar */
.freesky-composer-wrap {
    padding: 4px 10px 10px 10px;
}

.freesky-composer-frame {
    background-color: var(--view-bg-color);
    border: 1px solid color-mix(in srgb, var(--window-fg-color) 18%, transparent);
    border-radius: 10px;
    padding: 4px 5px 4px 10px;
}

.freesky-composer-frame:focus-within {
    border-color: var(--accent-color);
    box-shadow: 0 0 0 2px color-mix(in srgb, var(--accent-color) 26%, transparent);
}

.freesky-input-view,
.freesky-input-view text {
    background-color: transparent;
    color: var(--window-fg-color);
    font-size: 0.94rem;
}

scrolledwindow.freesky-input-scroll,
scrolledwindow.freesky-input-scroll > scrollbar.vertical,
scrolledwindow.freesky-input-scroll > scrollbar.vertical slider {
    min-height: 0;
}

.freesky-placeholder {
    color: color-mix(in srgb, var(--window-fg-color) 52%, transparent);
    font-size: 0.94rem;
}

togglebutton.freesky-mic-btn {
    min-width: 30px;
    min-height: 30px;
    padding: 4px;
    border-radius: 8px;
}

togglebutton.freesky-mic-btn:checked {
    background-color: var(--error-color);
    color: var(--destructive-fg-color);
}

button.freesky-send-btn {
    min-width: 30px;
    min-height: 30px;
    padding: 4px;
    border-radius: 8px;
}

progressbar.freesky-mic-meter trough {
    min-height: 3px;
    border-radius: 2px;
    background-color: color-mix(in srgb, var(--window-fg-color) 14%, transparent);
}

progressbar.freesky-mic-meter progress {
    min-height: 3px;
    border-radius: 2px;
    background-color: var(--error-color);
}

/* Floating capture indicator pill (shown only when panel is minimised and capture is active) */
.freesky-capture-pill {
    margin: 10px;
    background-color: var(--window-bg-color);
    color: var(--window-fg-color);
    border-radius: 999px;
    border: 1.5px solid var(--error-color);
    box-shadow: 0 4px 10px rgba(0, 0, 0, 0.20);
    padding: 3px 6px 3px 12px;
}

.freesky-live-dot {
    min-width: 9px;
    min-height: 9px;
    border-radius: 999px;
    background-color: var(--error-color);
}

.freesky-capture-label {
    font-size: 0.85rem;
    font-weight: 600;
}

button.freesky-capture-stop {
    padding: 2px 10px;
    min-height: 22px;
    border-radius: 999px;
    font-size: 0.8rem;
    font-weight: 600;
}

/* Confirmation card (impossible to miss) */
.freesky-confirm-card {
    margin: 22px;
    background-color: var(--window-bg-color);
    color: var(--window-fg-color);
    border-radius: 16px;
    border: 1.5px solid var(--warning-color);
    box-shadow: 0 8px 20px rgba(0, 0, 0, 0.30), 0 2px 6px rgba(0, 0, 0, 0.16);
    padding: 18px 20px;
}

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
.canvas-actions { margin-top: 10px; }
.canvas-actions button {
    font-size: 15px;
    font-weight: 600;
    padding: 6px 16px;
    border-radius: 999px;
    color: #ffffff;
    background: rgba(255, 255, 255, 0.10);
    border: 1px solid rgba(255, 255, 255, 0.38);
    box-shadow: none;
}
.canvas-actions button:hover { background: rgba(255, 255, 255, 0.22); }

.freesky-confirm-card.high-risk {
    border-color: var(--error-color);
}

.freesky-risk-badge {
    padding: 4px 10px;
    border-radius: 999px;
    font-size: 0.82rem;
    font-weight: 700;
    background-color: color-mix(in srgb, var(--warning-color) 18%, transparent);
    color: var(--window-fg-color);
    border: 1px solid color-mix(in srgb, var(--warning-color) 50%, transparent);
}

.freesky-risk-badge.high-risk {
    background-color: color-mix(in srgb, var(--error-color) 18%, transparent);
    border-color: color-mix(in srgb, var(--error-color) 55%, transparent);
}

.freesky-confirm-message {
    font-size: 1.02rem;
    font-weight: 600;
}

.freesky-confirm-sub {
    font-size: 0.88rem;
    color: color-mix(in srgb, var(--window-fg-color) 74%, transparent);
}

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
.freesky-panel-card button:focus-visible,
.freesky-panel-card togglebutton:focus-visible,
.freesky-confirm-card button:focus-visible,
.canvas-actions button:focus-visible,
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

fn ensure_runtime_icon_theme() -> Option<PathBuf> {
    let base =
        std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("freesky-icons");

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
