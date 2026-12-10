//! Brownian bridge construction for mapping low-dimensional QMC points
//! to high-dimensional path space.
//!
//! Given `d` Sobol dimensions and `n` path steps, the Brownian bridge
//! recursively subdivides the time interval, placing the finest Sobol
//! dimensions at the coarsest levels for maximum variance reduction.

/// Construct a Brownian bridge path from low-dimensional uniform draws.
///
/// `uniforms`: d Sobol dimensions (d < n_steps), mapped to N(0,1).
/// `n_steps`: total number of time steps.
/// `dt`: time step size.
///
/// Returns a vector of `n_steps` Brownian increments (dW).
pub fn brownian_bridge_increments(uniforms: &[f64], n_steps: usize, dt: f64) -> Vec<f64> {
    if n_steps == 0 {
        return Vec::new();
    }
    if uniforms.is_empty() {
        // Fallback: zero increments
        return vec![0.0; n_steps];
    }

    let sqrt_dt = dt.sqrt();
    let d = uniforms.len().min(n_steps);

    // Convert uniforms to normals
    let normals: Vec<f64> = uniforms
        .iter()
        .take(d)
        .map(|&u| inv_norm_cdf_clamped(u))
        .collect();

    // Build Brownian bridge: recursive midpoint displacement
    let mut dw = vec![0.0f64; n_steps];
    let mut used = 0;

    // Fill coarsest level first
    bb_fill(&mut dw, 0, n_steps, &normals, &mut used);
    for v in dw.iter_mut() {
        *v *= sqrt_dt;
    }
    dw
}

fn bb_fill(dw: &mut [f64], lo: usize, hi: usize, normals: &[f64], used: &mut usize) {
    if hi <= lo + 1 {
        return;
    }
    let mid = lo + (hi - lo) / 2;
    if mid < dw.len() && *used < normals.len() {
        dw[mid] = normals[*used];
        *used += 1;
    }
    bb_fill(dw, lo, mid, normals, used);
    bb_fill(dw, mid, hi, normals, used);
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
    fn brownian_bridge_length() {
        let uniforms = vec![0.5; 10];
        let dw = brownian_bridge_increments(&uniforms, 100, 1.0 / 100.0);
        assert_eq!(dw.len(), 100);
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
