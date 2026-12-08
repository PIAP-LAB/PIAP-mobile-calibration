use dioxus::prelude::*;

use piap_calibration_mobile_suite::config::APP_VERSION;
use piap_calibration_mobile_suite::models::{DeviceKind, DeviceStore};
use piap_calibration_mobile_suite::storage;
use piap_calibration_mobile_suite::updater::UpdateStatus;

use super::{trigger_update_check, Screen, PIAP_LOGO};

/// Main menu: asks whether the user wants a Temperature or Humidity error table and manages devices.
#[component]
pub fn HomeView(
    mut store: Signal<DeviceStore>,
    mut screen: Signal<Screen>,
    update_status: Signal<UpdateStatus>,
) -> Element {
    let devices = store.read().devices.clone();
    let temp_count = devices
        .iter()
        .filter(|d| d.kind == DeviceKind::Temperature)
        .count();
    let humidity_count = devices
        .iter()
        .filter(|d| d.kind == DeviceKind::Humidity)
        .count();

    let status_label = match &*update_status.read() {
        UpdateStatus::Checking => Some("Checking GitHub...".to_string()),
        UpdateStatus::UpToDate => Some("Up to date".to_string()),
        _ => None,
    };

    rsx! {
        div { class: "page home-page",
            header { class: "top-bar",
                div { class: "brand-row",
                    img { class: "piap-logo", src: PIAP_LOGO, alt: "PIAP" }
                    div { class: "brand-block",
                        h1 { class: "brand-title", "PIAP Calibration Suite" }
                        p { class: "brand-subtitle", "Sieć Badawcza Łukasiewicz - Przemysłowy Instytut Automatyki i Pomiarów PIAP" }
                    }
                }
                div { class: "top-bar-pills",
                    span { class: "version-pill", "v{APP_VERSION}" }
                    button {
                        class: "btn-pill-update",
                        onclick: move |_| trigger_update_check(update_status, false),
                        if let Some(label) = status_label {
                            "{label}"
                        } else {
                            "Check Update"
                        }
                    }
                }
            }

            section { class: "prompt-section",
                div { class: "piap-section-head",
                    h2 { class: "prompt-title", "Which error table do you need?" }
                }
                p { class: "prompt-subtitle",
                    "Choose temperature for single-probe lookup or humidity for paired top/bottom device selection."
                }

                div { class: "mode-grid",
                    button {
                        class: "mode-card mode-temp",
                        onclick: move |_| screen.set(Screen::SelectTemperatureDevice),
                        div { class: "mode-card-header",
                            span { class: "mode-badge badge-temp", "°C" }
                            span { class: "mode-count", "{temp_count} devices" }
                        }
                        div { class: "mode-card-title", "Temperature" }
                        div { class: "mode-card-desc",
                            "Select a temperature device and generate Bezier correction tables."
                        }
                    }

                    button {
                        class: "mode-card mode-humidity",
                        onclick: move |_| screen.set(Screen::SelectHumidityDevices),
                        div { class: "mode-card-header",
                            span { class: "mode-badge badge-humidity", "%RH" }
                            span { class: "mode-count", "{humidity_count} RH · {temp_count} T" }
                        }
                        div { class: "mode-card-title", "Humidity" }
                        div { class: "mode-card-desc",
                            "Split view: Top Temperature device + Bottom Humidity device."
                        }
                    }
                }
            }

            section { class: "devices-section",
                div { class: "section-header piap-section-head",
                    h2 { class: "section-title", "Configured Devices" }
                    button {
                        class: "btn btn-primary",
                        onclick: move |_| {
                            screen.set(Screen::DeviceEditor {
                                edit_id: None,
                                preset_kind: None,
                                return_to: Box::new(Screen::Home),
                            });
                        },
                        "+ Add Device"
                    }
                }

                if devices.is_empty() {
                    div { class: "empty-box",
                        "No devices added yet. Tap \"+ Add Device\" to enter a device code, full name, and correction points."
                    }
                } else {
                    div { class: "device-list",
                        for dev in devices {
                            {
                                let dev_id_edit = dev.id.clone();
                                let dev_id_del = dev.id.clone();
                                let badge_class = match dev.kind {
                                    DeviceKind::Temperature => "code-badge badge-temp",
                                    DeviceKind::Humidity => "code-badge badge-humidity",
                                };
                                let kind_pill = match dev.kind {
                                    DeviceKind::Temperature => "Temp (°C)",
                                    DeviceKind::Humidity => "Humidity (%RH)",
                                };
                                let meta_text = dev.summary_meta();

                                rsx! {
                                    div { class: "device-card", key: "{dev.id}",
                                        div { class: "device-card-main",
                                            span { class: "{badge_class}", "{dev.code}" }
                                            div { class: "device-card-info",
                                                div { class: "device-full-name", "{dev.full_name}" }
                                                div { class: "device-meta",
                                                    "{kind_pill} · {meta_text}"
                                                }
                                            }
                                        }
                                        div { class: "device-card-actions",
                                            button {
                                                class: "btn btn-sm btn-ghost",
                                                onclick: move |_| {
                                                    screen.set(Screen::DeviceEditor {
                                                        edit_id: Some(dev_id_edit.clone()),
                                                        preset_kind: None,
                                                        return_to: Box::new(Screen::Home),
                                                    });
                                                },
                                                "Edit"
                                            }
                                            button {
                                                class: "btn btn-sm btn-danger",
                                                onclick: move |_| {
                                                    store.write().remove(&dev_id_del);
                                                    let snapshot = store.read().clone();
                                                    let _ = storage::save_store(&snapshot);
                                                },
                                                "Delete"
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
