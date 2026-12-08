# PIAP Calibration Mobile Suite

A pure-Rust mobile application built with **Dioxus 0.6** for generating Temperature and Humidity calibration error tables using **piecewise monotone cubic Bezier splines**, with built-in **GitHub Releases auto-update** support.

## Features

- **Launch Workflow**: Immediately asks whether you need a **Temperature** (`°C`) or **Humidity** (`%RH`) error table.
  - **Temperature mode**: Proceeds directly to temperature device selection, then opens the direct lookup calculator and Bezier curve.
  - **Humidity mode**: Opens a **top/bottom split view** — **Top** for selecting the Temperature device, **Bottom** for selecting the Humidity device — then selects the nearest temperature-coupled humidity Bezier curve by rounding the corrected temperature up or down.
- **Device Management in Main Menu**:
  - Add, edit, or delete calibration devices directly from the main menu.
  - Store each device's **Shortened Code**, **Full Name**, measurement kind (`Temperature` / `Humidity`), and calibration correction points `(Measured, Correction)` (per reference temperature for Humidity devices).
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

## GitHub Releases Auto-Update & Android APK Signing

Every push to `main` (touching `src/`, `assets/`, `Cargo.toml`, `Cargo.lock`, `Dioxus.toml`, or `.github/workflows/release-android.yml`) or any `v*` tag automatically triggers `.github/workflows/release-android.yml`:

1. Computes a monotonic semantic version (`v<major>.<minor>.<run_number>` on `main`, or the pushed `v*` tag) and patches `Cargo.toml` for the build so the app's internal `APP_VERSION` matches the GitHub Release tag.
2. Builds the Android release APK via `dx build --platform android --release --no-default-features --features mobile --arch arm64 --device true`.
3. Aligns (`zipalign`) and signs (`apksigner` v1/v2/v3) the APK, generates a `.sha256` checksum, and publishes both to **GitHub Releases** as the latest release.
4. On launch (silently) and via **Check Update**, running installations query `https://api.github.com/repos/PIAP-LAB/PIAP-mobile-callibration/releases/latest`, compare semantic versions, and offer a one-tap **Install APK** update banner when a newer signed APK is published.

### Persistent Release Keystore Setup (Recommended)

Without signing secrets configured, CI signs APKs with an ephemeral dev keystore (Android will require uninstalling before upgrading between different signing keys). To sign all releases with your persistent PIAP release key:

1. Generate a release keystore and Base64 export locally:
   ```powershell
   .\scripts\generate-android-keystore.ps1
   ```
2. Add the 4 secrets under **Settings → Secrets and variables → Actions** in `PIAP-LAB/PIAP-mobile-callibration`:
   - `ANDROID_KEYSTORE_BASE64`: contents of `piap-release.jks.base64.txt`
   - `ANDROID_KEYSTORE_PASSWORD`: keystore password
   - `ANDROID_KEY_ALIAS`: `piap-release`
   - `ANDROID_KEY_PASSWORD`: key password

## License

Licensed under the [MIT License](LICENSE) — Copyright (c) 2026 **Sieć Badawcza Łukasiewicz PIAP** and **Faiafokkusu**.
