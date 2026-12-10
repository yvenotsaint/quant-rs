//! Price declarative structured products (`payoff-dsl`) using `StructuredNote`
//! and `PayoffDslMcEngine`:
//!   1. Single-asset Call payoff (cross-checked against Black-Scholes)
//!   2. Two-asset Worst-Of Call basket with explicit `CorrelationMatrix`
//!
//! Run with:
//! `cargo run -p quant-rs --example structured_payoff_dsl`

use chrono::NaiveDate;
use quant_rs::payoffs_dsl::Payoff;
use quant_rs::prelude::*;
use std::sync::Arc;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let d0 = NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();
    let maturity = NaiveDate::from_ymd_opt(2027, 1, 1).unwrap();
    let mat_days = (maturity - d0).num_days() as u32;

    let corr = CorrelationMatrix::new(
        vec!["EQ1".into(), "EQ2".into()],
        vec![1.0, 0.65, 0.65, 1.0],
    )?;

    let ctx = MarketContext::new(d0)
        .with_spot("EQ1", 100.0)
        .with_spot("EQ2", 100.0)
        .with_curve("USD", Arc::new(FlatCurve::new(0.05)))
        .with_vol_surface("EQ1_VOL", Arc::new(FlatVol { sigma: 0.20 }))
        .with_vol_surface("EQ2_VOL", Arc::new(FlatVol { sigma: 0.25 }))
        .with_correlation("EQ_CORR", Arc::new(corr));

    let mc_engine = PayoffDslMcEngine {
        paths: 40_000,
        seed: 42,
    };

    // 1. Single-asset Call via Payoff DSL
    let call_note = StructuredNote {
        payoff: Payoff::Call {
            t: mat_days,
            underlier: "EQ1".to_string(),
            notional: 1.0,
            strike: 100.0,
            ccy: "USD".to_string(),
        },
        underlyings: vec![SpotId::from("EQ1")],
        vol_surfaces: vec![VolSurfaceId::from("EQ1_VOL")],
        discount_curve_id: CurveId::from("USD"),
        correlation_id: None,
        observation_dates: vec![maturity],
        day_count: DayCountConvention::Act365F,
    };
    let dsl_call = mc_engine.price(&call_note, &ctx)?;

    let euro_call = EuropeanOption {
        kind: OptionKind::Call,
        strike: 100.0,
        expiry: maturity,
        day_count: DayCountConvention::Act365F,
        spot_id: SpotId::from("EQ1"),
        discount_curve_id: CurveId::from("USD"),
        dividend_curve_id: None,
        vol_surface_id: VolSurfaceId::from("EQ1_VOL"),
    };
    let bs_call = AnalyticBlackScholesEngine.price(&euro_call, &ctx)?;

    println!("=== 1. Single-Asset 1Y ATM Call (Payoff DSL vs Analytic BS) ===");
    println!("  PayoffDslMcEngine (40k paths): {:.6}", dsl_call.npv);
    println!("  AnalyticBlackScholesEngine   : {:.6}", bs_call.npv);

    // 2. Two-asset Worst-Of Call with rho = 0.65
    let wof_note = StructuredNote {
        payoff: Payoff::WorstOf {
            t: mat_days,
            underliers: vec!["EQ1".into(), "EQ2".into()],
            notionals: vec![100.0, 100.0],
            strikes: vec![1.0, 1.0],
            ccy: "USD".to_string(),
        },
        underlyings: vec![SpotId::from("EQ1"), SpotId::from("EQ2")],
        vol_surfaces: vec![VolSurfaceId::from("EQ1_VOL"), VolSurfaceId::from("EQ2_VOL")],
        discount_curve_id: CurveId::from("USD"),
        correlation_id: Some(CorrelationId::from("EQ_CORR")),
        observation_dates: vec![maturity],
        day_count: DayCountConvention::Act365F,
    };
    let wof_res = mc_engine.price(&wof_note, &ctx)?;
    println!("\n=== 2. Two-Asset Worst-Of 1Y ATM Call (rho=0.65) ===");
    println!("  PayoffDslMcEngine (40k paths): {:.6}", wof_res.npv);

    Ok(())
}
