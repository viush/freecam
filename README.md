# Freecam (Horizon Rust Mod)

A clean Horizon client mod port of **Freecam** — detach your camera and fly freely through the world while your player stays safely parked in place and remains visible so you never lose track of where you stood.

- **Author:** NotViush
- **Mod ID:** `freecam`
- **Version:** `0.1.0`
- **License:** MIT
- **Horizon SDK:** `f1bb66f353cf67f2aa4665293fc75c8d91186fc7` (API `0.2`, client-side WASM)

## Controls
- **`F4`** — Toggle Freecam on / off
- **`W` / `A` / `S` / `D`** — Fly forward / left / back / right
- **`Space` / `Shift`** — Ascend / descend
- **`Ctrl` (Sprint)** — Speed boost (configurable multiplier)
- **`Mouse Wheel`** — Adjust flight speed (`0.2x` – `8.0x`) without scrolling the hotbar
- **`R`** — Reset speed to configured base speed

## Features
- **Detached smooth camera** (`camera_pose`): partial-tick interpolated movement at any FPS with frame-accurate mouse look delta tracking.
- **Always-visible player body**: automatically switches `FirstPerson` → `ThirdPersonBack` when entering Freecam so you can always see where your player is standing, and restores your exact previous camera perspective on exit (including when disabling the mod).
- **Glitch-free 3rd-person support**: reads true `local_player().rotation(host)` directly (with `ThirdPersonFront` yaw/pitch un-flip fallback), avoiding 3rd-person interpolation jitter and front-view flips.
- **Frozen player & safe interactions**: zeros player movement (`movement_input`), pins body rotation (`set_local_rotation`), cancels block/mob clicks (`interaction_key_mapping_triggered`), and blocks item dropping via `key.drop` / `Q` (`key_mapping_pre`) while in Freecam.
- **Clear immersion**: clears underwater, lava, and powder snow submersion fog (`camera_submersion`) and hides the first-person arm/item (`render_hand`).
- **HUD pill** (`gui_render_post`): compact `FREECAM` overlay showing live speed multiplier, camera XYZ coordinates, and key hints.
- **Mod Settings integration** (configurable in-game):
  - **Base Flight Speed** (`0.2–5.0`, default `1.0`)
  - **Sprint Multiplier** (`1.5–6.0`, default `2.5`)
  - **Smooth Inertia** (default `true`)
  - **Pitch-Based Flight** (default `false`)
  - **Clear Fluid Fog** (default `true`)
  - **Hide First-Person Hand** (default `true`)
  - **Show Freecam HUD** (default `true`)

## Running Unit Tests
```sh
rustc --test --edition 2024 src/camera.rs -o camera_test
./camera_test
```

## Building the `.hmod`
```sh
.horizon/bin/cargo-horizon-mod.exe build --wasm
```

## Build from source

The SDK folder `.horizon/sdk/` is intentionally not in this repo (see
`.gitignore`) — it is fetched per machine for the pinned Horizon build
(`f1bb66f353cf67f2aa4665293fc75c8d91186fc7`, Nightly `2026-11-22`, game `26.3`).

Prerequisites: Rust 1.95 or newer, and git.

```sh
# 1. Install the Horizon mod tool (once)
cargo install --locked --git https://github.com/horizon-rust/horizon cargo-horizon-mod

# 2. Clone and fetch the SDK for the pinned build
git clone https://github.com/viush/freecam.git
cd freecam
cargo horizon-mod check

# 3. Build the .hmod
.horizon/bin/cargo-horizon-mod.exe build --wasm
```

`cargo horizon-mod check` re-fetches the SDK after any fresh clone.
`cargo horizon-mod update` moves the pin to a newer Horizon build.
