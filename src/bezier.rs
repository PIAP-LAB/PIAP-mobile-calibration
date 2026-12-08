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
    /// Evaluates `y(x)` directly for segments whose control-point x coordinates lie at thirds.
    /// Because `x(t) = x0 + t * (x3 - x0)` is exact, `t` is solved in closed form.
    #[must_use]
    pub fn evaluate_at_x(&self, x: f64) -> f64 {
        let span = self.p3.x - self.p0.x;
        if span.abs() <= DUPLICATE_X_EPSILON {
            return self.p0.y;
        }
        let t = ((x - self.p0.x) / span).clamp(0.0, 1.0);
        let u = 1.0 - t;
        let u2 = u * u;
        let t2 = t * t;
        (u2 * u) * self.p0.y
            + (3.0 * u2 * t) * self.c1.y
            + (3.0 * u * t2) * self.c2.y
            + (t2 * t) * self.p3.y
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
    #[must_use]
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
    #[must_use]
    pub fn x_range(&self) -> Option<(f64, f64)> {
        let first = self.points.first()?;
        let last = self.points.last()?;
        Some((first.x, last.x))
    }

    /// Evaluates the correction at `x`, clamping outside the calibrated range and flagging extrapolation.
    #[must_use]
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

    /// Computes exact bounding box `(min_x, max_x, min_y, max_y)` in O(n) with zero allocations.
    /// Because monotone cubic Hermite segments never overshoot knot values, extrema lie at knots.
    #[must_use]
    pub fn bounds(&self) -> Option<(f64, f64, f64, f64)> {
        let first = self.points.first()?;
        let last = self.points.last()?;
        let mut min_y = first.y;
        let mut max_y = first.y;
        for pt in &self.points[1..] {
            min_y = min_y.min(pt.y);
            max_y = max_y.max(pt.y);
        }
        Some((first.x, last.x, min_y, max_y))
    }
}

fn normalize_points(raw: &[CorrectionPoint]) -> Vec<Point2D> {
    let mut points: Vec<Point2D> = raw
        .iter()
        .filter(|p| p.x.is_finite() && p.y.is_finite())
        .map(|p| Point2D { x: p.x, y: p.y })
        .collect();

    if points.len() <= 1 {
        return points;
    }

    points.sort_unstable_by(|a, b| a.x.total_cmp(&b.x));

    let mut write = 0usize;
    let mut dup_count = 1usize;
    for read in 1..points.len() {
        let pt = points[read];
        if (pt.x - points[write].x).abs() <= DUPLICATE_X_EPSILON {
            let prev = dup_count as f64;
            dup_count += 1;
            points[write].y = (points[write].y * prev + pt.y) / (dup_count as f64);
        } else {
            write += 1;
            points[write] = pt;
            dup_count = 1;
        }
    }
    points.truncate(write + 1);
    points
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
        assert_eq!(empty.bounds(), None);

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
        assert_eq!(single.bounds(), Some((25.0, 25.0, -0.15, -0.15)));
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
    fn passes_through_every_point_and_reports_exact_bounds() {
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

        assert_eq!(curve.bounds(), Some((-20.0, 100.0, -0.11, 0.12)));

        // Verify monotonicity on the falling region [0, 50]: no overshoot above 0.03 or below -0.11.
        for step in 0..=50 {
            let x = f64::from(step);
            let y = curve.evaluate(x).correction;
            assert!((-0.11 - 1e-12..=0.03 + 1e-12).contains(&y), "x={x}, y={y}");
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
            let x = f64::from(x_i) / 10.0;
            let y = curve.evaluate(x).correction;
            assert!(
                (-1e-12..=1.0 + 1e-12).contains(&y),
                "overshoot at x={x}: {y}"
            );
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
