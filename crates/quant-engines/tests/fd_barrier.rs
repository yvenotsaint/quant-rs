//! `FdBlackScholesBarrierEngine` against the closed-form continuous barrier price.
//!
//! The engine checks the barrier once per time step and only at grid nodes, so it prices a
//! barrier slightly further out than the contract's:
//!
//! 1. the barrier acts at the first node at or beyond it, and
//! 2. checking every `dt` instead of continuously moves it out by a further factor
//!    `exp(0.5826 * sigma * sqrt(dt))` (Broadie, Glasserman and Kou, 1997).
//!
//! Barrier prices are monotone in the barrier level, so the engine's price must lie between the
//! closed form at the contract's barrier and the closed form at the shifted one. That interval
//! follows from the grid alone. The only slack is the scheme's own second-order grid error.

use chrono::NaiveDate;
use pe_conventions::DayCountConvention;
use quant_curves::FlatCurve;
use quant_engines::{AnalyticBlackScholesEngine, FdBlackScholesBarrierEngine};
use quant_instruments::{BarrierKind, BarrierOption, EuropeanOption, PricingEngine};
use quant_market::{CurveId, MarketContext, SpotId, VolSurfaceId};
use quant_models::OptionKind;
use quant_surfaces::FlatVol;
use std::sync::Arc;

const SIGMA: f64 = 0.20;
const KINDS: [OptionKind; 2] = [OptionKind::Call, OptionKind::Put];

fn date(year: i32) -> NaiveDate {
    NaiveDate::from_ymd_opt(year, 1, 1).unwrap()
}

/// One year to expiry, r = 5%, volatility 20%.
fn market(spot: f64, dividend_yield: f64) -> MarketContext {
    MarketContext::new(date(2026))
        .with_spot("EQ", spot)
        .with_curve("R", Arc::new(FlatCurve::new(0.05)))
        .with_curve("Q", Arc::new(FlatCurve::new(dividend_yield)))
        .with_vol_surface("V", Arc::new(FlatVol { sigma: SIGMA }))
}

fn option(kind: OptionKind, barrier_kind: BarrierKind, strike: f64, barrier: f64) -> BarrierOption {
    BarrierOption {
        kind,
        barrier_kind,
        strike,
        barrier,
        rebate: 0.0,
        expiry: date(2027),
        day_count: DayCountConvention::Act365F,
        spot_id: SpotId::from("EQ"),
        discount_curve_id: CurveId::from("R"),
        dividend_curve_id: Some(CurveId::from("Q")),
        vol_surface_id: VolSurfaceId::from("V"),
    }
}

fn grid(n_price: usize, n_time: usize) -> FdBlackScholesBarrierEngine {
    FdBlackScholesBarrierEngine {
        n_price,
        n_time,
        ..FdBlackScholesBarrierEngine::default()
    }
}

/// Closed-form vanilla price and gamma.
fn vanilla(opt: &BarrierOption, ctx: &MarketContext) -> (f64, f64) {
    let european = EuropeanOption {
        kind: opt.kind,
        strike: opt.strike,
        expiry: opt.expiry,
        day_count: opt.day_count,
        spot_id: opt.spot_id.clone(),
        discount_curve_id: opt.discount_curve_id.clone(),
        dividend_curve_id: opt.dividend_curve_id.clone(),
        vol_surface_id: opt.vol_surface_id.clone(),
    };
    let result = AnalyticBlackScholesEngine.price(&european, ctx).unwrap();
    (result.npv, result.greeks.unwrap().gamma)
}

fn node_spacing(engine: &FdBlackScholesBarrierEngine, opt: &BarrierOption, spot: f64) -> f64 {
    engine.s_max_mult * opt.strike.max(spot).max(opt.barrier) / engine.n_price as f64
}

/// `gamma * dx^2 / 8` bounds linear interpolation between nodes; the same again is allowed for
/// the difference stencil, which is also second order in `dx`.
fn grid_error(
    engine: &FdBlackScholesBarrierEngine,
    opt: &BarrierOption,
    spot: f64,
    gamma: f64,
) -> f64 {
    let dx = node_spacing(engine, opt, spot);
    2.0 * gamma * dx * dx / 8.0
}

/// The barrier the engine effectively applies.
fn shifted_barrier(engine: &FdBlackScholesBarrierEngine, opt: &BarrierOption, spot: f64) -> f64 {
    let dx = node_spacing(engine, opt, spot);
    let monitoring = 0.5826 * SIGMA * (1.0 / engine.n_time as f64).sqrt();
    match opt.barrier_kind {
        BarrierKind::UpIn | BarrierKind::UpOut => (opt.barrier / dx).ceil() * dx * monitoring.exp(),
        BarrierKind::DownIn | BarrierKind::DownOut => {
            (opt.barrier / dx).floor() * dx * (-monitoring).exp()
        }
    }
}

/// Returns a description of the miss if the engine leaves the interval in the module docs.
fn check(
    engine: &FdBlackScholesBarrierEngine,
    opt: &BarrierOption,
    spot: f64,
    q: f64,
) -> Option<String> {
    let ctx = market(spot, q);
    let fd = engine.price(opt, &ctx).unwrap().npv;
    let at_barrier = AnalyticBlackScholesEngine.price(opt, &ctx).unwrap().npv;
    let shifted = BarrierOption {
        barrier: shifted_barrier(engine, opt, spot),
        ..opt.clone()
    };
    let at_shifted = AnalyticBlackScholesEngine
        .price(&shifted, &ctx)
        .unwrap()
        .npv;
    let slack = grid_error(engine, opt, spot, vanilla(opt, &ctx).1);
    let (lo, hi) = (at_barrier.min(at_shifted), at_barrier.max(at_shifted));
    (fd < lo - slack || fd > hi + slack).then(|| {
        format!(
            "{:?} {:?} K={} H={} {}x{}: fd {fd:.4} outside [{lo:.4}, {hi:.4}] +- {slack:.4}",
            opt.kind, opt.barrier_kind, opt.strike, opt.barrier, engine.n_price, engine.n_time
        )
    })
}

fn all_types(up: f64, down: f64) -> [(BarrierKind, f64); 4] {
    [
        (BarrierKind::UpOut, up),
        (BarrierKind::UpIn, up),
        (BarrierKind::DownOut, down),
        (BarrierKind::DownIn, down),
    ]
}

#[test]
fn all_types_lie_between_continuous_and_shifted_barrier_prices() {
    // Unequal sizes would expose price and time steps in the wrong order.
    let engines = [grid(250, 250), grid(800, 100), grid(200, 600)];
    let mut misses = Vec::new();
    for engine in &engines {
        for kind in KINDS {
            for strike in [90.0, 100.0, 110.0] {
                for (barrier_kind, barrier) in all_types(125.0, 85.0) {
                    let opt = option(kind, barrier_kind, strike, barrier);
                    misses.extend(check(engine, &opt, 100.0, 0.03));
                }
            }
        }
    }
    assert!(
        misses.is_empty(),
        "{} misses:\n{}",
        misses.len(),
        misses.join("\n")
    );
}

#[test]
fn up_and_out_call_at_130_with_default_grid() {
    let opt = option(OptionKind::Call, BarrierKind::UpOut, 100.0, 130.0);
    let engine = FdBlackScholesBarrierEngine::default();
    assert_eq!(check(&engine, &opt, 100.0, 0.0), None);
}

#[test]
fn refining_the_grid_converges_to_the_continuous_price() {
    let opt = option(OptionKind::Call, BarrierKind::UpOut, 100.0, 130.0);
    let ctx = market(100.0, 0.0);
    let exact = AnalyticBlackScholesEngine.price(&opt, &ctx).unwrap().npv;
    let error = |n: usize| (grid(n, n).price(&opt, &ctx).unwrap().npv - exact).abs();
    let (coarse, fine) = (error(250), error(1000));
    // The slowest term, the monitoring shift, is of order sqrt(dt): four times the steps halve it.
    assert!(
        fine < 0.5 * coarse,
        "error {coarse:.4} at 250, {fine:.4} at 1000"
    );
    assert_eq!(check(&grid(1000, 1000), &opt, 100.0, 0.0), None);
}

#[test]
fn in_plus_out_is_vanilla() {
    let engine = FdBlackScholesBarrierEngine::default();
    let ctx = market(100.0, 0.03);
    for kind in KINDS {
        for (knock_in, knock_out, barrier) in [
            (BarrierKind::UpIn, BarrierKind::UpOut, 125.0),
            (BarrierKind::DownIn, BarrierKind::DownOut, 85.0),
        ] {
            let price = |barrier_kind| {
                let opt = option(kind, barrier_kind, 100.0, barrier);
                engine.price(&opt, &ctx).unwrap().npv
            };
            let opt = option(kind, knock_in, 100.0, barrier);
            let (exact, gamma) = vanilla(&opt, &ctx);
            let sum = price(knock_in) + price(knock_out);
            let slack = grid_error(&engine, &opt, 100.0, gamma);
            assert!(
                (sum - exact).abs() <= slack,
                "{kind:?} H={barrier}: in + out {sum:.4}, vanilla {exact:.4} +- {slack:.4}"
            );
        }
    }
}

#[test]
fn spot_at_or_beyond_the_barrier_is_already_knocked() {
    let engine = FdBlackScholesBarrierEngine::default();
    for kind in KINDS {
        for (knock_in, knock_out, barrier, spots) in [
            (
                BarrierKind::UpIn,
                BarrierKind::UpOut,
                110.0,
                [110.0, 110.5, 125.0],
            ),
            (
                BarrierKind::DownIn,
                BarrierKind::DownOut,
                90.0,
                [90.0, 89.5, 75.0],
            ),
        ] {
            for spot in spots {
                let ctx = market(spot, 0.03);
                let out = option(kind, knock_out, 100.0, barrier);
                let npv = engine.price(&out, &ctx).unwrap().npv;
                assert_eq!(npv, 0.0, "{kind:?} {knock_out:?} spot={spot}");

                let opt = option(kind, knock_in, 100.0, barrier);
                let npv = engine.price(&opt, &ctx).unwrap().npv;
                let (exact, gamma) = vanilla(&opt, &ctx);
                let slack = grid_error(&engine, &opt, spot, gamma);
                assert!(
                    (npv - exact).abs() <= slack,
                    "{kind:?} {knock_in:?} spot={spot}: {npv:.4}, vanilla {exact:.4} +- {slack:.4}"
                );
            }
        }
    }
}

#[test]
fn non_positive_levels_are_errors() {
    let engine = FdBlackScholesBarrierEngine::default();
    let ctx = market(100.0, 0.03);
    for (strike, barrier) in [
        (100.0, -130.0),
        (100.0, 0.0),
        (0.0, 130.0),
        (100.0, f64::NAN),
    ] {
        let opt = option(OptionKind::Call, BarrierKind::UpOut, strike, barrier);
        assert!(engine.price(&opt, &ctx).is_err(), "K={strike} H={barrier}");
    }
}

/// Barrier types with a rebate of 5, at barriers on both sides of a spot of 100.
fn rebate_options(kind: OptionKind, strike: f64) -> Vec<BarrierOption> {
    all_types(125.0, 85.0)
        .into_iter()
        .map(|(barrier_kind, barrier)| BarrierOption {
            rebate: 5.0,
            ..option(kind, barrier_kind, strike, barrier)
        })
        .collect()
}

/// What the rebate adds to the price.
fn rebate_value<E: PricingEngine<BarrierOption>>(
    engine: &E,
    opt: &BarrierOption,
    ctx: &MarketContext,
) -> f64 {
    let without = BarrierOption {
        rebate: 0.0,
        ..opt.clone()
    };
    engine.price(opt, ctx).unwrap().npv - engine.price(&without, ctx).unwrap().npv
}

/// The rebate's value is monotone in the barrier too, but in the opposite direction to the
/// option's, so only the rebate part is bracketed: the total need not lie in the interval.
#[test]
fn rebate_value_lies_between_continuous_and_shifted_barrier_values() {
    let mut misses = Vec::new();
    // The interval narrows as the grid is refined, so the finest one also shows convergence.
    let engines = [
        grid(250, 250),
        grid(800, 100),
        grid(200, 600),
        grid(500, 500),
    ];
    for engine in &engines {
        for opt in rebate_options(OptionKind::Call, 100.0) {
            let exact = |spot: f64, barrier: f64| {
                let moved = BarrierOption {
                    barrier,
                    ..opt.clone()
                };
                rebate_value(&AnalyticBlackScholesEngine, &moved, &market(spot, 0.03))
            };
            let fd = rebate_value(engine, &opt, &market(100.0, 0.03));
            let at_barrier = exact(100.0, opt.barrier);
            let at_shifted = exact(100.0, shifted_barrier(engine, &opt, 100.0));
            let gamma = exact(100.5, opt.barrier) - 2.0 * at_barrier + exact(99.5, opt.barrier);
            let slack = grid_error(engine, &opt, 100.0, (gamma / 0.25).abs());
            let (lo, hi) = (at_barrier.min(at_shifted), at_barrier.max(at_shifted));
            if fd < lo - slack || fd > hi + slack {
                misses.push(format!(
                    "{:?} {}x{}: rebate worth {fd:.4}, outside [{lo:.4}, {hi:.4}] +- {slack:.4}",
                    opt.barrier_kind, engine.n_price, engine.n_time
                ));
            }
        }
    }
    assert!(
        misses.is_empty(),
        "{} misses:\n{}",
        misses.len(),
        misses.join("\n")
    );
}

#[test]
fn rebate_does_not_depend_on_the_option_and_scales() {
    let engine = FdBlackScholesBarrierEngine::default();
    let ctx = market(100.0, 0.03);
    let calls = rebate_options(OptionKind::Call, 100.0);
    let puts = rebate_options(OptionKind::Put, 100.0);
    for (call, put) in calls.iter().zip(&puts) {
        let value = rebate_value(&engine, call, &ctx);
        assert!((value - rebate_value(&engine, put, &ctx)).abs() < 1e-10);
        let double = BarrierOption {
            rebate: 10.0,
            ..call.clone()
        };
        assert!((2.0 * value - rebate_value(&engine, &double, &ctx)).abs() < 1e-10);
        assert!(value > 0.0, "{:?}", call.barrier_kind);
    }
}

#[test]
fn rebate_when_the_spot_is_already_beyond_the_barrier() {
    let engine = FdBlackScholesBarrierEngine::default();
    for (barrier_kind, spot) in [(BarrierKind::UpOut, 125.0), (BarrierKind::DownOut, 80.0)] {
        let mut opts = rebate_options(OptionKind::Call, 100.0);
        opts.retain(|opt| opt.barrier_kind == barrier_kind);
        // Knocked out now, so the rebate is paid now.
        let npv = engine.price(&opts[0], &market(spot, 0.03)).unwrap().npv;
        assert_eq!(npv, 5.0);
    }
    for (barrier_kind, spot) in [(BarrierKind::UpIn, 125.0), (BarrierKind::DownIn, 80.0)] {
        let mut opts = rebate_options(OptionKind::Call, 100.0);
        opts.retain(|opt| opt.barrier_kind == barrier_kind);
        // Knocked in already, so the rebate is never paid.
        assert_eq!(rebate_value(&engine, &opts[0], &market(spot, 0.03)), 0.0);
    }
}

#[test]
fn negative_or_non_finite_rebates_are_errors() {
    let engine = FdBlackScholesBarrierEngine::default();
    for rebate in [-1.0, f64::NAN, f64::INFINITY] {
        let opt = BarrierOption {
            rebate,
            ..option(OptionKind::Call, BarrierKind::UpOut, 100.0, 130.0)
        };
        assert!(engine.price(&opt, &market(100.0, 0.0)).is_err(), "{rebate}");
    }
}
