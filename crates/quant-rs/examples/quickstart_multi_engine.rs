//! Multi-engine valuation of a single European Call and American Put contract
//! over an immutable `MarketContext`.
//!
//! Run with:
//! `cargo run -p quant-rs --example quickstart_multi_engine`

use chrono::NaiveDate;
use quant_rs::prelude::*;
use std::sync::Arc;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let d0 = NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();
    let expiry = NaiveDate::from_ymd_opt(2027, 1, 1).unwrap();

    let ctx = MarketContext::new(d0)
        .with_spot("EQ", 100.0)
        .with_curve("USD", Arc::new(FlatCurve::new(0.05)))
        .with_vol_surface("EQ_VOL", Arc::new(FlatVol { sigma: 0.20 }));

    let euro_call = EuropeanOption {
        kind: OptionKind::Call,
        strike: 100.0,
        expiry,
        day_count: DayCountConvention::Act365F,
        spot_id: SpotId::from("EQ"),
        discount_curve_id: CurveId::from("USD"),
        dividend_curve_id: None,
        vol_surface_id: VolSurfaceId::from("EQ_VOL"),
    };

    let bs = AnalyticBlackScholesEngine.price(&euro_call, &ctx)?;
    let tree = BinomialTreeEngine::crr(500).price(&euro_call, &ctx)?;
    let pde = Fd1dCrankNicolsonEngine::default().price(&euro_call, &ctx)?;
    let mc = McGbmEngine::default().price(&euro_call, &ctx)?;

    println!("=== European 1Y ATM Call (S=100, K=100, r=5%, sigma=20%) ===");
    println!("  AnalyticBlackScholesEngine : {:>10.6}", bs.npv);
    println!("  BinomialTreeEngine(CRR 500): {:>10.6}", tree.npv);
    println!("  Fd1dCrankNicolsonEngine    : {:>10.6}", pde.npv);
    println!("  McGbmEngine                : {:>10.6}", mc.npv);

    let amer_put = AmericanOption {
        kind: OptionKind::Put,
        strike: 100.0,
        expiry,
        day_count: DayCountConvention::Act365F,
        spot_id: SpotId::from("EQ"),
        discount_curve_id: CurveId::from("USD"),
        dividend_curve_id: None,
        vol_surface_id: VolSurfaceId::from("EQ_VOL"),
    };

    let crr_put = BinomialTreeEngine::crr(500).price(&amer_put, &ctx)?;
    let pde_put = Fd1dCrankNicolsonEngine::default().price(&amer_put, &ctx)?;

    println!("\n=== American 1Y ATM Put (S=100, K=100, r=5%, sigma=20%) ===");
    match BjerksundStenslandEngine.price(&amer_put, &ctx) {
        Ok(bs2002) => println!("  BjerksundStenslandEngine   : {:>10.6}", bs2002.npv),
        Err(err) => println!(
            "  BjerksundStenslandEngine   : fallback to CRR-500 ({err})"
        ),
    }
    println!("  BinomialTreeEngine(CRR 500): {:>10.6}", crr_put.npv);
    println!("  Fd1dCrankNicolsonEngine    : {:>10.6}", pde_put.npv);

    Ok(())
}
