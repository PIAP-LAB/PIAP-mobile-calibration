use crate::models::CorrectionPoint;

const DUPLICATE_X_EPSILON: f64 = 1e-9;

/// 2D point in calibration space (`x` = measured value, `y` = correction).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point2D {
    pub x: f64,
    pub y: f64,
}

/// Single cubic Bezier segment `B(t)` defined by endpoints `p0`, `p3` and handles `c1`, `c2`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CubicBezierSegment {
    pub p0: Point2D,
    pub c1: Point2D,
    pub c2: Point2D,
    pub p3: Point2D,
}

impl CubicBezierSegment {
    /// Evaluates the cubic Bezier curve at parameter `t` in `[0, 1]`.
    pub fn evaluate_t(&self, t: f64) -> Point2D {
        let u = 1.0 - t;
        let u2 = u * u;
        let t2 = t * t;
        let b0 = u2 * u;
        let b1 = 3.0 * u2 * t;
        let b2 = 3.0 * u * t2;
        let b3 = t2 * t;
        Point2D {
            x: b0 * self.p0.x + b1 * self.c1.x + b2 * self.c2.x + b3 * self.p3.x,
            y: b0 * self.p0.y + b1 * self.c1.y + b2 * self.c2.y + b3 * self.p3.y,
        }
    }

    /// Evaluates `y(x)` for segments whose control-point x coordinates lie at thirds (`x0 + h/3`, `x0 + 2h/3`).
    /// Because `x(t) = x0 + t * (x3 - x0)` is exact, `t` is solved directly in closed form.
    pub fn evaluate_at_x(&self, x: f64) -> f64 {
        let span = self.p3.x - self.p0.x;
        if span.abs() <= DUPLICATE_X_EPSILON {
            return self.p0.y;
        }
        let t = ((x - self.p0.x) / span).clamp(0.0, 1.0);
        self.evaluate_t(t).y
    }
}

/// Result of evaluating a calibration Bezier curve at a measured reading.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EvalResult {
    pub correction: f64,
    pub extrapolated: bool,
}

/// Piecewise monotone cubic Bezier spline constructed from calibration correction points.
#[derive(Debug, Clone, PartialEq)]
pub struct BezierCurve {
    pub points: Vec<Point2D>,
    pub segments: Vec<CubicBezierSegment>,
}

impl BezierCurve {
    /// Builds a Fritsch–Carlson monotone cubic Hermite spline represented as exact cubic Bezier segments.
    pub fn from_points(raw: &[CorrectionPoint]) -> Self {
        let points = normalize_points(raw);
        if points.len() < 2 {
            return Self {
                points,
                segments: Vec::new(),
            };
        }

        let n = points.len();
        let mut h = Vec::with_capacity(n - 1);
        let mut delta = Vec::with_capacity(n - 1);
        for i in 0..(n - 1) {
            let dx = points[i + 1].x - points[i].x;
            let dy = points[i + 1].y - points[i].y;
            h.push(dx);
            delta.push(dy / dx);
        }

        let mut tangents = vec![0.0; n];
        if n == 2 {
            tangents[0] = delta[0];
            tangents[1] = delta[0];
        } else {
            tangents[0] = delta[0];
            tangents[n - 1] = delta[n - 2];

            for i in 1..(n - 1) {
                if delta[i - 1] == 0.0
                    || delta[i] == 0.0
                    || (delta[i - 1] > 0.0) != (delta[i] > 0.0)
                {
                    tangents[i] = 0.0;
                } else {
                    let w1 = 2.0 * h[i] + h[i - 1];
                    let w2 = h[i] + 2.0 * h[i - 1];
                    tangents[i] = (w1 + w2) / (w1 / delta[i - 1] + w2 / delta[i]);
                }
            }

            // Fritsch–Carlson monotonicity clamp so segments cannot overshoot local extrema.
            for i in 0..(n - 1) {
                if delta[i] == 0.0 {
                    tangents[i] = 0.0;
                    tangents[i + 1] = 0.0;
                    continue;
                }
                let alpha = tangents[i] / delta[i];
                let beta = tangents[i + 1] / delta[i];
                let sq = alpha * alpha + beta * beta;
                if sq > 9.0 {
                    let tau = 3.0 / sq.sqrt();
                    tangents[i] = tau * alpha * delta[i];
                    tangents[i + 1] = tau * beta * delta[i];
                }
            }
        }

        let mut segments = Vec::with_capacity(n - 1);
        for i in 0..(n - 1) {
            let p0 = points[i];
            let p3 = points[i + 1];
            let dx_third = h[i] / 3.0;
            let c1 = Point2D {
                x: p0.x + dx_third,
                y: p0.y + tangents[i] * dx_third,
            };
            let c2 = Point2D {
                x: p3.x - dx_third,
                y: p3.y - tangents[i + 1] * dx_third,
            };
            segments.push(CubicBezierSegment { p0, c1, c2, p3 });
        }

        Self { points, segments }
    }

    /// Returns `(min_x, max_x)` if at least one normalized point exists.
    pub fn x_range(&self) -> Option<(f64, f64)> {
        let first = self.points.first()?;
        let last = self.points.last()?;
        Some((first.x, last.x))
    }

    /// Evaluates the correction at `x`, clamping outside the calibrated range and flagging extrapolation.
    pub fn evaluate(&self, x: f64) -> EvalResult {
        if self.points.is_empty() || !x.is_finite() {
            return EvalResult {
                correction: 0.0,
                extrapolated: true,
            };
        }

        if self.points.len() == 1 {
            let p = self.points[0];
            return EvalResult {
                correction: p.y,
                extrapolated: (x - p.x).abs() > DUPLICATE_X_EPSILON,
            };
        }

        let first = self.points[0];
        if x < first.x - DUPLICATE_X_EPSILON {
            return EvalResult {
                correction: first.y,
                extrapolated: true,
            };
        }
        if x <= first.x + DUPLICATE_X_EPSILON {
            return EvalResult {
                correction: first.y,
                extrapolated: false,
            };
        }

        let last = *self.points.last().unwrap();
        if x > last.x + DUPLICATE_X_EPSILON {
            return EvalResult {
                correction: last.y,
                extrapolated: true,
            };
        }
        if x >= last.x - DUPLICATE_X_EPSILON {
            return EvalResult {
                correction: last.y,
                extrapolated: false,
            };
        }

        let idx = self
            .segments
            .partition_point(|seg| seg.p3.x < x)
            .min(self.segments.len() - 1);
        EvalResult {
            correction: self.segments[idx].evaluate_at_x(x),
            extrapolated: false,
        }
    }

    /// Samples points along the Bezier segments for plotting or diagnostics.
    pub fn sample_points(&self, samples_per_segment: usize) -> Vec<Point2D> {
        if self.points.is_empty() {
            return Vec::new();
        }
        if self.segments.is_empty() {
            return self.points.clone();
        }

        let steps = samples_per_segment.max(2);
        let mut out = Vec::with_capacity(self.segments.len() * steps + 1);
        for (seg_idx, seg) in self.segments.iter().enumerate() {
            let start = if seg_idx == 0 { 0 } else { 1 };
            for step in start..=steps {
                let t = step as f64 / steps as f64;
                out.push(seg.evaluate_t(t));
            }
        }
        out
    }

    /// Computes bounding box `(min_x, max_x, min_y, max_y)` across knots and sampled curve points.
    pub fn bounds(&self) -> Option<(f64, f64, f64, f64)> {
        let sampled = self.sample_points(16);
        let first = sampled.first()?;
        let mut min_x = first.x;
        let mut max_x = first.x;
        let mut min_y = first.y;
        let mut max_y = first.y;
        for pt in sampled.iter().chain(self.points.iter()) {
            min_x = min_x.min(pt.x);
            max_x = max_x.max(pt.x);
            min_y = min_y.min(pt.y);
            max_y = max_y.max(pt.y);
        }
        Some((min_x, max_x, min_y, max_y))
    }
}

fn normalize_points(raw: &[CorrectionPoint]) -> Vec<Point2D> {
    let mut finite: Vec<Point2D> = raw
        .iter()
        .filter(|p| p.x.is_finite() && p.y.is_finite())
        .map(|p| Point2D { x: p.x, y: p.y })
        .collect();

    finite.sort_by(|a, b| a.x.total_cmp(&b.x));

    let mut merged: Vec<(Point2D, usize)> = Vec::with_capacity(finite.len());
    for pt in finite {
        if let Some((last, count)) = merged.last_mut() {
            if (pt.x - last.x).abs() <= DUPLICATE_X_EPSILON {
                let new_count = *count + 1;
                last.y = (last.y * (*count as f64) + pt.y) / (new_count as f64);
                *count = new_count;
                continue;
            }
        }
        merged.push((pt, 1));
    }

    merged.into_iter().map(|(pt, _)| pt).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_and_single_point_curves() {
        let empty = BezierCurve::from_points(&[]);
        assert_eq!(
            empty.evaluate(25.0),
            EvalResult {
                correction: 0.0,
                extrapolated: true
            }
        );

        let single = BezierCurve::from_points(&[CorrectionPoint { x: 25.0, y: -0.15 }]);
        assert_eq!(
            single.evaluate(25.0),
            EvalResult {
                correction: -0.15,
                extrapolated: false
            }
        );
        assert_eq!(
            single.evaluate(30.0),
            EvalResult {
                correction: -0.15,
                extrapolated: true
            }
        );
    }

    #[test]
    fn two_point_linear_interpolation() {
        let curve = BezierCurve::from_points(&[
            CorrectionPoint { x: 0.0, y: 0.0 },
            CorrectionPoint { x: 100.0, y: 2.0 },
        ]);
        let mid = curve.evaluate(25.0);
        assert!(!mid.extrapolated);
        assert!((mid.correction - 0.5).abs() < 1e-12);
    }

    #[test]
    fn passes_through_every_point_without_overshoot() {
        let pts = vec![
            CorrectionPoint { x: -20.0, y: 0.12 },
            CorrectionPoint { x: 0.0, y: 0.03 },
            CorrectionPoint { x: 25.0, y: -0.05 },
            CorrectionPoint { x: 50.0, y: -0.11 },
            CorrectionPoint { x: 100.0, y: 0.08 },
        ];
        let curve = BezierCurve::from_points(&pts);
        for p in &pts {
            let res = curve.evaluate(p.x);
            assert!(!res.extrapolated);
            assert!((res.correction - p.y).abs() < 1e-12);
        }

        // Verify monotonicity on the falling region [0, 50]: no overshoot above 0.03 or below -0.11.
        for step in 0..=50 {
            let x = step as f64;
            let y = curve.evaluate(x).correction;
            assert!(y <= 0.03 + 1e-12 && y >= -0.11 - 1e-12, "x={x}, y={y}");
        }
    }

    #[test]
    fn flat_step_does_not_ring_or_overshoot() {
        let pts = vec![
            CorrectionPoint { x: 0.0, y: 0.0 },
            CorrectionPoint { x: 10.0, y: 0.0 },
            CorrectionPoint { x: 20.0, y: 1.0 },
            CorrectionPoint { x: 30.0, y: 1.0 },
        ];
        let curve = BezierCurve::from_points(&pts);
        for x_i in 0..=300 {
            let x = x_i as f64 / 10.0;
            let y = curve.evaluate(x).correction;
            assert!(y >= -1e-12 && y <= 1.0 + 1e-12, "overshoot at x={x}: {y}");
        }
    }

    #[test]
    fn sorts_unsorted_points_merges_duplicates_and_clamps_out_of_range() {
        let curve = BezierCurve::from_points(&[
            CorrectionPoint { x: 50.0, y: 1.0 },
            CorrectionPoint { x: 10.0, y: 0.2 },
            CorrectionPoint { x: 10.0, y: 0.4 },
        ]);
        assert_eq!(curve.points.len(), 2);
        assert!((curve.points[0].y - 0.3).abs() < 1e-12);

        let low = curve.evaluate(0.0);
        assert!(low.extrapolated);
        assert!((low.correction - 0.3).abs() < 1e-12);

        let high = curve.evaluate(80.0);
        assert!(high.extrapolated);
        assert!((high.correction - 1.0).abs() < 1e-12);
    }
}
