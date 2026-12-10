use dioxus::prelude::*;

use piap_calibration_mobile_suite::bezier::BezierCurve;
use piap_calibration_mobile_suite::models::{
    detect_decimal_places, detect_humidity_decimal_places, sort_humidity_curves, CorrectionPoint,
    Device, DeviceKind, DeviceStore, HumidityTempCurve,
};
use piap_calibration_mobile_suite::storage;

use super::curve_chart::BezierChart;
use super::{format_clean, format_signed, parse_num, Screen, SignedNumberInput};

/// Screen for adding or editing a device:
/// - Temperature devices store `(Measured °C, ΔT)` points.
/// - Humidity devices store multiple temperature-coupled `(Measured %RH, ΔRH)` curves.
#[component]
pub fn DeviceEditorView(
    mut store: Signal<DeviceStore>,
    mut screen: Signal<Screen>,
    edit_id: Option<String>,
    preset_kind: Option<DeviceKind>,
    return_to: Screen,
) -> Element {
    let existing = edit_id
        .as_ref()
        .and_then(|id| store.read().find(id).cloned());

    let mut kind = use_signal(|| {
        existing
            .as_ref()
            .map(|d| d.kind)
            .or(preset_kind)
            .unwrap_or(DeviceKind::Temperature)
    });
    let mut code = use_signal(|| {
        existing
            .as_ref()
            .map(|d| d.code.clone())
            .unwrap_or_default()
    });
    let mut full_name = use_signal(|| {
        existing
            .as_ref()
            .map(|d| d.full_name.clone())
            .unwrap_or_default()
    });
    let mut temp_points = use_signal(|| {
        existing
            .as_ref()
            .filter(|d| d.kind == DeviceKind::Temperature)
            .map(|d| d.corrections.clone())
            .unwrap_or_default()
    });
    let mut humidity_curves = use_signal(|| {
        let initial = existing
            .as_ref()
            .filter(|d| d.kind == DeviceKind::Humidity)
            .map(|d| d.effective_humidity_curves())
            .unwrap_or_default();
        if initial.is_empty() {
            vec![HumidityTempCurve {
                temperature_c: 25.0,
                corrections: Vec::new(),
            }]
        } else {
            initial
        }
    });
    let mut active_curve_idx = use_signal(|| 0usize);
    let mut new_temp_input = use_signal(String::new);

    let mut new_x_input = use_signal(String::new);
    let mut new_y_input = use_signal(String::new);
    let mut test_x_input = use_signal(String::new);
    let mut decimal_places = use_signal(|| existing.as_ref().and_then(|d| d.decimal_places));
    let mut error_msg = use_signal(|| Option::<String>::None);

    let current_kind = *kind.read();
    let unit = current_kind.unit();
    let delta_label = current_kind.delta_label();

    let curves_snapshot = if current_kind == DeviceKind::Humidity {
        humidity_curves.read().clone()
    } else {
        Vec::new()
    };
    let safe_idx = if curves_snapshot.is_empty() {
        0
    } else {
        (*active_curve_idx.read()).min(curves_snapshot.len() - 1)
    };
    let active_temp_c = curves_snapshot
        .get(safe_idx)
        .map_or(25.0, |c| c.temperature_c);

    let current_points: Vec<CorrectionPoint> = match current_kind {
        DeviceKind::Temperature => temp_points.read().clone(),
        DeviceKind::Humidity => curves_snapshot
            .get(safe_idx)
            .map(|c| c.corrections.clone())
            .unwrap_or_default(),
    };
    let auto_dec = match current_kind {
        DeviceKind::Temperature => {
            detect_decimal_places(&temp_points.read(), DeviceKind::Temperature)
        }
        DeviceKind::Humidity => detect_humidity_decimal_places(&curves_snapshot),
    };
    let selected_override = *decimal_places.read();
    let display_dec = selected_override.map_or(auto_dec, |d| (d as usize).min(5));
    let curve = BezierCurve::from_points(&current_points);

    let test_eval = parse_num(&test_x_input.read()).map(|x| (x, curve.evaluate(x)));

    let title = if existing.is_some() {
        "Edit Device"
    } else {
        "Add Device"
    };

    let curve_card_title = match current_kind {
        DeviceKind::Temperature => "Monotone Cubic Bezier Curve".to_string(),
        DeviceKind::Humidity => {
            format!("Bezier Curve @ {} °C", format_clean(active_temp_c, 1))
        }
    };

    let return_cancel = return_to.clone();
    let return_save = return_to;

    rsx! {
        div { class: "page editor-page",
            header { class: "sub-header",
                button {
                    class: "btn btn-sm btn-ghost",
                    onclick: move |_| screen.set(return_cancel.clone()),
                    "← Cancel"
                }
                h2 { class: "sub-title", "{title}" }
                span { class: "header-spacer" }
            }

            if let Some(err) = error_msg.read().as_ref() {
                div { class: "alert-error", "{err}" }
            }

            div { class: "card form-card",
                label { class: "field-label", "Device Type" }
                div { class: "segmented-control",
                    button {
                        class: if current_kind == DeviceKind::Temperature {
                            "seg-btn seg-active-temp"
                        } else {
                            "seg-btn"
                        },
                        onclick: move |_| {
                            kind.set(DeviceKind::Temperature);
                            error_msg.set(None);
                        },
                        "Temperature (°C)"
                    }
                    button {
                        class: if current_kind == DeviceKind::Humidity {
                            "seg-btn seg-active-humidity"
                        } else {
                            "seg-btn"
                        },
                        onclick: move |_| {
                            kind.set(DeviceKind::Humidity);
                            error_msg.set(None);
                        },
                        "Humidity (%RH)"
                    }
                }

                label { class: "field-label", "Shortened Code" }
                input {
                    class: "input",
                    r#type: "text",
                    placeholder: if current_kind == DeviceKind::Temperature { "e.g. T-01" } else { "e.g. RH-01" },
                    value: "{code}",
                    oninput: move |evt| {
                        code.set(evt.value());
                        error_msg.set(None);
                    }
                }

                label { class: "field-label", "Full Name" }
                input {
                    class: "input",
                    r#type: "text",
                    placeholder: if current_kind == DeviceKind::Temperature {
                        "Enter full temperature device name"
                    } else {
                        "Enter full humidity device name"
                    },
                    value: "{full_name}",
                    oninput: move |evt| {
                        full_name.set(evt.value());
                        error_msg.set(None);
                    }
                }

                label { class: "field-label", "Decimal Places" }
                div { class: "temp-chips",
                    button {
                        class: if selected_override.is_none() {
                            "temp-chip temp-chip-active"
                        } else {
                            "temp-chip"
                        },
                        onclick: move |_| decimal_places.set(None),
                        "Auto ({auto_dec})"
                    }
                    for dec in 0u8..=4u8 {
                        button {
                            key: "dec-{dec}",
                            class: if selected_override == Some(dec) {
                                "temp-chip temp-chip-active"
                            } else {
                                "temp-chip"
                            },
                            onclick: move |_| decimal_places.set(Some(dec)),
                            "{dec}"
                        }
                    }
                }
            }

            if current_kind == DeviceKind::Humidity {
                div { class: "card form-card",
                    div { class: "section-header-compact",
                        h3 { class: "card-title", "Reference Temperatures (°C)" }
                        span { class: "muted", "{curves_snapshot.len()} curves" }
                    }
                    p { class: "mini-hint",
                        "Each calibrated temperature has its own set of %RH correction points and Bezier curve."
                    }

                    div { class: "temp-chips",
                        for (c_idx, slice) in curves_snapshot.iter().enumerate() {
                            {
                                let is_active = c_idx == safe_idx;
                                let cls = if is_active {
                                    "temp-chip temp-chip-active"
                                } else {
                                    "temp-chip"
                                };
                                let t_label = format_clean(slice.temperature_c, 1);
                                let pt_len = slice.corrections.len();
                                rsx! {
                                    button {
                                        class: "{cls}",
                                        key: "tc-{c_idx}-{t_label}",
                                        onclick: move |_| {
                                            active_curve_idx.set(c_idx);
                                            error_msg.set(None);
                                        },
                                        "{t_label}°C ({pt_len})"
                                    }
                                }
                            }
                        }
                    }

                    div { class: "temp-add-row",
                        div { class: "input-group",
                            SignedNumberInput {
                                value: new_temp_input,
                                placeholder: "Add temp (°C), e.g. -20".to_string(),
                            }
                        }
                        button {
                            class: "btn btn-sm btn-primary",
                            onclick: move |_| {
                                let parsed_temp = parse_num(&new_temp_input.read());
                                match parsed_temp {
                                    Some(t) => {
                                        let mut list = humidity_curves.write();
                                        if list.iter().any(|c| (c.temperature_c - t).abs() < 1e-6) {
                                            error_msg.set(Some(format!(
                                                "A curve for {} °C already exists.",
                                                format_clean(t, 1)
                                            )));
                                            return;
                                        }
                                        list.push(HumidityTempCurve {
                                            temperature_c: t,
                                            corrections: Vec::new(),
                                        });
                                        sort_humidity_curves(&mut list);
                                        let new_pos = list
                                            .iter()
                                            .position(|c| (c.temperature_c - t).abs() < 1e-6)
                                            .unwrap_or(0);
                                        drop(list);
                                        active_curve_idx.set(new_pos);
                                        new_temp_input.set(String::new());
                                        error_msg.set(None);
                                    }
                                    _ => {
                                        error_msg.set(Some("Enter a valid numeric temperature (°C).".to_string()));
                                    }
                                }
                            },
                            "+ Add Temp"
                        }
                        if curves_snapshot.len() > 1 {
                            button {
                                class: "btn btn-sm btn-danger",
                                onclick: move |_| {
                                    let mut list = humidity_curves.write();
                                    if list.len() > 1 && safe_idx < list.len() {
                                        list.remove(safe_idx);
                                        let new_idx = safe_idx.min(list.len().saturating_sub(1));
                                        drop(list);
                                        active_curve_idx.set(new_idx);
                                        error_msg.set(None);
                                    }
                                },
                                "Remove"
                            }
                        }
                    }
                }
            }

            div { class: "card form-card",
                div { class: "section-header-compact",
                    if current_kind == DeviceKind::Humidity {
                        h3 { class: "card-title", "Corrections @ {format_clean(active_temp_c, 1)} °C" }
                    } else {
                        h3 { class: "card-title", "Calibration Corrections" }
                    }
                    span { class: "muted", "{current_points.len()} pts · {curve.segments.len()} Bezier segments" }
                }

                div { class: "point-add-row",
                    div { class: "input-group",
                        label { class: "mini-label", "Measured ({unit})" }
                        if current_kind == DeviceKind::Temperature {
                            SignedNumberInput {
                                value: new_x_input,
                                placeholder: "25.0".to_string(),
                            }
                        } else {
                            input {
                                class: "input",
                                r#type: "number",
                                step: "any",
                                placeholder: "50.0",
                                value: "{new_x_input}",
                                oninput: move |evt| new_x_input.set(evt.value()),
                            }
                        }
                    }
                    div { class: "input-group",
                        label { class: "mini-label", "Correction ({delta_label})" }
                        SignedNumberInput {
                            value: new_y_input,
                            placeholder: "-0.05".to_string(),
                        }
                    }
                    button {
                        class: "btn btn-primary point-add-btn",
                        onclick: move |_| {
                            let parsed_x = parse_num(&new_x_input.read());
                            let parsed_y = parse_num(&new_y_input.read());
                            match (parsed_x, parsed_y) {
                                (Some(x), Some(y)) => {
                                    match *kind.read() {
                                        DeviceKind::Temperature => {
                                            let mut list = temp_points.write();
                                            list.push(CorrectionPoint { x, y });
                                            list.sort_by(|a, b| a.x.total_cmp(&b.x));
                                        }
                                        DeviceKind::Humidity => {
                                            let mut curves = humidity_curves.write();
                                            if let Some(slice) = curves.get_mut(safe_idx) {
                                                slice.corrections.push(CorrectionPoint { x, y });
                                                slice.corrections.sort_by(|a, b| a.x.total_cmp(&b.x));
                                            }
                                        }
                                    }
                                    new_x_input.set(String::new());
                                    new_y_input.set(String::new());
                                    error_msg.set(None);
                                }
                                _ => {
                                    error_msg.set(Some("Enter valid numeric Measured and Correction values.".to_string()));
                                }
                            }
                        },
                        "+ Add"
                    }
                }

                if current_points.is_empty() {
                    div { class: "empty-box", "No correction points added yet." }
                } else {
                    div { class: "points-table",
                        div { class: "points-row points-head",
                            span { "Measured ({unit})" }
                            span { "{delta_label} ({unit})" }
                            span { "True ({unit})" }
                            span { "" }
                        }
                        for (idx, pt) in current_points.iter().enumerate() {
                            div { class: "points-row", key: "pt-{safe_idx}-{idx}-{pt.x}",
                                span { class: "mono", "{format_clean(pt.x, display_dec)}" }
                                span { class: "mono", "{format_signed(pt.y, display_dec)}" }
                                span { class: "mono", "{format_clean(pt.x + pt.y, display_dec)}" }
                                button {
                                    class: "btn btn-xs btn-danger",
                                    onclick: move |_| {
                                        match *kind.read() {
                                            DeviceKind::Temperature => {
                                                let mut list = temp_points.write();
                                                if idx < list.len() {
                                                    list.remove(idx);
                                                }
                                            }
                                            DeviceKind::Humidity => {
                                                let mut curves = humidity_curves.write();
                                                if let Some(slice) = curves.get_mut(safe_idx) {
                                                    if idx < slice.corrections.len() {
                                                        slice.corrections.remove(idx);
                                                    }
                                                }
                                            }
                                        }
                                    },
                                    "×"
                                }
                            }
                        }
                    }
                }
            }

            div { class: "card form-card",
                div { class: "section-header-compact",
                    h3 { class: "card-title", "{curve_card_title}" }
                }
                BezierChart {
                    curve: curve.clone(),
                    kind: current_kind,
                    query_point: test_eval.map(|(x, eval)| (x, eval.correction)),
                    decimals: display_dec,
                }

                div { class: "test-probe-row",
                    if current_kind == DeviceKind::Temperature {
                        SignedNumberInput {
                            value: test_x_input,
                            placeholder: format!("Test reading ({unit})..."),
                        }
                    } else {
                        input {
                            class: "input",
                            r#type: "number",
                            step: "any",
                            placeholder: "Test reading ({unit})...",
                            value: "{test_x_input}",
                            oninput: move |evt| test_x_input.set(evt.value()),
                        }
                    }
                    if let Some((x, eval)) = test_eval {
                        div { class: "test-probe-result",
                            span { class: "mono", "{delta_label}: {format_signed(eval.correction, display_dec)}" }
                            span { class: "mono", " → {format_clean(x + eval.correction, display_dec)} {unit}" }
                            if eval.extrapolated {
                                span { class: "warn-pill", "clamped" }
                            }
                        }
                    }
                }
            }

            div { class: "save-bar",
                button {
                    class: "btn btn-primary btn-block",
                    onclick: move |_| {
                        let c = code.read().trim().to_string();
                        let fnm = full_name.read().trim().to_string();
                        let selected_kind = *kind.read();

                        if c.is_empty() {
                            error_msg.set(Some("Shortened code is required.".to_string()));
                            return;
                        }
                        if fnm.is_empty() {
                            error_msg.set(Some("Full device name is required.".to_string()));
                            return;
                        }

                        let mut device = match selected_kind {
                            DeviceKind::Temperature => {
                                let pts = temp_points.read().clone();
                                if pts.len() < 2 {
                                    error_msg.set(Some("Add at least 2 calibration points to calculate the Bezier curve.".to_string()));
                                    return;
                                }
                                if let Some(prev) = &existing {
                                    let mut updated = prev.clone();
                                    updated.code = c;
                                    updated.full_name = fnm;
                                    updated.kind = DeviceKind::Temperature;
                                    updated.corrections = pts;
                                    updated.corrections.sort_by(|a, b| a.x.total_cmp(&b.x));
                                    updated.humidity_curves.clear();
                                    updated
                                } else {
                                    Device::new(c, fnm, DeviceKind::Temperature, pts)
                                }
                            }
                            DeviceKind::Humidity => {
                                let mut curves = humidity_curves.read().clone();
                                if curves.is_empty() {
                                    error_msg.set(Some("Add at least one reference temperature curve.".to_string()));
                                    return;
                                }
                                sort_humidity_curves(&mut curves);
                                for slice in &curves {
                                    if slice.corrections.len() < 2 {
                                        error_msg.set(Some(format!(
                                            "Temperature {} °C needs at least 2 calibration points to calculate its Bezier curve.",
                                            format_clean(slice.temperature_c, 1)
                                        )));
                                        return;
                                    }
                                }
                                if let Some(prev) = &existing {
                                    let mut updated = prev.clone();
                                    updated.code = c;
                                    updated.full_name = fnm;
                                    updated.kind = DeviceKind::Humidity;
                                    updated.corrections.clear();
                                    updated.humidity_curves = curves;
                                    updated
                                } else {
                                    Device::new_humidity(c, fnm, curves)
                                }
                            }
                        };
                        device.decimal_places = *decimal_places.read();

                        store.write().upsert(device);
                        let snapshot = store.read().clone();
                        if let Err(err) = storage::save_store(&snapshot) {
                            error_msg.set(Some(err));
                            return;
                        }
                        screen.set(return_save.clone());
                    },
                    "Save Device & Bezier Curve"
                }
            }
        }
    }
}
