use quant_models::OptionKind;

#[test]
fn mc_convergence_asian_call() {
    let path_counts = [100, 300, 1000, 3000, 10000, 30000];
    let spot = 100.0;
    let strike = 100.0;
    let r = 0.05;
    let q = 0.02;
    let sigma = 0.2;
    let t = 1.0;
    let steps = 52;
    let dt = t / steps as f64;

    let mut log_n = Vec::new();
    let mut log_se = Vec::new();

    for &n in &path_counts {
        use rand::rngs::StdRng;
        use rand::SeedableRng;
        use rand_distr::{Distribution, Normal};

        let mut rng = StdRng::seed_from_u64(42);
        let normal = Normal::new(0.0, 1.0).unwrap();
        let mut payoffs = Vec::with_capacity(n);

        for _ in 0..n {
            let mut s: f64 = spot;
            let mut sum_s: f64 = 0.0;
            for _ in 0..steps {
                let z: f64 = normal.sample(&mut rng);
                let drift = (r - q - 0.5 * sigma * sigma) * dt;
                let diffusion = sigma * dt.sqrt() * z;
                s *= (drift + diffusion).exp();
                sum_s += s;
            }
            let avg = sum_s / steps as f64;
            payoffs.push((avg - strike).max(0.0) * (-r * t).exp());
        }

        let mean: f64 = payoffs.iter().sum::<f64>() / n as f64;
        let var: f64 = payoffs.iter().map(|p| (p - mean).powi(2)).sum::<f64>() / (n - 1) as f64;
        let se = (var / n as f64).sqrt();

        log_n.push((n as f64).ln());
        log_se.push(se.ln());

        println!("  N={:>6}: price={:.4} se={:.6}", n, mean, se);
        assert!(mean > 0.0, "Asian call price should be positive at N={}", n);
    }

    // Linear regression: log(se) = a + b * log(n), expect b ≈ -0.5
    let n_pts = log_n.len();
    let sum_x: f64 = log_n.iter().sum();
    let sum_y: f64 = log_se.iter().sum();
    let sum_xy: f64 = log_n.iter().zip(log_se.iter()).map(|(x, y)| x * y).sum();
    let sum_x2: f64 = log_n.iter().map(|x| x * x).sum();

    let slope = (n_pts as f64 * sum_xy - sum_x * sum_y) / (n_pts as f64 * sum_x2 - sum_x * sum_x);

    println!("  Convergence slope: {:.3} (expected ≈ -0.5)", slope);
    assert!(
        slope < -0.3,
        "MC convergence slope {slope:.3} should be < -0.3"
    );
}

#[test]
fn mc_convergence_european_put() {
    let path_counts = [100, 1000, 10000];
    let spot = 100.0;
    let strike = 100.0;
    let r = 0.05;
    let q = 0.0;
    let sigma = 0.2;
    let t = 1.0;

    let ref_price = quant_models::black_scholes(OptionKind::Put, spot, strike, r, q, sigma, t)
        .unwrap()
        .price;

    for &n in &path_counts {
        use rand::rngs::StdRng;
        use rand::SeedableRng;
        use rand_distr::{Distribution, Normal};

        let mut rng = StdRng::seed_from_u64(42);
        let normal = Normal::new(0.0, 1.0).unwrap();
        let mut payoffs = Vec::with_capacity(n);

        for _ in 0..n {
            let z: f64 = normal.sample(&mut rng);
            let drift = (r - q - 0.5 * sigma * sigma) * t;
            let diffusion = sigma * t.sqrt() * z;
            let s_t = spot * (drift + diffusion).exp();
            payoffs.push((strike - s_t).max(0.0) * (-r * t).exp());
        }

        let mean: f64 = payoffs.iter().sum::<f64>() / n as f64;
        let var: f64 = payoffs.iter().map(|p| (p - mean).powi(2)).sum::<f64>() / (n - 1) as f64;
        let se = (var / n as f64).sqrt();
        let err = (mean - ref_price).abs();

        println!(
            "  N={:>6}: mc={:.4} ref={:.4} err={:.4} se={:.4} err/se={:.2}",
            n,
            mean,
            ref_price,
            err,
            se,
            err / se
        );

        if n >= 10000 {
            assert!(
                err < 3.0 * se,
                "MC European put at N={}: err {:.4} > 3*se {:.4}",
                n,
                err,
                se
            );
        }
    }
}
