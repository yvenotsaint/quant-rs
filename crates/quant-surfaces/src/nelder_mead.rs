//! Nelder-Mead simplex search shared by the raw-SVI and SABR calibrations.

/// Stop when the best and worst costs are closer than this.
const COST_SPREAD_TOL: f64 = 1e-14;

#[derive(Clone, Copy)]
pub(crate) struct Vertex<const D: usize> {
    pub(crate) x: [f64; D],
    pub(crate) cost: f64,
}

/// Minimise `cost` from the starting points `initial`, for at most `max_iter` steps.
///
/// `project` maps a trial point back into the allowed region. `None` if `initial` is empty.
pub(crate) fn minimize<const D: usize>(
    initial: impl IntoIterator<Item = [f64; D]>,
    project: impl Fn([f64; D]) -> [f64; D],
    cost: impl Fn([f64; D]) -> f64,
    max_iter: usize,
) -> Option<Vertex<D>> {
    let mut simplex: Vec<Vertex<D>> = initial
        .into_iter()
        .map(|x| Vertex { x, cost: cost(x) })
        .collect();

    for _ in 0..max_iter {
        sort_by_cost(&mut simplex);
        if step(&mut simplex, &project, &cost)? < COST_SPREAD_TOL {
            break;
        }
    }
    sort_by_cost(&mut simplex);
    simplex.first().copied()
}

fn sort_by_cost<const D: usize>(simplex: &mut [Vertex<D>]) {
    simplex.sort_by(|a, b| a.cost.total_cmp(&b.cost));
}

/// Move the worst vertex of a sorted simplex, or shrink the simplex towards the best one.
/// Returns the remaining distance between the best and worst costs.
fn step<const D: usize>(
    simplex: &mut [Vertex<D>],
    project: &impl Fn([f64; D]) -> [f64; D],
    cost: &impl Fn([f64; D]) -> f64,
) -> Option<f64> {
    let (worst, others) = simplex.split_last_mut()?;
    let best = *others.first()?;
    let second_worst = *others.last()?;
    let center = centroid(others);

    let trial = |factor: f64| {
        let mut x = center;
        for (c, w) in x.iter_mut().zip(worst.x) {
            *c += factor * (*c - w);
        }
        let x = project(x);
        Vertex { x, cost: cost(x) }
    };

    let reflected = trial(1.0);
    let replacement = if reflected.cost < second_worst.cost && reflected.cost >= best.cost {
        Some(reflected)
    } else if reflected.cost < best.cost {
        let expanded = trial(2.0);
        Some(if expanded.cost < reflected.cost {
            expanded
        } else {
            reflected
        })
    } else {
        Some(trial(-0.5)).filter(|contracted| contracted.cost < worst.cost)
    };

    if let Some(vertex) = replacement {
        *worst = vertex;
    } else {
        for vertex in others.iter_mut().skip(1).chain([&mut *worst]) {
            for (xi, b) in vertex.x.iter_mut().zip(best.x) {
                *xi = b + 0.5 * (*xi - b);
            }
            vertex.cost = cost(vertex.x);
        }
    }
    Some((worst.cost - best.cost).abs())
}

fn centroid<const D: usize>(vertices: &[Vertex<D>]) -> [f64; D] {
    let mut center = [0.0; D];
    for vertex in vertices {
        for (c, x) in center.iter_mut().zip(vertex.x) {
            *c += x;
        }
    }
    let n = count(vertices);
    center.map(|c| c / n)
}

/// The number of items as an `f64`.
pub(crate) fn count<T>(items: &[T]) -> f64 {
    items.iter().fold(0.0, |n, _| n + 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: [[f64; 2]; 3] = [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]];

    #[test]
    fn finds_the_minimum_of_a_quadratic() {
        let cost = |[x, y]: [f64; 2]| (x - 2.0).powi(2) + (y + 1.0).powi(2);
        let best = minimize(START, |x| x, cost, 500).unwrap();
        assert!((best.x[0] - 2.0).abs() < 1e-5 && (best.x[1] + 1.0).abs() < 1e-5);
    }

    #[test]
    fn stays_in_the_projected_region() {
        let cost = |[x, y]: [f64; 2]| (x - 2.0).powi(2) + y.powi(2);
        let best = minimize(START, |[x, y]| [x.min(1.5), y], cost, 500).unwrap();
        assert!(best.x[0] <= 1.5 && (best.x[0] - 1.5).abs() < 1e-3);
    }

    #[test]
    fn has_no_answer_without_a_starting_point() {
        assert!(minimize([], |x: [f64; 2]| x, |_| 0.0, 10).is_none());
    }
}
