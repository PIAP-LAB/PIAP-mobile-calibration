pub mod curve_chart;
pub mod device_editor;
pub mod device_select;
pub mod error_table;
pub mod home;

use dioxus::prelude::*;

use piap_calibration_mobile_suite::config::{releases_page_url, APP_VERSION};
use piap_calibration_mobile_suite::models::DeviceKind;
use piap_calibration_mobile_suite::storage;
use piap_calibration_mobile_suite::updater::{self, InstallOutcome, ReleaseInfo, UpdateStatus};

const MAIN_CSS: Asset = asset!("/assets/main.css");
pub const PIAP_LOGO: Asset = asset!("/assets/piap-logo.png");
pub const PIAP_ICON: Asset = asset!("/assets/piap-icon.png");

/// Navigation route within the mobile app.
#[derive(Debug, Clone, PartialEq)]
pub enum Screen {
    Home,
    SelectTemperatureDevice,
    SelectHumidityDevices,
    DeviceEditor {
        edit_id: Option<String>,
        preset_kind: Option<DeviceKind>,
        return_to: Box<Screen>,
    },
    TemperatureErrorTable {
        device_id: String,
    },
    HumidityErrorTable {
        temp_device_id: String,
        humidity_device_id: String,
    },
}

/// Root Dioxus component managing device storage, navigation, and GitHub auto-updates.
#[component]
pub fn App() -> Element {
    let store = use_signal(storage::load_store);
    let screen = use_signal(|| Screen::Home);
    let update_status = use_signal(|| UpdateStatus::Idle);
    let mut update_checked = use_signal(|| false);

    // Automatically check GitHub Releases once on launch (quietly ignore offline errors).
    use_effect(move || {
        if *update_checked.peek() {
            return;
        }
        update_checked.set(true);
        trigger_update_check(update_status, true);
    });

    let current_screen = screen.read().clone();

    rsx! {
        document::Stylesheet { href: MAIN_CSS }
        document::Link { rel: "icon", href: PIAP_ICON }
        document::Title { "PIAP Calibration Mobile Suite" }

        div { class: "app-shell",
            UpdateBanner {
                update_status: update_status,
            }

            main { class: "app-main",
                match current_screen {
                    Screen::Home => rsx! {
                        home::HomeView {
                            store: store,
                            screen: screen,
                            update_status: update_status,
                        }
                    },
                    Screen::SelectTemperatureDevice => rsx! {
                        device_select::TemperatureDeviceSelect {
                            store: store,
                            screen: screen,
                        }
                    },
                    Screen::SelectHumidityDevices => rsx! {
                        device_select::HumidityDeviceSplitSelect {
                            store: store,
                            screen: screen,
                        }
                    },
                    Screen::DeviceEditor { edit_id, preset_kind, return_to } => rsx! {
                        device_editor::DeviceEditorView {
                            store: store,
                            screen: screen,
                            edit_id: edit_id,
                            preset_kind: preset_kind,
                            return_to: *return_to,
                        }
                    },
                    Screen::TemperatureErrorTable { device_id } => rsx! {
                        error_table::TemperatureErrorTableView {
                            store: store,
                            screen: screen,
                            device_id: device_id,
                        }
                    },
                    Screen::HumidityErrorTable { temp_device_id, humidity_device_id } => rsx! {
                        error_table::HumidityErrorTableView {
                            store: store,
                            screen: screen,
                            temp_device_id: temp_device_id,
                            humidity_device_id: humidity_device_id,
                        }
                    },
                }
            }
        }
    }
}

/// Triggers an asynchronous GitHub Releases check and updates `update_status`.
pub fn trigger_update_check(mut update_status: Signal<UpdateStatus>, silent_errors: bool) {
    if !silent_errors {
        update_status.set(UpdateStatus::Checking);
    }
    spawn(async move {
        match updater::check_for_updates().await {
            Ok(Some(release)) => {
                if cfg!(target_os = "android") && release.apk_download_url.is_some() {
                    download_and_install_apk(update_status, release).await;
                } else {
                    update_status.set(UpdateStatus::UpdateAvailable(release));
                }
            }
            Ok(None) => {
                if silent_errors {
                    update_status.set(UpdateStatus::Idle);
                } else {
                    update_status.set(UpdateStatus::UpToDate);
                }
            }
            Err(err) => {
                if silent_errors {
                    update_status.set(UpdateStatus::Idle);
                } else {
                    update_status.set(UpdateStatus::Error(err));
                }
            }
        }
    });
}

fn trigger_apk_download_and_install(update_status: Signal<UpdateStatus>, release: ReleaseInfo) {
    spawn(async move {
        download_and_install_apk(update_status, release).await;
    });
}

async fn download_and_install_apk(mut update_status: Signal<UpdateStatus>, release: ReleaseInfo) {
    update_status.set(UpdateStatus::Downloading(release.clone()));
    match updater::download_apk(&release).await {
        Ok(path) => match updater::install_apk(&path) {
            Ok(outcome) => update_status.set(UpdateStatus::Downloaded {
                path,
                release,
                needs_permission: outcome == InstallOutcome::PermissionRequested,
                installer_launched: outcome == InstallOutcome::InstallerLaunched,
            }),
            Err(err) => update_status.set(UpdateStatus::Error(err)),
        },
        Err(err) => update_status.set(UpdateStatus::Error(err)),
    }
}

#[component]
fn UpdateBanner(mut update_status: Signal<UpdateStatus>) -> Element {
    let status = update_status.read().clone();
    match status {
        UpdateStatus::UpdateAvailable(release) => {
            let release_for_dl = release.clone();
            let has_apk = release.apk_download_url.is_some();
            let size_label = release
                .apk_size_bytes
                .map(|b| format!("{:.1} MB", b as f64 / (1024.0 * 1024.0)))
                .unwrap_or_else(|| "APK".to_string());
            let notes_preview: String = release.notes.lines().take(2).collect::<Vec<_>>().join(" ");

            rsx! {
                div { class: "update-banner update-available",
                    div { class: "update-banner-text",
                        strong { "Update available: {release.tag} " }
                        span { class: "muted", "(current v{APP_VERSION})" }
                        if !notes_preview.is_empty() {
                            p { class: "update-notes", "{notes_preview}" }
                        }
                    }
                    div { class: "update-banner-actions",
                        if has_apk {
                            button {
                                class: "btn btn-sm btn-primary",
                                onclick: move |_| trigger_apk_download_and_install(update_status, release_for_dl.clone()),
                                "Update Now ({size_label})"
                            }
                        }
                        a {
                            class: "btn btn-sm btn-ghost",
                            href: "{release.html_url}",
                            target: "_blank",
                            "Release Notes"
                        }
                        button {
                            class: "btn btn-sm btn-ghost",
                            onclick: move |_| update_status.set(UpdateStatus::Idle),
                            "Dismiss"
                        }
                    }
                }
            }
        }
        UpdateStatus::Downloading(release) => {
            let size_hint = release
                .apk_size_bytes
                .map(|b| format!(" ({:.1} MB)", b as f64 / (1024.0 * 1024.0)))
                .unwrap_or_default();
            rsx! {
                div { class: "update-banner update-info",
                    span { "Downloading update {release.tag}{size_hint}..." }
                }
            }
        }
        UpdateStatus::Downloaded {
            path,
            release,
            needs_permission,
            installer_launched,
        } => {
            let path_for_install = path.clone();
            let release_for_install = release.clone();
            let banner_class = if needs_permission {
                "update-banner update-available"
            } else {
                "update-banner update-success"
            };
            rsx! {
                div { class: "{banner_class}",
                    div { class: "update-banner-text",
                        if needs_permission {
                            strong { "Permission needed for {release.tag}: " }
                            span { "Allow 'Install unknown apps' for PIAP calibration in Android Settings, then tap Install Now." }
                        } else if installer_launched {
                            strong { "Update {release.tag} downloaded — installer opened." }
                        } else {
                            strong { "Downloaded {release.tag} " }
                            span { class: "mono-small", "Saved to: {path}" }
                        }
                    }
                    div { class: "update-banner-actions",
                        if needs_permission || installer_launched {
                            button {
                                class: "btn btn-sm btn-primary",
                                onclick: move |_| match updater::install_apk(&path_for_install) {
                                    Ok(outcome) => update_status.set(UpdateStatus::Downloaded {
                                        path: path_for_install.clone(),
                                        release: release_for_install.clone(),
                                        needs_permission: outcome == InstallOutcome::PermissionRequested,
                                        installer_launched: outcome == InstallOutcome::InstallerLaunched,
                                    }),
                                    Err(err) => update_status.set(UpdateStatus::Error(err)),
                                },
                                "Install Now"
                            }
                        }
                        a {
                            class: "btn btn-sm btn-ghost",
                            href: "{release.html_url}",
                            target: "_blank",
                            "Release Notes"
                        }
                        button {
                            class: "btn btn-sm btn-ghost",
                            onclick: move |_| update_status.set(UpdateStatus::Idle),
                            "Close"
                        }
                    }
                }
            }
        }
        UpdateStatus::Error(err) => rsx! {
            div { class: "update-banner update-error",
                div { class: "update-banner-text",
                    span { "Update check failed: {err}" }
                }
                div { class: "update-banner-actions",
                    a {
                        class: "btn btn-sm btn-ghost",
                        href: "{releases_page_url()}",
                        target: "_blank",
                        "Releases"
                    }
                    button {
                        class: "btn btn-sm btn-ghost",
                        onclick: move |_| update_status.set(UpdateStatus::Idle),
                        "Dismiss"
                    }
                }
            }
        },
        UpdateStatus::Idle | UpdateStatus::Checking | UpdateStatus::UpToDate => rsx! {},
    }
}

/// Toggles a leading `-` sign on numeric input text, making negative entry easy without a minus key.
pub fn toggle_number_sign(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        "-".to_string()
    } else if let Some(rest) = trimmed.strip_prefix('-') {
        rest.to_string()
    } else if let Some(rest) = trimmed.strip_prefix('+') {
        format!("-{rest}")
    } else {
        format!("-{trimmed}")
    }
}

/// Numeric text box with an integrated `±` button on the left for toggling negative numbers on mobile keyboards.
#[component]
pub fn SignedNumberInput(
    mut value: Signal<String>,
    #[props(default)] placeholder: String,
    #[props(default)] large: bool,
    #[props(default)] on_change: Option<EventHandler<String>>,
) -> Element {
    let current = value.read().clone();
    let is_negative = current.trim_start().starts_with('-');
    let wrap_class = if large {
        "signed-input-wrap signed-input-lg"
    } else {
        "signed-input-wrap"
    };
    let btn_class = if is_negative {
        "sign-toggle-btn sign-toggle-active"
    } else {
        "sign-toggle-btn"
    };

    rsx! {
        div { class: "{wrap_class}",
            button {
                class: "{btn_class}",
                r#type: "button",
                title: "Toggle positive/negative sign",
                onclick: move |_| {
                    let next = toggle_number_sign(&value.read());
                    value.set(next.clone());
                    if let Some(cb) = &on_change {
                        cb.call(next);
                    }
                },
                "±"
            }
            input {
                class: "signed-input-field",
                r#type: "text",
                inputmode: "decimal",
                placeholder: "{placeholder}",
                value: "{current}",
                oninput: move |evt| {
                    let next = evt.value();
                    value.set(next.clone());
                    if let Some(cb) = &on_change {
                        cb.call(next);
                    }
                },
            }
        }
    }
}

/// Formats floating-point numbers cleanly for lab error tables without `-0.000`.
pub fn format_clean(value: f64, decimals: usize) -> String {
    let threshold = 0.5 * 10f64.powi(-(decimals as i32));
    let v = if value.abs() < threshold { 0.0 } else { value };
    format!("{v:.decimals$}")
}

/// Formats signed deltas (e.g., `+0.120` or `-0.050`).
pub fn format_signed(value: f64, decimals: usize) -> String {
    let threshold = 0.5 * 10f64.powi(-(decimals as i32));
    let v = if value.abs() < threshold { 0.0 } else { value };
    format!("{v:+.decimals$}")
}

/// Parses a finite floating-point number, accepting `.` and `,` without allocating on `.`.
pub fn parse_num(raw: &str) -> Option<f64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let parsed = if trimmed.contains(',') {
        trimmed.replace(',', ".").parse::<f64>()
    } else {
        trimmed.parse::<f64>()
    };
    parsed.ok().filter(|v| v.is_finite())
}
