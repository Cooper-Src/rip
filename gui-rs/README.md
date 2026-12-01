# RIP v2 — Rust + GPUI GUI

This directory contains the experimental native desktop GUI for RIP v2.

The archive format, file I/O, and compression implementation remain in the existing
C++ backend. The first GUI milestone invokes the existing `rip` command-line
program as a child process. This keeps the C++ implementation authoritative and
avoids maintaining a second archive implementation or an unstable cross-language
ABI.

## Current scope

- Native GPUI desktop window with a dark archive-workspace layout.
- Native file and folder pickers.
- Create a `.rip` archive from a file or directory.
- Open an archive by listing its entries.
- Test archive integrity.
- Extract an archive to a selected directory.
- Run backend operations off the UI thread and report their output/errors.
- Locate the C++ backend beside the GUI, through `PATH`, or using
  `RIP_BACKEND_PATH`.

This is an early v2 shell, not yet a replacement for the stable Qt GUI. Progress
callbacks, compression presets, archive-entry browsing, drag-and-drop, settings,
and release packaging are follow-up work.

## Build on Ubuntu

Install the Linux development dependencies used by GPUI:

```bash
sudo apt update
sudo apt install -y \
  build-essential clang cmake pkg-config \
  libasound2-dev libfontconfig-dev libgit2-dev libglib2.0-dev \
  libssl-dev libva-dev libvulkan1 libvulkan-dev libwayland-dev \
  libx11-xcb-dev libxkbcommon-x11-dev libzstd-dev
```

Install stable Rust with rustup if it is not already installed:

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
. "$HOME/.cargo/env"
rustup toolchain install stable
rustup default stable
```

Build the C++ CLI backend without the legacy Qt GUI:

```bash
cmake -S . -B build-v2-backend \
  -DCMAKE_BUILD_TYPE=Release \
  -DRIP_BUILD_QT_GUI=OFF
cmake --build build-v2-backend --target rip --parallel
```

The CMake option defaults to `ON`, so existing v1 Qt builds are unchanged.
Setting it to `OFF` skips the Qt GUI target and its Qt development dependency.

Build and launch the Rust GUI against that backend:

```bash
RIP_BACKEND_PATH="$PWD/build-v2-backend/rip" \
  cargo run --manifest-path gui-rs/Cargo.toml
```

The window needs a working graphical session (Wayland or X11) and a working
Vulkan-capable graphics driver.

## C++ backend discovery

The GUI looks for the C++ CLI in this order:

1. The path in `RIP_BACKEND_PATH`, when set.
2. A `rip` / `rip.exe` executable beside `rip-gui-v2`.
3. `rip` from the current `PATH`.

For example, when the C++ CLI is built in the repository's normal CMake build
directory:

```bash
RIP_BACKEND_PATH="$PWD/build/rip" \
  cargo run --manifest-path gui-rs/Cargo.toml
```

On Linux, an installed `/usr/bin/rip` is discoverable through `PATH`.

## GPUI dependency note

The initial prototype pins GPUI's API-compatible community republishing of
Zed's upstream GPUI source to `1.30.2` so dependency updates do not silently
change the API during the first implementation. The republished crates are
not published or maintained by Zed. GPUI is still evolving and can introduce
breaking changes; update both pinned crates together and run the GUI CI checks.

Upstream GPUI documentation: https://github.com/zed-industries/zed/tree/main/crates/gpui

The Rust GUI and Qt-free C++ backend are checked by `.github/workflows/rust-gui.yml` on Linux x64, Linux ARM64, and Windows.

The GPUI CI runs on both Linux x64 and ARM64, plus Windows.

The GUI disables additional archive actions while a backend operation is active to avoid overlapping writes to the same archive.
