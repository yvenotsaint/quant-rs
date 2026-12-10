use criterion::{black_box, criterion_group, criterion_main, BenchmarkId, Criterion};
use quant_pde::american::price_american;
use quant_pde::crank_nicolson::CnScheme;
use quant_pde::heston_2d::{heston_call_pde, HestonGrid, HestonPdeParams};

fn bench_european_call_cn(c: &mut Criterion) {
    let mut group = c.benchmark_group("european_call_cn");

    for &(n_price, n_time) in &[(100, 100), (200, 200), (400, 400)] {
        let label = format!("{}x{}", n_price, n_time);
        group.bench_with_input(
            BenchmarkId::new("grid", &label),
            &(n_price, n_time),
            |b, &(n_price, n_time)| {
                b.iter(|| {
                    let mut cn = CnScheme::new(
                        black_box(100.0),
                        black_box(0.05),
                        black_box(0.2),
                        black_box(1.0),
                        n_price,
                        n_time,
                        4.0,
                        |s| (s - 100.0).max(0.0),
                    );
                    cn.solve(0.0, cn.s_max - 100.0).unwrap();
                    let price = cn.interpolate(100.0);
                    black_box(price);
                })
            },
        );
    }
    group.finish();
}

fn bench_barrier_call_cn(c: &mut Criterion) {
    let mut group = c.benchmark_group("barrier_call_cn");

    let strike = 100.0;
    let barrier = 120.0;
    let obs_dates = vec![0.25, 0.5, 0.75, 1.0];

    for &(n_price, n_time) in &[(100, 100), (200, 200), (400, 400)] {
        let label = format!("{}x{}", n_price, n_time);
        group.bench_with_input(
            BenchmarkId::new("grid", &label),
            &(n_price, n_time),
            |b, &(n_price, n_time)| {
                b.iter(|| {
                    let mut cn = CnScheme::new(
                        black_box(strike),
                        black_box(0.05),
                        black_box(0.2),
                        black_box(1.0),
                        n_price,
                        n_time,
                        4.0,
                        |s| (s - strike).max(0.0),
                    );
                    cn.solve_with_barrier(0.0, cn.s_max - strike, barrier, &obs_dates, true)
                        .unwrap();
                    let price = cn.interpolate(100.0);
                    black_box(price);
                })
            },
        );
    }
    group.finish();
}

fn bench_american_put_psor(c: &mut Criterion) {
    let mut group = c.benchmark_group("american_put_psor");

    for &(n_price, n_time) in &[(100, 100), (200, 200)] {
        let label = format!("{}x{}", n_price, n_time);
        group.bench_with_input(
            BenchmarkId::new("grid", &label),
            &(n_price, n_time),
            |b, &(n_price, n_time)| {
                b.iter(|| {
                    let price = price_american(
                        black_box("put"),
                        black_box(100.0),
                        black_box(100.0),
                        black_box(0.05),
                        black_box(0.2),
                        black_box(1.0),
                        n_price,
                        n_time,
                        4.0,
                    )
                    .unwrap();
                    black_box(price);
                })
            },
        );
    }
    group.finish();
}

fn bench_heston_2d_adi(c: &mut Criterion) {
    let mut group = c.benchmark_group("heston_2d_adi");
    group.sample_size(10);

    let params = HestonPdeParams {
        s0: 100.0,
        v0: 0.04,
        strike: 100.0,
        rate: 0.05,
        kappa: 2.0,
        theta: 0.04,
        sigma_v: 0.3,
        rho: -0.5,
        expiry: 1.0,
    };

    for &(n_spot, n_var, n_time) in &[(50, 25, 100), (80, 40, 200)] {
        let label = format!("{}x{}x{}", n_spot, n_var, n_time);
        group.bench_with_input(
            BenchmarkId::new("grid", &label),
            &(n_spot, n_var, n_time),
            |b, &(n_spot, n_var, n_time)| {
                b.iter(|| {
                    let price = heston_call_pde(
                        black_box(params),
                        black_box(&HestonGrid {
                            n_spot,
                            n_var,
                            n_time,
                            s_max_mult: 3.0,
                            v_max_mult: 4.0,
                        }),
                    )
                    .unwrap();
                    black_box(price);
                })
            },
        );
    }
    group.finish();
}

criterion_group!(
    benches,
    bench_european_call_cn,
    bench_barrier_call_cn,
    bench_american_put_psor,
    bench_heston_2d_adi,
);
criterion_main!(benches);
