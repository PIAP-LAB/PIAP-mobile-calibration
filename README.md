# PIAP Calibration Mobile Suite

A pure-Rust mobile application built with **Dioxus 0.6** for generating Temperature and Humidity calibration error tables using **piecewise monotone cubic Bezier splines**, with built-in **GitHub Releases auto-update** support.

## Features

- **Launch Workflow**: Immediately asks whether you need a **Temperature** (`°C`) or **Humidity** (`%RH`) error table.
  - **Temperature mode**: Proceeds directly to temperature device selection, then opens the direct lookup calculator + step error table.
  - **Humidity mode**: Opens a **top/bottom split view** — **Top** for selecting the Temperature device, **Bottom** for selecting the Humidity device — then opens the combined Temperature + Humidity lookup calculator and step error tables (`%RH`, `°C`, and Paired `T × RH`).
- **Device Management in Main Menu**:
  - Add, edit, or delete calibration devices directly from the main menu.
  - Store each device's **Shortened Code** (e.g., `T3`), **Full Name** (e.g., `Keithley 2002 with a spare probe T3`), measurement kind (`Temperature` / `Humidity`), and calibration correction points `(Measured, Correction)`.
  - Pre-seeded with editable starter devices (`T3` and `H1`) on first launch.
- **Piecewise Monotone Cubic Bezier Spline**:
  - Uses Fritsch–Carlson monotone cubic Hermite tangents converted into exact cubic Bezier segments `(P0, C1, C2, P3)`.
  - Passes through every entered calibration point without overshoot or ringing.
  - Live interactive SVG Bezier curve preview while editing a device and on error table views.
- **GitHub Releases Auto-Update**:
  - Checks `https://api.github.com/repos/PIAP-LAB/PIAP-mobile-callibration/releases/latest` on launch (and on demand via **Check Update**).
  - Compares semantic versions (`semver`), surfaces an in-app update banner, and downloads the latest `.apk` release asset.

## Project Layout

```text
├── Cargo.toml
├── Dioxus.toml
├── assets/
│   └── main.css
├── .github/workflows/
│   ├── ci.yml
│   └── release-android.yml
└── src/
    ├── lib.rs          # Core library entry point
    ├── main.rs         # Dioxus binary entry point
    ├── config.rs       # GitHub repo & app version constants
    ├── models.rs       # Device, DeviceKind, CorrectionPoint, DeviceStore
    ├── bezier.rs       # Monotone cubic Bezier spline builder & evaluator
    ├── table.rs        # Single & paired step error table generators
    ├── storage.rs      # Persistent JSON device store
    ├── updater.rs      # GitHub Releases API check & APK downloader
    └── ui/             # Dioxus 0.6 RSX mobile views & SVG chart
```

## Local Development

### Prerequisites

1. Install Rust (`rustup`):
   ```powershell
   winget install Rustlang.Rustup
   ```
2. Install Dioxus CLI (`dx`):
   ```powershell
   cargo install dioxus-cli --locked
   # or with cargo-binstall:
   cargo binstall dioxus-cli
   ```
3. For Android builds, install Android SDK + NDK and add the Android Rust targets:
   ```powershell
   rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android
   ```

### Commands

- **Run pure-Rust core tests**:
  ```powershell
  cargo test --no-default-features
  ```
- **Run Desktop preview**:
  ```powershell
  dx serve --platform desktop
  # or
  cargo run --features desktop
  ```
- **Build Android Release APK**:
  ```powershell
  dx build --platform android --release
  ```

## GitHub Releases Auto-Update

Tagging a release (e.g., `v0.1.1`) and pushing the tag triggers `.github/workflows/release-android.yml`, which builds the Android `.apk` and attaches both the `.apk` and `.sha256` checksum to the GitHub Release. Running instances of the app detect the newer release tag via the GitHub Releases API and offer an in-app download.
