//! quant-math: pure-Rust numerical primitives (interpolators and 1D root finders).
//!
//! Zero platform/runtime dependencies — safe for reuse across all pure-quant crates
//! and future open-source extraction.

#![forbid(unsafe_code)]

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

/// Linear interpolation with flat extrapolation. `xs` must be sorted ascending.
pub fn linear_interp(xs: &[f64], ys: &[f64], x: f64) -> Result<f64, MathError> {
    if xs.len() != ys.len() || xs.len() < 2 {
        return Err(MathError::TooFewPoints);
    }
    if x <= xs[0] {
        return Ok(ys[0]);
    }
    if x >= *xs.last().unwrap() {
        return Ok(*ys.last().unwrap());
    }
    let idx = xs.partition_point(|&v| v <= x).saturating_sub(1);
    let (x0, x1, y0, y1) = (xs[idx], xs[idx + 1], ys[idx], ys[idx + 1]);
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

/// Natural cubic spline interpolation with flat extrapolation. `xs` must be strictly ascending.
pub fn cubic_spline_interp(xs: &[f64], ys: &[f64], x: f64) -> Result<f64, MathError> {
    let n = xs.len();
    if n != ys.len() || n < 3 {
        return Err(MathError::TooFewPoints);
    }
    if x <= xs[0] {
        return Ok(ys[0]);
    }
    if x >= *xs.last().unwrap() {
        return Ok(*ys.last().unwrap());
    }
    let m = n - 1;
    let mut h = vec![0.0f64; m];
    let mut alpha = vec![0.0f64; m];
    for i in 0..m {
        h[i] = xs[i + 1] - xs[i];
        if h[i] <= 0.0 {
            return Err(MathError::NotSorted);
        }
    }
    for i in 1..m {
        alpha[i] = 3.0 * ((ys[i + 1] - ys[i]) / h[i] - (ys[i] - ys[i - 1]) / h[i - 1]);
    }
    let mut l = vec![1.0f64; n];
    let mut mu = vec![0.0f64; n];
    let mut z = vec![0.0f64; n];
    for i in 1..m {
        l[i] = 2.0 * (xs[i + 1] - xs[i - 1]) - h[i - 1] * mu[i - 1];
        mu[i] = h[i] / l[i];
        z[i] = (alpha[i] - h[i - 1] * z[i - 1]) / l[i];
    }
    let mut c = vec![0.0f64; n];
    let mut b = vec![0.0f64; m];
    let mut d = vec![0.0f64; m];
    for j in (0..m).rev() {
        c[j] = z[j] - mu[j] * c[j + 1];
        b[j] = (ys[j + 1] - ys[j]) / h[j] - h[j] * (c[j + 1] + 2.0 * c[j]) / 3.0;
        d[j] = (c[j + 1] - c[j]) / (3.0 * h[j]);
    }
    let idx = xs.partition_point(|&v| v <= x).saturating_sub(1).min(m - 1);
    let dx = x - xs[idx];
    Ok(ys[idx] + b[idx] * dx + c[idx] * dx * dx + d[idx] * dx * dx * dx)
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
    if x <= xs[0] {
        return Ok(ys[0]);
    }
    if x >= *xs.last().unwrap() {
        return Ok(*ys.last().unwrap());
    }
    let idx = xs.partition_point(|&v| v <= x).saturating_sub(1).min(n - 2);
    let h = xs[idx + 1] - xs[idx];
    if h <= 0.0 {
        return Err(MathError::NotSorted);
    }
    let delta_i = (ys[idx + 1] - ys[idx]) / h;
    let delta_prev = if idx > 0 {
        (ys[idx] - ys[idx - 1]) / (xs[idx] - xs[idx - 1])
    } else {
        delta_i
    };
    let delta_next = if idx + 2 < n {
        (ys[idx + 2] - ys[idx + 1]) / (xs[idx + 2] - xs[idx + 1])
    } else {
        delta_i
    };
    let d_i = if delta_prev * delta_i <= 0.0 {
        0.0
    } else {
        (2.0 * delta_prev * delta_i) / (delta_prev + delta_i)
    };
    let d_ip1 = if delta_i * delta_next <= 0.0 {
        0.0
    } else {
        (2.0 * delta_i * delta_next) / (delta_i + delta_next)
    };
    let t = (x - xs[idx]) / h;
    let t2 = t * t;
    let t3 = t2 * t;
    let h00 = 2.0 * t3 - 3.0 * t2 + 1.0;
    let h10 = t3 - 2.0 * t2 + t;
    let h01 = -2.0 * t3 + 3.0 * t2;
    let h11 = t3 - t2;
    Ok(h00 * ys[idx] + h10 * h * d_i + h01 * ys[idx + 1] + h11 * h * d_ip1)
}

/// 1D Brent's method root finder (bracketed superlinear convergence, matching QuantLib `Brent`).
pub fn brent<F>(f: F, mut a: f64, mut b: f64, tol: f64, max_iter: usize) -> Result<f64, MathError>
where
    F: Fn(f64) -> f64,
{
    let mut fa = f(a);
    let mut fb = f(b);
    if fa.abs() <= tol {
        return Ok(a);
    }
    if fb.abs() <= tol {
        return Ok(b);
    }
    if fa * fb > 0.0 {
        return Err(MathError::Domain("root not bracketed".into()));
    }
    let mut c = a;
    let mut fc = fa;
    let mut d = b - a;
    let mut e = d;

    for _ in 0..max_iter {
        if (fb > 0.0 && fc > 0.0) || (fb < 0.0 && fc < 0.0) {
            c = a;
            fc = fa;
            d = b - a;
            e = d;
        }
        if fc.abs() < fb.abs() {
            a = b;
            b = c;
            c = a;
            fa = fb;
            fb = fc;
            fc = fa;
        }
        let tol1 = 2.0 * f64::EPSILON * b.abs() + 0.5 * tol;
        let xm = 0.5 * (c - b);
        if xm.abs() <= tol1 || fb.abs() <= tol {
            return Ok(b);
        }
        if e.abs() >= tol1 && fa.abs() > fb.abs() {
            let s = fb / fa;
            let (mut p, mut q) = if (a - c).abs() < f64::EPSILON {
                (2.0 * xm * s, 1.0 - s)
            } else {
                let q_r = fa / fc;
                let r = fb / fc;
                (
                    s * (2.0 * xm * q_r * (q_r - r) - (b - a) * (r - 1.0)),
                    (q_r - 1.0) * (r - 1.0) * (s - 1.0),
                )
            };
            if p > 0.0 {
                q = -q;
            }
            p = p.abs();
            let min1 = 3.0 * xm * q - (tol1 * q).abs();
            let min2 = (e * q).abs();
            if 2.0 * p < min1.min(min2) {
                e = d;
                d = p / q;
            } else {
                d = xm;
                e = d;
            }
        } else {
            d = xm;
            e = d;
        }
        a = b;
        fa = fb;
        if d.abs() > tol1 {
            b += d;
        } else {
            b += if xm >= 0.0 { tol1 } else { -tol1 };
        }
        fb = f(b);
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
pub fn bisect<F: Fn(f64) -> f64>(
    f: F,
    mut lo: f64,
    mut hi: f64,
    tol: f64,
    max_iter: usize,
) -> Result<f64, MathError> {
    let mut flo = f(lo);
    let fhi = f(hi);
    if flo * fhi > 0.0 {
        return Err(MathError::Domain("root not bracketed".into()));
    }
    for _ in 0..max_iter {
        let mid = 0.5 * (lo + hi);
        let fm = f(mid);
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

    #[test]
    fn cubic_spline_monotone() {
        let xs = [0.0, 1.0, 2.0, 3.0, 4.0];
        let ys = [0.0, 1.0, 4.0, 9.0, 16.0];
        let mut prev = -1e30;
        for i in 0..100 {
            let x = i as f64 * 4.0 / 99.0;
            let y = cubic_spline_interp(&xs, &ys, x).unwrap();
            assert!(y >= prev - 1e-10, "not monotone at x={x}: y={y} < prev={prev}");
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
            assert!(y >= prev - 1e-10, "not monotone at x={x}: y={y} < prev={prev}");
            prev = y;
        }
    }
}
