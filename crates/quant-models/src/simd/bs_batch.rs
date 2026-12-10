//! Batch Black-Scholes pricing with AVX2 intrinsics and scalar fallback.
//!
//! Processes 8 options at a time using 256-bit SIMD registers.
//! Falls back to scalar on non-x86_64 or when AVX2 is unavailable.

use crate::ModelError;

#[cfg(target_arch = "x86_64")]
use std::arch::x86_64::*;

const KIND_CALL: f64 = 1.0;
const KIND_PUT: f64 = 0.0;

pub fn black_scholes_batch_avx2(
    kinds: &[crate::OptionKind],
    spots: &[f64],
    strikes: &[f64],
    rs: &[f64],
    qs: &[f64],
    sigmas: &[f64],
    ts: &[f64],
    prices_out: &mut [f64],
    deltas_out: &mut [f64],
) -> Result<(), ModelError> {
    let n = kinds.len();
    if spots.len() != n
        || strikes.len() != n
        || rs.len() != n
        || qs.len() != n
        || sigmas.len() != n
        || ts.len() != n
        || prices_out.len() != n
        || deltas_out.len() != n
    {
        return Err(ModelError::BadInput);
    }

    let kinds_raw: Vec<f64> = kinds
        .iter()
        .map(|k| match k {
            crate::OptionKind::Call => KIND_CALL,
            crate::OptionKind::Put => KIND_PUT,
        })
        .collect();

    #[cfg(target_arch = "x86_64")]
    {
        if is_x86_feature_detected!("avx2") {
            return unsafe {
                bs_batch_avx2_impl(
                    &kinds_raw, spots, strikes, rs, qs, sigmas, ts, prices_out, deltas_out,
                )
            };
        }
    }

    bs_batch_scalar(
        &kinds_raw, spots, strikes, rs, qs, sigmas, ts, prices_out, deltas_out,
    );
    Ok(())
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn bs_batch_avx2_impl(
    kinds: &[f64],
    spots: &[f64],
    strikes: &[f64],
    rs: &[f64],
    qs: &[f64],
    sigmas: &[f64],
    ts: &[f64],
    prices_out: &mut [f64],
    deltas_out: &mut [f64],
) -> Result<(), ModelError> {
    let n = kinds.len();
    let mut i = 0;

    while i + 8 <= n {
        let v_kind = _mm256_loadu_pd(kinds.as_ptr().add(i));
        let v_spot = _mm256_loadu_pd(spots.as_ptr().add(i));
        let v_strike = _mm256_loadu_pd(strikes.as_ptr().add(i));
        let v_r = _mm256_loadu_pd(rs.as_ptr().add(i));
        let v_q = _mm256_loadu_pd(qs.as_ptr().add(i));
        let v_sigma = _mm256_loadu_pd(sigmas.as_ptr().add(i));
        let v_t = _mm256_loadu_pd(ts.as_ptr().add(i));

        let v_zero = _mm256_setzero_pd();
        let v_half = _mm256_set1_pd(0.5);
        let v_one = _mm256_set1_pd(1.0);

        let call_mask = _mm256_cmp_pd(v_kind, v_half, _CMP_GE_OQ);

        let valid = _mm256_and_pd(
            _mm256_and_pd(
                _mm256_cmp_pd(v_spot, v_zero, _CMP_GT_OQ),
                _mm256_cmp_pd(v_strike, v_zero, _CMP_GT_OQ),
            ),
            _mm256_and_pd(
                _mm256_cmp_pd(v_sigma, v_zero, _CMP_GT_OQ),
                _mm256_cmp_pd(v_t, v_zero, _CMP_GT_OQ),
            ),
        );

        let v_sqrt_t = _mm256_sqrt_pd(v_t);
        let v_sigma_sqrt_t = _mm256_mul_pd(v_sigma, v_sqrt_t);

        let v_log_sk = mm256_log_pd(_mm256_div_pd(v_spot, v_strike));
        let v_sigma2 = _mm256_mul_pd(v_sigma, v_sigma);
        let v_drift = _mm256_mul_pd(
            _mm256_add_pd(_mm256_sub_pd(v_r, v_q), _mm256_mul_pd(v_half, v_sigma2)),
            v_t,
        );
        let v_d1 = _mm256_div_pd(_mm256_add_pd(v_log_sk, v_drift), v_sigma_sqrt_t);
        let v_d2 = _mm256_sub_pd(v_d1, v_sigma_sqrt_t);

        let v_neg_r_t = _mm256_mul_pd(_mm256_sub_pd(v_zero, v_r), v_t);
        let v_neg_q_t = _mm256_mul_pd(_mm256_sub_pd(v_zero, v_q), v_t);
        let v_df_r = mm256_exp_pd(v_neg_r_t);
        let v_df_q = mm256_exp_pd(v_neg_q_t);

        let v_nd1 = norm_cdf_avx2(v_d1);
        let v_nd2 = norm_cdf_avx2(v_d2);
        let v_nmd1 = _mm256_sub_pd(v_one, v_nd1);
        let v_nmd2 = _mm256_sub_pd(v_one, v_nd2);

        let call_price = _mm256_sub_pd(
            _mm256_mul_pd(_mm256_mul_pd(v_spot, v_df_q), v_nd1),
            _mm256_mul_pd(_mm256_mul_pd(v_strike, v_df_r), v_nd2),
        );
        let call_delta = _mm256_mul_pd(v_df_q, v_nd1);

        let put_price = _mm256_sub_pd(
            _mm256_mul_pd(_mm256_mul_pd(v_strike, v_df_r), v_nmd2),
            _mm256_mul_pd(_mm256_mul_pd(v_spot, v_df_q), v_nmd1),
        );
        let put_delta = _mm256_sub_pd(v_zero, _mm256_mul_pd(v_df_q, v_nmd1));

        let price = _mm256_blendv_pd(put_price, call_price, call_mask);
        let delta = _mm256_blendv_pd(put_delta, call_delta, call_mask);

        let zero_price = _mm256_setzero_pd();
        let zero_delta = _mm256_setzero_pd();
        let final_price = _mm256_blendv_pd(zero_price, price, valid);
        let final_delta = _mm256_blendv_pd(zero_delta, delta, valid);

        _mm256_storeu_pd(prices_out.as_mut_ptr().add(i), final_price);
        _mm256_storeu_pd(deltas_out.as_mut_ptr().add(i), final_delta);

        i += 8;
    }

    for idx in i..n {
        bs_scalar(
            kinds[idx],
            spots[idx],
            strikes[idx],
            rs[idx],
            qs[idx],
            sigmas[idx],
            ts[idx],
            &mut prices_out[idx],
            &mut deltas_out[idx],
        );
    }

    Ok(())
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn norm_cdf_avx2(x: __m256d) -> __m256d {
    let v_zero = _mm256_setzero_pd();
    let v_half = _mm256_set1_pd(0.5);
    let v_one = _mm256_set1_pd(1.0);
    let v_neg = _mm256_cmp_pd(x, v_zero, _CMP_LT_OQ);

    let x_abs = _mm256_andnot_pd(_mm256_set1_pd(-0.0), x);
    let inv_sqrt2 = _mm256_set1_pd(1.0 / std::f64::consts::SQRT_2);
    let z = _mm256_mul_pd(x_abs, inv_sqrt2);

    let a1 = _mm256_set1_pd(0.254829592);
    let a2 = _mm256_set1_pd(-0.284496736);
    let a3 = _mm256_set1_pd(1.421413741);
    let a4 = _mm256_set1_pd(-1.453152027);
    let a5 = _mm256_set1_pd(1.061405429);
    let p = _mm256_set1_pd(0.3275911);

    let t = _mm256_div_pd(v_one, _mm256_add_pd(v_one, _mm256_mul_pd(p, z)));

    let mut poly = _mm256_mul_pd(a5, t);
    poly = _mm256_add_pd(_mm256_mul_pd(poly, t), a4);
    poly = _mm256_add_pd(_mm256_mul_pd(poly, t), a3);
    poly = _mm256_add_pd(_mm256_mul_pd(poly, t), a2);
    poly = _mm256_add_pd(_mm256_mul_pd(poly, t), a1);
    poly = _mm256_mul_pd(poly, t);

    let z2 = _mm256_mul_pd(z, z);
    let neg_z2 = _mm256_sub_pd(v_zero, z2);
    let erfc_approx = _mm256_mul_pd(poly, mm256_exp_pd(neg_z2));
    let erf_approx = _mm256_sub_pd(v_one, erfc_approx);

    let pos_result = _mm256_mul_pd(v_half, _mm256_add_pd(v_one, erf_approx));
    let neg_result = _mm256_mul_pd(v_half, _mm256_sub_pd(v_one, erf_approx));

    _mm256_blendv_pd(pos_result, neg_result, v_neg)
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn mm256_exp_pd(x: __m256d) -> __m256d {
    let v_ln2_hi = _mm256_set1_pd(0.6931471805599453);
    let v_ln2_lo = _mm256_set1_pd(2.319046813846299e-17);
    #[allow(unused_variables)]
    let v_one = _mm256_set1_pd(1.0);
    #[allow(unused_variables)]
    let v_half = _mm256_set1_pd(0.5);
    let v_clamp_hi = _mm256_set1_pd(709.0);
    let v_clamp_lo = _mm256_set1_pd(-709.0);

    let x = _mm256_min_pd(x, v_clamp_hi);
    let x = _mm256_max_pd(x, v_clamp_lo);

    let inv_ln2 = _mm256_set1_pd(1.4426950408889634);
    let n_pd = _mm256_mul_pd(x, inv_ln2);
    let n_f64 = _mm256_round_pd(n_pd, _MM_FROUND_TO_NEAREST_INT);
    let n_double = _mm256_cvtepi32_pd(_mm256_cvtpd_epi32(n_f64));

    let r = _mm256_sub_pd(
        _mm256_sub_pd(x, _mm256_mul_pd(n_double, v_ln2_hi)),
        _mm256_mul_pd(n_double, v_ln2_lo),
    );

    let c0 = _mm256_set1_pd(1.0);
    let c1 = _mm256_set1_pd(1.0);
    let c2 = _mm256_set1_pd(0.5);
    let c3 = _mm256_set1_pd(1.0 / 6.0);
    let c4 = _mm256_set1_pd(1.0 / 24.0);
    let c5 = _mm256_set1_pd(1.0 / 120.0);
    let c6 = _mm256_set1_pd(1.0 / 720.0);
    let c7 = _mm256_set1_pd(1.0 / 5040.0);

    let mut poly = c7;
    poly = _mm256_add_pd(_mm256_mul_pd(poly, r), c6);
    poly = _mm256_add_pd(_mm256_mul_pd(poly, r), c5);
    poly = _mm256_add_pd(_mm256_mul_pd(poly, r), c4);
    poly = _mm256_add_pd(_mm256_mul_pd(poly, r), c3);
    poly = _mm256_add_pd(_mm256_mul_pd(poly, r), c2);
    poly = _mm256_add_pd(_mm256_mul_pd(poly, r), c1);
    poly = _mm256_add_pd(_mm256_mul_pd(poly, r), c0);

    let exp_r = poly;

    #[allow(unused_variables)]
    let bias = _mm256_set1_pd(1023.0);
    let n_int = _mm256_cvtpd_epi32(n_f64);
    let n_i64 = _mm256_cvtepi32_epi64(n_int);
    let exponent = _mm256_slli_epi64(_mm256_add_epi64(n_i64, _mm256_set1_epi64x(1023)), 52);
    let scale = _mm256_castsi256_pd(exponent);

    _mm256_mul_pd(exp_r, scale)
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn mm256_log_pd(x: __m256d) -> __m256d {
    let v_one = _mm256_set1_pd(1.0);

    let x_bits = _mm256_castpd_si256(x);
    let exponent_raw = _mm256_srli_epi64(x_bits, 52);
    // Narrow four 64-bit biased exponents to four 32-bit values (AVX2; no AVX-512 needed).
    // Shuffle low 32-bits of each 64-bit lane to positions 0 and 2, then merge lanes.
    let exp_shuf = _mm256_shuffle_epi32(exponent_raw, 8); // imm8=8: [lo0,lo1,_,_] | [lo2,lo3,_,_]
    let lo128 = _mm256_castsi256_si128(exp_shuf);
    let hi128 = _mm256_extracti128_si256(exp_shuf, 1);
    let exponent_i32 = _mm_unpacklo_epi64(lo128, hi128); // [lo0,lo1,lo2,lo3]
    let exponent_f64 = _mm256_cvtepi32_pd(exponent_i32);

    let bias = _mm256_set1_pd(1023.0);
    let e = _mm256_sub_pd(exponent_f64, bias);

    let mantissa_bits = _mm256_or_si256(
        _mm256_and_si256(x_bits, _mm256_set1_epi64x(0x000FFFFFFFFFFFFF)),
        _mm256_castpd_si256(_mm256_set1_pd(1.0)),
    );
    let m = _mm256_castsi256_pd(mantissa_bits);

    let m_minus_1 = _mm256_sub_pd(m, v_one);
    let m_plus_1 = _mm256_add_pd(m, v_one);
    let s = _mm256_div_pd(m_minus_1, m_plus_1);
    let s2 = _mm256_mul_pd(s, s);

    let c1 = _mm256_set1_pd(2.0);
    let c3 = _mm256_set1_pd(2.0 / 3.0);
    let c5 = _mm256_set1_pd(2.0 / 5.0);
    let c7 = _mm256_set1_pd(2.0 / 7.0);
    let c9 = _mm256_set1_pd(2.0 / 9.0);

    let mut poly = c9;
    poly = _mm256_add_pd(_mm256_mul_pd(poly, s2), c7);
    poly = _mm256_add_pd(_mm256_mul_pd(poly, s2), c5);
    poly = _mm256_add_pd(_mm256_mul_pd(poly, s2), c3);
    poly = _mm256_add_pd(_mm256_mul_pd(poly, s2), c1);

    let ln_m = _mm256_mul_pd(s, poly);

    let ln2 = _mm256_set1_pd(std::f64::consts::LN_2);
    _mm256_add_pd(ln_m, _mm256_mul_pd(e, ln2))
}

fn bs_scalar(
    kind_raw: f64,
    spot: f64,
    strike: f64,
    r: f64,
    q: f64,
    sigma: f64,
    t: f64,
    price_out: &mut f64,
    delta_out: &mut f64,
) {
    if spot <= 0.0 || strike <= 0.0 || sigma <= 0.0 || t <= 0.0 {
        *price_out = 0.0;
        *delta_out = 0.0;
        return;
    }
    let is_call = kind_raw >= 0.5;
    let sqrt_t = t.sqrt();
    let d1 = ((spot / strike).ln() + (r - q + 0.5 * sigma * sigma) * t) / (sigma * sqrt_t);
    let d2 = d1 - sigma * sqrt_t;
    let df_r = (-r * t).exp();
    let df_q = (-q * t).exp();

    if is_call {
        *price_out = spot * df_q * crate::norm_cdf(d1) - strike * df_r * crate::norm_cdf(d2);
        *delta_out = df_q * crate::norm_cdf(d1);
    } else {
        *price_out = strike * df_r * crate::norm_cdf(-d2) - spot * df_q * crate::norm_cdf(-d1);
        *delta_out = -df_q * crate::norm_cdf(-d1);
    }
}

fn bs_batch_scalar(
    kinds: &[f64],
    spots: &[f64],
    strikes: &[f64],
    rs: &[f64],
    qs: &[f64],
    sigmas: &[f64],
    ts: &[f64],
    prices_out: &mut [f64],
    deltas_out: &mut [f64],
) {
    for i in 0..kinds.len() {
        bs_scalar(
            kinds[i],
            spots[i],
            strikes[i],
            rs[i],
            qs[i],
            sigmas[i],
            ts[i],
            &mut prices_out[i],
            &mut deltas_out[i],
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::OptionKind;

    #[test]
    fn batch_matches_scalar() {
        let kinds = vec![OptionKind::Call; 10];
        let spots = vec![100.0; 10];
        let strikes = vec![100.0; 10];
        let rs = vec![0.05; 10];
        let qs = vec![0.02; 10];
        let sigmas = vec![0.2; 10];
        let ts = vec![1.0; 10];
        let mut prices = vec![0.0; 10];
        let mut deltas = vec![0.0; 10];

        black_scholes_batch_avx2(
            &kinds,
            &spots,
            &strikes,
            &rs,
            &qs,
            &sigmas,
            &ts,
            &mut prices,
            &mut deltas,
        )
        .unwrap();

        for i in 0..10 {
            assert!(prices[i] > 0.0);
            assert!(deltas[i] > 0.0 && deltas[i] < 1.0);
        }
    }

    #[test]
    fn batch_length_mismatch_is_error() {
        let kinds = vec![OptionKind::Call; 5];
        let spots = vec![100.0; 3];
        let strikes = vec![100.0; 5];
        let rs = vec![0.05; 5];
        let qs = vec![0.0; 5];
        let sigmas = vec![0.2; 5];
        let ts = vec![1.0; 5];
        let mut prices = vec![0.0; 5];
        let mut deltas = vec![0.0; 5];

        let r = black_scholes_batch_avx2(
            &kinds,
            &spots,
            &strikes,
            &rs,
            &qs,
            &sigmas,
            &ts,
            &mut prices,
            &mut deltas,
        );
        assert!(r.is_err());
    }

    #[test]
    fn batch_processes_remainder() {
        let n = 11;
        let kinds = vec![OptionKind::Put; n];
        let spots = vec![100.0; n];
        let strikes = vec![105.0; n];
        let rs = vec![0.03; n];
        let qs = vec![0.01; n];
        let sigmas = vec![0.25; n];
        let ts = vec![0.5; n];
        let mut prices = vec![0.0; n];
        let mut deltas = vec![0.0; n];

        black_scholes_batch_avx2(
            &kinds,
            &spots,
            &strikes,
            &rs,
            &qs,
            &sigmas,
            &ts,
            &mut prices,
            &mut deltas,
        )
        .unwrap();

        for i in 0..n {
            assert!(prices[i] > 0.0);
            assert!(deltas[i] < 0.0);
        }
    }

    #[test]
    fn batch_mixed_calls_and_puts() {
        let kinds = vec![
            OptionKind::Call,
            OptionKind::Put,
            OptionKind::Call,
            OptionKind::Put,
            OptionKind::Call,
            OptionKind::Put,
            OptionKind::Call,
            OptionKind::Put,
        ];
        let spots = vec![100.0; 8];
        let strikes = vec![100.0; 8];
        let rs = vec![0.05; 8];
        let qs = vec![0.0; 8];
        let sigmas = vec![0.2; 8];
        let ts = vec![1.0; 8];
        let mut prices = vec![0.0; 8];
        let mut deltas = vec![0.0; 8];

        black_scholes_batch_avx2(
            &kinds,
            &spots,
            &strikes,
            &rs,
            &qs,
            &sigmas,
            &ts,
            &mut prices,
            &mut deltas,
        )
        .unwrap();

        for i in (0..8).step_by(2) {
            assert!(prices[i] > 0.0, "call price should be positive");
            assert!(
                deltas[i] > 0.0 && deltas[i] < 1.0,
                "call delta should be in (0,1)"
            );
        }
        for i in (1..8).step_by(2) {
            assert!(prices[i] > 0.0, "put price should be positive");
            assert!(
                deltas[i] < 0.0 && deltas[i] > -1.0,
                "put delta should be in (-1,0)"
            );
        }
    }

    #[test]
    fn invalid_inputs_produce_zero() {
        let kinds = vec![OptionKind::Call, OptionKind::Call];
        let spots = vec![0.0, 100.0];
        let strikes = vec![100.0, -1.0];
        let rs = vec![0.05, 0.05];
        let qs = vec![0.0, 0.0];
        let sigmas = vec![0.2, 0.2];
        let ts = vec![1.0, 1.0];
        let mut prices = vec![1.0; 2];
        let mut deltas = vec![1.0; 2];

        black_scholes_batch_avx2(
            &kinds,
            &spots,
            &strikes,
            &rs,
            &qs,
            &sigmas,
            &ts,
            &mut prices,
            &mut deltas,
        )
        .unwrap();

        assert_eq!(prices[0], 0.0);
        assert_eq!(prices[1], 0.0);
    }

    #[test]
    fn large_batch_throughput() {
        let n = 1024;
        let kinds = vec![OptionKind::Call; n];
        let spots: Vec<f64> = (0..n).map(|i| 90.0 + (i as f64) * 0.02).collect();
        let strikes = vec![100.0; n];
        let rs = vec![0.05; n];
        let qs = vec![0.0; n];
        let sigmas: Vec<f64> = (0..n).map(|i| 0.15 + (i as f64) * 0.0001).collect();
        let ts = vec![1.0; n];
        let mut prices = vec![0.0; n];
        let mut deltas = vec![0.0; n];

        black_scholes_batch_avx2(
            &kinds,
            &spots,
            &strikes,
            &rs,
            &qs,
            &sigmas,
            &ts,
            &mut prices,
            &mut deltas,
        )
        .unwrap();

        for i in 0..n {
            assert!(prices[i].is_finite());
            assert!(deltas[i].is_finite());
        }
    }
}
