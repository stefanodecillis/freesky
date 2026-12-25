# freesky-gtk

Linux desktop application (`freesky`, app ID `io.github.freesky.FreeSky`) built with GTK4, libadwaita, and gtk4-layer-shell.

## Runtime dependencies

- GTK 4 (`libgtk-4-1`)
- libadwaita (`libadwaita-1-0`)
- gtk4-layer-shell (`libgtk4-layer-shell0`) for floating surfaces and click-through overlays on Sway, Hyprland, and KDE Plasma (optional at runtime; GNOME falls back to normal windows and in-panel notes)
- `adwaita-icon-theme`
- `librsvg2-common` (SVG pixbuf loader required for symbolic and application icons)

## Connecting the real core

All backend communication passes through [`src/backend.rs`](src/backend.rs). Replace `StubBackend::new` inside `create_backend` with an adapter implementing `Backend` for `freesky-core`, keeping `DemoBackend` for `freesky --demo`.
