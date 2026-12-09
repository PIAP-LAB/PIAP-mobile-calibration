use base64::Engine as _;
use dioxus::prelude::*;

use piap_calibration_mobile_suite::config::APP_VERSION;
use piap_calibration_mobile_suite::db::{self, ImportMode, PickerResult};
use piap_calibration_mobile_suite::models::{DeviceKind, DeviceStore};
use piap_calibration_mobile_suite::storage;
use piap_calibration_mobile_suite::updater::UpdateStatus;

use super::{trigger_update_check, Screen, PIAP_LOGO};

#[derive(Clone, PartialEq)]
enum DbFeedback {
    Ok(String),
    Err(String),
    Exported {
        path: String,
        size_kb: f64,
        data_uri: String,
    },
}

fn apply_loaded_db(
    mut store: Signal<DeviceStore>,
    mut db_feedback: Signal<Option<DbFeedback>>,
    mode: ImportMode,
    loaded: Result<(DeviceStore, db::ImportReport), String>,
) {
    match loaded {
        Ok((imported, mut report)) => {
            if report.standards_read == 0 && report.uncertainty_budgets_found > 0 {
                db_feedback.set(Some(DbFeedback::Err(format!(
                    "This file contains {} uncertainty budget(s) (niepewnosc.db) and no reference standards. Please select wzorce.db instead.",
                    report.uncertainty_budgets_found
                ))));
                return;
            }
            let mut next_store = store.read().clone();
            db::apply_import(&mut next_store, imported, mode, &mut report);
            if let Err(err) = storage::save_store(&next_store) {
                db_feedback.set(Some(DbFeedback::Err(err)));
                return;
            }
            store.set(next_store);
            db_feedback.set(Some(DbFeedback::Ok(format!(
                "Imported {} standard(s): {} added, {} updated ({} points).",
                report.standards_read,
                report.devices_added,
                report.devices_updated,
                report.corrections_imported
            ))));
        }
        Err(err) => {
            db_feedback.set(Some(DbFeedback::Err(err)));
        }
    }
}

/// Main menu: asks whether the user wants a Temperature or Humidity error table and manages devices.
#[component]
pub fn HomeView(
    mut store: Signal<DeviceStore>,
    mut screen: Signal<Screen>,
    update_status: Signal<UpdateStatus>,
) -> Element {
    let mut import_mode = use_signal(|| ImportMode::Merge);
    let mut db_feedback = use_signal(|| Option::<DbFeedback>::None);

    let current_import_mode = *import_mode.read();
    let devices = store.read().devices.clone();
    let (mut temp_count, mut humidity_count) = (0usize, 0usize);
    for d in &devices {
        match d.kind {
            DeviceKind::Temperature => temp_count += 1,
            DeviceKind::Humidity => humidity_count += 1,
        }
    }

    let status_label = match &*update_status.read() {
        UpdateStatus::Checking => Some("Checking GitHub..."),
        UpdateStatus::UpToDate => Some("Up to date"),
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

            section { class: "card db-card",
                div { class: "section-header-compact",
                    h3 { class: "card-title", "Calibration Database (SQLite)" }
                    span { class: "version-pill", "wzorce.db" }
                }
                p { class: "mini-hint",
                    "Compatible with PIAP core (wzorce.db). Import reference standards or export your current database."
                }
                div { class: "db-controls",
                    div { class: "segmented-control db-mode-toggle",
                        button {
                            class: if current_import_mode == ImportMode::Merge {
                                "seg-btn seg-active-humidity"
                            } else {
                                "seg-btn"
                            },
                            onclick: move |_| import_mode.set(ImportMode::Merge),
                            "Merge"
                        }
                        button {
                            class: if current_import_mode == ImportMode::Replace {
                                "seg-btn seg-active-humidity"
                            } else {
                                "seg-btn"
                            },
                            onclick: move |_| import_mode.set(ImportMode::Replace),
                            "Replace"
                        }
                    }
                    if cfg!(target_os = "android") {
                        button {
                            class: "btn btn-sm btn-primary",
                            onclick: move |_| {
                                let mode = *import_mode.read();
                                spawn(async move {
                                    match db::pick_android_import_db_async().await {
                                        Ok(PickerResult::Selected(path)) => {
                                            let loaded = db::load_from_sqlite_path(&path);
                                            let _ = std::fs::remove_file(&path);
                                            apply_loaded_db(store, db_feedback, mode, loaded);
                                        }
                                        Ok(PickerResult::Cancelled) => {}
                                        Err(err) => {
                                            db_feedback.set(Some(DbFeedback::Err(err)));
                                        }
                                    }
                                });
                            },
                            "Import .db"
                        }
                    } else {
                        label { class: "btn btn-sm btn-primary file-picker-btn",
                            "Import .db"
                            input {
                                class: "file-input-hidden",
                                r#type: "file",
                                accept: ".db,.sqlite,.sqlite3,*/*",
                                onchange: move |evt| async move {
                                    let mode = *import_mode.read();
                                    let Some(engine) = evt.files() else {
                                        return;
                                    };
                                    let Some(file_name) = engine.files().into_iter().next() else {
                                        return;
                                    };
                                    let Some(bytes) = engine.read_file(&file_name).await else {
                                        db_feedback.set(Some(DbFeedback::Err(format!(
                                            "Could not read selected file '{file_name}'."
                                        ))));
                                        return;
                                    };
                                    let loaded = db::load_from_sqlite_bytes(&bytes);
                                    apply_loaded_db(store, db_feedback, mode, loaded);
                                }
                            }
                        }
                    }
                    button {
                        class: "btn btn-sm btn-ghost",
                        onclick: move |_| {
                            let snapshot = store.read().clone();
                            match db::export_to_sqlite_bytes(&snapshot) {
                                Ok((bytes, path)) => {
                                    let size_kb = bytes.len() as f64 / 1024.0;
                                    if cfg!(target_os = "android") {
                                        spawn(async move {
                                            match db::export_android_db_async(path).await {
                                                Ok(PickerResult::Selected(())) => {
                                                    db_feedback.set(Some(DbFeedback::Ok(format!(
                                                        "Exported wzorce.db ({size_kb:.1} KB)."
                                                    ))));
                                                }
                                                Ok(PickerResult::Cancelled) => {}
                                                Err(err) => {
                                                    db_feedback.set(Some(DbFeedback::Err(err)));
                                                }
                                            }
                                        });
                                    } else {
                                        let b64 =
                                            base64::engine::general_purpose::STANDARD.encode(&bytes);
                                        db_feedback.set(Some(DbFeedback::Exported {
                                            path: path.display().to_string(),
                                            size_kb,
                                            data_uri: format!(
                                                "data:application/x-sqlite3;base64,{b64}"
                                            ),
                                        }));
                                    }
                                }
                                Err(err) => {
                                    db_feedback.set(Some(DbFeedback::Err(err)));
                                }
                            }
                        },
                        "Export .db"
                    }
                }
                if let Some(feedback) = db_feedback.read().as_ref() {
                    match feedback {
                        DbFeedback::Ok(msg) => rsx! {
                            div { class: "db-banner-ok", "{msg}" }
                        },
                        DbFeedback::Err(msg) => rsx! {
                            div { class: "alert-error", "{msg}" }
                        },
                        DbFeedback::Exported { path, size_kb, data_uri } => rsx! {
                            div { class: "db-banner-ok",
                                div { class: "section-header-compact",
                                    span { "Exported wzorce.db ({size_kb:.1} KB)" }
                                    a {
                                        class: "btn btn-xs btn-primary",
                                        href: "{data_uri}",
                                        download: "wzorce.db",
                                        "Download wzorce.db"
                                    }
                                }
                                div { class: "mono-small muted", "Saved to: {path}" }
                            }
                        },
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
