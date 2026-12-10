//! Cholesky decomposition for correlated multi-asset MC.

/// Compute the lower-triangular Cholesky factor L such that L Lᵀ = Σ.
///
/// `cov` must be a square n×n positive-definite matrix stored row-major.
/// Returns a row-major lower-triangular matrix (zeros above diagonal).
pub fn cholesky_decompose(cov: &[Vec<f64>]) -> Result<Vec<Vec<f64>>, String> {
    let n = cov.len();
    if n == 0 {
        return Err("empty covariance matrix".into());
    }
    for row in cov {
        if row.len() != n {
            return Err("non-square covariance matrix".into());
        }
    }
    let mut l = vec![vec![0.0; n]; n];
    for i in 0..n {
        for j in 0..=i {
            let mut sum = 0.0;
            for k in 0..j {
                sum += l[i][k] * l[j][k];
            }
            if i == j {
                let diag = cov[i][i] - sum;
                if diag <= 0.0 {
                    return Err(format!("non-positive-definite: diag[{i}] = {diag}"));
                }
                l[i][j] = diag.sqrt();
            } else {
                l[i][j] = (cov[i][j] - sum) / l[j][j];
            }
        }
    }
    Ok(l)
}

/// Multiply lower-triangular L by a vector of independent normals.
/// Returns correlated normals: z_corr = L · z_indep.
pub fn apply_cholesky(l: &[Vec<f64>], z: &[f64]) -> Vec<f64> {
    let n = l.len();
    let mut out = vec![0.0; n];
    for i in 0..n {
        let mut sum = 0.0;
        for j in 0..=i.min(z.len() - 1) {
            sum += l[i][j] * z[j];
        }
        out[i] = sum;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cholesky_identity() {
        let id = vec![vec![1.0, 0.0], vec![0.0, 1.0]];
        let l = cholesky_decompose(&id).unwrap();
        assert!((l[0][0] - 1.0).abs() < 1e-12);
        assert!((l[1][1] - 1.0).abs() < 1e-12);
        assert!((l[1][0]).abs() < 1e-12);
    }

    #[test]
    fn cholesky_2x2() {
        let cov = vec![vec![4.0, 2.0], vec![2.0, 5.0]];
        let l = cholesky_decompose(&cov).unwrap();
        // L = [[2, 0], [1, 2]]
        assert!((l[0][0] - 2.0).abs() < 1e-12);
        assert!((l[1][0] - 1.0).abs() < 1e-12);
        assert!((l[1][1] - 2.0).abs() < 1e-12);
    }

    #[test]
    fn cholesky_reconstructs_cov() {
        let cov = vec![
            vec![1.0, 0.5, 0.3],
            vec![0.5, 1.0, 0.2],
            vec![0.3, 0.2, 1.0],
        ];
        let l = cholesky_decompose(&cov).unwrap();
        let n = cov.len();
        for i in 0..n {
            for j in 0..n {
                let mut sum = 0.0;
                for k in 0..n {
                    sum += l[i][k] * l[j][k];
                }
                assert!(
                    (sum - cov[i][j]).abs() < 1e-10,
                    "reconstruct [{i}][{j}]: {sum} vs {}",
                    cov[i][j]
                );
            }
        }
    }

    #[test]
    fn cholesky_rejects_non_psd() {
        let cov = vec![vec![1.0, 2.0], vec![2.0, 1.0]];
        assert!(cholesky_decompose(&cov).is_err());
    }
}
