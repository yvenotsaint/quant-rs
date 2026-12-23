//! SSVI full-surface calibration.
//!
//! Multi-expiry SSVI calibration: independent per-expiry SSVI fits fix
//! theta and rho, a joint differential-evolution fit determines the SSVI
//! power-law (eta, lambda), a butterfly-arbitrage screen and a necessary
//! calendar-arbitrage screen guard the result, and the SSVI-to-Dupire
//! local vol pipeline rounds it out.

use crate::de::{differential_evolution, DiffEvolConfig};
use crate::nelder_mead::{count, minimize, Vertex};
use crate::{local_vol::LocalVolSurface, ssvi::Ssvi, SurfaceError, VolSurface};

/// Search region of the SSVI power law.
const ETA_BOUNDS: (f64, f64) = (0.001, 5.0);
const LAMBDA_BOUNDS: (f64, f64) = (0.0, 1.0);

/// Improvements of the squared vol error below this are negligible.
const SETTLED_COST: f64 = 1e-12;

/// Per-expiry intermediate fit retained for the joint (eta, lambda) stage.
struct SliceFit {
    expiry: f64,
    forward: f64,
    theta: f64,
    rho: f64,
    vols: Vec<(f64, f64)>,
}

/// Calibrate a full SSVI surface across multiple expiries.
///
/// Two stages:
/// 1. Each expiry is fit independently with a single SSVI slice (theta, rho
///    and a free phi), giving per-expiry theta and rho.
/// 2. The SSVI power-law parameters eta and lambda (phi(theta) =
///    eta * theta^(-lambda)) are fit jointly across every
///    (expiry, strike, market vol) triple by differential evolution,
///    minimising total squared implied-vol residual with theta and rho
///    held fixed from stage 1.
///
/// Butterfly arbitrage: every returned slice satisfies the Gatheral-
/// Jacquier sufficient no-butterfly-arbitrage condition
/// theta * phi(theta) * (1 + |rho|) < 4 (with the power-law phi this is
/// eta * theta^(1 - lambda) * (1 + |rho|) < 4, evaluated per expiry with
/// that expiry's own theta); a violation aborts with
/// `SurfaceError::CalibrationFailed` naming the offending expiry.
///
/// Calendar arbitrage: because rho is fit independently per expiry, the
/// classical smile-wide SSVI calendar-arbitrage theorem (which requires a
/// single constant rho across the surface; see Hendriks-Martini for the
/// varying-rho extension) does not apply here. Only a NECESSARY condition
/// is checked: ATM total variance theta(T) must be non-decreasing in T.
/// Passing that check does NOT guarantee full calendar-arbitrage-freeness
/// of the whole smile.
pub fn calibrate_ssvi_surface(
    expiries: &[f64],
    market_vols: &[(f64, Vec<(f64, f64)>)], // (expiry, Vec<(strike, vol)>)
    forwards: &[f64],
) -> Result<Vec<Ssvi>, SurfaceError> {
    if expiries.is_empty() || market_vols.is_empty() {
        return Err(SurfaceError::CalibrationFailed("empty input".into()));
    }

    let slices = expiries
        .iter()
        .enumerate()
        .map(|(i, &expiry)| {
            let forward = forwards.get(i).copied().unwrap_or(100.0);
            let (_, vols) = market_vols.get(i).ok_or_else(|| {
                SurfaceError::CalibrationFailed(format!("no vols for expiry {expiry}"))
            })?;
            fit_slice(expiry, forward, vols)
        })
        .collect::<Result<Vec<_>, _>>()?;
    ensure_atm_variance_non_decreasing(&slices)?;

    let (eta, lambda) = fit_power_law(&slices)?;
    let result: Vec<Ssvi> = slices
        .iter()
        .map(|s| {
            let slice = s.ssvi(eta, lambda);
            Ssvi {
                phi: slice.phi.max(0.0),
                ..slice
            }
        })
        .collect();

    ensure_butterfly_free(&result)?;

    Ok(result)
}

impl SliceFit {
    /// The SSVI slice for the power law phi(theta) = eta * theta^(-lambda).
    fn ssvi(&self, eta: f64, lambda: f64) -> Ssvi {
        Ssvi {
            theta: self.theta,
            phi: eta * self.theta.max(1e-12).powf(-lambda),
            rho: self.rho,
            eta,
            lambda,
            forward: self.forward,
            expiry: self.expiry,
        }
    }
}

/// Stage 1: fit theta, rho and a free phi to the quotes of one expiry.
///
/// Raw SVI is not used here: its five parameters are nearly degenerate, so an accurate fit can
/// still have a rho far from the smile's.
fn fit_slice(expiry: f64, forward: f64, vols: &[(f64, f64)]) -> Result<SliceFit, SurfaceError> {
    if vols.is_empty() || expiry <= 0.0 {
        return Err(SurfaceError::CalibrationFailed(
            "need market data and positive expiry".into(),
        ));
    }
    let slice = |[ln_theta, atanh_rho, ln_phi]: [f64; 3]| Ssvi {
        theta: ln_theta.exp(),
        phi: ln_phi.exp(),
        rho: atanh_rho.tanh(),
        eta: 0.0,
        lambda: 0.0,
        forward,
        expiry,
    };
    let squared_error = |x: [f64; 3]| -> f64 {
        let ssvi = slice(x);
        vols.iter()
            .map(|&(k, v)| (ssvi.implied_vol(k, expiry) - v).powi(2))
            .sum()
    };

    let mean_variance = vols.iter().map(|&(_, v)| v * v * expiry).sum::<f64>() / count(vols);
    let ln_theta = mean_variance.max(1e-12).ln();
    let mut start = [ln_theta, 0.0, -0.5 * ln_theta];
    // Restarting from the best point rebuilds a simplex that collapsed too early.
    for _ in 0..3 {
        let [t, r, p] = start;
        let simplex = [start, [t + 0.2, r, p], [t, r + 0.5, p], [t, r, p + 0.5]];
        start = minimize(simplex, |x| x, squared_error, 500)
            .ok_or_else(|| SurfaceError::CalibrationFailed("empty simplex".into()))?
            .x;
    }

    let fitted = slice(start);
    Ok(SliceFit {
        expiry,
        forward,
        theta: fitted.theta.max(1e-12),
        rho: fitted.rho.clamp(-0.9999, 0.9999),
        vols: vols.to_vec(),
    })
}

/// Reflect `x` back into the bounds. Clamping would flatten a simplex against the edge.
fn mirror(x: f64, (lo, hi): (f64, f64)) -> f64 {
    let x = if x < lo { 2.0 * lo - x } else { x };
    let x = if x > hi { 2.0 * hi - x } else { x };
    x.clamp(lo, hi)
}

/// Necessary (but not sufficient) calendar-arbitrage screen, valid
/// regardless of how rho varies across slices: ATM total variance
/// theta(T) must be non-decreasing in T. The smile-wide sufficient
/// condition is not checked because it requires a single constant rho,
/// which this per-expiry-rho calibration does not provide.
fn ensure_atm_variance_non_decreasing(slices: &[SliceFit]) -> Result<(), SurfaceError> {
    let mut ordered: Vec<&SliceFit> = slices.iter().collect();
    ordered.sort_by(|a, b| a.expiry.total_cmp(&b.expiry));
    for (earlier, later) in ordered.iter().zip(ordered.iter().skip(1)) {
        if later.theta < earlier.theta {
            return Err(SurfaceError::CalibrationFailed(format!(
                "calendar arbitrage: ATM total variance decreases from theta={:.6} at expiry {} to theta={:.6} at expiry {}",
                earlier.theta, earlier.expiry, later.theta, later.expiry
            )));
        }
    }
    Ok(())
}

/// Stage 2: fit (eta, lambda) jointly across every slice.
fn fit_power_law(slices: &[SliceFit]) -> Result<(f64, f64), SurfaceError> {
    // A 2-D problem does not need default-scale DE:
    // 20 members x 150 generations (~3k objective evaluations) resolves
    // (eta, lambda) far below any quotable vol precision.
    let config = DiffEvolConfig {
        population_size: 20,
        max_generations: 150,
        tol: 1e-9,
        seed: 42,
        ..Default::default()
    };
    let tol = config.tol;
    let squared_error = |[eta, lambda]: [f64; 2]| -> f64 {
        slices
            .iter()
            .map(|s| {
                let slice = s.ssvi(eta, lambda);
                s.vols
                    .iter()
                    .map(|&(k, v)| (slice.implied_vol(k, s.expiry) - v).powi(2))
                    .sum::<f64>()
            })
            .sum()
    };
    let objective = |params: &[f64]| match params {
        &[eta, lambda] => squared_error([eta, lambda]),
        _ => f64::NAN,
    };
    let fitted = differential_evolution(objective, &[ETA_BOUNDS, LAMBDA_BOUNDS], config)?;

    // The optimizer converges when its members agree on (eta, lambda). They never do if many
    // pairs give the same surface, as with one expiry, so a settled polish counts as well.
    match fitted.params.as_slice() {
        &[eta, lambda] => {
            let (best, settled) = polish([eta, lambda], squared_error);
            (fitted.converged || settled).then_some(best)
        }
        _ => None,
    }
    .ok_or(SurfaceError::DidNotConverge {
        generations: fitted.generations,
        tol,
        fitness: fitted.fitness,
    })
}

/// Finish the search from the point where differential evolution stopped, which can be
/// a little short of the minimum. The result is never worse than `start`.
///
/// Restarts until that no longer improves the fit, and also returns whether it got that far.
fn polish(start: [f64; 2], cost: impl Fn([f64; 2]) -> f64) -> ((f64, f64), bool) {
    let project =
        |[eta, lambda]: [f64; 2]| [mirror(eta, ETA_BOUNDS), mirror(lambda, LAMBDA_BOUNDS)];
    let mut best = Vertex {
        x: start,
        cost: cost(start),
    };
    let mut settled = false;
    for _ in 0..20 {
        let [eta, lambda] = best.x;
        // Step towards the inside of the region, so that the simplex is not flat at a bound.
        let eta_step = if eta > 1.0 { -0.1 * eta } else { 0.1 * eta };
        let lambda_step = if lambda > 0.5 { -0.05 } else { 0.05 };
        let simplex = [best.x, [eta + eta_step, lambda], [eta, lambda + lambda_step]];
        let next = minimize(simplex, project, &cost, 500).unwrap_or(best);
        settled = best.cost - next.cost <= 1e-6 * next.cost + SETTLED_COST;
        best = next;
        if settled {
            break;
        }
    }
    let [eta, lambda] = best.x;
    ((eta, lambda), settled)
}

/// Per-slice butterfly-arbitrage screen (Gatheral-Jacquier 2014,
/// sufficient condition for a single SSVI slice):
///   theta * phi(theta) * (1 + |rho|) < 4.
/// Evaluated per expiry with that expiry's own theta, so longer-dated
/// slices with larger theta are naturally the binding constraint.
/// Equality violates the strict `< 4` sufficiency region and is rejected
/// as well.
fn ensure_butterfly_free(slices: &[Ssvi]) -> Result<(), SurfaceError> {
    for s in slices {
        let cond = s.theta * s.phi * (1.0 + s.rho.abs());
        if cond >= 4.0 {
            return Err(SurfaceError::CalibrationFailed(format!(
                "butterfly arbitrage: theta*phi(theta)*(1+|rho|) = {cond:.4} >= 4 at expiry {} (theta = {}, phi = {}, rho = {})",
                s.expiry, s.theta, s.phi, s.rho
            )));
        }
    }
    Ok(())
}

/// Convert SSVI slices to a local vol surface via Dupire.
pub fn ssvi_to_local_vol(
    ssvi_slices: &[Ssvi],
    strikes: &[f64],
    forward: f64,
) -> Result<LocalVolSurface, SurfaceError> {
    if ssvi_slices.is_empty() || strikes.is_empty() {
        return Err(SurfaceError::CalibrationFailed("empty input".into()));
    }

    let expiries: Vec<f64> = ssvi_slices.iter().map(|s| s.expiry).collect();
    let mut vols = Vec::with_capacity(ssvi_slices.len());

    for ssvi in ssvi_slices {
        let row: Vec<f64> = strikes
            .iter()
            .map(|k| ssvi.implied_vol(*k, ssvi.expiry))
            .collect();
        vols.push(row);
    }

    Ok(LocalVolSurface::new(
        expiries,
        strikes.to_vec(),
        vols,
        forward,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Synthetic market quotes generated by an exact SSVI power-law surface.
    fn ssvi_market_data(
        expiries: &[f64],
        forward: f64,
        eta: f64,
        lambda: f64,
        rho: f64,
    ) -> Vec<(f64, Vec<(f64, f64)>)> {
        let strikes: Vec<f64> = (80..=120).step_by(5).map(|k| k as f64).collect();
        expiries
            .iter()
            .map(|&t| {
                let theta = 0.04 * t;
                let phi = eta * theta.max(1e-12).powf(-lambda);
                let s = Ssvi {
                    theta,
                    phi,
                    rho,
                    eta,
                    lambda,
                    forward,
                    expiry: t,
                };
                let vols = strikes.iter().map(|&k| (k, s.implied_vol(k, t))).collect();
                (t, vols)
            })
            .collect()
    }

    #[test]
    fn ssvi_surface_calibration_produces_slices() {
        let expiries: Vec<f64> = vec![0.25, 0.5, 1.0];
        let forward: f64 = 100.0;

        // Quotes from an exact SSVI power-law surface (eta = 1.2,
        // lambda = 0.5, rho = 0: worst-case butterfly bound over these
        // expiries is theta*phi*(1+|rho|) = 1.2 * sqrt(0.08) = 0.34 << 4,
        // so the surface is arbitrage-free and must calibrate cleanly).
        let market_vols = ssvi_market_data(&expiries, forward, 1.2, 0.5, 0.0);

        let forwards = vec![forward; expiries.len()];
        let result = calibrate_ssvi_surface(&expiries, &market_vols, &forwards);
        assert!(result.is_ok());
        let slices = result.unwrap();
        assert_eq!(slices.len(), 3);
        for s in &slices {
            assert!(s.theta > 0.0);
            assert!(s.phi >= 0.0);
        }
    }

    #[test]
    fn joint_fit_recovers_power_law_eta_lambda() {
        let forward = 100.0_f64;
        // Surfaces with skew are covered by `skewed_surfaces_are_recovered`.
        let (true_eta, true_lambda, true_rho) = (1.2_f64, 0.5_f64, 0.0_f64);
        let expiries = vec![0.25, 0.5, 1.0, 2.0];
        let market_vols = ssvi_market_data(&expiries, forward, true_eta, true_lambda, true_rho);
        let forwards = vec![forward; expiries.len()];

        let slices = calibrate_ssvi_surface(&expiries, &market_vols, &forwards).unwrap();

        assert_eq!(slices.len(), expiries.len());
        for s in &slices {
            assert!(
                (s.eta - true_eta).abs() < 0.08,
                "eta: got {}, expected {true_eta}",
                s.eta
            );
            assert!(
                (s.lambda - true_lambda).abs() < 0.03,
                "lambda: got {}, expected {true_lambda}",
                s.lambda
            );
            assert!(s.theta > 0.0 && s.phi >= 0.0);
        }
    }

    /// Every parameter and every quote of an exact surface comes back.
    fn assert_recovers(expiries: &[f64], eta: f64, lambda: f64, rho: f64) {
        let market_vols = ssvi_market_data(expiries, 100.0, eta, lambda, rho);
        let forwards = vec![100.0; expiries.len()];
        let slices = calibrate_ssvi_surface(expiries, &market_vols, &forwards).unwrap();
        for (slice, (t, quotes)) in slices.iter().zip(&market_vols) {
            assert!(
                (slice.theta / (0.04 * t) - 1.0).abs() < 1e-5,
                "rho {rho}, expiry {t}: theta {}",
                slice.theta
            );
            assert!(
                (slice.rho - rho).abs() < 1e-4,
                "rho {rho}, expiry {t}: got {}",
                slice.rho
            );
            for &(strike, vol) in quotes {
                let fitted = slice.implied_vol(strike, *t);
                assert!(
                    (fitted - vol).abs() < 1e-5,
                    "rho {rho}, expiry {t}, strike {strike}: {fitted} for {vol}"
                );
            }
        }
    }

    #[test]
    fn skewed_surfaces_are_recovered() {
        for rho in [-0.9, -0.7, -0.5, -0.3, 0.0, 0.3, 0.5] {
            assert_recovers(&[0.25, 0.5, 1.0], 0.8, 0.4, rho);
        }
    }

    #[test]
    fn power_law_near_the_edge_of_its_range_is_recovered() {
        assert_recovers(&[0.5, 1.0], 4.95, 0.01, -0.3);
    }

    /// One expiry cannot tell eta from lambda, but the surface itself is well defined.
    #[test]
    fn single_expiry_is_recovered() {
        for i in 1..40 {
            let expiry = 0.05 * f64::from(i);
            assert_recovers(&[expiry], 0.5 + 0.03 * f64::from(i), 0.3, -0.4);
        }
    }

    #[test]
    fn mirror_reflects_into_the_bounds() {
        assert_eq!(mirror(-0.25, (0.0, 1.0)), 0.25);
        assert_eq!(mirror(1.25, (0.0, 1.0)), 0.75);
        assert_eq!(mirror(0.5, (0.0, 1.0)), 0.5);
        assert_eq!(mirror(7.0, (0.0, 1.0)), 0.0);
    }

    #[test]
    fn missing_quotes_or_expiry_is_an_error() {
        assert!(fit_slice(1.0, 100.0, &[]).is_err());
        assert!(fit_slice(0.0, 100.0, &[(100.0, 0.2)]).is_err());
    }

    #[test]
    fn butterfly_arbitrage_violation_returns_error() {
        // The fixture violates the Gatheral-Jacquier butterfly bound
        //   theta * phi(theta) * (1 + |rho|) < 4,
        // i.e. with the power law phi = eta * theta^(-lambda):
        //   eta * theta^(1 - lambda) * (1 + |rho|):
        //
        // violating slice (eta = 4.0, lambda = 0.5, rho = 0, theta = 1.2):
        //   phi    = 4.0 * 1.2^(-0.5)          = 3.6515
        //   cond   = 1.2 * 3.6515 * (1 + 0)    = 4.3818 >= 4  -> rejected
        //
        // clean slice (same eta/lambda/rho, theta = 0.04, the old test's
        // regime):
        //   phi    = 4.0 * 0.04^(-0.5)         = 20.0
        //   cond   = 0.04 * 20.0 * (1 + 0)     = 0.8    <  4  -> accepted
        // (The old theta-less check eta*(1+|rho|) > 2 rejected ANY
        // eta > 2 regardless of theta; these two slices show the same
        // surface params are fine at small theta and only violate once
        // theta grows.)
        let mk = |expiry: f64, theta: f64| Ssvi {
            theta,
            phi: 4.0 * theta.powf(-0.5),
            rho: 0.0,
            eta: 4.0,
            lambda: 0.5,
            forward: 100.0,
            expiry,
        };

        let err = ensure_butterfly_free(&[mk(30.0, 1.2)]).unwrap_err();
        let msg = format!("{err}");
        assert!(
            msg.contains("butterfly arbitrage"),
            "unexpected error: {msg}"
        );
        assert!(msg.contains("expiry"), "error should name the expiry: {msg}");
        assert!(msg.contains("30"), "error should name the violating expiry: {msg}");

        ensure_butterfly_free(&[mk(1.0, 0.04)])
            .expect("theta=0.04 slice satisfies the butterfly bound");
    }

    /// Regression gate for the silently-accepted-unconverged-fit bug:
    /// `differential_evolution` only returns `Err` on a non-finite
    /// objective; exhausting `max_generations` without the population
    /// spread falling below `tol` still returns `Ok` with `converged:
    /// false` and whatever the current best-so-far is. Before this fix,
    /// `calibrate_ssvi_surface` used `fitted.params` unconditionally and
    /// returned `Ok` with a surface built from that unconverged fit.
    ///
    /// `calibrate_ssvi_surface` hardcodes its own `DiffEvolConfig`
    /// (population_size=20, max_generations=150, tol=1e-9) with no way
    /// for a caller to inject a starved config, so non-convergence can't
    /// be forced through its own public API without making the DE
    /// algorithm itself behave adversarially on ordinary input (DE's
    /// population-spread convergence criterion collapses reliably on a
    /// smooth, low-dimensional least-squares objective like this one
    /// regardless of fit quality, so bad market data alone does not
    /// reliably starve it -- that would be a flaky test). This test
    /// instead forces non-convergence deterministically at the
    /// `differential_evolution` primitive with `max_generations: 0` (the
    /// generation loop never runs, so `converged` cannot become `true`),
    /// using the exact same objective shape and bounds
    /// `calibrate_ssvi_surface`'s joint (eta, lambda) fit uses, proving
    /// the non-convergence signal the new `if !fitted.converged { return
    /// Err(...) }` check consumes is real, reachable, and exactly what
    /// gates the fix. The happy path (clean synthetic data converges
    /// within the real 150-generation budget and calibration succeeds)
    /// is already covered by `ssvi_surface_calibration_produces_slices`
    /// and `joint_fit_recovers_power_law_eta_lambda` above.
    #[test]
    fn differential_evolution_reports_non_convergence_when_starved() {
        let config = DiffEvolConfig {
            population_size: 20,
            max_generations: 0,
            tol: 1e-9,
            seed: 42,
            ..Default::default()
        };
        let result = differential_evolution(
            |params| (params[0] - 3.0).powi(2) + (params[1] - 2.0).powi(2),
            &[(0.001, 5.0), (0.0, 1.0)],
            config,
        )
        .expect("finite objective, so Ok even though unconverged");
        assert!(
            !result.converged,
            "zero generations must never converge: {result:?}"
        );
        assert_eq!(result.generations, 0);
    }

    /// Pins the caller-side contract added by this fix: the new
    /// `SurfaceError::DidNotConverge` variant carries the diagnostics
    /// (generations run, tolerance, best fitness found) a caller needs
    /// to log or alert on, and its message names the failure clearly
    /// rather than looking like a generic calibration error.
    #[test]
    fn did_not_converge_error_carries_diagnostics() {
        let err = SurfaceError::DidNotConverge {
            generations: 150,
            tol: 1e-9,
            fitness: 0.042,
        };
        let msg = format!("{err}");
        assert!(msg.contains("150"), "error should report generations: {msg}");
        assert!(msg.contains("did not converge"), "error should name the failure: {msg}");
    }

    #[test]
    fn calendar_arbitrage_decreasing_theta_returns_error() {
        let forward = 100.0_f64;
        // Shorter expiry carries MORE ATM total variance than the longer
        // one, so the necessary calendar condition theta(T) non-decreasing
        // in T must fire after sorting by expiry:
        //   theta(0.25) = 0.09  (60% ATM vol: 0.25 * 0.6^2)
        //   theta(1.0)  = 0.01  (10% ATM vol: 1.0 * 0.1^2)
        // sorted: [0.25 -> 0.09, 1.0 -> 0.01]: decreases 0.09 -> 0.01.
        // Both slices individually satisfy the butterfly bound
        //   1.2 * sqrt(0.09) = 0.36 < 4  and  1.2 * sqrt(0.01) = 0.12 < 4,
        // isolating the calendar screen as the source of the error.
        let mk_slice = |expiry: f64, theta: f64| {
            let phi = 1.2 * theta.powf(-0.5);
            let s = Ssvi {
                theta,
                phi,
                rho: 0.0,
                eta: 1.2,
                lambda: 0.5,
                forward,
                expiry,
            };
            let vols = (80..=120)
                .step_by(5)
                .map(|k| (k as f64, s.implied_vol(k as f64, expiry)))
                .collect();
            (expiry, vols)
        };
        let expiries = vec![0.25, 1.0];
        let market_vols = vec![mk_slice(0.25, 0.09), mk_slice(1.0, 0.01)];
        let forwards = vec![forward; expiries.len()];

        let err = calibrate_ssvi_surface(&expiries, &market_vols, &forwards).unwrap_err();
        let msg = format!("{err}");
        assert!(
            msg.contains("calendar arbitrage"),
            "unexpected error: {msg}"
        );
        assert!(msg.contains("0.25"), "error should name expiry 0.25: {msg}");
        assert!(msg.contains("expiry 1"), "error should name expiry 1: {msg}");
        assert!(msg.contains("theta"), "error should report theta values: {msg}");
    }
}
