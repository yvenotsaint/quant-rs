//! Base correlation for CDO tranche pricing.
//!
//! The base correlation (BC) framework expresses the implied correlation
//! for each equity tranche [0, X_i] as a function of the detachment
//! point X_i. Mezzanine tranches [A, B] are priced as the difference
//! of two equity tranches:
//!
//!   PV(A, B) = PV(0, B) − PV(0, A)
//!
//! Given market quotes for a set of standard tranches, we back out
//! the base correlation at each detachment by inverting the Gaussian
//! copula CDO pricer.

use crate::cdo::{cdo_tranche_pv, tranche_legs};
use crate::HazardCurve;

/// Configuration for base correlation calibration.
#[derive(Debug, Clone)]
pub struct BaseCorrelationConfig {
    pub n_paths: usize,
    pub seed: u64,
    pub max_iter: usize,
    pub tol: f64,
    /// Contractual running spread on the tranche (default 500 bps = 0.05).
    pub running_spread: f64,
}

impl Default for BaseCorrelationConfig {
    fn default() -> Self {
        Self {
            n_paths: 50_000,
            seed: 42,
            max_iter: 50,
            tol: 1e-4,
            running_spread: 0.05,
        }
    }
}

/// A market tranche quote: (attachment, detachment, market_upfront_frac).
///
/// `market_upfront_frac` is the market-quoted upfront as a fraction of
/// the tranche notional. For a fair-value tranche, this is 0.
#[derive(Debug, Clone)]
pub struct TrancheQuote {
    pub attachment: f64,
    pub detachment: f64,
    pub market_upfront_frac: f64,
}

/// Result of base correlation calibration for one detachment point.
#[derive(Debug, Clone)]
pub struct BaseCorrelationPoint {
    pub detachment: f64,
    pub base_correlation: f64,
}

/// Calibrate base correlations from market tranche quotes.
///
/// For each equity tranche [0, D_i], solve for the correlation ρ_i
/// that reprices the equity tranche to match the market quote.
///
/// Returns a vector of (detachment, base_correlation) pairs sorted by
/// detachment. A correlation is NaN if a name that defaults has no entry in
/// `notionals`, or if a curve lacks a hazard rate.
pub fn calibrate_base_correlations(
    names: &[HazardCurve],
    notionals: &[f64],
    quotes: &[TrancheQuote],
    maturity: f64,
    discount: impl Fn(f64) -> f64 + Copy,
    recovery: f64,
    premium_frequency: usize,
    config: &BaseCorrelationConfig,
) -> Vec<BaseCorrelationPoint> {
    // Legs of the equity tranche [0, detachment] at correlation `rho`
    let equity_legs = |rho: f64, detachment: f64| {
        tranche_legs(
            names,
            notionals,
            rho,
            0.0,
            detachment,
            maturity,
            discount,
            recovery,
            premium_frequency,
            config.n_paths,
            config.seed,
        )
    };
    let mut results: Vec<BaseCorrelationPoint> = Vec::new();

    let mut sorted_quotes: Vec<&TrancheQuote> = quotes.iter().collect();
    sorted_quotes.sort_by(|a, b| a.detachment.total_cmp(&b.detachment));

    for quote in sorted_quotes {
        // For mezzanine [A, B] (A > 0), subtract the already-calibrated equity tranche [0, A]
        let lower_legs = if quote.attachment > 1e-12 && !results.is_empty() {
            let rho_a = interpolate_bc(&results, quote.attachment);
            equity_legs(rho_a, quote.attachment)
        } else {
            Some((0.0, 0.0))
        };
        let rho = lower_legs
            .and_then(|legs| {
                let upper_legs = |rho| equity_legs(rho, quote.detachment);
                solve_equity_correlation(quote, legs, upper_legs, config)
            })
            .unwrap_or(f64::NAN);
        results.push(BaseCorrelationPoint {
            detachment: quote.detachment,
            base_correlation: rho,
        });
    }

    results.sort_by(|a, b| a.detachment.total_cmp(&b.detachment));
    results
}

/// Solve for the correlation of the equity tranche `[0, B]` that reprices the quoted tranche
/// `[A, B]`, given the legs of `[0, A]` and a function for the legs of `[0, B]`.
///
/// `None` if a notional or a hazard rate is missing.
fn solve_equity_correlation(
    quote: &TrancheQuote,
    (prot_a, prem_a): (f64, f64),
    upper_legs: impl Fn(f64) -> Option<(f64, f64)>,
    config: &BaseCorrelationConfig,
) -> Option<f64> {
    let tranche_size = (quote.detachment - quote.attachment).max(1e-12);
    let mut lo = 0.01;
    let mut hi = 0.99;

    for _ in 0..config.max_iter {
        let mid = 0.5 * (lo + hi);
        let (prot_b, prem_b) = upper_legs(mid)?;
        let prot = prot_b - prot_a;
        let prem = prem_b - prem_a;
        let model_upfront = (prot - config.running_spread * prem) / tranche_size;

        if (model_upfront - quote.market_upfront_frac).abs() < config.tol {
            return Some(mid);
        }
        if model_upfront > quote.market_upfront_frac {
            lo = mid;
        } else {
            hi = mid;
        }
    }

    Some(0.5 * (lo + hi))
}

/// Price a mezzanine tranche [attachment, detachment] using base
/// correlations via the decomposition:
///
///   PV(A, B) = PV(0, B, ρ_B) − PV(0, A, ρ_A)
///
/// where ρ_A and ρ_B are the base correlations at the attachment
/// and detachment points, interpolated from the calibrated curve.
pub fn price_mezzanine_with_bc(
    names: &[HazardCurve],
    notionals: &[f64],
    attachment: f64,
    detachment: f64,
    bc_curve: &[BaseCorrelationPoint],
    maturity: f64,
    discount: impl Fn(f64) -> f64 + Copy,
    recovery: f64,
    premium_frequency: usize,
    config: &BaseCorrelationConfig,
) -> (f64, f64) {
    let rho_upper = interpolate_bc(bc_curve, detachment);
    let rho_lower = if attachment <= 1e-6 {
        0.0
    } else {
        interpolate_bc(bc_curve, attachment)
    };

    let (prot_upper, prem_upper) = cdo_tranche_pv(
        names,
        notionals,
        rho_upper,
        0.0,
        detachment,
        maturity,
        discount,
        recovery,
        premium_frequency,
        config.n_paths,
        config.seed,
    );

    let (prot_lower, prem_lower) = if attachment > 1e-6 {
        cdo_tranche_pv(
            names,
            notionals,
            rho_lower,
            0.0,
            attachment,
            maturity,
            discount,
            recovery,
            premium_frequency,
            config.n_paths,
            config.seed,
        )
    } else {
        (0.0, 0.0)
    };

    (prot_upper - prot_lower, prem_upper - prem_lower)
}

/// Linearly interpolate the base correlation curve at a given detachment.
fn interpolate_bc(curve: &[BaseCorrelationPoint], detachment: f64) -> f64 {
    let Some(first) = curve.first() else {
        return 0.5;
    };
    let Some(last) = curve.last() else {
        return 0.5;
    };
    if detachment <= first.detachment {
        return first.base_correlation;
    }
    if detachment >= last.detachment {
        return last.base_correlation;
    }
    for (left, right) in curve.iter().zip(curve.iter().skip(1)) {
        if detachment >= left.detachment && detachment <= right.detachment {
            let denom = right.detachment - left.detachment;
            if denom.abs() < 1e-14 {
                return left.base_correlation;
            }
            let t = (detachment - left.detachment) / denom;
            return left.base_correlation * (1.0 - t) + right.base_correlation * t;
        }
    }
    last.base_correlation
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_names(n: usize, hazard: f64) -> Vec<HazardCurve> {
        let h = HazardCurve::new(vec![10.0], vec![hazard]).unwrap();
        (0..n).map(|_| h.clone()).collect()
    }

    #[test]
    fn missing_notional_gives_nan_correlation() {
        let names = make_names(3, 0.5);
        let quotes = [TrancheQuote {
            attachment: 0.0,
            detachment: 0.1,
            market_upfront_frac: 0.0,
        }];
        let config = BaseCorrelationConfig {
            n_paths: 100,
            ..Default::default()
        };
        let discount = |t: f64| (-0.02 * t).exp();
        let bc =
            calibrate_base_correlations(&names, &[1.0], &quotes, 5.0, discount, 0.40, 4, &config);
        assert_eq!(bc.len(), 1);
        assert!(bc[0].base_correlation.is_nan());
    }

    #[test]
    fn base_correlation_between_zero_and_one() {
        let names = make_names(10, 0.02);
        let notionals = vec![10_000_000.0; 10];
        let quotes = vec![
            TrancheQuote {
                attachment: 0.0,
                detachment: 0.03,
                market_upfront_frac: 0.0,
            },
            TrancheQuote {
                attachment: 0.0,
                detachment: 0.07,
                market_upfront_frac: 0.0,
            },
        ];
        let config = BaseCorrelationConfig {
            n_paths: 2_000,
            max_iter: 20,
            ..Default::default()
        };
        let bcs = calibrate_base_correlations(
            &names,
            &notionals,
            &quotes,
            5.0,
            |t| (-0.02 * t).exp(),
            0.40,
            4,
            &config,
        );
        assert_eq!(bcs.len(), 2);
        for bc in &bcs {
            assert!(
                bc.base_correlation > 0.0 && bc.base_correlation < 1.0,
                "BC out of range: {}",
                bc.base_correlation
            );
        }
    }

    #[test]
    fn base_correlation_is_sorted() {
        let names = make_names(5, 0.03);
        let notionals = vec![10_000_000.0; 5];
        let quotes = vec![
            TrancheQuote {
                attachment: 0.0,
                detachment: 0.03,
                market_upfront_frac: 0.0,
            },
            TrancheQuote {
                attachment: 0.0,
                detachment: 0.07,
                market_upfront_frac: 0.0,
            },
            TrancheQuote {
                attachment: 0.0,
                detachment: 0.15,
                market_upfront_frac: 0.0,
            },
        ];
        let config = BaseCorrelationConfig {
            n_paths: 2_000,
            max_iter: 20,
            ..Default::default()
        };
        let bcs = calibrate_base_correlations(
            &names,
            &notionals,
            &quotes,
            5.0,
            |t| (-0.02 * t).exp(),
            0.40,
            4,
            &config,
        );
        for i in 1..bcs.len() {
            assert!(bcs[i].detachment >= bcs[i - 1].detachment);
        }
    }

    #[test]
    fn interpolate_bc_midpoint() {
        let curve = vec![
            BaseCorrelationPoint {
                detachment: 0.03,
                base_correlation: 0.3,
            },
            BaseCorrelationPoint {
                detachment: 0.07,
                base_correlation: 0.5,
            },
        ];
        let rho = interpolate_bc(&curve, 0.05);
        assert!((rho - 0.4).abs() < 1e-10);
    }

    #[test]
    fn price_mezzanine_returns_finite() {
        let names = make_names(5, 0.02);
        let notionals = vec![10_000_000.0; 5];
        let bc_curve = vec![
            BaseCorrelationPoint {
                detachment: 0.03,
                base_correlation: 0.3,
            },
            BaseCorrelationPoint {
                detachment: 0.07,
                base_correlation: 0.5,
            },
            BaseCorrelationPoint {
                detachment: 0.15,
                base_correlation: 0.7,
            },
        ];
        let config = BaseCorrelationConfig {
            n_paths: 2_000,
            ..Default::default()
        };
        let (prot, prem) = price_mezzanine_with_bc(
            &names,
            &notionals,
            0.03,
            0.07,
            &bc_curve,
            5.0,
            |t| (-0.02 * t).exp(),
            0.40,
            4,
            &config,
        );
        assert!(prot.is_finite());
        assert!(prem.is_finite());
    }
}
