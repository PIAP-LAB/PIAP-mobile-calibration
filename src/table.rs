use crate::bezier::BezierCurve;
use crate::config::MAX_TABLE_ROWS;
use crate::models::Device;

/// Single-device error table row.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ErrorTableRow {
    pub measured: f64,
    pub correction: f64,
    pub corrected: f64,
    pub extrapolated: bool,
}

/// Paired temperature + humidity error table row using the nearest temperature-coupled humidity Bezier curve.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PairedHumidityRow {
    pub measured_temp: f64,
    pub temp_correction: f64,
    pub corrected_temp: f64,
    pub temp_extrapolated: bool,
    pub matched_temp_c: f64,
    pub measured_rh: f64,
    pub rh_correction: f64,
    pub corrected_rh: f64,
    pub rh_extrapolated: bool,
}

/// Generates a step-by-step calibration error table across `[from, to]` in increments of `step`.
pub fn generate_error_table(
    curve: &BezierCurve,
    from: f64,
    to: f64,
    step: f64,
) -> Result<Vec<ErrorTableRow>, String> {
    let values = build_axis_values(from, to, step, MAX_TABLE_ROWS)?;
    Ok(values
        .into_iter()
        .map(|measured| {
            let eval = curve.evaluate(measured);
            ErrorTableRow {
                measured,
                correction: eval.correction,
                corrected: measured + eval.correction,
                extrapolated: eval.extrapolated,
            }
        })
        .collect())
}

/// Generates a paired Temperature × Humidity table capped at `MAX_TABLE_ROWS` total rows.
/// Each temperature row rounds `corrected_temp` up/down to hit the nearest calibrated humidity curve slice.
#[allow(clippy::too_many_arguments)]
pub fn generate_paired_humidity_table(
    temp_curve: &BezierCurve,
    rh_device: &Device,
    temp_from: f64,
    temp_to: f64,
    temp_step: f64,
    rh_from: f64,
    rh_to: f64,
    rh_step: f64,
) -> Result<Vec<PairedHumidityRow>, String> {
    if rh_device.effective_humidity_curves().is_empty() {
        return Err("Humidity device has no calibrated temperature curves.".to_string());
    }

    let temps = build_axis_values(temp_from, temp_to, temp_step, MAX_TABLE_ROWS)?;
    let rhs = build_axis_values(rh_from, rh_to, rh_step, MAX_TABLE_ROWS)?;

    let total = temps.len().saturating_mul(rhs.len());
    if total > MAX_TABLE_ROWS {
        return Err(format!(
            "Paired table would produce {total} rows (limit is {MAX_TABLE_ROWS}). Increase step size or narrow the range."
        ));
    }

    let mut rows = Vec::with_capacity(total);
    for t in &temps {
        let t_eval = temp_curve.evaluate(*t);
        let corrected_temp = *t + t_eval.correction;
        let matched = rh_device
            .nearest_humidity_curve(corrected_temp)
            .ok_or_else(|| "Humidity device has no calibrated temperature curves.".to_string())?;
        let rh_curve = matched.curve_slice.curve();

        for rh in &rhs {
            let rh_eval = rh_curve.evaluate(*rh);
            rows.push(PairedHumidityRow {
                measured_temp: *t,
                temp_correction: t_eval.correction,
                corrected_temp,
                temp_extrapolated: t_eval.extrapolated,
                matched_temp_c: matched.curve_slice.temperature_c,
                measured_rh: *rh,
                rh_correction: rh_eval.correction,
                corrected_rh: *rh + rh_eval.correction,
                rh_extrapolated: rh_eval.extrapolated,
            });
        }
    }
    Ok(rows)
}

fn build_axis_values(from: f64, to: f64, step: f64, max_rows: usize) -> Result<Vec<f64>, String> {
    if !from.is_finite() || !to.is_finite() || !step.is_finite() {
        return Err("Range and step values must be valid finite numbers.".to_string());
    }
    if step <= 0.0 {
        return Err("Step must be greater than 0.".to_string());
    }
    if to < from {
        return Err("End value ('To') must be greater than or equal to 'From'.".to_string());
    }

    let approx_count = ((to - from) / step).floor() as usize + 1;
    if approx_count > max_rows {
        return Err(format!(
            "Table would generate about {approx_count} rows (limit is {max_rows}). Increase step or narrow range."
        ));
    }

    let mut values = Vec::with_capacity(approx_count + 1);
    let tolerance = step * 1e-6;
    let mut i = 0usize;
    loop {
        let val = from + (i as f64) * step;
        if val > to + tolerance {
            break;
        }
        let clamped = if (val - to).abs() <= tolerance {
            to
        } else {
            val
        };
        values.push(round_clean(clamped));
        if values.len() > max_rows {
            return Err(format!("Table exceeded the {max_rows}-row limit."));
        }
        i += 1;
    }

    if values.is_empty() {
        values.push(round_clean(from));
    }
    Ok(values)
}

fn round_clean(v: f64) -> f64 {
    let rounded = (v * 1_000_000.0).round() / 1_000_000.0;
    if rounded == -0.0 {
        0.0
    } else {
        rounded
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{CorrectionPoint, HumidityTempCurve};

    #[test]
    fn generates_expected_step_rows() {
        let curve = BezierCurve::from_points(&[
            CorrectionPoint { x: 0.0, y: 0.1 },
            CorrectionPoint { x: 10.0, y: -0.1 },
        ]);
        let rows = generate_error_table(&curve, 0.0, 10.0, 5.0).unwrap();
        assert_eq!(rows.len(), 3);
        assert!((rows[1].measured - 5.0).abs() < 1e-9);
        assert!((rows[1].correction - 0.0).abs() < 1e-9);
        assert!((rows[1].corrected - 5.0).abs() < 1e-9);
    }

    #[test]
    fn validates_step_range_and_row_cap() {
        let curve = BezierCurve::from_points(&[]);
        assert!(generate_error_table(&curve, 0.0, 10.0, 0.0).is_err());
        assert!(generate_error_table(&curve, 10.0, 0.0, 1.0).is_err());
        assert!(generate_error_table(&curve, 0.0, 1000.0, 1.0).is_err());
    }

    #[test]
    fn generates_paired_humidity_table_hitting_nearest_temperature_curves() {
        let t_curve = BezierCurve::from_points(&[
            CorrectionPoint { x: 20.0, y: 0.1 },
            CorrectionPoint { x: 26.0, y: -0.1 },
        ]);
        let rh_device = Device::new_humidity(
            "HUM-1",
            "Coupled RH Probe",
            vec![
                HumidityTempCurve {
                    temperature_c: 20.0,
                    corrections: vec![
                        CorrectionPoint { x: 30.0, y: 0.2 },
                        CorrectionPoint { x: 70.0, y: -0.2 },
                    ],
                },
                HumidityTempCurve {
                    temperature_c: 25.0,
                    corrections: vec![
                        CorrectionPoint { x: 30.0, y: 1.0 },
                        CorrectionPoint { x: 70.0, y: -1.0 },
                    ],
                },
            ],
        );

        let rows = generate_paired_humidity_table(
            &t_curve, &rh_device, 20.0, 26.0, 6.0, 30.0, 70.0, 40.0,
        )
        .unwrap();
        assert_eq!(rows.len(), 4);

        // Measured 20.0 °C -> true 20.1 °C -> hits 20.0 °C curve (ΔRH at 30% = +0.2)
        assert_eq!(rows[0].matched_temp_c, 20.0);
        assert!((rows[0].rh_correction - 0.2).abs() < 1e-9);

        // Measured 26.0 °C -> true 25.9 °C -> hits 25.0 °C curve (ΔRH at 30% = +1.0)
        assert_eq!(rows[2].matched_temp_c, 25.0);
        assert!((rows[2].rh_correction - 1.0).abs() < 1e-9);
    }
}
