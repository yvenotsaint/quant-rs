use criterion::{black_box, criterion_group, criterion_main, BenchmarkId, Criterion};
use quant_mc::brownian_bridge::brownian_bridge_increments;
use quant_mc::euler_maruyama::{gbm_paths, GbmPathParams};
use quant_mc::heston::{heston_paths, HestonParams};
use quant_mc::multi_asset::correlated_gbm_paths;
use quant_mc::sobol::{owen_scramble, SobolGenerator};
use quant_mc::GbmParams;

fn bench_gbm_terminal(c: &mut Criterion) {
    let mut group = c.benchmark_group("gbm_terminal");
    group.sample_size(100);

    for &n in &[10_000, 100_000] {
        let p = GbmParams {
            s0: 100.0,
            drift: 0.05,
            vol: 0.2,
            maturity: 1.0,
        };
        group.bench_with_input(BenchmarkId::new("antithetic", n), &n, |b, &n| {
            b.iter(|| {
                let paths =
                    quant_mc::gbm_terminal_antithetic(black_box(p), black_box(n), 42).unwrap();
                black_box(paths);
            })
        });
    }
    group.finish();
}

fn bench_gbm_multistep(c: &mut Criterion) {
    let mut group = c.benchmark_group("gbm_multistep");
    group.sample_size(50);

    for &steps in &[52, 252] {
        let p = GbmPathParams {
            s0: 100.0,
            drift: 0.05,
            vol: 0.2,
            steps,
            maturity: 1.0,
        };
        group.bench_with_input(BenchmarkId::new("100k_paths", steps), &steps, |b, _| {
            b.iter(|| {
                let paths = gbm_paths(black_box(p), 100_000, 42).unwrap();
                black_box(paths);
            })
        });
    }
    group.finish();
}

fn bench_heston(c: &mut Criterion) {
    let mut group = c.benchmark_group("heston");
    group.sample_size(50);

    let p = HestonParams {
        s0: 100.0,
        v0: 0.04,
        kappa: 2.0,
        theta: 0.04,
        sigma_v: 0.3,
        rho: -0.7,
        mu: 0.05,
    };

    for &steps in &[52, 252] {
        group.bench_with_input(
            BenchmarkId::new("100k_paths", steps),
            &steps,
            |b, &steps| {
                b.iter(|| {
                    let paths = heston_paths(black_box(p), black_box(steps), 100_000, 42).unwrap();
                    black_box(paths);
                })
            },
        );
    }
    group.finish();
}

fn bench_sobol_qmc(c: &mut Criterion) {
    let mut group = c.benchmark_group("sobol_qmc");
    group.sample_size(50);

    let s0 = 100.0_f64;
    let rate = 0.05_f64;
    let vol = 0.2_f64;
    let maturity = 1.0_f64;
    let n_paths = 100_000_usize;

    for &steps in &[52, 252] {
        group.bench_with_input(
            BenchmarkId::new("100k_paths", steps),
            &steps,
            |b, &steps| {
                b.iter(|| {
                    let dt = maturity / steps as f64;
                    let sqrt_dt = dt.sqrt();
                    let sobol_dim = steps.min(32);
                    let drift_coeff = (rate - 0.5 * vol * vol) * dt;
                    let diff_coeff = vol * sqrt_dt;

                    let mut gen = SobolGenerator::new(sobol_dim);
                    gen.skip(43);

                    let mut paths = Vec::with_capacity(n_paths);
                    for _ in 0..n_paths {
                        let mut sobol_point = gen.next_point();
                        owen_scramble(&mut sobol_point, 42);
                        let uniforms: Vec<f64> = sobol_point;
                        let dw = brownian_bridge_increments(&uniforms, steps, dt);
                        let mut path = vec![0.0; steps + 1];
                        path[0] = s0;
                        for i in 0..steps {
                            path[i + 1] = path[i] * (drift_coeff + diff_coeff * dw[i]).exp();
                        }
                        paths.push(path);
                    }
                    black_box(paths);
                })
            },
        );
    }
    group.finish();
}

fn bench_multi_asset(c: &mut Criterion) {
    let mut group = c.benchmark_group("multi_asset");
    group.sample_size(20);

    for &n_assets in &[2, 5] {
        let mut assets = Vec::new();
        let mut corr = vec![vec![0.0; n_assets]; n_assets];
        for i in 0..n_assets {
            assets.push(GbmPathParams {
                s0: 100.0,
                drift: 0.03 + 0.01 * i as f64,
                vol: 0.2 + 0.02 * i as f64,
                steps: 252,
                maturity: 1.0,
            });
            for j in 0..n_assets {
                corr[i][j] = if i == j { 1.0 } else { 0.5 };
            }
        }

        group.bench_with_input(
            BenchmarkId::new("20k_paths_252_steps", n_assets),
            &n_assets,
            |b, _| {
                b.iter(|| {
                    let paths =
                        correlated_gbm_paths(black_box(&assets), black_box(&corr), 252, 20_000, 42)
                            .unwrap();
                    black_box(paths);
                })
            },
        );
    }
    group.finish();
}

fn bench_phoenix_autocall_payoff(c: &mut Criterion) {
    let mut group = c.benchmark_group("phoenix_autocall");
    group.sample_size(50);

    let p = GbmPathParams {
        s0: 100.0,
        drift: 0.05,
        vol: 0.25,
        steps: 12,
        maturity: 1.0,
    };
    let paths = gbm_paths(p, 100_000, 42).unwrap();

    let coupon_barrier = 0.80;
    let autocall_barrier = 1.00;
    let protection_barrier = 0.60;
    let coupon_rate = 0.05;

    group.bench_function("100k_paths_12_steps", |b| {
        b.iter(|| {
            let mut total = 0.0_f64;
            for path in black_box(&paths) {
                let mut cumulative_unpaid = 0.0_f64;
                let mut autocall_step = None;
                for (step, &s) in path.iter().enumerate().skip(1) {
                    let s_ratio = s / path[0];
                    if s_ratio >= autocall_barrier {
                        autocall_step = Some(step);
                        break;
                    }
                    if s_ratio >= coupon_barrier {
                        cumulative_unpaid += coupon_rate;
                    }
                }
                let payoff = if let Some(step) = autocall_step {
                    let t_frac = step as f64 / path.len() as f64;
                    (cumulative_unpaid + coupon_rate) * (-0.05 * t_frac).exp()
                } else {
                    let terminal = *path.last().unwrap();
                    let s_ratio = terminal / path[0];
                    if s_ratio < protection_barrier {
                        s_ratio
                    } else {
                        1.0 + cumulative_unpaid
                    }
                };
                total += payoff;
            }
            black_box(total);
        })
    });

    group.finish();
}

criterion_group!(
    benches,
    bench_gbm_terminal,
    bench_gbm_multistep,
    bench_heston,
    bench_sobol_qmc,
    bench_multi_asset,
    bench_phoenix_autocall_payoff,
);
criterion_main!(benches);
