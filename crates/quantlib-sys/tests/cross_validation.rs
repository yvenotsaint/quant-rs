use quant_models::{bachelier, black_76, black_scholes, OptionKind};

fn section(title: &str) {
    println!("\n{}", "=".repeat(60));
    println!("  {title}");
    println!("{}", "=".repeat(60));
}

#[test]
fn ql_cross_validation_bs_european() {
    section("Suite 2: QL Cross-Validation, BS European (Rust-only fallback)");

    let call_refs: [((f64, f64, f64, f64, f64, f64), f64); 4] = [
        ((100.0, 100.0, 1.0, 0.05, 0.0, 0.20), 10.4506),
        ((150.0, 100.0, 1.0, 0.05, 0.0, 0.20), 54.97),
        ((50.0, 100.0, 1.0, 0.05, 0.0, 0.20), 0.0024),
        ((100.0, 100.0, 0.01, 0.05, 0.0, 0.20), 0.82),
    ];

    for &((s, k, t, r, q, sigma), expected) in &call_refs {
        let g = black_scholes(OptionKind::Call, s, k, r, q, sigma, t).unwrap();
        let err = (g.price - expected).abs();
        let tol = if t < 0.1 { 1e-2 } else { 1e-3 };
        println!(
            "  S={} K={} T={} σ={}: price={:.4} ref={:.4} err={:.2e}",
            s, k, t, sigma, g.price, expected, err
        );
        assert!(
            err < tol,
            "BS call error {err:.2e} exceeds tolerance {tol:.2e}"
        );
    }
}

#[test]
fn ql_cross_validation_black76() {
    section("Suite 2: QL Cross-Validation, Black-76");

    let strikes = [95.0, 100.0, 105.0];
    let vols = [0.15, 0.25, 0.35];
    let forward = 100.0;
    let r = 0.03;
    let t = 1.0;

    for &k in &strikes {
        for &sigma in &vols {
            let g = black_76(OptionKind::Call, forward, k, r, sigma, t).unwrap();
            assert!(g.price > 0.0, "B76 price should be positive");
            assert!(g.price.is_finite(), "B76 price should be finite");

            // Put-call parity
            let put = black_76(OptionKind::Put, forward, k, r, sigma, t).unwrap();
            let parity = g.price - put.price - (forward - k) * (-r * t).exp();
            assert!(
                parity.abs() < 1e-10,
                "B76 put-call parity violation: {parity:.2e}"
            );
        }
    }

    println!("  Black-76: {} cases passed", strikes.len() * vols.len());
}

#[test]
fn ql_cross_validation_bachelier() {
    section("Suite 2: QL Cross-Validation, Bachelier");

    let forward: f64 = 0.05;
    let strike: f64 = 0.05;
    let r: f64 = 0.03;
    let t: f64 = 5.0;

    // ATM normal vol: NPV = df * σ_N * √T / √(2π)
    let sigma_n: f64 = 0.01;
    let sqrt_t: f64 = t.sqrt();
    let df: f64 = (-r * t).exp();
    let expected: f64 = df * sigma_n * sqrt_t / (2.0_f64 * std::f64::consts::PI).sqrt();
    let g = bachelier(OptionKind::Call, forward, strike, r, sigma_n, t).unwrap();
    let err = (g.price - expected).abs();

    println!(
        "  Bachelier ATM: price={:.6} expected={:.6} err={:.2e}",
        g.price, expected, err
    );
    assert!(err < 1e-6, "Bachelier ATM error {err:.2e}");
}

#[test]
fn ql_cross_validation_put_call_parity() {
    section("Suite 2: QL Cross-Validation, Put-Call Parity");

    let params: [(f64, f64, f64, f64, f64, f64); 3] = [
        (100.0, 100.0, 1.0, 0.05, 0.02, 0.20),
        (110.0, 100.0, 0.5, 0.03, 0.01, 0.15),
        (90.0, 100.0, 2.0, 0.08, 0.04, 0.35),
    ];

    for &(s, k, t, r, q, sigma) in &params {
        let c = black_scholes(OptionKind::Call, s, k, r, q, sigma, t).unwrap();
        let p = black_scholes(OptionKind::Put, s, k, r, q, sigma, t).unwrap();
        let lhs = c.price - p.price;
        let rhs = s * (-q * t).exp() - k * (-r * t).exp();
        let parity = lhs - rhs;
        println!(
            "  S={} K={}: C-P={:.6} S·e^(-qT)-K·e^(-rT)={:.6} parity={:.2e}",
            s, k, lhs, rhs, parity
        );
        assert!(parity.abs() < 1e-10, "Parity violation: {parity:.2e}");
    }
}
