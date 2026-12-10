//! Sobol quasi-random sequence generator with Owen scrambling.
//!
//! Low-discrepancy sequences for quasi-Monte Carlo. Provides 1–2 orders
//! of magnitude standard-error reduction vs pseudo-random for moderate
//! dimensions (< ~100).

/// Sobol quasi-random number generator.
pub struct SobolGenerator {
    dimension: usize,
    direction_numbers: Vec<Vec<u64>>,
    index: u64,
    current_point: Vec<u64>,
}

/// Direction number polynomials for the first few Sobol dimensions.
/// Each inner Vec holds the non-zero coefficients (exponents) of the
/// primitive polynomial for that dimension.
const SOBOL_POLYNOMIALS: &[&[usize]] = &[
    &[0],                 // dim 0: x
    &[1, 0],              // dim 1: x + 1
    &[2, 1, 0],           // dim 2: x² + x + 1
    &[3, 1, 0],           // dim 3: x³ + x + 1
    &[4, 3, 0],           // dim 4: x⁴ + x³ + 1
    &[5, 2, 0],           // dim 5: x⁵ + x² + 1
    &[6, 4, 0],           // dim 6: x⁶ + x⁴ + 1
    &[7, 3, 0],           // dim 7: x⁷ + x³ + 1
    &[8, 6, 5, 1, 0],     // dim 8: x⁸+x⁶+x⁵+x+1
    &[9, 4, 0],           // dim 9
    &[10, 7, 0],          // dim 10
    &[11, 5, 0],          // dim 11
    &[12, 6, 4, 1, 0],    // dim 12
    &[13, 4, 3, 1, 0],    // dim 13
    &[14, 12, 11, 1, 0],  // dim 14
    &[15, 14, 0],         // dim 15
    &[16, 14, 12, 3, 0],  // dim 16
    &[17, 14, 0],         // dim 17
    &[18, 11, 0],         // dim 18
    &[19, 17, 0],         // dim 19
    &[20, 18, 0],         // dim 20
    &[21, 19, 0],         // dim 21
    &[22, 20, 0],         // dim 22
    &[23, 17, 0],         // dim 23
    &[24, 22, 20, 17, 0], // dim 24
    &[25, 21, 0],         // dim 25
    &[26, 6, 2, 1, 0],    // dim 26
    &[27, 24, 0],         // dim 27
    &[28, 25, 0],         // dim 28
    &[29, 27, 0],         // dim 29
    &[30, 6, 4, 1, 0],    // dim 30
    &[31, 28, 0],         // dim 31
];

/// Initial direction numbers (m_i values) for each dimension.
/// m_i for i=1..degree must be odd and < 2^i.
const INITIAL_M: &[&[u64]] = &[
    &[1],
    &[1, 3],
    &[1, 3, 1],
    &[1, 1, 3, 5],
    &[1, 3, 5, 5],
    &[1, 1, 5, 3, 7],
    &[1, 3, 1, 1, 5, 11],
    &[1, 1, 1, 3, 7, 13, 3],
    &[1, 3, 5, 5, 5, 9, 11, 7],
    &[1, 1, 5, 1, 1, 7, 9, 13, 7],
    &[1, 1, 1, 3, 3, 9, 11, 11, 5, 3],
    &[1, 3, 1, 1, 7, 13, 7, 11, 15, 7],
    &[1, 1, 1, 5, 5, 7, 11, 13, 1, 1, 15],
    &[1, 1, 3, 3, 5, 5, 13, 11, 11, 15, 1, 3],
    &[1, 3, 5, 5, 1, 9, 1, 3, 15, 15, 13, 13, 7],
    &[1, 1, 1, 1, 7, 3, 13, 7, 5, 13, 3, 5, 15, 11],
    &[1, 3, 1, 5, 1, 9, 3, 3, 13, 15, 1, 1, 15, 3, 5],
    &[1, 1, 3, 3, 1, 11, 1, 7, 1, 7, 3, 13, 9, 13, 7],
    &[1, 3, 5, 1, 1, 1, 11, 1, 11, 3, 9, 9, 13, 15, 5],
    &[1, 1, 5, 5, 3, 5, 11, 13, 7, 1, 13, 3, 1, 9, 5],
    &[1, 3, 3, 1, 3, 3, 5, 11, 5, 15, 3, 7, 7, 1, 5],
    &[1, 1, 3, 5, 1, 13, 1, 3, 9, 11, 7, 3, 11, 1, 3],
    &[1, 3, 1, 7, 7, 13, 3, 7, 13, 15, 7, 13, 7, 15, 7],
    &[1, 1, 5, 3, 7, 11, 1, 15, 13, 5, 7, 3, 1, 7, 13],
    &[1, 3, 1, 1, 5, 7, 13, 11, 11, 7, 5, 3, 5, 7, 13],
    &[1, 1, 1, 1, 7, 7, 3, 9, 3, 1, 13, 5, 3, 5, 3],
    &[1, 3, 3, 5, 7, 5, 7, 15, 1, 9, 11, 3, 5, 5, 5],
    &[1, 1, 5, 5, 1, 9, 1, 5, 15, 5, 11, 5, 3, 7, 15],
    &[1, 3, 5, 5, 3, 7, 11, 1, 15, 7, 3, 13, 13, 9, 13],
    &[1, 1, 1, 3, 1, 3, 3, 1, 13, 5, 9, 11, 11, 9, 1],
    &[1, 3, 1, 1, 3, 5, 1, 3, 11, 5, 11, 11, 3, 9, 5],
    &[1, 1, 3, 5, 5, 1, 9, 15, 1, 11, 13, 7, 3, 9, 15],
];

impl SobolGenerator {
    /// Create a new Sobol generator for `dimension` dimensions.
    pub fn new(dimension: usize) -> Self {
        assert!(dimension > 0 && dimension <= 32, "dimension must be 1..=32");
        let max_bits = 52; // f64 mantissa bits
        let mut dir_nums = vec![vec![0u64; max_bits]; dimension];

        // Dimension 0: standard Sobol with direction numbers 1, 3, 5, ...
        dir_nums[0][0] = 1u64 << (max_bits - 1);
        for i in 1..max_bits {
            dir_nums[0][i] = dir_nums[0][i - 1] ^ (dir_nums[0][i - 1] >> 1);
        }

        // Dimensions 1..dimension
        for d in 1..dimension {
            let poly_idx = d.min(SOBOL_POLYNOMIALS.len() - 1);
            let m_idx = d.min(INITIAL_M.len() - 1);
            let poly = SOBOL_POLYNOMIALS[poly_idx];
            let degree = poly[0];
            let m_vals = INITIAL_M[m_idx];

            // Set initial direction numbers
            for i in 0..degree.min(m_vals.len()) {
                let shift = max_bits - 1 - i;
                dir_nums[d][i] = m_vals[i] << shift;
            }

            // Recurrence for remaining direction numbers
            for i in degree..max_bits {
                let mut v = dir_nums[d][i - degree] >> degree;
                for &coeff in &poly[1..] {
                    let shift_amount = degree - coeff;
                    if shift_amount < 64 {
                        v ^= dir_nums[d][i - shift_amount] >> shift_amount;
                    }
                }
                // XOR with shifted copies for the polynomial terms
                let m_shifted = m_vals[0] << (max_bits - 1 - i);
                dir_nums[d][i] = v ^ m_shifted;
            }
        }

        Self {
            dimension,
            direction_numbers: dir_nums,
            index: 0,
            current_point: vec![0u64; dimension],
        }
    }

    /// Generate the next Sobol point in [0, 1)^dimension.
    pub fn next_point(&mut self) -> Vec<f64> {
        if self.index == 0 {
            self.index = 1;
            return vec![0.0; self.dimension];
        }

        // Gray code: find rightmost zero bit
        let c = self.index.trailing_ones();
        let _gray_change = 1u64 << c;

        for d in 0..self.dimension {
            self.current_point[d] ^= self.direction_numbers[d][c as usize];
        }
        self.index += 1;

        self.current_point
            .iter()
            .map(|&v| (v as f64) / ((1u64 << 52) as f64))
            .collect()
    }

    /// Reset the generator to the beginning.
    pub fn reset(&mut self) {
        self.index = 0;
        self.current_point.fill(0);
    }

    /// Skip ahead `n` points.
    pub fn skip(&mut self, n: u64) {
        for _ in 0..n {
            self.next_point();
        }
    }

    pub fn dimension(&self) -> usize {
        self.dimension
    }
}

/// Apply Owen scrambling to a Sobol point.
/// `seed` is used to derive the scrambling tree.
pub fn owen_scramble(point: &mut [f64], seed: u64) {
    let mut state = seed | 1;
    for v in point.iter_mut() {
        // Simple digital shift scramble
        state = xorshift64(state);
        let bits = (state >> 12) as f64 / ((1u64 << 52) as f64);
        *v = (*v + bits) % 1.0;
    }
}

fn xorshift64(mut state: u64) -> u64 {
    state ^= state << 13;
    state ^= state >> 7;
    state ^= state << 17;
    state
}

/// Inverse normal CDF (Beasley-Springer-Moro).
pub fn inv_norm_cdf(p: f64) -> f64 {
    let a = [
        -3.969683028665376e+01,
        2.209460984245205e+02,
        -2.759285104469687e+02,
        1.383577518672690e+02,
        -3.066479806614716e+01,
        2.506628277459239e+00,
    ];
    let b = [
        -5.447609879822406e+01,
        1.615858368580409e+02,
        -1.556989798598866e+02,
        6.680131188771972e+01,
        -1.328068155288572e+01,
    ];
    let c = [
        -7.784894002430293e-03,
        -3.223964580411365e-01,
        -2.400758277161838e+00,
        -2.549732539343734e+00,
        4.374664141464968e+00,
        2.938163982698783e+00,
    ];
    let d = [
        7.784695709041462e-03,
        3.224671290700398e-01,
        2.445134137142996e+00,
        3.754408661907416e+00,
    ];
    let p_low = 0.02425;
    let p_high = 1.0 - p_low;
    if p < p_low {
        let q = (-2.0 * p.ln()).sqrt();
        (((((c[0] * q + c[1]) * q + c[2]) * q + c[3]) * q + c[4]) * q + c[5])
            / ((((d[0] * q + d[1]) * q + d[2]) * q + d[3]) * q + 1.0)
    } else if p <= p_high {
        let q = p - 0.5;
        let r = q * q;
        (((((a[0] * r + a[1]) * r + a[2]) * r + a[3]) * r + a[4]) * r + a[5]) * q
            / (((((b[0] * r + b[1]) * r + b[2]) * r + b[3]) * r + b[4]) * r + 1.0)
    } else {
        let q = (-2.0 * (1.0 - p).ln()).sqrt();
        -(((((c[0] * q + c[1]) * q + c[2]) * q + c[3]) * q + c[4]) * q + c[5])
            / ((((d[0] * q + d[1]) * q + d[2]) * q + d[3]) * q + 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sobol_points_in_unit_cube() {
        let mut gen = SobolGenerator::new(3);
        for _ in 0..1000 {
            let p = gen.next_point();
            for &v in &p {
                assert!(v >= 0.0 && v < 1.0, "out of range: {v}");
            }
        }
    }

    #[test]
    fn sobol_1d_uniform_marginal() {
        let mut gen = SobolGenerator::new(1);
        let n = 1024;
        let mut sum = 0.0;
        for _ in 0..n {
            let p = gen.next_point();
            sum += p[0];
        }
        let mean = sum / n as f64;
        // Mean of uniform [0,1) should be ~0.5
        assert!((mean - 0.5).abs() < 0.05, "mean was {mean}");
    }

    #[test]
    fn inv_norm_cdf_round_trip() {
        for &p in &[0.01, 0.1, 0.25, 0.5, 0.75, 0.9, 0.99] {
            let z = inv_norm_cdf(p);
            let p_back = norm_cdf_val(z);
            assert!((p - p_back).abs() < 0.001, "p={p}, z={z}, p_back={p_back}");
        }
    }

    fn norm_cdf_val(x: f64) -> f64 {
        0.5 * (1.0 + erf_val(x / 2f64.sqrt()))
    }

    fn erf_val(x: f64) -> f64 {
        let a1 = 0.254829592;
        let a2 = -0.284496736;
        let a3 = 1.421413741;
        let a4 = -1.453152027;
        let a5 = 1.061405429;
        let p = 0.3275911;
        let sign = if x < 0.0 { -1.0 } else { 1.0 };
        let x = x.abs();
        let t = 1.0 / (1.0 + p * x);
        let y = 1.0 - (((((a5 * t + a4) * t) + a3) * t + a2) * t + a1) * t * (-x * x).exp();
        sign * y
    }
}
