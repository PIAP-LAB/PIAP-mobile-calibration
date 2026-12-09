use std::fmt::Write;

use dioxus::prelude::*;

use piap_calibration_mobile_suite::bezier::BezierCurve;
use piap_calibration_mobile_suite::models::DeviceKind;

use super::format_clean;

const SVG_WIDTH: f64 = 360.0;
const SVG_HEIGHT: f64 = 188.0;
const PAD_LEFT: f64 = 46.0;
const PAD_RIGHT: f64 = 14.0;
const PAD_TOP: f64 = 14.0;
const PAD_BOTTOM: f64 = 28.0;

/// Interactive SVG visualization of a device's piecewise monotone cubic Bezier curve.
#[component]
pub fn BezierChart(
    curve: BezierCurve,
    kind: DeviceKind,
    #[props(default)] query_point: Option<(f64, f64)>,
    #[props(default = 2)] decimals: usize,
) -> Element {
    let accent = match kind {
        DeviceKind::Temperature => "#b45309",
        DeviceKind::Humidity => "#163669",
    };

    if curve.points.is_empty() {
        return rsx! {
            div { class: "chart-empty",
                "Add at least 2 correction points to preview the Bezier curve."
            }
        };
    }

    let (raw_min_x, raw_max_x, raw_min_y, raw_max_y) =
        curve.bounds().unwrap_or((0.0, 1.0, -1.0, 1.0));
    let mut min_x = raw_min_x;
    let mut max_x = raw_max_x;
    let mut min_y = raw_min_y;
    let mut max_y = raw_max_y;

    if let Some((qx, qy)) = query_point {
        if qx.is_finite() && qy.is_finite() {
            min_x = min_x.min(qx);
            max_x = max_x.max(qx);
            min_y = min_y.min(qy);
            max_y = max_y.max(qy);
        }
    }

    let span_x = (max_x - min_x).abs().max(1.0);
    let span_y = (max_y - min_y).abs().max(0.2);
    let pad_y = span_y * 0.16;
    let y_lo = min_y - pad_y;
    let y_hi = max_y + pad_y;
    let y_range = (y_hi - y_lo).max(1e-6);

    let plot_w = SVG_WIDTH - PAD_LEFT - PAD_RIGHT;
    let plot_h = SVG_HEIGHT - PAD_TOP - PAD_BOTTOM;

    let map_x = |x: f64| -> f64 {
        if (max_x - min_x).abs() < 1e-9 {
            PAD_LEFT + plot_w * 0.5
        } else {
            PAD_LEFT + ((x - min_x) / span_x) * plot_w
        }
    };
    let map_y = |y: f64| -> f64 { PAD_TOP + (1.0 - (y - y_lo) / y_range) * plot_h };

    let mut path_d = String::with_capacity(curve.segments.len() * 36 + 16);
    if let Some(first) = curve.segments.first() {
        let _ = write!(
            path_d,
            "M {:.2} {:.2}",
            map_x(first.p0.x),
            map_y(first.p0.y)
        );
        for seg in &curve.segments {
            let _ = write!(
                path_d,
                " C {:.2} {:.2}, {:.2} {:.2}, {:.2} {:.2}",
                map_x(seg.c1.x),
                map_y(seg.c1.y),
                map_x(seg.c2.x),
                map_y(seg.c2.y),
                map_x(seg.p3.x),
                map_y(seg.p3.y),
            );
        }
    }

    let zero_y_line = if y_lo <= 0.0 && y_hi >= 0.0 {
        Some(map_y(0.0))
    } else {
        None
    };

    let y_mid = (y_lo + y_hi) * 0.5;
    let x_mid = (min_x + max_x) * 0.5;
    let unit = kind.unit();

    rsx! {
        div { class: "chart-card",
            svg {
                class: "bezier-svg",
                view_box: "0 0 360 188",
                preserve_aspect_ratio: "xMidYMid meet",

                // Plot border & horizontal grid lines
                rect {
                    x: "{PAD_LEFT}",
                    y: "{PAD_TOP}",
                    width: "{plot_w}",
                    height: "{plot_h}",
                    fill: "#f8fafc",
                    stroke: "#cbd5e1",
                    stroke_width: "1",
                    rx: "6",
                }
                line {
                    x1: "{PAD_LEFT}",
                    y1: "{map_y(y_mid):.2}",
                    x2: "{PAD_LEFT + plot_w}",
                    y2: "{map_y(y_mid):.2}",
                    stroke: "#e2e8f0",
                    stroke_width: "1",
                }
                line {
                    x1: "{map_x(x_mid):.2}",
                    y1: "{PAD_TOP}",
                    x2: "{map_x(x_mid):.2}",
                    y2: "{PAD_TOP + plot_h}",
                    stroke: "#e2e8f0",
                    stroke_width: "1",
                }

                if let Some(zy) = zero_y_line {
                    line {
                        x1: "{PAD_LEFT}",
                        y1: "{zy:.2}",
                        x2: "{PAD_LEFT + plot_w}",
                        y2: "{zy:.2}",
                        stroke: "#94a3b8",
                        stroke_width: "1",
                        stroke_dasharray: "4 4",
                    }
                }

                // Bezier spline path
                if !path_d.is_empty() {
                    path {
                        d: "{path_d}",
                        fill: "none",
                        stroke: "{accent}",
                        stroke_width: "2.75",
                        stroke_linecap: "round",
                        stroke_linejoin: "round",
                    }
                }

                // Entered calibration knots
                for pt in curve.points.iter() {
                    circle {
                        cx: "{map_x(pt.x):.2}",
                        cy: "{map_y(pt.y):.2}",
                        r: "4.2",
                        fill: "#ffffff",
                        stroke: "{accent}",
                        stroke_width: "2.2",
                    }
                }

                // Highlighted live reading marker
                if let Some((qx, qy)) = query_point {
                    if qx.is_finite() && qy.is_finite() {
                        line {
                            x1: "{map_x(qx):.2}",
                            y1: "{PAD_TOP}",
                            x2: "{map_x(qx):.2}",
                            y2: "{PAD_TOP + plot_h}",
                            stroke: "#64748b",
                            stroke_width: "1",
                            stroke_dasharray: "3 3",
                        }
                        circle {
                            cx: "{map_x(qx):.2}",
                            cy: "{map_y(qy):.2}",
                            r: "5.5",
                            fill: "#dc2626",
                            stroke: "#ffffff",
                            stroke_width: "2",
                        }
                    }
                }

                // Y-axis labels
                text {
                    x: "{PAD_LEFT - 5.0}",
                    y: "{PAD_TOP + 5.0}",
                    fill: "#475569",
                    font_size: "10",
                    text_anchor: "end",
                    "{format_clean(y_hi, decimals)}"
                }
                text {
                    x: "{PAD_LEFT - 5.0}",
                    y: "{PAD_TOP + plot_h}",
                    fill: "#475569",
                    font_size: "10",
                    text_anchor: "end",
                    "{format_clean(y_lo, decimals)}"
                }

                // X-axis labels
                text {
                    x: "{PAD_LEFT}",
                    y: "{SVG_HEIGHT - 8.0}",
                    fill: "#475569",
                    font_size: "10",
                    text_anchor: "start",
                    "{format_clean(min_x, decimals.min(2))}{unit}"
                }
                text {
                    x: "{PAD_LEFT + plot_w}",
                    y: "{SVG_HEIGHT - 8.0}",
                    fill: "#475569",
                    font_size: "10",
                    text_anchor: "end",
                    "{format_clean(max_x, decimals.min(2))}{unit}"
                }
            }
        }
    }
}
