use std::fmt::Write;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::bezier::BezierCurve;

const TEMP_TIE_EPSILON: f64 = 1e-9;

/// Physical quantity measured by a calibration device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeviceKind {
    Temperature,
    Humidity,
}

impl DeviceKind {
    /// Measurement unit symbol for this device kind.
    #[must_use]
    pub const fn unit(self) -> &'static str {
        match self {
            DeviceKind::Temperature => "°C",
            DeviceKind::Humidity => "%RH",
        }
    }

    /// Delta/correction symbol used in lookup cards and point tables.
    #[must_use]
    pub const fn delta_label(self) -> &'static str {
        match self {
            DeviceKind::Temperature => "ΔT",
            DeviceKind::Humidity => "ΔRH",
        }
    }
}

/// Single calibration correction point: `x` is the measured reading, `y` is the additive correction.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CorrectionPoint {
    pub x: f64,
    pub y: f64,
}

/// Temperature-coupled humidity calibration slice: all `%RH` correction points at a specific temperature.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HumidityTempCurve {
    pub temperature_c: f64,
    pub corrections: Vec<CorrectionPoint>,
}

impl HumidityTempCurve {
    /// Builds the piecewise monotone cubic Bezier curve for this temperature slice.
    #[must_use]
    pub fn curve(&self) -> BezierCurve {
        BezierCurve::from_points(&self.corrections)
    }

    /// Returns the calibrated `%RH` `(min_x, max_x)` range if at least one valid point exists.
    #[must_use]
    pub fn range(&self) -> Option<(f64, f64)> {
        self.curve().x_range()
    }
}

/// Result of matching an ambient/true temperature to the nearest calibrated humidity curve slice.
#[derive(Debug, Clone, PartialEq)]
pub struct HumidityMatch {
    pub curve_slice: HumidityTempCurve,
    /// `matched_temp_c - target_temp_c` (`> 0` rounded up, `< 0` rounded down, `0` exact hit).
    pub delta_temp_c: f64,
}

/// Optional metadata preserved from `PIAP core` `reference_standard` rows.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct StandardMetadata {
    pub serial_number: Option<String>,
    pub inventory_number: Option<String>,
    pub device_type: Option<String>,
    pub certificate_number: Option<String>,
    pub certificate_date: Option<String>,
    pub probe_info: Option<String>,
    pub notes: Option<String>,
}

/// Calibrated reference device with a shortened code, full name, and correction curves.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Device {
    pub id: String,
    pub code: String,
    pub full_name: String,
    pub kind: DeviceKind,
    #[serde(default)]
    pub corrections: Vec<CorrectionPoint>,
    #[serde(default)]
    pub humidity_curves: Vec<HumidityTempCurve>,
    #[serde(default)]
    pub metadata: StandardMetadata,
}

impl Device {
    /// Creates a new device with flat correction points (used for Temperature devices).
    pub fn new(
        code: impl Into<String>,
        full_name: impl Into<String>,
        kind: DeviceKind,
        mut corrections: Vec<CorrectionPoint>,
    ) -> Self {
        corrections.sort_unstable_by(|a, b| a.x.total_cmp(&b.x));
        Self {
            id: Uuid::new_v4().to_string(),
            code: code.into().trim().to_string(),
            full_name: full_name.into().trim().to_string(),
            kind,
            corrections,
            humidity_curves: Vec::new(),
            metadata: StandardMetadata::default(),
        }
    }

    /// Creates a new Humidity device with temperature-coupled correction curves sorted ascending.
    pub fn new_humidity(
        code: impl Into<String>,
        full_name: impl Into<String>,
        mut humidity_curves: Vec<HumidityTempCurve>,
    ) -> Self {
        sort_humidity_curves(&mut humidity_curves);
        Self {
            id: Uuid::new_v4().to_string(),
            code: code.into().trim().to_string(),
            full_name: full_name.into().trim().to_string(),
            kind: DeviceKind::Humidity,
            corrections: Vec::new(),
            humidity_curves,
            metadata: StandardMetadata::default(),
        }
    }

    /// Builds the piecewise monotone cubic Bezier curve for a Temperature (or legacy flat) device.
    #[must_use]
    pub fn curve(&self) -> BezierCurve {
        BezierCurve::from_points(&self.corrections)
    }

    /// Returns sorted temperature-coupled humidity curves, falling back to legacy `corrections` at 25°C if needed.
    #[must_use]
    pub fn effective_humidity_curves(&self) -> Vec<HumidityTempCurve> {
        if !self.humidity_curves.is_empty() {
            let mut curves = self.humidity_curves.clone();
            sort_humidity_curves(&mut curves);
            curves
        } else if !self.corrections.is_empty() {
            let mut pts = self.corrections.clone();
            pts.sort_unstable_by(|a, b| a.x.total_cmp(&b.x));
            vec![HumidityTempCurve {
                temperature_c: 25.0,
                corrections: pts,
            }]
        } else {
            Vec::new()
        }
    }

    /// Rounds `target_temp_c` up or down to hit the nearest calibrated temperature curve (ties round half-up).
    #[must_use]
    pub fn nearest_humidity_curve(&self, target_temp_c: f64) -> Option<HumidityMatch> {
        if !target_temp_c.is_finite() {
            return None;
        }
        if let Some((slice, delta_temp_c)) =
            nearest_humidity_slice(&self.humidity_curves, target_temp_c)
        {
            return Some(HumidityMatch {
                curve_slice: slice.clone(),
                delta_temp_c,
            });
        }
        if !self.corrections.is_empty() {
            let mut pts = self.corrections.clone();
            pts.sort_unstable_by(|a, b| a.x.total_cmp(&b.x));
            return Some(HumidityMatch {
                curve_slice: HumidityTempCurve {
                    temperature_c: 25.0,
                    corrections: pts,
                },
                delta_temp_c: 25.0 - target_temp_c,
            });
        }
        None
    }

    /// Compact human-readable metadata summary for device lists.
    #[must_use]
    pub fn summary_meta(&self) -> String {
        match self.kind {
            DeviceKind::Temperature => format!("{} calibration points", self.corrections.len()),
            DeviceKind::Humidity => {
                if self.humidity_curves.is_empty() {
                    if self.corrections.is_empty() {
                        return "0 temp curves".to_string();
                    }
                    return format!("1 temp curve (25°C) · {} pts", self.corrections.len());
                }
                let count = self.humidity_curves.len();
                let noun = if count == 1 {
                    "temp curve"
                } else {
                    "temp curves"
                };
                let mut out = String::with_capacity(48);
                let _ = write!(out, "{count} {noun} (");
                let mut total_pts = 0usize;
                for (i, slice) in self.humidity_curves.iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    write_temp_short(&mut out, slice.temperature_c);
                    out.push('°');
                    total_pts += slice.corrections.len();
                }
                let _ = write!(out, "C) · {total_pts} pts");
                out
            }
        }
    }
}

/// Finds the nearest `HumidityTempCurve` in `curves` without cloning the slice, returning `(slice, delta_temp_c)`.
#[must_use]
pub fn nearest_humidity_slice(
    curves: &[HumidityTempCurve],
    target_temp_c: f64,
) -> Option<(&HumidityTempCurve, f64)> {
    let first = curves.first()?;
    if !target_temp_c.is_finite() {
        return None;
    }

    let mut best = first;
    let mut best_dist = (best.temperature_c - target_temp_c).abs();

    for slice in &curves[1..] {
        let dist = (slice.temperature_c - target_temp_c).abs();
        if dist + TEMP_TIE_EPSILON < best_dist
            || ((dist - best_dist).abs() <= TEMP_TIE_EPSILON
                && slice.temperature_c > best.temperature_c)
        {
            best_dist = dist;
            best = slice;
        }
    }

    Some((best, best.temperature_c - target_temp_c))
}

/// Sorts humidity temperature slices ascending by `temperature_c` and each slice's points by `x`.
pub fn sort_humidity_curves(curves: &mut [HumidityTempCurve]) {
    for slice in curves.iter_mut() {
        slice
            .corrections
            .sort_unstable_by(|a, b| a.x.total_cmp(&b.x));
    }
    curves.sort_unstable_by(|a, b| a.temperature_c.total_cmp(&b.temperature_c));
}

fn write_temp_short(out: &mut String, t: f64) {
    if (t - t.round()).abs() < 1e-6 {
        let _ = write!(out, "{:.0}", t.round());
    } else {
        let _ = write!(out, "{t:.1}");
    }
}

/// Persistent collection of calibration devices.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct DeviceStore {
    pub devices: Vec<Device>,
}

impl DeviceStore {
    /// Finds a device by its unique ID.
    #[must_use]
    pub fn find(&self, id: &str) -> Option<&Device> {
        self.devices.iter().find(|d| d.id == id)
    }

    /// Returns all devices matching the requested kind.
    #[must_use]
    pub fn by_kind(&self, kind: DeviceKind) -> Vec<&Device> {
        self.devices.iter().filter(|d| d.kind == kind).collect()
    }

    /// Inserts a new device or updates an existing device with the same ID.
    pub fn upsert(&mut self, device: Device) {
        if let Some(existing) = self.devices.iter_mut().find(|d| d.id == device.id) {
            *existing = device;
        } else {
            self.devices.push(device);
        }
    }

    /// Removes a device by ID and returns whether one was removed.
    pub fn remove(&mut self, id: &str) -> bool {
        let before = self.devices.len();
        self.devices.retain(|d| d.id != id);
        self.devices.len() != before
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_humidity_device() -> Device {
        Device::new_humidity(
            "HUM-TEST",
            "Test Humidity Sensor",
            vec![
                HumidityTempCurve {
                    temperature_c: 20.0,
                    corrections: vec![
                        CorrectionPoint { x: 20.0, y: 0.70 },
                        CorrectionPoint { x: 50.0, y: 0.05 },
                        CorrectionPoint { x: 80.0, y: -0.75 },
                    ],
                },
                HumidityTempCurve {
                    temperature_c: 25.0,
                    corrections: vec![
                        CorrectionPoint { x: 15.0, y: 0.85 },
                        CorrectionPoint { x: 35.0, y: 0.30 },
                        CorrectionPoint { x: 65.0, y: -0.40 },
                        CorrectionPoint { x: 90.0, y: -1.15 },
                    ],
                },
                HumidityTempCurve {
                    temperature_c: 40.0,
                    corrections: vec![
                        CorrectionPoint { x: 20.0, y: 1.10 },
                        CorrectionPoint { x: 50.0, y: 0.25 },
                        CorrectionPoint { x: 80.0, y: -0.95 },
                    ],
                },
            ],
        )
    }

    #[test]
    fn nearest_humidity_curve_rounds_down_up_ties_and_clamps_extremes() {
        let dev = sample_humidity_device();

        let down = dev.nearest_humidity_curve(21.2).unwrap();
        assert!((down.curve_slice.temperature_c - 20.0).abs() < 1e-12);
        assert!((down.delta_temp_c - (-1.2)).abs() < 1e-9);

        let up = dev.nearest_humidity_curve(23.8).unwrap();
        assert!((up.curve_slice.temperature_c - 25.0).abs() < 1e-12);
        assert!((up.delta_temp_c - 1.2).abs() < 1e-9);

        // Exact midpoint between 20 and 25 rounds half-up to 25.
        let tie = dev.nearest_humidity_curve(22.5).unwrap();
        assert!((tie.curve_slice.temperature_c - 25.0).abs() < 1e-12);

        let low = dev.nearest_humidity_curve(5.0).unwrap();
        assert!((low.curve_slice.temperature_c - 20.0).abs() < 1e-12);

        let high = dev.nearest_humidity_curve(60.0).unwrap();
        assert!((high.curve_slice.temperature_c - 40.0).abs() < 1e-12);
    }

    #[test]
    fn legacy_flat_humidity_json_falls_back_to_effective_curves() {
        let legacy_json = r#"{
            "id": "legacy-h",
            "code": "H0",
            "full_name": "Legacy Probe",
            "kind": "Humidity",
            "corrections": [
                {"x": 20.0, "y": 0.5},
                {"x": 80.0, "y": -0.5}
            ]
        }"#;
        let dev: Device = serde_json::from_str(legacy_json).unwrap();
        let curves = dev.effective_humidity_curves();
        assert_eq!(curves.len(), 1);
        assert!((curves[0].temperature_c - 25.0).abs() < 1e-12);
        assert_eq!(curves[0].corrections.len(), 2);
        assert_eq!(dev.summary_meta(), "1 temp curve (25°C) · 2 pts");
    }
}
