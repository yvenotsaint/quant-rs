//! quant-math: pure-Rust numerical primitives (interpolators and 1D root finders).
//!
//! Zero platform/runtime dependencies — safe for reuse across all pure-quant crates
//! and future open-source extraction.

#![forbid(unsafe_code)]
// CR-RUST-STD lock: zero findings, so production code may never regress. Kept here
// rather than in Cargo.toml because that table would bind the test targets too.
#![deny(static_mut_refs, unreachable_pub)]
#![cfg_attr(
    not(test),
    deny(
        clippy::arithmetic_side_effects,
        clippy::as_conversions,
        clippy::await_holding_lock,
        clippy::cognitive_complexity,
        clippy::else_if_without_else,
        clippy::expect_used,
        clippy::float_cmp,
        clippy::host_endian_bytes,
        clippy::indexing_slicing,
        clippy::iter_over_hash_type,
        clippy::large_futures,
        clippy::large_stack_arrays,
        clippy::let_underscore_future,
        clippy::let_underscore_must_use,
        clippy::mem_forget,
        clippy::panic,
        clippy::shadow_unrelated,
        clippy::todo,
        clippy::too_many_arguments,
        clippy::too_many_lines,
        clippy::unimplemented,
        clippy::unreachable,
        clippy::unwrap_used,
        clippy::wildcard_enum_match_arm,
        clippy::wildcard_imports,
    )
)]

use thiserror::Error;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum MathError {
    #[error("domain error: {0}")]
    Domain(String),
    #[error("not enough data points for interpolation")]
    TooFewPoints,
    #[error("negative or non-positive value not allowed for log-linear interpolation")]
    NegativeValue,
    #[error("arrays must be strictly sorted ascending")]
    NotSorted,
}

/// The value at the first or last knot when `x` lies on or beyond it, else `None`.
fn flat_extrapolation(xs: &[f64], ys: &[f64], x: f64) -> Option<f64> {
    if x <= *xs.first()? {
        return ys.first().copied();
    }
    if x >= *xs.last()? {
        return ys.last().copied();
    }
    None
}

/// Index of the segment `[xs[i], xs[i + 1])` that holds `x`.
fn segment_index(xs: &[f64], x: f64) -> usize {
    xs.partition_point(|&v| v <= x).saturating_sub(1)
}

/// The knots `(x0, y0, x1, y1)` at both ends of segment `idx`, or `None` past the last one.
fn segment(xs: &[f64], ys: &[f64], idx: usize) -> Option<(f64, f64, f64, f64)> {
    let next = idx.checked_add(1)?;
    Some((*xs.get(idx)?, *ys.get(idx)?, *xs.get(next)?, *ys.get(next)?))
}

/// Linear interpolation with flat extrapolation. `xs` must be sorted ascending.
pub fn linear_interp(xs: &[f64], ys: &[f64], x: f64) -> Result<f64, MathError> {
    if xs.len() != ys.len() || xs.len() < 2 {
        return Err(MathError::TooFewPoints);
    }
    if let Some(y) = flat_extrapolation(xs, ys, x) {
        return Ok(y);
    }
    let (x0, y0, x1, y1) = segment(xs, ys, segment_index(xs, x)).ok_or(MathError::NotSorted)?;
    let t = (x - x0) / (x1 - x0);
    Ok(y0 + (y1 - y0) * t)
}

/// Log-linear interpolation with flat extrapolation. All `ys` must be strictly positive.
pub fn log_linear_interp(xs: &[f64], ys: &[f64], x: f64) -> Result<f64, MathError> {
    if xs.len() != ys.len() || xs.len() < 2 {
        return Err(MathError::TooFewPoints);
    }
    for &y in ys {
        if y <= 0.0 {
            return Err(MathError::NegativeValue);
        }
    }
    let log_ys: Vec<f64> = ys.iter().map(|y| y.ln()).collect();
    let log_result = linear_interp(xs, &log_ys, x)?;
    Ok(log_result.exp())
}

/// Differences between neighbours: `v[i + 1] - v[i]`.
fn differences(values: &[f64]) -> Vec<f64> {
    let next = values.iter().skip(1);
    values.iter().zip(next).map(|(v0, v1)| v1 - v0).collect()
}

/// Forward sweep of the natural-spline tridiagonal system: `(mu, z)` for every knot but the last.
fn spline_forward_sweep(xs: &[f64], widths: &[f64], slopes: &[f64]) -> Vec<(f64, f64)> {
    let spans = xs.iter().zip(xs.iter().skip(2)).map(|(x0, x2)| x2 - x0);
    let width_pairs = widths.iter().zip(widths.iter().skip(1));
    let slope_pairs = slopes.iter().zip(slopes.iter().skip(1));

    let (mut mu, mut z) = (0.0_f64, 0.0_f64);
    let mut rows = Vec::with_capacity(widths.len());
    rows.push((mu, z));
    for ((span, (h_prev, h)), (slope_prev, slope)) in spans.zip(width_pairs).zip(slope_pairs) {
        let alpha = 3.0 * (slope - slope_prev);
        let l = 2.0 * span - h_prev * mu;
        mu = h / l;
        z = (alpha - h_prev * z) / l;
        rows.push((mu, z));
    }
    rows
}

/// Natural cubic spline interpolation with flat extrapolation. `xs` must be strictly ascending.
pub fn cubic_spline_interp(xs: &[f64], ys: &[f64], x: f64) -> Result<f64, MathError> {
    if xs.len() != ys.len() || xs.len() < 3 {
        return Err(MathError::TooFewPoints);
    }
    if let Some(y) = flat_extrapolation(xs, ys, x) {
        return Ok(y);
    }
    let widths = differences(xs);
    if widths.iter().any(|&h| h <= 0.0) {
        return Err(MathError::NotSorted);
    }
    let slopes: Vec<f64> = differences(ys)
        .iter()
        .zip(&widths)
        .map(|(dy, h)| dy / h)
        .collect();
    let rows = spline_forward_sweep(xs, &widths, &slopes);

    // Back substitution runs from the last segment down to the one that holds `x`.
    let idx = segment_index(xs, x).min(widths.len().saturating_sub(1));
    let mut c_next = 0.0_f64;
    let segments = rows.iter().zip(&widths).zip(&slopes);
    for (j, (((mu, z), h), slope)) in segments.enumerate().rev() {
        let c = z - mu * c_next;
        if j == idx {
            let (x0, y0, _, _) = segment(xs, ys, idx).ok_or(MathError::NotSorted)?;
            let b = slope - h * (c_next + 2.0 * c) / 3.0;
            let d = (c_next - c) / (3.0 * h);
            let dx = x - x0;
            return Ok(y0 + b * dx + c * dx * dx + d * dx * dx * dx);
        }
        c_next = c;
    }
    Err(MathError::TooFewPoints)
}

/// Secant slope of segment `idx`, or `None` past the last one.
fn segment_slope(xs: &[f64], ys: &[f64], idx: usize) -> Option<f64> {
    let (x0, y0, x1, y1) = segment(xs, ys, idx)?;
    Some((y1 - y0) / (x1 - x0))
}

/// Harmonic mean of two neighbouring slopes; zero at a local extremum.
fn limited_slope(left: f64, right: f64) -> f64 {
    if left * right <= 0.0 {
        0.0
    } else {
        (2.0 * left * right) / (left + right)
    }
}

/// Monotone-preserving cubic Hermite interpolation (Fritsch-Carlson) with flat extrapolation.
pub fn monotone_convex_interp(xs: &[f64], ys: &[f64], x: f64) -> Result<f64, MathError> {
    let n = xs.len();
    if n != ys.len() || n < 2 {
        return Err(MathError::TooFewPoints);
    }
    if n == 2 {
        return linear_interp(xs, ys, x);
    }
    if let Some(y) = flat_extrapolation(xs, ys, x) {
        return Ok(y);
    }
    let idx = segment_index(xs, x).min(n.saturating_sub(2));
    let (x0, y0, x1, y1) = segment(xs, ys, idx).ok_or(MathError::NotSorted)?;
    let h = x1 - x0;
    if h <= 0.0 {
        return Err(MathError::NotSorted);
    }
    // The first and last segments have one neighbour, so their own slope stands in.
    let slope = (y1 - y0) / h;
    let slope_prev = idx
        .checked_sub(1)
        .and_then(|i| segment_slope(xs, ys, i))
        .unwrap_or(slope);
    let slope_next = segment_slope(xs, ys, idx.saturating_add(1)).unwrap_or(slope);
    let d0 = limited_slope(slope_prev, slope);
    let d1 = limited_slope(slope, slope_next);

    let t = (x - x0) / h;
    let t2 = t * t;
    let t3 = t2 * t;
    let h00 = 2.0 * t3 - 3.0 * t2 + 1.0;
    let h10 = t3 - 2.0 * t2 + t;
    let h01 = -2.0 * t3 + 3.0 * t2;
    let h11 = t3 - t2;
    Ok(h00 * y0 + h10 * h * d0 + h01 * y1 + h11 * h * d1)
}

/// Working state of [`brent`]: iterates with their function values, and the last two steps.
struct BrentState {
    /// Previous iterate.
    a: f64,
    fa: f64,
    /// Best iterate so far.
    b: f64,
    fb: f64,
    /// Other end of the bracket: `f(c)` and `f(b)` have opposite signs.
    c: f64,
    fc: f64,
    /// Current step.
    d: f64,
    /// Step before that.
    e: f64,
}

impl BrentState {
    /// Restores the invariants: `b` and `c` bracket the root and `b` is the better end.
    fn rebracket(&mut self) {
        if (self.fb > 0.0 && self.fc > 0.0) || (self.fb < 0.0 && self.fc < 0.0) {
            self.c = self.a;
            self.fc = self.fa;
            self.d = self.b - self.a;
            self.e = self.d;
        }
        if self.fc.abs() < self.fb.abs() {
            self.a = self.b;
            self.b = self.c;
            self.c = self.a;
            self.fa = self.fb;
            self.fb = self.fc;
            self.fc = self.fa;
        }
    }

    /// Secant or inverse-quadratic step as `(p, q)`: the step is `p / q` and `p >= 0`.
    fn interpolated_step(&self, half_width: f64) -> (f64, f64) {
        let s = self.fb / self.fa;
        let (p, q) = if (self.a - self.c).abs() < f64::EPSILON {
            (2.0 * half_width * s, 1.0 - s)
        } else {
            let q_r = self.fa / self.fc;
            let r = self.fb / self.fc;
            (
                s * (2.0 * half_width * q_r * (q_r - r) - (self.b - self.a) * (r - 1.0)),
                (q_r - 1.0) * (r - 1.0) * (s - 1.0),
            )
        };
        (p.abs(), if p > 0.0 { -q } else { q })
    }

    /// Picks the next step: interpolation while it converges fast enough, else bisection.
    fn choose_step(&mut self, half_width: f64, step_tol: f64) {
        if self.e.abs() >= step_tol && self.fa.abs() > self.fb.abs() {
            let (p, q) = self.interpolated_step(half_width);
            let min1 = 3.0 * half_width * q - (step_tol * q).abs();
            let min2 = (self.e * q).abs();
            if 2.0 * p < min1.min(min2) {
                self.e = self.d;
                self.d = p / q;
                return;
            }
        }
        self.d = half_width;
        self.e = self.d;
    }

    /// Moves `b` by the chosen step, or by `step_tol` toward the root if the step is smaller.
    fn advance(&mut self, half_width: f64, step_tol: f64) {
        self.a = self.b;
        self.fa = self.fb;
        self.b += if self.d.abs() > step_tol {
            self.d
        } else if half_width >= 0.0 {
            step_tol
        } else {
            -step_tol
        };
    }
}

/// Passes `value` through, or fails if it is NaN: a NaN has no sign, so it cannot bracket a root.
fn reject_nan(value: f64) -> Result<f64, MathError> {
    if value.is_nan() {
        return Err(MathError::Domain("function returned NaN".into()));
    }
    Ok(value)
}

/// 1D Brent's method root finder (bracketed superlinear convergence, matching QuantLib `Brent`).
///
/// # Errors
///
/// [`MathError::Domain`] if the root is not bracketed, `f` returns NaN at a point the search
/// relies on, or the search does not converge in `max_iter` steps.
pub fn brent<F>(f: F, a: f64, b: f64, tol: f64, max_iter: usize) -> Result<f64, MathError>
where
    F: Fn(f64) -> f64,
{
    let fa = f(a);
    let fb = f(b);
    if fa.abs() <= tol {
        return Ok(a);
    }
    if fb.abs() <= tol {
        return Ok(b);
    }
    reject_nan(fa)?;
    reject_nan(fb)?;
    if fa * fb > 0.0 {
        return Err(MathError::Domain("root not bracketed".into()));
    }
    let step = b - a;
    let mut state = BrentState {
        a,
        fa,
        b,
        fb,
        c: a,
        fc: fa,
        d: step,
        e: step,
    };

    for _ in 0..max_iter {
        state.rebracket();
        let step_tol = 2.0 * f64::EPSILON * state.b.abs() + 0.5 * tol;
        let half_width = 0.5 * (state.c - state.b);
        if half_width.abs() <= step_tol || state.fb.abs() <= tol {
            return Ok(state.b);
        }
        state.choose_step(half_width, step_tol);
        state.advance(half_width, step_tol);
        state.fb = reject_nan(f(state.b))?;
    }
    Err(MathError::Domain("brent did not converge".into()))
}

/// 1D Newton-Raphson root finder.
pub fn newton<F, FP>(
    f: F,
    f_prime: FP,
    guess: f64,
    tol: f64,
    max_iter: usize,
) -> Result<f64, MathError>
where
    F: Fn(f64) -> f64,
    FP: Fn(f64) -> f64,
{
    let mut x = guess;
    for _ in 0..max_iter {
        let fx = f(x);
        if fx.abs() < tol {
            return Ok(x);
        }
        let fp = f_prime(x);
        if fp.abs() < 1e-14 {
            return Err(MathError::Domain("zero derivative".into()));
        }
        x -= fx / fp;
    }
    Err(MathError::Domain("did not converge".into()))
}

/// 1D bisection root finder on a bracket `[lo, hi]` where `f(lo)` and `f(hi)` have opposite signs.
///
/// # Errors
///
/// [`MathError::Domain`] if the root is not bracketed, `f` returns NaN at either end or at a
/// midpoint, or the search does not converge in `max_iter` steps.
pub fn bisect<F: Fn(f64) -> f64>(
    f: F,
    mut lo: f64,
    mut hi: f64,
    tol: f64,
    max_iter: usize,
) -> Result<f64, MathError> {
    let mut flo = reject_nan(f(lo))?;
    let fhi = reject_nan(f(hi))?;
    if flo * fhi > 0.0 {
        return Err(MathError::Domain("root not bracketed".into()));
    }
    for _ in 0..max_iter {
        let mid = 0.5 * (lo + hi);
        let fm = reject_nan(f(mid))?;
        if fm.abs() < tol || (hi - lo).abs() < tol {
            return Ok(mid);
        }
        if fm * flo < 0.0 {
            hi = mid;
        } else {
            lo = mid;
            flo = fm;
        }
    }
    Err(MathError::Domain("bisection did not converge".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linear_interp_midpoint() {
        let xs = [0.0, 1.0, 2.0];
        let ys = [0.0, 10.0, 20.0];
        assert!((linear_interp(&xs, &ys, 0.5).unwrap() - 5.0).abs() < 1e-9);
    }

    #[test]
    fn newton_finds_sqrt2() {
        let r = newton(|x| x * x - 2.0, |x| 2.0 * x, 1.0, 1e-12, 50).unwrap();
        assert!((r - 2f64.sqrt()).abs() < 1e-10);
    }

    #[test]
    fn bisect_finds_sqrt2() {
        let r = bisect(|x| x * x - 2.0, 1.0, 2.0, 1e-12, 100).unwrap();
        assert!((r - 2f64.sqrt()).abs() < 1e-10);
    }

    fn assert_nan_error(result: Result<f64, MathError>) {
        assert_eq!(
            result,
            Err(MathError::Domain("function returned NaN".into()))
        );
    }

    #[test]
    fn bracketing_solvers_reject_nan_inside_the_bracket() {
        // Opposite signs at the ends, no root, NaN in between.
        let f = |x: f64| {
            if x <= 0.0 {
                -1.0
            } else if x >= 1.0 {
                1.0
            } else {
                f64::NAN
            }
        };
        assert_nan_error(bisect(f, 0.0, 1.0, 1e-10, 200));
        assert_nan_error(brent(f, 0.0, 1.0, 1e-10, 200));
    }

    #[test]
    fn bracketing_solvers_reject_nan_at_either_end() {
        let nan_high = |x: f64| if x > 0.3 { f64::NAN } else { -1.0 };
        let nan_low = |x: f64| if x < 0.7 { f64::NAN } else { 1.0 };
        assert_nan_error(bisect(nan_high, 0.0, 1.0, 1e-10, 200));
        assert_nan_error(brent(nan_high, 0.0, 1.0, 1e-10, 200));
        assert_nan_error(bisect(nan_low, 0.0, 1.0, 1e-10, 200));
        assert_nan_error(brent(nan_low, 0.0, 1.0, 1e-10, 200));
    }

    #[test]
    fn brent_keeps_a_root_at_one_end_when_the_other_is_nan() {
        let f = |x: f64| if x > 0.5 { f64::NAN } else { x };
        assert_eq!(brent(f, 0.0, 1.0, 1e-10, 200), Ok(0.0));
        assert_eq!(brent(f, 1.0, 0.0, 1e-10, 200), Ok(0.0));
    }

    #[test]
    fn cubic_spline_monotone() {
        let xs = [0.0, 1.0, 2.0, 3.0, 4.0];
        let ys = [0.0, 1.0, 4.0, 9.0, 16.0];
        let mut prev = -1e30;
        for i in 0..100 {
            let x = i as f64 * 4.0 / 99.0;
            let y = cubic_spline_interp(&xs, &ys, x).unwrap();
            assert!(
                y >= prev - 1e-10,
                "not monotone at x={x}: y={y} < prev={prev}"
            );
            prev = y;
        }
    }

    #[test]
    fn cubic_spline_exact_at_knots() {
        let xs = [0.0, 1.0, 2.0, 3.0];
        let ys = [10.0, 20.0, 30.0, 40.0];
        for i in 0..xs.len() {
            let y = cubic_spline_interp(&xs, &ys, xs[i]).unwrap();
            assert!((y - ys[i]).abs() < 1e-10);
        }
    }

    #[test]
    fn log_linear_preserves_monotonicity() {
        let xs = [0.0, 1.0, 2.0, 3.0];
        let ys = [1.0, 0.95, 0.88, 0.80];
        let mut prev = 1e30;
        for i in 0..100 {
            let x = i as f64 * 3.0 / 99.0;
            let y = log_linear_interp(&xs, &ys, x).unwrap();
            assert!(y <= prev + 1e-10);
            prev = y;
        }
    }

    #[test]
    fn log_linear_rejects_negative_values() {
        let xs = [0.0, 1.0];
        let ys = [1.0, -0.5];
        assert!(matches!(
            log_linear_interp(&xs, &ys, 0.5),
            Err(MathError::NegativeValue)
        ));
    }

    #[test]
    fn monotone_convex_preserves_monotonicity() {
        let xs = [0.0, 0.5, 1.0, 2.0, 5.0, 10.0];
        let ys = [0.02, 0.025, 0.03, 0.035, 0.04, 0.042];
        let mut prev = -1e30;
        for i in 0..1000 {
            let x = i as f64 * 10.0 / 999.0;
            let y = monotone_convex_interp(&xs, &ys, x).unwrap();
            assert!(
                y >= prev - 1e-10,
                "not monotone at x={x}: y={y} < prev={prev}"
            );
            prev = y;
        }
    }
}
