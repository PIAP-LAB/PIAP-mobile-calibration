use dioxus::prelude::*;

use piap_calibration_mobile_suite::models::{DeviceKind, DeviceStore};

use super::Screen;

/// Single-pane device picker for Temperature error tables.
#[component]
pub fn TemperatureDeviceSelect(store: Signal<DeviceStore>, mut screen: Signal<Screen>) -> Element {
    let temp_devices: Vec<_> = store
        .read()
        .by_kind(DeviceKind::Temperature)
        .into_iter()
        .cloned()
        .collect();

    rsx! {
        div { class: "page select-page",
            header { class: "sub-header",
                button {
                    class: "btn btn-sm btn-ghost",
                    onclick: move |_| screen.set(Screen::Home),
                    "← Back"
                }
                h2 { class: "sub-title", "Select Temperature Device" }
                button {
                    class: "btn btn-sm btn-primary",
                    onclick: move |_| {
                        screen.set(Screen::DeviceEditor {
                            edit_id: None,
                            preset_kind: Some(DeviceKind::Temperature),
                            return_to: Box::new(Screen::SelectTemperatureDevice),
                        });
                    },
                    "+ Add"
                }
            }

            if temp_devices.is_empty() {
                div { class: "empty-box",
                    "No Temperature devices configured yet. Tap \"+ Add\" to create one."
                }
            } else {
                div { class: "device-list",
                    for dev in temp_devices {
                        {
                            let dev_id = dev.id.clone();
                            let meta_text = dev.summary_meta();
                            rsx! {
                                button {
                                    class: "select-card",
                                    key: "{dev.id}",
                                    onclick: move |_| {
                                        screen.set(Screen::TemperatureErrorTable {
                                            device_id: dev_id.clone(),
                                        });
                                    },
                                    span { class: "code-badge badge-temp", "{dev.code}" }
                                    div { class: "device-card-info",
                                        div { class: "device-full-name", "{dev.full_name}" }
                                        div { class: "device-meta", "{meta_text} · °C" }
                                    }
                                    span { class: "chevron", "›" }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Top/Bottom split view for Humidity error tables:
/// Top pane selects the Temperature device; Bottom pane selects the Humidity device.
#[component]
pub fn HumidityDeviceSplitSelect(
    store: Signal<DeviceStore>,
    mut screen: Signal<Screen>,
) -> Element {
    let snapshot = store.read();
    let temp_devices: Vec<_> = snapshot
        .by_kind(DeviceKind::Temperature)
        .into_iter()
        .cloned()
        .collect();
    let humidity_devices: Vec<_> = snapshot
        .by_kind(DeviceKind::Humidity)
        .into_iter()
        .cloned()
        .collect();
    drop(snapshot);

    let mut selected_temp_id = use_signal(|| temp_devices.first().map(|d| d.id.clone()));
    let mut selected_rh_id = use_signal(|| humidity_devices.first().map(|d| d.id.clone()));

    let cur_temp_id = selected_temp_id.read().clone();
    let cur_rh_id = selected_rh_id.read().clone();

    let temp_code = cur_temp_id
        .as_ref()
        .and_then(|id| store.read().find(id).map(|d| d.code.clone()));
    let rh_code = cur_rh_id
        .as_ref()
        .and_then(|id| store.read().find(id).map(|d| d.code.clone()));

    let can_continue = temp_code.is_some() && rh_code.is_some();
    let temp_label = temp_code.as_deref().unwrap_or("—");
    let rh_label = rh_code.as_deref().unwrap_or("—");

    rsx! {
        div { class: "split-page",
            header { class: "sub-header split-header",
                button {
                    class: "btn btn-sm btn-ghost",
                    onclick: move |_| screen.set(Screen::Home),
                    "← Back"
                }
                h2 { class: "sub-title", "Humidity · Select Devices" }
                span { class: "header-spacer" }
            }

            div { class: "split-container",
                // TOP PANE: Temperature Device
                section { class: "split-pane split-pane-top",
                    div { class: "split-pane-bar",
                        div { class: "split-pane-label",
                            span { class: "split-pill badge-temp", "TOP" }
                            strong { "Temperature Device (°C)" }
                        }
                        button {
                            class: "btn btn-xs btn-ghost",
                            onclick: move |_| {
                                screen.set(Screen::DeviceEditor {
                                    edit_id: None,
                                    preset_kind: Some(DeviceKind::Temperature),
                                    return_to: Box::new(Screen::SelectHumidityDevices),
                                });
                            },
                            "+ Add Temp"
                        }
                    }

                    div { class: "split-scroll",
                        if temp_devices.is_empty() {
                            div { class: "empty-box", "No temperature devices. Tap \"+ Add Temp\"." }
                        } else {
                            for dev in temp_devices {
                                {
                                    let is_selected = cur_temp_id.as_deref() == Some(dev.id.as_str());
                                    let dev_id = dev.id.clone();
                                    let cls = if is_selected {
                                        "select-card selected-temp"
                                    } else {
                                        "select-card"
                                    };
                                    let meta_text = dev.summary_meta();
                                    rsx! {
                                        button {
                                            class: "{cls}",
                                            key: "top-{dev.id}",
                                            onclick: move |_| selected_temp_id.set(Some(dev_id.clone())),
                                            span { class: "code-badge badge-temp", "{dev.code}" }
                                            div { class: "device-card-info",
                                                div { class: "device-full-name", "{dev.full_name}" }
                                                div { class: "device-meta", "{meta_text}" }
                                            }
                                            if is_selected {
                                                span { class: "selected-check", "✓" }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                div { class: "split-divider" }

                // BOTTOM PANE: Humidity Device
                section { class: "split-pane split-pane-bottom",
                    div { class: "split-pane-bar",
                        div { class: "split-pane-label",
                            span { class: "split-pill badge-humidity", "BOTTOM" }
                            strong { "Humidity Device (%RH)" }
                        }
                        button {
                            class: "btn btn-xs btn-ghost",
                            onclick: move |_| {
                                screen.set(Screen::DeviceEditor {
                                    edit_id: None,
                                    preset_kind: Some(DeviceKind::Humidity),
                                    return_to: Box::new(Screen::SelectHumidityDevices),
                                });
                            },
                            "+ Add Humidity"
                        }
                    }

                    div { class: "split-scroll",
                        if humidity_devices.is_empty() {
                            div { class: "empty-box", "No humidity devices. Tap \"+ Add Humidity\"." }
                        } else {
                            for dev in humidity_devices {
                                {
                                    let is_selected = cur_rh_id.as_deref() == Some(dev.id.as_str());
                                    let dev_id = dev.id.clone();
                                    let cls = if is_selected {
                                        "select-card selected-humidity"
                                    } else {
                                        "select-card"
                                    };
                                    let meta_text = dev.summary_meta();
                                    rsx! {
                                        button {
                                            class: "{cls}",
                                            key: "bot-{dev.id}",
                                            onclick: move |_| selected_rh_id.set(Some(dev_id.clone())),
                                            span { class: "code-badge badge-humidity", "{dev.code}" }
                                            div { class: "device-card-info",
                                                div { class: "device-full-name", "{dev.full_name}" }
                                                div { class: "device-meta", "{meta_text}" }
                                            }
                                            if is_selected {
                                                span { class: "selected-check", "✓" }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            footer { class: "split-footer",
                div { class: "pair-summary",
                    span { class: "muted", "Pair: " }
                    strong { "{temp_label} + {rh_label}" }
                }
                button {
                    class: "btn btn-primary",
                    disabled: !can_continue,
                    onclick: move |_| {
                        if let (Some(t_id), Some(h_id)) = (
                            selected_temp_id.read().clone(),
                            selected_rh_id.read().clone(),
                        ) {
                            screen.set(Screen::HumidityErrorTable {
                                temp_device_id: t_id,
                                humidity_device_id: h_id,
                            });
                        }
                    },
                    "Open Error Table →"
                }
            }
        }
    }
}
