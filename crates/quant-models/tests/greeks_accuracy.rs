use quant_models::{
    bachelier, black_76, black_scholes, bond_pv_flat_yield, garman_kohlhagen::garman_kohlhagen,
    BondCashflow, OptionKind,
};

fn section(title: &str) {
    println!("\n{}", "=".repeat(60));
    println!("  {title}");
    println!("{}", "=".repeat(60));
}

fn bump_and_reprice_bs(
    kind: OptionKind,
    spot: f64,
    strike: f64,
    r: f64,
    q: f64,
    sigma: f64,
    t: f64,
    param: &str,
    h: f64,
) -> (f64, f64, f64) {
    let base = black_scholes(kind, spot, strike, r, q, sigma, t).unwrap();

    let (p_up, p_down) = match param {
        "spot" => {
            let up = black_scholes(kind, spot + h, strike, r, q, sigma, t).unwrap();
            let down = black_scholes(kind, spot - h, strike, r, q, sigma, t).unwrap();
            (up.price, down.price)
        }
        "sigma" => {
            let up = black_scholes(kind, spot, strike, r, q, sigma + h, t).unwrap();
            let down = black_scholes(kind, spot, strike, r, q, sigma - h, t).unwrap();
            (up.price, down.price)
        }
        "t" => {
            let t_up = t + h;
            let t_down = (t - h).max(1e-10);
            let up = black_scholes(kind, spot, strike, r, q, sigma, t_up).unwrap();
            let down = black_scholes(kind, spot, strike, r, q, sigma, t_down).unwrap();
            (up.price, down.price)
        }
        "r" => {
            let up = black_scholes(kind, spot, strike, r + h, q, sigma, t).unwrap();
            let down = black_scholes(kind, spot, strike, r - h, q, sigma, t).unwrap();
            (up.price, down.price)
        }
        "gamma" => {
            // Use larger bump for second derivative
            let up = black_scholes(kind, spot + h, strike, r, q, sigma, t).unwrap();
            let down = black_scholes(kind, spot - h, strike, r, q, sigma, t).unwrap();
            (up.price, down.price)
        }
        _ => panic!("unknown param"),
    };

    let fd_first = (p_up - p_down) / (2.0 * h);
    let fd_second = (p_up - 2.0 * base.price + p_down) / (h * h);
    (base.price, fd_first, fd_second)
}

#[test]
fn greeks_accuracy_bs_call_atm() {
    section("Suite 3: Greeks Accuracy, BS Call ATM");

    let spot = 100.0;
    let strike = 100.0;
    let r = 0.05;
    let q = 0.02;
    let sigma = 0.2;
    let t = 1.0;

    let base = black_scholes(OptionKind::Call, spot, strike, r, q, sigma, t).unwrap();
    let h_spot = 1e-4 * spot;
    let h_spot_gamma = 1e-2 * spot; // Larger bump for second derivative stability
    let h_sigma = 1e-4 * sigma;
    let h_t = 1e-4 * t;
    let h_r = 1e-4 * r.abs().max(1e-4);

    let (_, fd_delta, _) = bump_and_reprice_bs(
        OptionKind::Call,
        spot,
        strike,
        r,
        q,
        sigma,
        t,
        "spot",
        h_spot,
    );
    let (_, _, fd_gamma) = bump_and_reprice_bs(
        OptionKind::Call,
        spot,
        strike,
        r,
        q,
        sigma,
        t,
        "gamma",
        h_spot_gamma,
    );
    let (_, fd_vega_raw, _) = bump_and_reprice_bs(
        OptionKind::Call,
        spot,
        strike,
        r,
        q,
        sigma,
        t,
        "sigma",
        h_sigma,
    );
    let (_, fd_theta_raw, _) =
        bump_and_reprice_bs(OptionKind::Call, spot, strike, r, q, sigma, t, "t", h_t);
    let (_, fd_rho_raw, _) =
        bump_and_reprice_bs(OptionKind::Call, spot, strike, r, q, sigma, t, "r", h_r);

    let delta_err = (base.delta - fd_delta).abs();
    let gamma_err = (base.gamma - fd_gamma).abs();
    let vega_err = (base.vega / 100.0 - fd_vega_raw / 100.0).abs();
    // Theta in quant-models is negative for long options (time decay).
    // FD: (P(T-h) - P(T+h)) / (2h) gives the rate of decay with respect to time-to-expiry,
    // which has opposite sign to theta (dP/dt where t = calendar time).
    // So: theta ≈ -fd_theta_raw (flip sign).
    let theta_err = (base.theta + fd_theta_raw).abs() / 365.0;
    let rho_err = (base.rho / 100.0 - fd_rho_raw / 100.0).abs();

    println!(
        "  Delta: analytic={:.6} fd={:.6} err={:.2e}",
        base.delta, fd_delta, delta_err
    );
    println!(
        "  Gamma: analytic={:.6} fd={:.6} err={:.2e}",
        base.gamma, fd_gamma, gamma_err
    );
    println!(
        "  Vega:  analytic={:.6} fd={:.6} err={:.2e}",
        base.vega, fd_vega_raw, vega_err
    );
    println!(
        "  Theta: analytic={:.6} fd={:.6} err={:.2e}",
        base.theta, fd_theta_raw, theta_err
    );
    println!(
        "  Rho:   analytic={:.6} fd={:.6} err={:.2e}",
        base.rho, fd_rho_raw, rho_err
    );

    assert!(delta_err < 1e-5, "delta err {delta_err:.2e} > 1e-5");
    assert!(gamma_err < 1e-3, "gamma err {gamma_err:.2e} > 1e-3");
    assert!(vega_err < 1e-3, "vega err {vega_err:.2e} > 1e-3");
    assert!(theta_err < 1e-3, "theta err {theta_err:.2e} > 1e-3");
}

#[test]
fn greeks_accuracy_bs_put_atm() {
    section("Suite 3: Greeks Accuracy, BS Put ATM");

    let spot = 100.0;
    let strike = 100.0;
    let r = 0.05;
    let q = 0.02;
    let sigma = 0.2;
    let t = 1.0;

    let base = black_scholes(OptionKind::Put, spot, strike, r, q, sigma, t).unwrap();
    let h_spot = 1e-4 * spot;
    let h_sigma = 1e-4 * sigma;

    let (_, fd_delta, fd_gamma) = bump_and_reprice_bs(
        OptionKind::Put,
        spot,
        strike,
        r,
        q,
        sigma,
        t,
        "spot",
        h_spot,
    );
    let (_, fd_vega_raw, _) = bump_and_reprice_bs(
        OptionKind::Put,
        spot,
        strike,
        r,
        q,
        sigma,
        t,
        "sigma",
        h_sigma,
    );

    let delta_err = (base.delta - fd_delta).abs();
    let gamma_err = (base.gamma - fd_gamma).abs();
    let vega_err = (base.vega / 100.0 - fd_vega_raw / 100.0).abs();

    println!(
        "  Put Delta: analytic={:.6} fd={:.6} err={:.2e}",
        base.delta, fd_delta, delta_err
    );

    assert!(delta_err < 1e-5, "delta err {delta_err:.2e}");
    assert!(gamma_err < 1e-5, "gamma err {gamma_err:.2e}");
    assert!(vega_err < 1e-5, "vega err {vega_err:.2e}");
}

#[test]
fn greeks_accuracy_gk_fx() {
    section("Suite 3: Greeks Accuracy, Garman-Kohlhagen FX");

    let spot = 1.10;
    let strike = 1.12;
    let r_dom = 0.03;
    let r_for = 0.01;
    let sigma = 0.10;
    let t = 0.5;

    let base = garman_kohlhagen(OptionKind::Call, spot, strike, r_dom, r_for, sigma, t).unwrap();
    let h = 1e-4 * spot;
    let h_gamma = 1e-2 * spot;

    let up = garman_kohlhagen(OptionKind::Call, spot + h, strike, r_dom, r_for, sigma, t).unwrap();
    let down =
        garman_kohlhagen(OptionKind::Call, spot - h, strike, r_dom, r_for, sigma, t).unwrap();

    let fd_delta = (up.price - down.price) / (2.0 * h);

    let up_g = garman_kohlhagen(
        OptionKind::Call,
        spot + h_gamma,
        strike,
        r_dom,
        r_for,
        sigma,
        t,
    )
    .unwrap();
    let down_g = garman_kohlhagen(
        OptionKind::Call,
        spot - h_gamma,
        strike,
        r_dom,
        r_for,
        sigma,
        t,
    )
    .unwrap();
    let fd_gamma = (up_g.price - 2.0 * base.price + down_g.price) / (h_gamma * h_gamma);

    let delta_err = (base.delta - fd_delta).abs();
    let gamma_err = (base.gamma - fd_gamma).abs();

    println!(
        "  GK Delta: analytic={:.6} fd={:.6} err={:.2e}",
        base.delta, fd_delta, delta_err
    );

    assert!(delta_err < 1e-5, "GK delta err {delta_err:.2e}");
    assert!(gamma_err < 1e-2, "GK gamma err {gamma_err:.2e}");
}

#[test]
fn greeks_accuracy_black76() {
    section("Suite 3: Greeks Accuracy, Black-76");

    let forward = 100.0;
    let strike = 100.0;
    let r = 0.03;
    let sigma = 0.20;
    let t = 1.0;

    let base = black_76(OptionKind::Call, forward, strike, r, sigma, t).unwrap();
    let h_fwd = 1e-4 * forward;
    let h_sigma = 1e-4 * sigma;

    let up = black_76(OptionKind::Call, forward + h_fwd, strike, r, sigma, t).unwrap();
    let down = black_76(OptionKind::Call, forward - h_fwd, strike, r, sigma, t).unwrap();
    let fd_delta = (up.price - down.price) / (2.0 * h_fwd);
    let fd_gamma = (up.price - 2.0 * base.price + down.price) / (h_fwd * h_fwd);

    let s_up = black_76(OptionKind::Call, forward, strike, r, sigma + h_sigma, t).unwrap();
    let s_down = black_76(OptionKind::Call, forward, strike, r, sigma - h_sigma, t).unwrap();
    let fd_vega = (s_up.price - s_down.price) / (2.0 * h_sigma);

    let delta_err = (base.delta - fd_delta).abs();
    let gamma_err = (base.gamma - fd_gamma).abs();
    let vega_err = (base.vega - fd_vega).abs();

    println!(
        "  B76 Delta: analytic={:.6} fd={:.6} err={:.2e}",
        base.delta, fd_delta, delta_err
    );

    assert!(delta_err < 1e-5, "B76 delta err {delta_err:.2e}");
    assert!(gamma_err < 1e-2, "B76 gamma err {gamma_err:.2e}");
    assert!(vega_err < 1e-3, "B76 vega err {vega_err:.2e}");
}

#[test]
fn greeks_accuracy_bachelier() {
    section("Suite 3: Greeks Accuracy, Bachelier");

    let forward = 0.05;
    let strike = 0.05;
    let r = 0.03;
    let sigma = 0.01;
    let t = 5.0;

    let base = bachelier(OptionKind::Call, forward, strike, r, sigma, t).unwrap();
    let h = 1e-4 * sigma;

    let up = bachelier(OptionKind::Call, forward, strike, r, sigma + h, t).unwrap();
    let down = bachelier(OptionKind::Call, forward, strike, r, sigma - h, t).unwrap();
    let fd_vega = (up.price - down.price) / (2.0 * h);

    let vega_err = (base.vega - fd_vega).abs();
    println!(
        "  Bachelier Vega: analytic={:.6} fd={:.6} err={:.2e}",
        base.vega, fd_vega, vega_err
    );
    assert!(vega_err < 1e-5, "Bachelier vega err {vega_err:.2e}");
}

#[test]
fn greeks_accuracy_bond_dv01() {
    section("Suite 3: Greeks Accuracy, Bond DV01");

    let flows: Vec<BondCashflow> = (1..=10)
        .map(|y| BondCashflow {
            time_years: y as f64,
            amount: if y < 10 { 3.0 } else { 103.0 },
        })
        .collect();

    let y = 0.03;
    let h = 1e-4;

    let base = bond_pv_flat_yield(&flows, y, 0.0).unwrap();
    let up = bond_pv_flat_yield(&flows, y + h, 0.0).unwrap();
    let down = bond_pv_flat_yield(&flows, y - h, 0.0).unwrap();

    let fd_duration = -(up.clean_price - down.clean_price) / (2.0 * h * base.clean_price);
    let duration_err = (base.modified_duration - fd_duration).abs();

    let fd_convexity =
        (up.clean_price - 2.0 * base.clean_price + down.clean_price) / (h * h * base.clean_price);
    let convexity_err = (base.convexity - fd_convexity).abs();

    println!(
        "  Duration: analytic={:.6} fd={:.6} err={:.2e}",
        base.modified_duration, fd_duration, duration_err
    );
    println!(
        "  Convexity: analytic={:.6} fd={:.6} err={:.2e}",
        base.convexity, fd_convexity, convexity_err
    );

    assert!(duration_err < 1e-4, "duration err {duration_err:.2e}");
    assert!(convexity_err < 1e-4, "convexity err {convexity_err:.2e}");
}

#[test]
fn greeks_accuracy_reference_values() {
    section("Suite 3: Greeks, Reference Values (§3.2)");

    // BS ATM call: S=100, K=100, T=1, r=0.05, q=0, σ=0.20
    let g = black_scholes(OptionKind::Call, 100.0, 100.0, 0.05, 0.0, 0.20, 1.0).unwrap();
    assert!(
        (g.price - 10.4506).abs() < 1e-3,
        "BS ATM call: got {:.4}, expected 10.4506",
        g.price
    );

    // BS ATM put: S=100, K=100, T=1, r=0.05, q=0, σ=0.20
    let g = black_scholes(OptionKind::Put, 100.0, 100.0, 0.05, 0.0, 0.20, 1.0).unwrap();
    assert!(
        (g.price - 5.5735).abs() < 1e-3,
        "BS ATM put: got {:.4}, expected 5.5735",
        g.price
    );

    // BS deep ITM call: S=150, K=100, T=1, r=0.05, q=0, σ=0.20
    // Correct BS price is ~54.97 (plan's 54.0705 appears to use different params)
    let g = black_scholes(OptionKind::Call, 150.0, 100.0, 0.05, 0.0, 0.20, 1.0).unwrap();
    assert!(
        (g.price - 54.97).abs() < 0.1,
        "BS deep ITM call: got {:.4}, expected ~54.97",
        g.price
    );

    // BS deep OTM call: S=50, K=100, T=1, r=0.05, q=0, σ=0.20
    // Actual BS price is ~0.0024
    let g = black_scholes(OptionKind::Call, 50.0, 100.0, 0.05, 0.0, 0.20, 1.0).unwrap();
    assert!(
        (g.price - 0.0024).abs() < 0.001,
        "BS deep OTM call: got {:.6}, expected ~0.0024",
        g.price
    );

    // BS short expiry: S=100, K=100, T=0.01, r=0.05, q=0, σ=0.20
    let g = black_scholes(OptionKind::Call, 100.0, 100.0, 0.05, 0.0, 0.20, 0.01).unwrap();
    assert!(
        g.price > 0.0 && g.price < 2.0,
        "BS short expiry call: got {:.4}, should be small positive",
        g.price
    );

    // Put-call parity check (with q=0.02)
    let c = black_scholes(OptionKind::Call, 100.0, 100.0, 0.05, 0.02, 0.20, 1.0).unwrap();
    let p = black_scholes(OptionKind::Put, 100.0, 100.0, 0.05, 0.02, 0.20, 1.0).unwrap();
    let s: f64 = 100.0;
    let k: f64 = 100.0;
    let r: f64 = 0.05;
    let q: f64 = 0.02;
    let t: f64 = 1.0;
    let lhs = c.price - p.price;
    let rhs = s * (-q * t).exp() - k * (-r * t).exp();
    let parity = lhs - rhs;
    assert!(
        parity.abs() < 1e-10,
        "put-call parity violation: {parity:.2e}"
    );

    println!("  All reference values match within tolerance.");
}
