use dioxus::prelude::*;

use piap_calibration_mobile_suite::bezier::BezierCurve;
use piap_calibration_mobile_suite::models::{
    nearest_humidity_slice, DeviceKind, DeviceStore, HumidityTempCurve,
};

use super::curve_chart::BezierChart;
use super::{format_clean, format_signed, parse_num, Screen};

/// Temperature Error Table screen: direct single-point lookup + Bezier curve.
#[component]
pub fn TemperatureErrorTableView(
    store: Signal<DeviceStore>,
    mut screen: Signal<Screen>,
    device_id: String,
) -> Element {
    let dev_id_memo = device_id.clone();
    let device_data = use_memo(move || {
        store
            .read()
            .find(&dev_id_memo)
            .map(|dev| (dev.clone(), dev.curve()))
    });

    let data_guard = device_data.read();
    let (def_from, def_to) = data_guard
        .as_ref()
        .and_then(|(_, curve)| curve.x_range())
        .unwrap_or((0.0, 100.0));

    let mut measured_input = use_signal(|| format_clean((def_from + def_to) * 0.5, 1));
    let mut show_chart = use_signal(|| true);

    let Some((device, curve)) = data_guard.as_ref() else {
        return rsx! {
            div { class: "page",
                header { class: "sub-header",
                    button {
                        class: "btn btn-sm btn-ghost",
                        onclick: move |_| screen.set(Screen::Home),
                        "← Home"
                    }
                    h2 { class: "sub-title", "Device Not Found" }
                    span { class: "header-spacer" }
                }
                div { class: "empty-box", "Selected temperature device no longer exists." }
            }
        };
    };

    let t_dec = device.display_decimals();
    let query_val = parse_num(&measured_input.read());
    let query_eval = query_val.map(|x| (x, curve.evaluate(x)));

    let edit_id = device.id.clone();
    let current_screen = Screen::TemperatureErrorTable {
        device_id: device.id.clone(),
    };

    rsx! {
        div { class: "page table-page",
            header { class: "sub-header",
                button {
                    class: "btn btn-sm btn-ghost",
                    onclick: move |_| screen.set(Screen::SelectTemperatureDevice),
                    "← Devices"
                }
                div { class: "header-device-title",
                    span { class: "code-badge badge-temp", "{device.code}" }
                    span { class: "header-device-name", "{device.full_name}" }
                }
                button {
                    class: "btn btn-sm btn-ghost",
                    onclick: move |_| {
                        screen.set(Screen::DeviceEditor {
                            edit_id: Some(edit_id.clone()),
                            preset_kind: Some(DeviceKind::Temperature),
                            return_to: Box::new(current_screen.clone()),
                        });
                    },
                    "Edit"
                }
            }

            // Direct Single-Point Calculator
            section { class: "card calc-card",
                h3 { class: "card-title", "Single-Point Lookup (°C)" }
                div { class: "calc-row",
                    div { class: "input-group",
                        label { class: "mini-label", "Measured Reading (°C)" }
                        input {
                            class: "input input-lg",
                            r#type: "number",
                            step: "any",
                            value: "{measured_input}",
                            oninput: move |evt| measured_input.set(evt.value()),
                        }
                    }
                }

                if let Some((x, eval)) = query_eval {
                    div { class: "result-grid",
                        div { class: "result-tile result-tile-temp",
                            span { class: "result-label", "Correction (ΔT)" }
                            strong { class: "result-value mono temp-accent", "{format_signed(eval.correction, t_dec)} °C" }
                        }
                        div { class: "result-tile result-tile-temp",
                            span { class: "result-label", "Corrected Temp" }
                            strong { class: "result-value mono", "{format_clean(x + eval.correction, t_dec)} °C" }
                        }
                    }
                    if eval.extrapolated {
                        div { class: "warn-banner",
                            "Outside calibrated range ({format_clean(def_from, t_dec)} to {format_clean(def_to, t_dec)} °C) — endpoint clamped."
                        }
                    }
                }
            }

            // Toggleable Bezier Curve
            section { class: "card",
                div { class: "section-header-compact",
                    h3 { class: "card-title", "Bezier Curve" }
                    button {
                        class: "btn btn-xs btn-ghost",
                        onclick: move |_| {
                            let cur = *show_chart.read();
                            show_chart.set(!cur);
                        },
                        if *show_chart.read() { "Hide" } else { "Show" }
                    }
                }
                if *show_chart.read() {
                    BezierChart {
                        curve: curve.clone(),
                        kind: DeviceKind::Temperature,
                        query_point: query_eval.map(|(x, eval)| (x, eval.correction)),
                        decimals: t_dec,
                    }
                }
            }
        }
    }
}

/// Humidity Error Table screen combining the Top Temperature device and Bottom Humidity device.
/// The corrected temperature is rounded up or down to hit the nearest calibrated humidity curve slice.
#[component]
pub fn HumidityErrorTableView(
    store: Signal<DeviceStore>,
    mut screen: Signal<Screen>,
    temp_device_id: String,
    humidity_device_id: String,
) -> Element {
    let pair_data = use_memo(move || {
        let snapshot = store.read();
        let temp_dev = snapshot.find(&temp_device_id)?.clone();
        let rh_dev = snapshot.find(&humidity_device_id)?.clone();
        let t_curve = temp_dev.curve();
        let rh_slices = rh_dev.effective_humidity_curves();
        let rh_curves: Vec<BezierCurve> = rh_slices.iter().map(HumidityTempCurve::curve).collect();
        Some((temp_dev, t_curve, rh_dev, rh_slices, rh_curves))
    });

    let pair_guard = pair_data.read();
    let (default_t_init, default_rh_init) = pair_guard
        .as_ref()
        .map(|(_, t_curve, _, rh_slices, _)| {
            let (t_lo, t_hi) = t_curve.x_range().unwrap_or((15.0, 35.0));
            let (rh_lo, rh_hi) = rh_slices
                .first()
                .and_then(HumidityTempCurve::range)
                .unwrap_or((10.0, 90.0));
            let t_mid = rh_slices
                .get(rh_slices.len() / 2)
                .map_or_else(|| (t_lo + t_hi) * 0.5, |c| c.temperature_c);
            (t_mid, (rh_lo + rh_hi) * 0.5)
        })
        .unwrap_or((25.0, 50.0));

    let mut measured_t = use_signal(|| format_clean(default_t_init, 1));
    let mut measured_rh = use_signal(|| format_clean(default_rh_init, 1));
    let mut show_charts = use_signal(|| true);

    let Some((temp_dev, t_curve, rh_dev, rh_slices, rh_curves)) = pair_guard.as_ref() else {
        return rsx! {
            div { class: "page",
                header { class: "sub-header",
                    button {
                        class: "btn btn-sm btn-ghost",
                        onclick: move |_| screen.set(Screen::SelectHumidityDevices),
                        "← Back"
                    }
                    h2 { class: "sub-title", "Devices Missing" }
                    span { class: "header-spacer" }
                }
                div { class: "empty-box", "One of the selected devices is missing." }
            }
        };
    };

    let q_t = parse_num(&measured_t.read());
    let q_rh = parse_num(&measured_rh.read());
    let eval_t = q_t.map(|x| (x, t_curve.evaluate(x)));

    let target_temp_c = eval_t.map_or(default_t_init, |(tx, te)| tx + te.correction);
    let matched_slice = nearest_humidity_slice(rh_slices, target_temp_c);
    let matched_idx = matched_slice.and_then(|(slice, _)| {
        rh_slices
            .iter()
            .position(|s| (s.temperature_c - slice.temperature_c).abs() < 1e-12)
    });

    let matched_temp_c = matched_slice.map_or(25.0, |(s, _)| s.temperature_c);
    let empty_curve = BezierCurve::from_points(&[]);
    let matched_rh_curve = matched_idx
        .and_then(|i| rh_curves.get(i))
        .unwrap_or(&empty_curve);

    let t_dec = temp_dev.display_decimals();
    let rh_dec = rh_dev.display_decimals();

    let eval_rh = q_rh.map(|x| (x, matched_rh_curve.evaluate(x)));

    let match_reason = matched_slice.map(|(_, delta_temp_c)| {
        if delta_temp_c.abs() < 1e-6 {
            "exact hit".to_string()
        } else if delta_temp_c > 0.0 {
            format!(
                "rounded up {} °C",
                format_signed(delta_temp_c, t_dec.min(2))
            )
        } else {
            format!(
                "rounded down {} °C",
                format_signed(delta_temp_c, t_dec.min(2))
            )
        }
    });

    rsx! {
        div { class: "page table-page",
            header { class: "sub-header",
                button {
                    class: "btn btn-sm btn-ghost",
                    onclick: move |_| screen.set(Screen::SelectHumidityDevices),
                    "← Pair"
                }
                div { class: "header-pair-badges",
                    span { class: "code-badge badge-temp", "{temp_dev.code}" }
                    span { class: "muted", "+" }
                    span { class: "code-badge badge-humidity", "{rh_dev.code}" }
                }
                button {
                    class: "btn btn-sm btn-ghost",
                    onclick: move |_| screen.set(Screen::Home),
                    "Home"
                }
            }

            div { class: "pair-banner card",
                div { class: "pair-banner-row",
                    span { class: "split-pill badge-temp", "TOP T" }
                    span { class: "pair-device-name", "{temp_dev.code} — {temp_dev.full_name}" }
                }
                div { class: "pair-banner-row",
                    span { class: "split-pill badge-humidity", "BOT RH" }
                    span { class: "pair-device-name", "{rh_dev.code} — {rh_dev.full_name}" }
                }
            }

            // Direct Single-Point Calculator
            section { class: "card calc-card",
                h3 { class: "card-title", "Single-Point Lookup" }
                div { class: "range-grid-2",
                    div { class: "input-group",
                        label { class: "mini-label", "Measured Temp (°C)" }
                        input {
                            class: "input",
                            r#type: "number",
                            step: "any",
                            value: "{measured_t}",
                            oninput: move |evt| measured_t.set(evt.value()),
                        }
                    }
                    div { class: "input-group",
                        label { class: "mini-label", "Measured Humidity (%RH)" }
                        input {
                            class: "input",
                            r#type: "number",
                            step: "any",
                            value: "{measured_rh}",
                            oninput: move |evt| measured_rh.set(evt.value()),
                        }
                    }
                }

                div { class: "result-grid",
                    if let Some((tx, te)) = eval_t {
                        div { class: "result-tile result-tile-temp",
                            span { class: "result-label", "Temp ({temp_dev.code})" }
                            strong { class: "result-value mono temp-accent", "True: {format_clean(tx + te.correction, t_dec)} °C" }
                            span { class: "result-sub mono", "ΔT {format_signed(te.correction, t_dec)} °C" }
                            if te.extrapolated {
                                span { class: "warn-pill", "clamped" }
                            }
                        }
                    }
                    if let Some((rx, re)) = eval_rh {
                        div { class: "result-tile result-tile-humidity",
                            span { class: "result-label", "RH ({rh_dev.code} @ {format_clean(matched_temp_c, 1)}°C)" }
                            strong { class: "result-value mono humidity-accent", "True: {format_clean(rx + re.correction, rh_dec)} %RH" }
                            span { class: "result-sub mono", "ΔRH {format_signed(re.correction, rh_dec)} %RH" }
                            if re.extrapolated {
                                span { class: "warn-pill", "clamped" }
                            }
                        }
                    }
                }

                if let Some(reason) = &match_reason {
                    div { class: "match-banner",
                        div { class: "match-banner-top",
                            span { "True Temp " }
                            strong { class: "mono", "{format_clean(target_temp_c, t_dec)} °C" }
                            span { " → " }
                            strong { class: "humidity-accent", "{format_clean(matched_temp_c, 1)} °C curve" }
                            span { class: "match-detail", " ({reason})" }
                        }
                        div { class: "temp-chips",
                            for slice in rh_slices.iter() {
                                {
                                    let is_hit = (slice.temperature_c - matched_temp_c).abs() < 1e-6;
                                    let cls = if is_hit {
                                        "temp-chip temp-chip-matched"
                                    } else {
                                        "temp-chip temp-chip-readonly"
                                    };
                                    rsx! {
                                        span { class: "{cls}", key: "hit-{slice.temperature_c}",
                                            "{format_clean(slice.temperature_c, 1)}°C"
                                        }
                                    }
                                }
                            }
                        }
                    }
                } else {
                    div { class: "alert-error",
                        "Humidity device {rh_dev.code} has no temperature curves configured."
                    }
                }
            }

            // Toggleable Bezier Curves
            section { class: "card",
                div { class: "section-header-compact",
                    h3 { class: "card-title", "Bezier Curves" }
                    button {
                        class: "btn btn-xs btn-ghost",
                        onclick: move |_| {
                            let cur = *show_charts.read();
                            show_charts.set(!cur);
                        },
                        if *show_charts.read() { "Hide" } else { "Show Curves" }
                    }
                }
                if *show_charts.read() {
                    div { class: "charts-stack",
                        div {
                            div { class: "mini-label", "Top · {temp_dev.code} (°C)" }
                            BezierChart {
                                curve: t_curve.clone(),
                                kind: DeviceKind::Temperature,
                                query_point: eval_t.map(|(x, e)| (x, e.correction)),
                                decimals: t_dec,
                            }
                        }
                        div {
                            div { class: "mini-label",
                                "Bottom · {rh_dev.code} @ {format_clean(matched_temp_c, 1)}°C (%RH)"
                            }
                            BezierChart {
                                curve: matched_rh_curve.clone(),
                                kind: DeviceKind::Humidity,
                                query_point: eval_rh.map(|(x, e)| (x, e.correction)),
                                decimals: rh_dec,
                            }
                        }
                    }
                }
            }
        }
    }
}
