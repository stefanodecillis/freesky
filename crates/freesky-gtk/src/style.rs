//! Styling, libadwaita colour tokens, and icon registration.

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
window.freesky-confirm-window {
    background-color: transparent;
    background-image: none;
    box-shadow: none;
}

/* Main floating command bar */
.freesky-panel-card {
    background-color: var(--window-bg-color);
    color: var(--window-fg-color);
    border-radius: 14px;
    border: 1px solid color-mix(in srgb, var(--window-fg-color) 16%, transparent);
    box-shadow: 0 10px 28px rgba(0, 0, 0, 0.24), 0 2px 6px rgba(0, 0, 0, 0.14);
}

.freesky-panel-header {
    padding: 8px 10px 6px 12px;
}

.freesky-status-label {
    font-weight: 600;
    font-size: 0.92rem;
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

/* Compact stop button always clearly visible while running */
button.freesky-stop-btn {
    padding: 3px 10px;
    min-height: 26px;
    border-radius: 999px;
    font-weight: 600;
    font-size: 0.85rem;
}

button.freesky-resume-btn {
    padding: 3px 10px;
    min-height: 26px;
    border-radius: 999px;
    font-weight: 600;
    font-size: 0.85rem;
}

button.freesky-icon-btn {
    min-width: 28px;
    min-height: 28px;
    padding: 4px;
    border-radius: 8px;
}

/* Activity and bounded recent messages area */
.freesky-activity-box {
    border-top: 1px solid color-mix(in srgb, var(--window-fg-color) 10%, transparent);
    padding: 8px 12px;
}

.freesky-msg-row {
    padding: 5px 8px;
    border-radius: 8px;
}

.freesky-msg-user {
    background-color: color-mix(in srgb, var(--accent-bg-color) 12%, transparent);
}

.freesky-msg-agent {
    background-color: color-mix(in srgb, var(--window-fg-color) 5%, transparent);
}

.freesky-msg-speaker {
    font-size: 0.76rem;
    font-weight: 700;
    color: color-mix(in srgb, var(--window-fg-color) 65%, transparent);
}

.freesky-msg-text {
    font-size: 0.9rem;
    color: var(--window-fg-color);
}

.freesky-action-strip {
    padding: 6px 8px;
    border-radius: 8px;
    background-color: color-mix(in srgb, var(--accent-bg-color) 10%, transparent);
    border: 1px solid color-mix(in srgb, var(--accent-bg-color) 28%, transparent);
}

.freesky-action-strip.failed {
    background-color: color-mix(in srgb, var(--error-color) 12%, transparent);
    border-color: color-mix(in srgb, var(--error-color) 35%, transparent);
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

/* Composer bar */
.freesky-composer-wrap {
    padding: 6px 10px 10px 10px;
}

.freesky-composer-frame {
    background-color: var(--view-bg-color);
    border: 1px solid color-mix(in srgb, var(--window-fg-color) 18%, transparent);
    border-radius: 10px;
    padding: 4px 6px 4px 10px;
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

/* Capture indicator pill (always visible when screen or mic is on) */
.freesky-capture-pill {
    background-color: var(--window-bg-color);
    color: var(--window-fg-color);
    border-radius: 999px;
    border: 1.5px solid var(--error-color);
    box-shadow: 0 6px 18px rgba(0, 0, 0, 0.24);
    padding: 4px 6px 4px 12px;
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
    padding: 2px 9px;
    min-height: 22px;
    border-radius: 999px;
    font-size: 0.8rem;
    font-weight: 600;
}

/* Confirmation card (impossible to miss) */
.freesky-confirm-card {
    background-color: var(--window-bg-color);
    color: var(--window-fg-color);
    border-radius: 16px;
    border: 2px solid var(--warning-color);
    box-shadow: 0 16px 42px rgba(0, 0, 0, 0.38), 0 4px 12px rgba(0, 0, 0, 0.22);
    padding: 18px 20px;
}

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
    border: 1px solid color-mix(in srgb, var(--window-fg-color) 28%, transparent);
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
.freesky-capture-pill button:focus-visible,
button.freesky-overlay-close:focus-visible {
    outline: 2px solid var(--accent-color);
    outline-offset: 2px;
}
"#;

/// Installs the application CSS provider and registers embedded icons so both
/// full-colour and symbolic icons work even when running uninstalled.
pub fn init_styling() {
    let Some(display) = gdk::Display::default() else {
        return;
    };

    let provider = gtk4::CssProvider::new();
    provider.load_from_string(APP_CSS);
    gtk4::style_context_add_provider_for_display(&display, &provider, gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION);

    if let Some(icon_dir) = ensure_runtime_icon_theme() {
        let theme = gtk4::IconTheme::for_display(&display);
        theme.add_search_path(&icon_dir);
    }
}

fn ensure_runtime_icon_theme() -> Option<PathBuf> {
    let base =
        std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("freesky-icons");

    let scalable = base.join("hicolor/scalable/apps");
    let symbolic = base.join("hicolor/symbolic/apps");
    std::fs::create_dir_all(&scalable).ok()?;
    std::fs::create_dir_all(&symbolic).ok()?;

    let app_path = scalable.join("io.github.freesky.FreeSky.svg");
    let sym_path = symbolic.join("io.github.freesky.FreeSky-symbolic.svg");
    let _ = std::fs::write(&app_path, APP_ICON_SVG);
    let _ = std::fs::write(&sym_path, SYMBOLIC_ICON_SVG);
    Some(base)
}

/// Returns whether animations are enabled in GTK settings (honouring reduced motion).
pub fn animations_enabled() -> bool {
    gtk4::Settings::default().map(|s| s.is_gtk_enable_animations()).unwrap_or(true)
}
