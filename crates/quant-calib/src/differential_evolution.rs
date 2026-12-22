//! Differential evolution optimizer (DE/best/1/bin).
//!
//! Population-based global optimizer for multi-dimensional problems.
//! Used for Heston calibration and SSVI surface fitting where
//! gradient-based methods may get stuck in local minima.

use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};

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

/// A candidate parameter vector and its objective value.
struct Member {
    params: Vec<f64>,
    fitness: f64,
}

/// First member with the lowest fitness.
fn best_member(population: &[Member]) -> Result<&Member, CalibError> {
    population
        .iter()
        .min_by(|m, n| m.fitness.total_cmp(&n.fitness))
        .ok_or(CalibError::Empty)
}

/// Last member with the highest fitness.
fn worst_member(population: &[Member]) -> Result<&Member, CalibError> {
    population
        .iter()
        .max_by(|m, n| m.fitness.total_cmp(&n.fitness))
        .ok_or(CalibError::Empty)
}

/// Draws two members that differ from each other and from member `i`.
fn draw_pair<'p>(
    population: &'p [Member],
    i: usize,
    rng: &mut StdRng,
) -> Result<(&'p Member, &'p Member), CalibError> {
    let np = population.len();
    let (a, b) = loop {
        let a = rng.gen_range(0..np);
        let b = rng.gen_range(0..np);
        if a != i && b != i && a != b {
            break (a, b);
        }
    };
    population
        .get(a)
        .zip(population.get(b))
        .ok_or(CalibError::Empty)
}

/// Builds the trial vector that competes with member `i` (mutation and binomial crossover).
fn build_trial(
    population: &[Member],
    i: usize,
    bounds: &[(f64, f64)],
    config: &DiffEvolConfig,
    rng: &mut StdRng,
) -> Result<Vec<f64>, CalibError> {
    let (first, second) = draw_pair(population, i, rng)?;
    let best = best_member(population)?;
    let current = population.get(i).ok_or(CalibError::Empty)?;

    let j_rand = rng.gen_range(0..bounds.len());
    let genes = best.params.iter().zip(&first.params).zip(&second.params);
    let mut trial = Vec::with_capacity(bounds.len());
    for (j, ((((x_best, xa), xb), x), &(lo, hi))) in
        genes.zip(&current.params).zip(bounds).enumerate()
    {
        if rng.gen::<f64>() < config.crossover_rate || j == j_rand {
            // `f64::clamp` panics on a reversed or NaN range.
            if lo > hi || lo.is_nan() || hi.is_nan() {
                return Err(CalibError::InvalidInput("each bound must satisfy lo <= hi"));
            }
            trial.push((x_best + config.f_scale * (xa - xb)).clamp(lo, hi));
        } else {
            trial.push(*x);
        }
    }
    Ok(trial)
}

/// True once the best and worst members agree within `tol` in every dimension.
fn has_converged(population: &[Member], tol: f64) -> Result<bool, CalibError> {
    let best = best_member(population)?;
    let worst = worst_member(population)?;
    Ok(best
        .params
        .iter()
        .zip(&worst.params)
        .all(|(b, w)| (b - w).abs() < tol))
}

/// Minimize `objective` over `bounds` using DE/best/1/bin.
///
/// Returns [`CalibError::InvalidInput`] if `bounds` is empty or a trial meets a
/// bound with `lo > hi` or NaN.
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
    let np = config.population_size.max(dim.saturating_mul(5));
    let mut rng = StdRng::seed_from_u64(config.seed);

    // Every member is drawn before the objective runs, one dimension at a time.
    let draws: Vec<Vec<f64>> = (0..np)
        .map(|_| {
            bounds
                .iter()
                .map(|&(lo, hi)| lo + rng.gen::<f64>() * (hi - lo))
                .collect()
        })
        .collect();
    let mut population: Vec<Member> = draws
        .into_iter()
        .map(|params| Member {
            fitness: eval(&objective, &params),
            params,
        })
        .collect();

    let mut generations = 0_usize;
    let mut converged = false;
    while generations < config.max_generations && !converged {
        for i in 0..np {
            let params = build_trial(&population, i, bounds, &config, &mut rng)?;
            let fitness = eval(&objective, &params);
            if let Some(member) = population.get_mut(i).filter(|m| fitness <= m.fitness) {
                *member = Member { params, fitness };
            }
        }
        generations = generations.saturating_add(1);
        converged = has_converged(&population, config.tol)?;
    }

    let best = best_member(&population)?;
    if !best.fitness.is_finite() {
        return Err(CalibError::NonFinite);
    }
    Ok(DeResult {
        params: best.params.clone(),
        fitness: best.fitness,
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
    fn reversed_or_nan_bounds_return_error() {
        for bounds in [[(1.0, -1.0)], [(f64::NAN, 1.0)], [(0.0, f64::NAN)]] {
            let result = differential_evolution(|x| x[0], &bounds, DiffEvolConfig::default());
            assert!(
                matches!(result, Err(CalibError::InvalidInput(_))),
                "{bounds:?}"
            );
        }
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
        assert!(
            result.params[0] <= 4.0,
            "best must lie in the finite region"
        );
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
            |x| {
                if x[0] < 0.0 {
                    f64::NEG_INFINITY
                } else {
                    x[0] * x[0]
                }
            },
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
