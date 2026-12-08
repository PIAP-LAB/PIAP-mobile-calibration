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
    pub fn unit(&self) -> &'static str {
        match self {
            DeviceKind::Temperature => "°C",
            DeviceKind::Humidity => "%RH",
        }
    }

    /// Human-readable category label.
    pub fn label(&self) -> &'static str {
        match self {
            DeviceKind::Temperature => "Temperature",
            DeviceKind::Humidity => "Humidity",
        }
    }

    /// Delta/correction symbol used in error tables.
    pub fn delta_label(&self) -> &'static str {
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
    pub fn curve(&self) -> BezierCurve {
        BezierCurve::from_points(&self.corrections)
    }

    /// Returns the calibrated `%RH` `(min_x, max_x)` range if at least one valid point exists.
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
}

impl Device {
    /// Creates a new device with flat correction points (used for Temperature devices).
    pub fn new(
        code: impl Into<String>,
        full_name: impl Into<String>,
        kind: DeviceKind,
        mut corrections: Vec<CorrectionPoint>,
    ) -> Self {
        corrections.sort_by(|a, b| a.x.total_cmp(&b.x));
        Self {
            id: Uuid::new_v4().to_string(),
            code: code.into().trim().to_string(),
            full_name: full_name.into().trim().to_string(),
            kind,
            corrections,
            humidity_curves: Vec::new(),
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
        }
    }

    /// Builds the piecewise monotone cubic Bezier curve for a Temperature (or legacy flat) device.
    pub fn curve(&self) -> BezierCurve {
        BezierCurve::from_points(&self.corrections)
    }

    /// Returns the calibrated `(min_x, max_x)` range for a Temperature device.
    pub fn range(&self) -> Option<(f64, f64)> {
        self.curve().x_range()
    }

    /// Returns sorted temperature-coupled humidity curves, falling back to legacy `corrections` at 25°C if needed.
    pub fn effective_humidity_curves(&self) -> Vec<HumidityTempCurve> {
        if !self.humidity_curves.is_empty() {
            let mut curves = self.humidity_curves.clone();
            sort_humidity_curves(&mut curves);
            curves
        } else if !self.corrections.is_empty() {
            let mut pts = self.corrections.clone();
            pts.sort_by(|a, b| a.x.total_cmp(&b.x));
            vec![HumidityTempCurve {
                temperature_c: 25.0,
                corrections: pts,
            }]
        } else {
            Vec::new()
        }
    }

    /// Rounds `target_temp_c` up or down to hit the nearest calibrated temperature curve (ties round half-up).
    pub fn nearest_humidity_curve(&self, target_temp_c: f64) -> Option<HumidityMatch> {
        let curves = self.effective_humidity_curves();
        if curves.is_empty() || !target_temp_c.is_finite() {
            return None;
        }

        let mut best = curves[0].clone();
        let mut best_dist = (best.temperature_c - target_temp_c).abs();

        for slice in curves.into_iter().skip(1) {
            let dist = (slice.temperature_c - target_temp_c).abs();
            if dist + TEMP_TIE_EPSILON < best_dist
                || ((dist - best_dist).abs() <= TEMP_TIE_EPSILON
                    && slice.temperature_c > best.temperature_c)
            {
                best_dist = dist;
                best = slice;
            }
        }

        let delta_temp_c = best.temperature_c - target_temp_c;
        Some(HumidityMatch {
            curve_slice: best,
            delta_temp_c,
        })
    }

    /// Total number of calibration points across this device.
    pub fn total_point_count(&self) -> usize {
        match self.kind {
            DeviceKind::Temperature => self.corrections.len(),
            DeviceKind::Humidity => self
                .effective_humidity_curves()
                .iter()
                .map(|c| c.corrections.len())
                .sum(),
        }
    }

    /// Compact human-readable metadata summary for device lists.
    pub fn summary_meta(&self) -> String {
        match self.kind {
            DeviceKind::Temperature => format!("{} calibration points", self.corrections.len()),
            DeviceKind::Humidity => {
                let curves = self.effective_humidity_curves();
                if curves.is_empty() {
                    return "0 temp curves".to_string();
                }
                let temps: Vec<String> = curves
                    .iter()
                    .map(|c| format!("{}°", format_temp_short(c.temperature_c)))
                    .collect();
                let total_pts: usize = curves.iter().map(|c| c.corrections.len()).sum();
                let noun = if curves.len() == 1 {
                    "temp curve"
                } else {
                    "temp curves"
                };
                format!("{} {noun} ({}C) · {total_pts} pts", curves.len(), temps.join(", "))
            }
        }
    }
}

/// Sorts humidity temperature slices ascending by `temperature_c` and each slice's points by `x`.
pub fn sort_humidity_curves(curves: &mut Vec<HumidityTempCurve>) {
    for slice in curves.iter_mut() {
        slice.corrections.sort_by(|a, b| a.x.total_cmp(&b.x));
    }
    curves.sort_by(|a, b| a.temperature_c.total_cmp(&b.temperature_c));
}

fn format_temp_short(t: f64) -> String {
    if (t - t.round()).abs() < 1e-6 {
        format!("{:.0}", t.round())
    } else {
        format!("{t:.1}")
    }
}

/// Persistent collection of calibration devices.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct DeviceStore {
    pub devices: Vec<Device>,
}

impl DeviceStore {
    /// Starter devices seeded on first launch so temperature and humidity workflows work immediately.
    pub fn default_seeded() -> Self {
        Self {
            devices: vec![
                Device::new(
                    "T3",
                    "Keithley 2002 with a spare probe T3",
                    DeviceKind::Temperature,
                    vec![
                        CorrectionPoint { x: -20.0, y: 0.12 },
                        CorrectionPoint { x: 0.0, y: 0.03 },
                        CorrectionPoint { x: 25.0, y: -0.05 },
                        CorrectionPoint { x: 50.0, y: -0.11 },
                        CorrectionPoint { x: 100.0, y: 0.08 },
                    ],
                ),
                Device::new_humidity(
                    "H1",
                    "Rotronic HC2A-S Reference Probe H1",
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
                ),
            ],
        }
    }

    /// Finds a device by its unique ID.
    pub fn find(&self, id: &str) -> Option<&Device> {
        self.devices.iter().find(|d| d.id == id)
    }

    /// Returns all devices matching the requested kind.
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
            "H1",
            "Sample Probe",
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
        assert_eq!(down.curve_slice.temperature_c, 20.0);
        assert!((down.delta_temp_c - (-1.2)).abs() < 1e-9);

        let up = dev.nearest_humidity_curve(23.8).unwrap();
        assert_eq!(up.curve_slice.temperature_c, 25.0);
        assert!((up.delta_temp_c - 1.2).abs() < 1e-9);

        // Exact midpoint between 20 and 25 rounds half-up to 25.
        let tie = dev.nearest_humidity_curve(22.5).unwrap();
        assert_eq!(tie.curve_slice.temperature_c, 25.0);

        let low = dev.nearest_humidity_curve(5.0).unwrap();
        assert_eq!(low.curve_slice.temperature_c, 20.0);

        let high = dev.nearest_humidity_curve(60.0).unwrap();
        assert_eq!(high.curve_slice.temperature_c, 40.0);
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
        assert_eq!(curves[0].temperature_c, 25.0);
        assert_eq!(curves[0].corrections.len(), 2);
    }
}
