# Build and test environment for FreeSky on Linux.
#   base   compile everything, run unit tests, drive Sway headless
#   gnome  base + GNOME Shell (headless) and its portal
#   kde    base + KWin (virtual) and its portal
FROM debian:trixie-slim AS base
ENV DEBIAN_FRONTEND=noninteractive LANG=C.UTF-8
RUN apt-get update && apt-get install -y --no-install-recommends \
      ca-certificates curl git build-essential pkg-config clang libclang-dev mold \
      libgtk-4-dev libadwaita-1-dev libgtk4-layer-shell-dev \
      libpipewire-0.3-dev libspa-0.2-dev libasound2-dev libxkbcommon-dev libwayland-dev libdbus-1-dev \
      dbus dbus-x11 dbus-user-session at-spi2-core \
      pipewire wireplumber pipewire-pulse pipewire-alsa pipewire-bin pulseaudio-utils espeak-ng \
      xdg-desktop-portal xdg-desktop-portal-wlr xdg-utils \
      sway swaybg grim wtype foot wev jq \
      gnome-calculator gnome-text-editor \
      fonts-dejavu-core fonts-inter adwaita-icon-theme librsvg2-common \
      libgl1-mesa-dri mesa-vulkan-drivers \
      python3 python3-pil python3-gi gir1.2-gtk-4.0 gir1.2-adw-1 gir1.2-atspi-2.0 \
      desktop-file-utils appstream procps \
 && rm -rf /var/lib/apt/lists/*
ENV RUSTUP_HOME=/opt/rustup CARGO_HOME=/opt/cargo PATH=/opt/cargo/bin:$PATH
RUN curl -fsSL https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain 1.100.1 -c clippy -c rustfmt \
 && chmod -R a+rwX /opt/rustup /opt/cargo
WORKDIR /src

FROM base AS gnome
RUN apt-get update && apt-get install -y --no-install-recommends \
      gnome-shell gnome-session-bin gnome-settings-daemon mutter xdg-desktop-portal-gnome xdg-desktop-portal-gtk \
      gnome-keyring gnome-shell-extension-prefs \
 && rm -rf /var/lib/apt/lists/*

FROM base AS kde
RUN apt-get update && apt-get install -y --no-install-recommends \
      kwin-wayland xdg-desktop-portal-kde kglobalacceld plasma-workspace kde-cli-tools libkscreen-bin flatpak libcap2-bin \
 && rm -rf /var/lib/apt/lists/*
# The capability only buys real-time priority, and containers refuse to run a binary that has it.
RUN setcap -r /usr/bin/kwin_wayland

# Hyprland is not in Debian. This stage only runs tests: build in the others.
FROM archlinux:base AS hyprland
RUN pacman -Syu --noconfirm --needed hyprland sway foot gtk4 python-gobject python-pillow at-spi2-core \
      pipewire wireplumber libpulse xkeyboard-config mesa jq procps-ng gnome-calculator gnome-text-editor \
      ttf-dejavu dbus labwc \
 && pacman -Scc --noconfirm
# As above, for real-time priority.
RUN setcap -r /usr/bin/labwc; setcap -r /usr/bin/sway; true
ENV LANG=C.UTF-8
WORKDIR /src
