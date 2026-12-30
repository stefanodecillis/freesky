# Build and test environment for FreeSky on Linux.
#   base   compile everything, run unit tests, drive Sway headless
#   gnome  base + GNOME Shell (headless) and its portal
#   kde    base + KWin (virtual) and its portal
FROM debian:trixie-slim@sha256:faa19aad47c2bab02ff384beff2e98af8a452d6a089015a639b502e123d48979 AS base
ENV DEBIAN_FRONTEND=noninteractive LANG=C.UTF-8
RUN apt-get update && apt-get install -y --no-install-recommends \
      ca-certificates curl git build-essential cmake pkg-config clang libclang-dev mold \
      libgtk-4-dev libadwaita-1-dev libgtk4-layer-shell-dev \
      libpipewire-0.3-dev libspa-0.2-dev libasound2-dev libxkbcommon-dev libwayland-dev libdbus-1-dev \
      dbus dbus-x11 dbus-user-session at-spi2-core \
      pipewire wireplumber pipewire-pulse pipewire-alsa pipewire-bin pulseaudio-utils espeak-ng \
      xdg-desktop-portal xdg-desktop-portal-wlr xdg-utils \
      sway swaybg grim wtype foot wev jq \
      gnome-calculator gnome-text-editor chromium \
      fonts-dejavu-core fonts-inter adwaita-icon-theme librsvg2-common \
      libgl1-mesa-dri mesa-vulkan-drivers \
      python3 python3-pil python3-gi gir1.2-gtk-4.0 gir1.2-adw-1 gir1.2-atspi-2.0 \
      desktop-file-utils appstream procps \
 && rm -rf /var/lib/apt/lists/*
ENV RUSTUP_HOME=/opt/rustup CARGO_HOME=/opt/cargo PATH=/opt/cargo/bin:$PATH
# Releases are built in here, so nothing comes in that is not known.
RUN case $(uname -m) in \
      x86_64) hash=dd881cd289f588cae10e098b675fe77e2dc66cba7246a2ef2381f33a0f363c13 ;; \
      aarch64) hash=62688ed6e38d7331725d3d7d6029811188350be85d74f07f6edf22929a8a9125 ;; \
    esac \
 && curl -fsSLo /tmp/rustup-init "https://static.rust-lang.org/rustup/archive/1.29.4/$(uname -m)-unknown-linux-gnu/rustup-init" \
 && echo "$hash  /tmp/rustup-init" | sha256sum -c - && chmod +x /tmp/rustup-init \
 && /tmp/rustup-init -y --profile minimal --default-toolchain 1.100.1 -c clippy -c rustfmt && rm /tmp/rustup-init \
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
RUN pacman -Syu --noconfirm --needed hyprland gtk4 python-gobject python-pillow at-spi2-core \
      pipewire wireplumber libpulse xkeyboard-config mesa jq procps-ng gnome-calculator gnome-text-editor chromium \
      ttf-dejavu dbus labwc \
 && pacman -Scc --noconfirm
# As above, for real-time priority.
RUN setcap -r /usr/bin/labwc
ENV LANG=C.UTF-8
WORKDIR /src
