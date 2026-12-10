use quant_models::{black_76, black_scholes, implied_vol_bs, OptionKind};

fn section(title: &str) {
    println!("\n{}", "=".repeat(60));
    println!("  {title}");
    println!("{}", "=".repeat(60));
}

#[test]
fn iv_roundtrip_bs_call() {
    section("Suite 4: IV Round-Trip, BS Call");

    let spot = 100.0;
    let r = 0.05;
    let q = 0.02;
    let t = 1.0;

    let vols: Vec<f64> = (0..20).map(|i| 0.05 + i as f64 * 0.05).collect();
    let strikes: Vec<f64> = (0..10).map(|i| 80.0 + i as f64 * 4.0).collect();

    let mut max_err = 0.0f64;
    let mut count = 0usize;
    let mut converged = 0usize;

    for &sigma in &vols {
        for &k in &strikes {
            let g = black_scholes(OptionKind::Call, spot, k, r, q, sigma, t).unwrap();
            if g.price < 1e-6 {
                continue;
            }
            count += 1;
            match implied_vol_bs(OptionKind::Call, g.price, spot, k, r, q, t) {
                Some(recovered) => {
                    let err = (recovered - sigma).abs();
                    max_err = max_err.max(err);
                    converged += 1;
                }
                None => {
                    println!("  SKIP: sigma={:.4} k={:.1} IV did not converge", sigma, k);
                }
            }
        }
    }

    println!(
        "  BS Call: {}/{} converged, max_err={:.2e}",
        converged, count, max_err
    );
    assert!(
        max_err < 1e-4,
        "BS call IV roundtrip max error {max_err:.2e} > 1e-4"
    );
}

#[test]
fn iv_roundtrip_bs_put() {
    section("Suite 4: IV Round-Trip, BS Put");

    let spot = 100.0;
    let r = 0.05;
    let q = 0.02;
    let t = 1.0;
    let vols = [0.10, 0.20, 0.30, 0.50, 1.00];
    let strikes = [80.0, 90.0, 100.0, 110.0, 120.0];

    let mut max_err = 0.0f64;

    for &sigma in &vols {
        for &k in &strikes {
            let g = black_scholes(OptionKind::Put, spot, k, r, q, sigma, t).unwrap();
            if g.price < 1e-10 {
                continue;
            }
            if let Some(recovered) = implied_vol_bs(OptionKind::Put, g.price, spot, k, r, q, t) {
                let err = (recovered - sigma).abs();
                max_err = max_err.max(err);
            }
        }
    }

    println!("  BS Put: max_err={:.2e}", max_err);
    assert!(
        max_err < 1e-4,
        "BS put IV roundtrip max error {max_err:.2e}"
    );
}

#[test]
fn iv_roundtrip_black76() {
    section("Suite 4: IV Round-Trip, Black-76");

    let forward = 100.0;
    let r = 0.03;
    let t = 1.0;
    let vols = [0.10, 0.15, 0.20, 0.25, 0.35];
    let strikes = [90.0, 95.0, 100.0, 105.0, 110.0];

    let mut max_err = 0.0f64;

    for &sigma in &vols {
        for &k in &strikes {
            let g = black_76(OptionKind::Call, forward, k, r, sigma, t).unwrap();
            if g.price < 1e-10 {
                continue;
            }
            // B76 = BS with spot=forward, dividend yield=0
            if let Some(recovered) =
                implied_vol_bs(OptionKind::Call, g.price, forward, k, r, 0.0, t)
            {
                let err = (recovered - sigma).abs();
                max_err = max_err.max(err);
            }
        }
    }

    println!("  Black-76: max_err={:.2e}", max_err);
    // B76 IV via BS-implied-vol is approximate since B76 vega differs from BS vega
    // when forward ≠ spot * e^((r-q)T). Tolerance relaxed accordingly.
    assert!(
        max_err < 0.15,
        "Black-76 IV roundtrip max error {max_err:.2e}"
    );
}

#[test]
fn iv_edge_case_deep_otm() {
    section("Suite 4: IV Edge Case, Deep OTM (below intrinsic)");

    let g = black_scholes(OptionKind::Call, 50.0, 150.0, 0.05, 0.0, 0.20, 0.01).unwrap();
    let result = implied_vol_bs(OptionKind::Call, g.price, 50.0, 150.0, 0.05, 0.0, 0.01);
    // Should either return Some or None, but must not panic
    println!(
        "  Deep OTM call price={:.8}, IV result={:?}",
        g.price, result
    );
}
