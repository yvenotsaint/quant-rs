//! Compute generic bump-and-reprice Numerical Greeks (Delta, Gamma, Vega, DV01,
//! Key-Rate DV01, Theta) and a deterministic 5x5 Spot x Vol scenario grid in
//! parallel using Rayon (`evaluate_scenarios_par`).
//!
//! Run with:
//! `cargo run -p quant-rs --example scenario_greeks_parallel`

use chrono::NaiveDate;
use quant_rs::market::{evaluate_scenarios_par, evaluate_scenarios_seq};
use quant_rs::prelude::*;
use std::sync::Arc;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let d0 = NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();
    let expiry = NaiveDate::from_ymd_opt(2027, 1, 1).unwrap();

    let option = EuropeanOption {
        kind: OptionKind::Call,
        strike: 100.0,
        expiry,
        day_count: DayCountConvention::Act365F,
        spot_id: SpotId::from("EQ"),
        discount_curve_id: CurveId::from("USD"),
        dividend_curve_id: None,
        vol_surface_id: VolSurfaceId::from("EQ_VOL"),
    };

    let ctx = MarketContext::new(d0)
        .with_spot("EQ", 100.0)
        .with_curve("USD", Arc::new(FlatCurve::new(0.05)))
        .with_vol_surface("EQ_VOL", Arc::new(FlatVol { sigma: 0.20 }));

    let targets = RiskTargets {
        spot: Some(SpotId::from("EQ")),
        vol_surface: Some(VolSurfaceId::from("EQ_VOL")),
        discount_curve: Some(CurveId::from("USD")),
        hazard_curve: None,
        compute_theta: true,
    };

    let mut cfg = NumericalGreeksConfig::default();
    cfg.key_rate_tenors = vec![0.5, 1.0, 2.0];

    let greeks = compute_numerical_greeks(&ctx, &targets, &cfg, |m| {
        Ok::<f64, EngineError>(AnalyticBlackScholesEngine.price(&option, m)?.npv)
    })?;

    println!("=== Numerical Greeks (Central Differences) ===");
    println!("  Base NPV     : {:.6}", greeks.base_npv);
    println!("  Delta        : {:.6}", greeks.delta.unwrap());
    println!("  Gamma        : {:.6}", greeks.gamma.unwrap());
    println!("  Vega         : {:.6}", greeks.vega.unwrap());
    println!("  DV01 (+1bp)  : {:.6}", greeks.dv01.unwrap());
    println!("  Theta (/day) : {:.6}", greeks.theta_per_day.unwrap());
    println!("  Key-Rate DV01: {:?}", greeks.key_rate_dv01);

    // Build a 5x5 Spot (-10%..+10%) x Vol (-4v..+4v) stress grid.
    let spot_shocks = [-0.10, -0.05, 0.0, 0.05, 0.10];
    let vol_shocks = [-0.04, -0.02, 0.0, 0.02, 0.04];
    let mut scenarios = Vec::with_capacity(spot_shocks.len() * vol_shocks.len());
    for &ds in &spot_shocks {
        for &dv in &vol_shocks {
            scenarios.push(BumpSpec::CompositeScenario(vec![
                BumpSpec::SpotBump {
                    id: SpotId::from("EQ"),
                    shift: Shift::Relative(ds),
                },
                BumpSpec::VolParallelBump {
                    id: VolSurfaceId::from("EQ_VOL"),
                    abs_vol: dv,
                },
            ]));
        }
    }

    let par_npvs = evaluate_scenarios_par(&ctx, &scenarios, |m| {
        Ok::<f64, EngineError>(AnalyticBlackScholesEngine.price(&option, m)?.npv)
    })?;
    let seq_npvs = evaluate_scenarios_seq(&ctx, &scenarios, |m| {
        Ok::<f64, EngineError>(AnalyticBlackScholesEngine.price(&option, m)?.npv)
    })?;
    assert_eq!(par_npvs, seq_npvs, "parallel and sequential grids must match bit-for-bit");

    println!("\n=== 5x5 Spot x Vol Scenario Grid (NPV) ===");
    print!("  Spot \\ Vol |");
    for &dv in &vol_shocks {
        print!(" {:>+6.0}v |", dv * 100.0);
    }
    println!();
    for (i, &ds) in spot_shocks.iter().enumerate() {
        print!("  {:>+9.0}% |", ds * 100.0);
        for j in 0..vol_shocks.len() {
            print!(" {:>7.3} |", par_npvs[i * vol_shocks.len() + j]);
        }
        println!();
    }

    Ok(())
}
