//! Brownian bridge construction for mapping low-dimensional QMC points
//! to high-dimensional path space.
//!
//! Uses exact conditional Gaussian bridge interpolation:
//!   W(t_mid) | W(t_lo), W(t_hi) ~ N(mean, var)
//! where
//!   mean = ((hi - mid) * W(t_lo) + (mid - lo) * W(t_hi)) / (hi - lo)
//!   var  = ((mid - lo) * (hi - mid) / (hi - lo)) * dt.

use std::collections::VecDeque;

/// Construct Brownian increments `dW[0..n_steps]` from `uniforms` using exact
/// breadth-first Brownian bridge construction.
///
/// The first uniform maps to the terminal value `W(T)`, subsequent uniforms
/// refine the coarsest dyadic midpoints. If `uniforms.len() < n_steps`, the
/// finest unseeded sub-intervals follow their exact conditional expectation
/// (preserving `sum(dW) == W(T)` with zero artificial zero-increment gaps).
pub fn brownian_bridge_increments(uniforms: &[f64], n_steps: usize, dt: f64) -> Vec<f64> {
    if n_steps == 0 {
        return Vec::new();
    }
    if uniforms.is_empty() || dt <= 0.0 {
        return vec![0.0; n_steps];
    }

    let normals: Vec<f64> = uniforms
        .iter()
        .take(n_steps)
        .map(|&u| inv_norm_cdf_clamped(u))
        .collect();

    // W[0..=n_steps], W[0] = 0.0
    let mut w = vec![0.0_f64; n_steps + 1];
    let total_t = n_steps as f64 * dt;
    w[n_steps] = total_t.sqrt() * normals[0];

    let mut used = 1usize;
    let mut queue: VecDeque<(usize, usize)> = VecDeque::new();
    if n_steps > 1 {
        queue.push_back((0, n_steps));
    }

    while let Some((lo, hi)) = queue.pop_front() {
        if hi <= lo + 1 {
            continue;
        }
        let mid = lo + (hi - lo) / 2;
        let span = (hi - lo) as f64;
        let left = (mid - lo) as f64;
        let right = (hi - mid) as f64;

        let cond_mean = (right * w[lo] + left * w[hi]) / span;
        let cond_std = (left * right / span * dt).sqrt();
        let z = if used < normals.len() {
            let v = normals[used];
            used += 1;
            v
        } else {
            0.0
        };
        w[mid] = cond_mean + cond_std * z;

        if mid > lo + 1 {
            queue.push_back((lo, mid));
        }
        if hi > mid + 1 {
            queue.push_back((mid, hi));
        }
    }

    let mut dw = Vec::with_capacity(n_steps);
    for i in 0..n_steps {
        dw.push(w[i + 1] - w[i]);
    }
    dw
}

/// Clamp-safe inverse normal CDF.
fn inv_norm_cdf_clamped(p: f64) -> f64 {
    let p = p.clamp(1e-10, 1.0 - 1e-10);
    crate::sobol::inv_norm_cdf(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brownian_bridge_length_and_terminal_sum() {
        let uniforms = vec![0.841344746; 10]; // Z_0 ≈ 1.0
        let n = 100;
        let dt = 1.0 / n as f64;
        let dw = brownian_bridge_increments(&uniforms, n, dt);
        assert_eq!(dw.len(), n);
        let sum: f64 = dw.iter().sum();
        let expected_w_t = (n as f64 * dt).sqrt() * inv_norm_cdf_clamped(uniforms[0]);
        assert!(
            (sum - expected_w_t).abs() < 1e-12,
            "sum(dW)={sum} must equal W(T)={expected_w_t}"
        );
        // Every increment should be non-zero (no zero-filled gaps)
        assert!(dw.iter().all(|&x| x.abs() > 1e-9));
    }

    #[test]
    fn brownian_bridge_zero_steps() {
        let dw = brownian_bridge_increments(&[0.5], 0, 0.1);
        assert!(dw.is_empty());
    }

    #[test]
    fn brownian_bridge_increments_finite() {
        let uniforms: Vec<f64> = (0..32).map(|i| ((i * 7 + 3) % 97) as f64 / 97.0).collect();
        let dw = brownian_bridge_increments(&uniforms, 252, 1.0 / 252.0);
        for v in &dw {
            assert!(v.is_finite(), "non-finite increment: {v}");
        }
    }
}
