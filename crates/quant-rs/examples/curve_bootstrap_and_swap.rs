//! Bootstrap a `PiecewiseYieldCurve` from Deposit, OIS, and Swap rate helpers,
//! verify zero calibration residuals, and price a 5Y FixedRateBond and VanillaSwap.
//!
//! Run with:
//! `cargo run -p quant-rs --example curve_bootstrap_and_swap`

use chrono::NaiveDate;
use quant_rs::prelude::*;
use std::sync::Arc;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let d0 = NaiveDate::from_ymd_opt(2026, 1, 2).unwrap();

    let helpers = vec![
        RateHelper::Deposit { tenor_years: 0.25, rate: 0.0450 },
        RateHelper::Deposit { tenor_years: 0.50, rate: 0.0460 },
        RateHelper::Ois     { tenor_years: 1.0,  par_rate: 0.0470, pay_freq: 1 },
        RateHelper::Swap    { tenor_years: 2.0,  par_rate: 0.0485, fixed_freq: 2 },
        RateHelper::Swap    { tenor_years: 5.0,  par_rate: 0.0500, fixed_freq: 2 },
        RateHelper::Swap    { tenor_years: 10.0, par_rate: 0.0515, fixed_freq: 2 },
    ];

    let curve = PiecewiseYieldCurve::bootstrap(d0, DayCountConvention::Act365F, &helpers)?;
    println!("=== Bootstrapped PiecewiseYieldCurve ===");
    for h in &helpers {
        let t = h.maturity();
        let df = curve.discount_factor(t);
        let zr = curve.zero_rate(t);
        let res = h.residual(&curve);
        println!(
            "  T={:>4.2}y | DF={:.6} | Zero={:.4}% | Residual={:+.2e}",
            t,
            df,
            zr * 100.0,
            res
        );
        assert!(res.abs() < 1e-10, "helper residual exceeded tolerance");
    }

    let curve_arc: Arc<dyn Curve> = Arc::new(curve);
    let ctx = MarketContext::new(d0)
        .with_curve("USD_OIS", Arc::clone(&curve_arc))
        .with_curve("USD_FWD", curve_arc);

    let maturity = NaiveDate::from_ymd_opt(2031, 1, 2).unwrap();
    let bond = FixedRateBond::from_schedule(
        d0,
        maturity,
        100.0,
        0.05,
        Frequency::Semiannual,
        FinancialCalendar::Usny,
        RollConvention::ModifiedFollowing,
        DayCountConvention::ActActIsda,
        StubRule::ShortInitial,
        "USD_OIS",
    )?;
    let bond_res = DiscountingBondEngine.price(&bond, &ctx)?;
    println!("\n=== 5Y 5.00% FixedRateBond (Face=100) ===");
    println!("  NPV = {:.6}", bond_res.npv);

    let index = IndexSpec {
        id: IndexId::from("USD_SOFR_3M"),
        forward_curve_id: CurveId::from("USD_FWD"),
        day_count: DayCountConvention::Act360,
        calendar: FinancialCalendar::Usny,
    };
    let swap = VanillaSwap::from_schedule(
        SwapSide::Payer,
        d0,
        maturity,
        1_000_000.0,
        0.0500,
        Frequency::Semiannual,
        Frequency::Quarterly,
        FinancialCalendar::Usny,
        RollConvention::ModifiedFollowing,
        DayCountConvention::Thirty360,
        DayCountConvention::Act360,
        index,
        "USD_OIS",
    )?;
    let swap_res = DiscountingSwapEngine.price(&swap, &ctx)?;
    println!("\n=== 5Y Payer VanillaSwap (Notional=1,000,000, Fixed=5.00%) ===");
    println!("  NPV = {:+.2}", swap_res.npv);

    Ok(())
}
