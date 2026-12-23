//! quant-market: immutable `MarketContext`, explicit `BumpSpec` decorators,
//! acyclic `MarketGraph` DAG, and deterministic numerical Greeks / scenario evaluation.
//!
//! Designed as an idiomatic, lock-free Rust replacement for QuantLib's global
//! `Settings::instance().evaluationDate` and mutable `Observer`/`Observable` graph.

#![forbid(unsafe_code)]
// CR-RUST-STD lock: these lints have zero findings, so production code may never regress.
// Kept here because the Cargo.toml table would bind the test targets too.
#![deny(static_mut_refs, unreachable_pub)]
#![cfg_attr(
    not(test),
    deny(
        clippy::arithmetic_side_effects,
        clippy::as_conversions,
        clippy::await_holding_lock,
        clippy::cognitive_complexity,
        clippy::else_if_without_else,
        clippy::expect_used,
        clippy::float_cmp,
        clippy::host_endian_bytes,
        clippy::indexing_slicing,
        clippy::iter_over_hash_type,
        clippy::large_futures,
        clippy::large_stack_arrays,
        clippy::let_underscore_future,
        clippy::let_underscore_must_use,
        clippy::mem_forget,
        clippy::panic,
        clippy::shadow_unrelated,
        clippy::todo,
        clippy::too_many_arguments,
        clippy::too_many_lines,
        clippy::unimplemented,
        clippy::unreachable,
        clippy::unwrap_used,
        clippy::wildcard_enum_match_arm,
        clippy::wildcard_imports,
    )
)]

pub mod bump;
pub mod context;
pub mod error;
pub mod graph;
pub mod keys;
pub mod risk;

pub use bump::{
    BucketKernel, BucketShiftedVolSurface, BumpSpec, KeyRateShiftedCurve, ParallelShiftedCurve,
    ParallelShiftedVolSurface, RollMode, RolledCurve, Shift,
};
pub use context::{CorrelationMatrix, FixingStore, MarketContext};
pub use error::MarketError;
pub use graph::{CurveBuilderFn, MarketGraph, QuoteMap, SurfaceBuilderFn};
pub use keys::{
    CorrelationId, CurveId, FxPair, HazardCurveId, IndexId, InflationCurveId, QuoteKey, SpotId,
    VolSurfaceId,
};
pub use risk::{
    compute_numerical_greeks, evaluate_scenarios_seq, NumericalGreeks, NumericalGreeksConfig,
    RiskTargets,
};

#[cfg(feature = "parallel")]
pub use risk::evaluate_scenarios_par;

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;
    use quant_curves::{Curve, FlatCurve, ZeroCurve};
    use quant_surfaces::{FlatVol, VolSurface};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    fn assert_send_sync_clone<T: Send + Sync + Clone>() {}

    #[test]
    fn roll_past_the_supported_dates_is_an_error() {
        let base = MarketContext::new(NaiveDate::from_ymd_opt(2026, 6, 1).unwrap());
        for days in [i64::MAX, i64::MIN, 200_000_000, -200_000_000, 1 << 40] {
            let spec = BumpSpec::TimeRoll {
                days,
                roll_mode: RollMode::RollDownForward,
            };
            let rolled = base.apply_bump(&spec);
            assert!(matches!(rolled, Err(MarketError::InvalidBump(_))), "{days}");
        }
    }

    #[test]
    fn correlation_without_its_entry_is_none() {
        let mut matrix =
            CorrelationMatrix::new(vec!["A".into(), "B".into()], vec![1.0, 0.5, 0.5, 1.0]).unwrap();
        assert_eq!(matrix.get(0, 1), Some(0.5));
        assert_eq!(matrix.get(0, 2), None);
        matrix.values.truncate(3);
        assert_eq!(matrix.get(1, 1), None);
    }

    #[test]
    fn market_context_is_send_sync_clone() {
        assert_send_sync_clone::<MarketContext>();
    }

    #[test]
    fn bump_preserves_arc_ptr_eq_for_unaffected_entries() {
        let d0 = NaiveDate::from_ymd_opt(2026, 6, 1).unwrap();
        let usd: Arc<dyn Curve> = Arc::new(FlatCurve::new(0.05));
        let eur: Arc<dyn Curve> = Arc::new(FlatCurve::new(0.03));
        let vol: Arc<dyn VolSurface> = Arc::new(FlatVol { sigma: 0.20 });

        let base = MarketContext::new(d0)
            .with_spot("SPX", 5000.0)
            .with_curve("USD", Arc::clone(&usd))
            .with_curve("EUR", Arc::clone(&eur))
            .with_vol_surface("SPX_VOL", Arc::clone(&vol));

        // Bumping spot leaves every curve and vol surface pointer-equal.
        let spot_bumped = base
            .apply_bump(&BumpSpec::SpotBump {
                id: SpotId::from("SPX"),
                shift: Shift::Relative(0.01),
            })
            .unwrap();
        assert!((spot_bumped.spot(&SpotId::from("SPX")).unwrap() - 5050.0).abs() < 1e-12);
        assert!(Arc::ptr_eq(
            &base.curve_arc(&CurveId::from("USD")).unwrap(),
            &spot_bumped.curve_arc(&CurveId::from("USD")).unwrap()
        ));
        assert!(Arc::ptr_eq(
            &base
                .vol_surface_arc(&VolSurfaceId::from("SPX_VOL"))
                .unwrap(),
            &spot_bumped
                .vol_surface_arc(&VolSurfaceId::from("SPX_VOL"))
                .unwrap()
        ));

        // Bumping USD curve replaces USD but keeps EUR and vol surface pointer-equal.
        let usd_bumped = base
            .apply_bump(&BumpSpec::CurveParallelBump {
                id: CurveId::from("USD"),
                bp: 10.0,
            })
            .unwrap();
        assert!(!Arc::ptr_eq(
            &base.curve_arc(&CurveId::from("USD")).unwrap(),
            &usd_bumped.curve_arc(&CurveId::from("USD")).unwrap()
        ));
        assert!(Arc::ptr_eq(
            &base.curve_arc(&CurveId::from("EUR")).unwrap(),
            &usd_bumped.curve_arc(&CurveId::from("EUR")).unwrap()
        ));
        assert!(
            (usd_bumped
                .curve(&CurveId::from("USD"))
                .unwrap()
                .zero_rate(1.0)
                - 0.051)
                .abs()
                < 1e-12
        );
    }

    #[test]
    fn market_graph_rebuilds_only_affected_nodes_and_matches_cold_bootstrap() {
        let d0 = NaiveDate::from_ymd_opt(2026, 6, 1).unwrap();
        let usd_builds = Arc::new(AtomicUsize::new(0));
        let eur_builds = Arc::new(AtomicUsize::new(0));
        let spread_builds = Arc::new(AtomicUsize::new(0));

        let usd_c = Arc::clone(&usd_builds);
        let eur_c = Arc::clone(&eur_builds);
        let spread_c = Arc::clone(&spread_builds);

        let graph = MarketGraph::new()
            .with_quote("usd:1y", 0.04)
            .with_quote("usd:5y", 0.05)
            .with_quote("eur:1y", 0.02)
            .with_quote("eur:5y", 0.025)
            .with_quote("basis:spread", 0.005)
            .add_curve_node(
                "USD",
                vec![QuoteKey::from("usd:1y"), QuoteKey::from("usd:5y")],
                vec![],
                move |q, _| {
                    usd_c.fetch_add(1, Ordering::SeqCst);
                    let r1 = q[&QuoteKey::from("usd:1y")];
                    let r5 = q[&QuoteKey::from("usd:5y")];
                    Ok(Arc::new(
                        ZeroCurve::new(vec![1.0, 5.0], vec![r1, r5]).unwrap(),
                    ))
                },
            )
            .add_curve_node(
                "EUR",
                vec![QuoteKey::from("eur:1y"), QuoteKey::from("eur:5y")],
                vec![],
                move |q, _| {
                    eur_c.fetch_add(1, Ordering::SeqCst);
                    let r1 = q[&QuoteKey::from("eur:1y")];
                    let r5 = q[&QuoteKey::from("eur:5y")];
                    Ok(Arc::new(
                        ZeroCurve::new(vec![1.0, 5.0], vec![r1, r5]).unwrap(),
                    ))
                },
            )
            .add_curve_node(
                "USD_FUNDING",
                vec![QuoteKey::from("basis:spread")],
                vec![CurveId::from("USD")],
                move |q, ctx| {
                    spread_c.fetch_add(1, Ordering::SeqCst);
                    let base = ctx.curve(&CurveId::from("USD"))?;
                    let sp = q[&QuoteKey::from("basis:spread")];
                    Ok(Arc::new(
                        ZeroCurve::new(
                            vec![1.0, 5.0],
                            vec![base.zero_rate(1.0) + sp, base.zero_rate(5.0) + sp],
                        )
                        .unwrap(),
                    ))
                },
            );

        let base = graph.build_base(d0).unwrap();
        assert_eq!(usd_builds.load(Ordering::SeqCst), 1);
        assert_eq!(eur_builds.load(Ordering::SeqCst), 1);
        assert_eq!(spread_builds.load(Ordering::SeqCst), 1);

        // Bump only usd:5y by +10bp (0.001)
        let bumped = graph
            .build_bumped(&base, &[(QuoteKey::from("usd:5y"), Shift::Absolute(0.001))])
            .unwrap();

        // USD and downstream USD_FUNDING rebuilt once; EUR untouched!
        assert_eq!(usd_builds.load(Ordering::SeqCst), 2);
        assert_eq!(spread_builds.load(Ordering::SeqCst), 2);
        assert_eq!(eur_builds.load(Ordering::SeqCst), 1);
        assert!(Arc::ptr_eq(
            &base.curve_arc(&CurveId::from("EUR")).unwrap(),
            &bumped.curve_arc(&CurveId::from("EUR")).unwrap()
        ));

        // Compare against cold bootstrap from bumped quotes
        let cold = MarketGraph::new()
            .with_quote("usd:1y", 0.04)
            .with_quote("usd:5y", 0.051)
            .with_quote("basis:spread", 0.005)
            .add_curve_node(
                "USD",
                vec![QuoteKey::from("usd:1y"), QuoteKey::from("usd:5y")],
                vec![],
                |q, _| {
                    Ok(Arc::new(
                        ZeroCurve::new(
                            vec![1.0, 5.0],
                            vec![q[&QuoteKey::from("usd:1y")], q[&QuoteKey::from("usd:5y")]],
                        )
                        .unwrap(),
                    ))
                },
            )
            .add_curve_node(
                "USD_FUNDING",
                vec![QuoteKey::from("basis:spread")],
                vec![CurveId::from("USD")],
                |q, ctx| {
                    let b = ctx.curve(&CurveId::from("USD"))?;
                    let sp = q[&QuoteKey::from("basis:spread")];
                    Ok(Arc::new(
                        ZeroCurve::new(
                            vec![1.0, 5.0],
                            vec![b.zero_rate(1.0) + sp, b.zero_rate(5.0) + sp],
                        )
                        .unwrap(),
                    ))
                },
            )
            .build_base(d0)
            .unwrap();

        for t in [0.5, 1.0, 3.0, 5.0] {
            let df_inc = bumped
                .curve(&CurveId::from("USD_FUNDING"))
                .unwrap()
                .discount_factor(t);
            let df_cold = cold
                .curve(&CurveId::from("USD_FUNDING"))
                .unwrap()
                .discount_factor(t);
            assert!((df_inc - df_cold).abs() < 1e-13);
        }
    }

    #[test]
    fn market_graph_rejects_cycles() {
        let d0 = NaiveDate::from_ymd_opt(2026, 6, 1).unwrap();
        let graph = MarketGraph::new()
            .add_curve_node("A", vec![], vec![CurveId::from("B")], |_, _| {
                Ok(Arc::new(FlatCurve::new(0.05)))
            })
            .add_curve_node("B", vec![], vec![CurveId::from("A")], |_, _| {
                Ok(Arc::new(FlatCurve::new(0.05)))
            });

        assert!(matches!(
            graph.build_base(d0),
            Err(MarketError::CyclicDependency(_))
        ));
    }

    #[test]
    fn key_rate_bumps_sum_to_parallel_bump_for_linear_cashflow() {
        let d0 = NaiveDate::from_ymd_opt(2026, 6, 1).unwrap();
        let base = MarketContext::new(d0).with_curve("USD", Arc::new(FlatCurve::new(0.05)));

        let cfg = NumericalGreeksConfig {
            rate_bp: 1.0,
            key_rate_tenors: vec![1.0, 2.0, 5.0],
            key_rate_kernel: BucketKernel::Triangular,
            ..Default::default()
        };
        let targets = RiskTargets {
            discount_curve: Some(CurveId::from("USD")),
            ..Default::default()
        };

        // Portfolio of zero-coupon cashflows at 1y, 2y, 3.5y, 5y
        let res =
            compute_numerical_greeks(&base, &targets, &cfg, |ctx| -> Result<f64, MarketError> {
                let c = ctx.curve(&CurveId::from("USD"))?;
                Ok(100.0 * c.discount_factor(1.0)
                    + 100.0 * c.discount_factor(2.0)
                    + 100.0 * c.discount_factor(3.5)
                    + 100.0 * c.discount_factor(5.0))
            })
            .unwrap();

        let parallel = res.dv01.unwrap();
        let sum_krd: f64 = res.key_rate_dv01.iter().map(|(_, v)| *v).sum();
        assert!(
            (parallel - sum_krd).abs() < 1e-6,
            "parallel DV01 {parallel} != sum KRD {sum_krd}"
        );
    }

    #[test]
    fn time_roll_down_forward_matches_forward_df() {
        let d0 = NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();
        let curve = ZeroCurve::new(vec![1.0, 5.0], vec![0.03, 0.06]).unwrap();
        let base = MarketContext::new(d0).with_curve("USD", Arc::new(curve.clone()));

        let rolled = base
            .apply_bump(&BumpSpec::TimeRoll {
                days: 365,
                roll_mode: RollMode::RollDownForward,
            })
            .unwrap();
        assert_eq!(
            rolled.valuation_date(),
            NaiveDate::from_ymd_opt(2027, 1, 1).unwrap()
        );
        let expected_df_1y = curve.discount_factor(2.0) / curve.discount_factor(1.0);
        let actual_df_1y = rolled
            .curve(&CurveId::from("USD"))
            .unwrap()
            .discount_factor(1.0);
        assert!((actual_df_1y - expected_df_1y).abs() < 1e-12);
    }

    #[cfg(feature = "parallel")]
    #[test]
    fn parallel_scenario_evaluation_is_bit_identical_to_sequential() {
        let d0 = NaiveDate::from_ymd_opt(2026, 6, 1).unwrap();
        let base = MarketContext::new(d0)
            .with_spot("SPX", 5000.0)
            .with_curve("USD", Arc::new(FlatCurve::new(0.05)));

        let scenarios: Vec<BumpSpec> = (0..1000)
            .map(|i| {
                let shift = -0.10 + (i as f64) * 0.0002;
                BumpSpec::SpotBump {
                    id: SpotId::from("SPX"),
                    shift: Shift::Relative(shift),
                }
            })
            .collect();

        let eval = |ctx: &MarketContext| -> Result<f64, MarketError> {
            let s = ctx.spot(&SpotId::from("SPX"))?;
            let df = ctx.curve(&CurveId::from("USD"))?.discount_factor(1.0);
            Ok((s - 5000.0).max(0.0) * df)
        };

        let seq = evaluate_scenarios_seq(&base, &scenarios, eval).unwrap();
        let par = evaluate_scenarios_par(&base, &scenarios, eval).unwrap();
        assert_eq!(seq.len(), par.len());
        for (a, b) in seq.iter().zip(par.iter()) {
            assert_eq!(a.to_bits(), b.to_bits());
        }
    }
}
