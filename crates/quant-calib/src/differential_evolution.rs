//! Differential evolution optimizer (DE/best/1/bin).
//!
//! Population-based global optimizer for multi-dimensional problems.
//! Used for Heston calibration and SSVI surface fitting where
//! gradient-based methods may get stuck in local minima.

use rand::Rng;
use rand::SeedableRng;

use crate::CalibError;

/// Configuration for the differential evolution optimizer.
#[derive(Debug, Clone)]
pub struct DiffEvolConfig {
    pub population_size: usize,
    pub f_scale: f64,
    pub crossover_rate: f64,
    pub max_generations: usize,
    pub tol: f64,
    pub seed: u64,
}

impl Default for DiffEvolConfig {
    fn default() -> Self {
        Self {
            population_size: 50,
            f_scale: 0.8,
            crossover_rate: 0.9,
            max_generations: 500,
            tol: 1e-10,
            seed: 42,
        }
    }
}

/// Result of differential evolution optimisation.
#[derive(Debug, Clone)]
pub struct DeResult {
    /// Best parameter vector found (within `bounds`).
    pub params: Vec<f64>,
    /// Objective value at `params`. Non-finite objective evaluations are
    /// mapped to +Inf, so this is finite whenever any evaluated candidate
    /// was finite; check `converged` before trusting the fit.
    pub fitness: f64,
    /// Generations actually executed before stopping.
    pub generations: usize,
    /// True if the population spread fell below `DiffEvolConfig::tol`.
    pub converged: bool,
}

/// Evaluate the objective, mapping any non-finite result (NaN or ±Inf) to
/// +Inf so a poisoned candidate always ranks worst under `total_cmp` and
/// can never be selected as best over a finite incumbent.
fn eval<F: Fn(&[f64]) -> f64>(objective: &F, x: &[f64]) -> f64 {
    let v = objective(x);
    if v.is_finite() {
        v
    } else {
        f64::INFINITY
    }
}

/// Minimize `objective` over `bounds` using DE/best/1/bin.
///
/// Returns [`CalibError::InvalidInput`] if `bounds` is empty or the
/// effective population size would be zero.
pub fn differential_evolution<F>(
    objective: F,
    bounds: &[(f64, f64)],
    config: DiffEvolConfig,
) -> Result<DeResult, CalibError>
where
    F: Fn(&[f64]) -> f64,
{
    let dim = bounds.len();
    if dim == 0 {
        return Err(CalibError::InvalidInput("bounds must not be empty"));
    }
    let np = config.population_size.max(dim * 5);
    if np == 0 {
        return Err(CalibError::InvalidInput(
            "population size must be greater than zero",
        ));
    }
    let mut rng = rand::rngs::StdRng::seed_from_u64(config.seed);

    let mut pop: Vec<Vec<f64>> = (0..np)
        .map(|_| {
            bounds
                .iter()
                .map(|&(lo, hi)| lo + rng.gen::<f64>() * (hi - lo))
                .collect()
        })
        .collect();

    let mut fitness: Vec<f64> = pop.iter().map(|x| eval(&objective, x)).collect();

    let mut generations = 0usize;
    let mut converged = false;

    for _gen in 0..config.max_generations {
        for i in 0..np {
            let (a, b) = loop {
                let a = rng.gen_range(0..np);
                let b = rng.gen_range(0..np);
                if a != i && b != i && a != b {
                    break (a, b);
                }
            };

            let best_idx = fitness
                .iter()
                .enumerate()
                .min_by(|(_, a), (_, b)| a.total_cmp(b))
                .map(|(idx, _)| idx)
                .unwrap_or(0);

            let mut trial = Vec::with_capacity(dim);
            let j_rand = rng.gen_range(0..dim);
            for j in 0..dim {
                if rng.gen::<f64>() < config.crossover_rate || j == j_rand {
                    let val = pop[best_idx][j] + config.f_scale * (pop[a][j] - pop[b][j]);
                    trial.push(val.clamp(bounds[j].0, bounds[j].1));
                } else {
                    trial.push(pop[i][j]);
                }
            }

            let trial_fitness = eval(&objective, &trial);
            if trial_fitness <= fitness[i] {
                pop[i] = trial;
                fitness[i] = trial_fitness;
            }
        }

        generations += 1;

        let best_idx = fitness
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| a.total_cmp(b))
            .map(|(idx, _)| idx)
            .unwrap_or(0);
        let worst_idx = fitness
            .iter()
            .enumerate()
            .max_by(|(_, a), (_, b)| a.total_cmp(b))
            .map(|(idx, _)| idx)
            .unwrap_or(0);

        let spread_ok =
            (0..dim).all(|j| (pop[best_idx][j] - pop[worst_idx][j]).abs() < config.tol);
        if spread_ok {
            converged = true;
            break;
        }
    }

    let best_idx = fitness
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| a.total_cmp(b))
        .map(|(idx, _)| idx)
        .unwrap_or(0);
    if !fitness[best_idx].is_finite() {
        return Err(CalibError::NonFinite);
    }
    Ok(DeResult {
        params: pop[best_idx].clone(),
        fitness: fitness[best_idx],
        generations,
        converged,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minimizes_quadratic() {
        let config = DiffEvolConfig {
            population_size: 30,
            max_generations: 200,
            tol: 1e-8,
            seed: 123,
            ..Default::default()
        };
        let result = differential_evolution(
            |x| (x[0] - 3.0).powi(2) + (x[1] + 2.0).powi(2),
            &[(-10.0, 10.0), (-10.0, 10.0)],
            config,
        )
        .unwrap();
        assert!(result.converged || result.fitness < 0.1);
        assert!((result.params[0] - 3.0).abs() < 0.1);
        assert!((result.params[1] + 2.0).abs() < 0.1);
    }

    #[test]
    fn minimizes_rosenbrock() {
        let config = DiffEvolConfig {
            population_size: 50,
            max_generations: 1000,
            tol: 1e-6,
            seed: 42,
            ..Default::default()
        };
        let result = differential_evolution(
            |x| {
                let a = 1.0 - x[0];
                let b = x[1] - x[0] * x[0];
                a * a + 100.0 * b * b
            },
            &[(-5.0, 5.0), (-5.0, 5.0)],
            config,
        )
        .unwrap();
        assert!((result.params[0] - 1.0).abs() < 0.1);
        assert!((result.params[1] - 1.0).abs() < 0.1);
    }

    #[test]
    fn handles_single_param() {
        let config = DiffEvolConfig {
            population_size: 20,
            max_generations: 200,
            tol: 1e-8,
            seed: 7,
            ..Default::default()
        };
        let result =
            differential_evolution(|x| (x[0] - 5.0).powi(2), &[(0.0, 10.0)], config).unwrap();
        assert!((result.params[0] - 5.0).abs() < 0.1);
        assert!(result.fitness.is_finite());
        assert!(result.generations >= 1 && result.generations <= 200);
    }

    #[test]
    fn empty_bounds_return_error() {
        let err = differential_evolution(|_| 0.0, &[], DiffEvolConfig::default()).unwrap_err();
        assert!(matches!(err, CalibError::InvalidInput(_)));
    }

    #[test]
    fn nan_objective_never_panics_and_is_rejected() {
        let config = DiffEvolConfig {
            population_size: 30,
            max_generations: 300,
            tol: 1e-8,
            seed: 99,
            ..Default::default()
        };
        let result = differential_evolution(
            |x| {
                if x[0] > 4.0 {
                    f64::NAN
                } else {
                    (x[0] - 1.0).powi(2) + (x[1] - 2.0).powi(2)
                }
            },
            &[(-5.0, 5.0), (-5.0, 5.0)],
            config,
        )
        .unwrap();
        assert!(
            result.fitness.is_finite(),
            "NaN candidates must not be selected as best"
        );
        assert!(result.params[0] <= 4.0, "best must lie in the finite region");
        assert!(result.generations >= 1);
    }

    #[test]
    fn all_candidates_non_finite_returns_error() {
        let config = DiffEvolConfig {
            population_size: 8,
            max_generations: 3,
            seed: 1,
            ..Default::default()
        };
        let result = differential_evolution(|_| f64::NAN, &[(-1.0, 1.0)], config);
        assert!(matches!(result, Err(CalibError::NonFinite)));
    }

    #[test]
    fn infinite_objective_treated_like_nan() {
        let result = differential_evolution(
            |x| if x[0] < 0.0 { f64::NEG_INFINITY } else { x[0] * x[0] },
            &[(-1.0, 1.0)],
            DiffEvolConfig {
                population_size: 20,
                max_generations: 100,
                seed: 3,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(result.fitness.is_finite());
    }
}
