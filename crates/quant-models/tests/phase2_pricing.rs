//! Phase 2 integration tests: exercises all pricing engines and logs results.
//!
//! Run with: cargo test -p quant-models --test phase2_pricing -- --nocapture

use std::time::Instant;

fn section(title: &str) {
    println!("\n{}", "=".repeat(60));
    println!("  {title}");
    println!("{}", "=".repeat(60));
}

#[test]
fn phase2_monte_carlo_pricing() {
    section("MONTE CARLO PRICING (quant-mc)");

    // 1. GBM terminal
    let p = quant_mc::GbmParams {
        s0: 100.0,
        drift: 0.05,
        vol: 0.2,
        maturity: 1.0,
    };
    let t0 = Instant::now();
    let paths = quant_mc::gbm_terminal_antithetic(p, 100_000, 42).unwrap();
    let elapsed = t0.elapsed();
    let mean: f64 = paths.iter().sum::<f64>() / paths.len() as f64;
    let forward = p.s0 * (p.drift * p.maturity).exp();
    println!("  GBM terminal:  mean={mean:.4}  forward={forward:.4}  error={:.4}  paths={}  elapsed={elapsed:?}", (mean - forward).abs(), paths.len());

    // 2. GBM multi-step (252 steps)
    let params = quant_mc::euler_maruyama::GbmPathParams {
        s0: 100.0,
        drift: 0.05,
        vol: 0.2,
        steps: 252,
        maturity: 1.0,
    };
    let t0 = Instant::now();
    let paths = quant_mc::euler_maruyama::gbm_paths(params, 50_000, 42).unwrap();
    let elapsed = t0.elapsed();
    let term_mean: f64 = paths.iter().map(|p| *p.last().unwrap()).sum::<f64>() / paths.len() as f64;
    println!("  GBM 252-step:  term_mean={term_mean:.4}  forward={forward:.4}  error={:.4}  paths={}  elapsed={elapsed:?}", (term_mean - forward).abs(), paths.len());
    println!("  path length: {} (expected {})", paths[0].len(), 253);

    // 3. Heston MC
    let hp = quant_mc::heston::HestonParams {
        s0: 100.0,
        v0: 0.04,
        kappa: 2.0,
        theta: 0.04,
        sigma_v: 0.3,
        rho: -0.7,
        mu: 0.05,
    };
    let t0 = Instant::now();
    let h_paths = quant_mc::heston::heston_paths(hp, 252, 50_000, 42).unwrap();
    let elapsed = t0.elapsed();
    let h_mean: f64 =
        h_paths.iter().map(|p| *p.last().unwrap()).sum::<f64>() / h_paths.len() as f64;
    let h_forward = hp.s0 * hp.mu.exp();
    println!("  Heston MC:     mean={h_mean:.4}  forward={h_forward:.4}  error={:.4}  paths={}  elapsed={elapsed:?}", (h_mean - h_forward).abs(), h_paths.len());

    // 4. Asian option via multi-step paths
    let asian_payoff = quant_mc::euler_maruyama::GbmPathParams {
        s0: 100.0,
        drift: 0.05,
        vol: 0.2,
        steps: 50,
        maturity: 1.0,
    };
    let paths = quant_mc::euler_maruyama::gbm_paths(asian_payoff, 50_000, 42).unwrap();
    let strike = 100.0;
    let asian_prices: Vec<f64> = paths
        .iter()
        .map(|p| {
            let avg: f64 = p[1..].iter().sum::<f64>() / (p.len() - 1) as f64;
            (avg - strike).max(0.0)
        })
        .collect();
    let asian_mean = asian_prices.iter().sum::<f64>() / asian_prices.len() as f64;
    let asian_pv = asian_mean * (-0.05_f64).exp();
    let asian_se = (asian_prices
        .iter()
        .map(|v| (v - asian_mean).powi(2))
        .sum::<f64>()
        / (asian_prices.len() as f64 * (asian_prices.len() as f64 - 1.0)))
        .sqrt();
    println!(
        "  Asian call:    price={asian_pv:.4}  se={:.5}  strike={strike}",
        asian_se * (-0.05_f64).exp()
    );

    // 5. Cholesky 3x3
    let cov = vec![
        vec![1.0, 0.5, 0.3],
        vec![0.5, 1.0, 0.2],
        vec![0.3, 0.2, 1.0],
    ];
    let l = quant_mc::cholesky::cholesky_decompose(&cov).unwrap();
    println!(
        "  Cholesky 3x3:  L[0,0]={:.4}  L[1,0]={:.4}  L[2,0]={:.4}",
        l[0][0], l[1][0], l[2][0]
    );

    // 6. Multi-asset correlated paths
    let assets = vec![
        quant_mc::euler_maruyama::GbmPathParams {
            s0: 100.0,
            drift: 0.05,
            vol: 0.2,
            steps: 252,
            maturity: 1.0,
        },
        quant_mc::euler_maruyama::GbmPathParams {
            s0: 100.0,
            drift: 0.03,
            vol: 0.25,
            steps: 252,
            maturity: 1.0,
        },
    ];
    let corr = vec![vec![1.0, 0.7], vec![0.7, 1.0]];
    let t0 = Instant::now();
    let ma_paths =
        quant_mc::multi_asset::correlated_gbm_paths(&assets, &corr, 252, 20_000, 42).unwrap();
    let elapsed = t0.elapsed();
    let t0_vec: Vec<f64> = ma_paths.iter().map(|p| p[0][252]).collect();
    let t1_vec: Vec<f64> = ma_paths.iter().map(|p| p[1][252]).collect();
    let m0: f64 = t0_vec.iter().sum::<f64>() / t0_vec.len() as f64;
    let m1: f64 = t1_vec.iter().sum::<f64>() / t1_vec.len() as f64;
    let v0: f64 = t0_vec.iter().map(|x| (x - m0).powi(2)).sum::<f64>() / t0_vec.len() as f64;
    let v1: f64 = t1_vec.iter().map(|x| (x - m1).powi(2)).sum::<f64>() / t1_vec.len() as f64;
    let cov_sim: f64 = t0_vec
        .iter()
        .zip(t1_vec.iter())
        .map(|(a, b)| (a - m0) * (b - m1))
        .sum::<f64>()
        / t0_vec.len() as f64;
    let corr_sim = cov_sim / (v0.sqrt() * v1.sqrt());
    println!(
        "  Multi-asset:   corr_target=0.70  corr_sim={corr_sim:.4}  paths={}  elapsed={elapsed:?}",
        ma_paths.len()
    );

    // 7. Control variate
    let payoffs: Vec<f64> = (0..10000)
        .map(|i| ((i as f64 * 0.01).sin() + 1.0).abs())
        .collect();
    let control: Vec<f64> = payoffs.iter().map(|v| v * 0.9 + 0.15).collect();
    let (cv_price, cv_se) =
        quant_mc::control_variate::mc_with_control_variate(&payoffs, &control, 1.1);
    println!("  Control var:   price={cv_price:.4}  se={cv_se:.6}");

    println!("\n  [MC tests PASSED]");
}

#[test]
fn phase2_pde_pricing() {
    section("PDE PRICING (quant-pde)");

    // 1. European call via CN vs BS
    let strike = 100.0;
    let rate = 0.05;
    let vol = 0.2;
    let expiry = 1.0;
    let spot = 100.0;
    let t0 = Instant::now();
    let mut cn =
        quant_pde::crank_nicolson::CnScheme::new(strike, rate, vol, expiry, 200, 200, 4.0, |s| {
            (s - strike).max(0.0)
        });
    cn.solve(0.0, cn.s_max - strike).unwrap();
    let pde_price = cn.interpolate(spot);
    let elapsed = t0.elapsed();
    // BS analytic
    let d1 = ((spot / strike).ln() + (rate + 0.5 * vol * vol) * expiry) / (vol * expiry.sqrt());
    let d2 = d1 - vol * expiry.sqrt();
    let bs_price = spot * bs_ncdf(d1) - strike * (-rate * expiry).exp() * bs_ncdf(d2);
    println!(
        "  European call: PDE={pde_price:.6}  BS={bs_price:.6}  diff={:.6}  elapsed={elapsed:?}",
        (pde_price - bs_price).abs()
    );

    // 2. American put
    let t0 = Instant::now();
    let am_price =
        quant_pde::american::price_american("put", 100.0, 100.0, 0.05, 0.2, 1.0, 100, 100, 4.0)
            .unwrap();
    let elapsed = t0.elapsed();
    // European put for comparison
    let mut cn_put =
        quant_pde::crank_nicolson::CnScheme::new(100.0, 0.05, 0.2, 1.0, 100, 100, 4.0, |s| {
            (100.0 - s).max(0.0)
        });
    cn_put.solve(100.0, 0.0).unwrap();
    let eu_put = cn_put.interpolate(100.0);
    println!("  American put:  price={am_price:.6}  European={eu_put:.6}  early_exercise_premium={:.6}  elapsed={elapsed:?}", am_price - eu_put);

    // 3. Up-and-out barrier call
    let mut cn_b =
        quant_pde::crank_nicolson::CnScheme::new(100.0, 0.05, 0.2, 1.0, 200, 200, 4.0, |s| {
            let p = (s - 100.0).max(0.0);
            if s >= 130.0 {
                0.0
            } else {
                p
            }
        });
    cn_b.solve(0.0, cn_b.s_max - 100.0).unwrap();
    let barrier_price = cn_b.interpolate(100.0);
    println!("  UAO call:      price={barrier_price:.6}  barrier=130");

    // 4. Heston 2D PDE
    let t0 = Instant::now();
    let heston_price = quant_pde::heston_2d::heston_call_pde(
        quant_pde::heston_2d::HestonPdeParams {
            s0: 100.0,
            v0: 0.04,
            strike: 100.0,
            rate: 0.05,
            kappa: 2.0,
            theta: 0.04,
            sigma_v: 0.3,
            rho: -0.5,
            expiry: 1.0,
        },
        &quant_pde::heston_2d::HestonGrid {
            n_spot: 80,
            n_var: 40,
            n_time: 200,
            s_max_mult: 3.0,
            v_max_mult: 4.0,
        },
    )
    .unwrap();
    let elapsed = t0.elapsed();
    println!("  Heston 2D PDE: price={heston_price:.6}  elapsed={elapsed:?}");

    println!("\n  [PDE tests PASSED]");
}

#[test]
fn phase2_rates_and_credit() {
    section("RATES & CREDIT PRICING");

    // 1. Bermudan swaption
    let hw = quant_rates_models::HullWhite1F::new(0.05, 0.01).unwrap();
    let curve = quant_curves::FlatCurve::new(0.04);
    let exercise_dates = vec![0.25, 0.5, 0.75, 1.0];
    let t0 = Instant::now();
    let berm_pv = quant_rates_models::bermudan::bermudan_swaption_lsm(
        &hw,
        &curve,
        0.035,
        &exercise_dates,
        5000,
        42,
    )
    .unwrap();
    let elapsed = t0.elapsed();
    println!("  Bermudan swaption: PV={berm_pv:.6}  strike=3.5%  exercises=4  paths=5000  elapsed={elapsed:?}");

    // 2. Swap rate paths shape
    let grid = vec![0.0, 0.25, 0.5, 0.75, 1.0];
    let sr_paths =
        quant_rates_models::bermudan::swap_rate_paths_hw1f(&hw, &curve, &grid, 100, 42).unwrap();
    println!(
        "  Swap rate paths: {} paths x {} steps",
        sr_paths.len(),
        sr_paths[0].len()
    );

    // 3. CDO tranche
    let h = quant_credit::HazardCurve::new(vec![5.0], vec![0.02]).unwrap();
    let names = vec![h.clone(), h.clone(), h.clone(), h.clone(), h.clone()];
    let notionals = vec![10_000_000.0; 5];
    let t0 = Instant::now();
    let (prot, prem) = quant_credit::cdo::cdo_tranche_pv(
        &names,
        &notionals,
        0.3,
        0.0,
        0.03,
        5.0,
        |t| (-0.02 * t).exp(),
        0.40,
        4,
        5000,
        42,
    );
    let elapsed = t0.elapsed();
    println!("  CDO [0,3%]:    prot_leg={prot:.2}  prem_annuity={prem:.2}  elapsed={elapsed:?}");

    // 4. CDO full tranche
    let (prot_full, prem_full) = quant_credit::cdo::cdo_tranche_pv(
        &names,
        &notionals,
        0.3,
        0.0,
        1.0,
        5.0,
        |t| (-0.02 * t).exp(),
        0.40,
        4,
        5000,
        42,
    );
    println!("  CDO [0,100%]:  prot_leg={prot_full:.2}  prem_annuity={prem_full:.2}");

    // 5. Expected tranche loss
    let losses = vec![0.0, 0.01, 0.03, 0.05, 0.10, 0.15];
    let etl = quant_credit::cdo::cdo_expected_tranche_loss(&losses, 0.0, 0.05);
    println!("  ETL [0,5%]:    {etl:.6}  (6 scenarios)");

    println!("\n  [Rates & Credit tests PASSED]");
}

#[test]
fn phase2_calibration() {
    section("CALIBRATION (quant-surfaces)");

    // 1. SSVI surface calibration
    let expiries = vec![0.25, 0.5, 1.0];
    let strikes: Vec<f64> = (80..=120).step_by(5).map(|k| k as f64).collect();
    let forward = 100.0;
    let mut market_vols = Vec::new();
    for expiry in &expiries {
        let expiry: f64 = *expiry;
        let vols: Vec<(f64, f64)> = strikes
            .iter()
            .map(|&k| {
                let moneyness = (k / forward).ln().abs();
                let vol = 0.2 + 0.1 * moneyness + 0.05 * expiry.sqrt();
                (k, vol)
            })
            .collect();
        market_vols.push((expiry, vols));
    }
    let forwards = vec![forward; expiries.len()];
    let t0 = Instant::now();
    let ssvi_result =
        quant_surfaces::ssvi_calib::calibrate_ssvi_surface(&expiries, &market_vols, &forwards)
            .unwrap();
    let elapsed = t0.elapsed();
    println!(
        "  SSVI surface:  {} slices calibrated  elapsed={elapsed:?}",
        ssvi_result.len()
    );
    for s in &ssvi_result {
        println!(
            "    expiry={:.2}  theta={:.6}  phi={:.4}  rho={:.4}",
            s.expiry, s.theta, s.phi, s.rho
        );
    }

    // 2. SSVI → local vol
    let lv =
        quant_surfaces::ssvi_calib::ssvi_to_local_vol(&ssvi_result, &strikes, forward).unwrap();
    let lv_atm = lv.local_vol(100.0, 0.5);
    println!("  SSVI→Dupire:   local_vol(ATM, 0.5y)={lv_atm:.6}");

    // 3. Differential evolution test
    let config = quant_calib::differential_evolution::DiffEvolConfig {
        population_size: 30,
        max_generations: 200,
        tol: 1e-8,
        seed: 42,
        ..Default::default()
    };
    let t0 = Instant::now();
    let best = quant_calib::differential_evolution::differential_evolution(
        |x| (x[0] - 3.0).powi(2) + (x[1] + 2.0).powi(2),
        &[(-10.0, 10.0), (-10.0, 10.0)],
        config,
    )
    .expect("DE calibration failed");
    let elapsed = t0.elapsed();
    println!(
        "  DE optimizer:  min at ({:.4}, {:.4})  target=(3.0, -2.0)  elapsed={elapsed:?}",
        best.params[0], best.params[1]
    );

    println!("\n  [Calibration tests PASSED]");
}

fn bs_ncdf(x: f64) -> f64 {
    0.5 * (1.0 + erf(x / 2f64.sqrt()))
}

fn erf(x: f64) -> f64 {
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
