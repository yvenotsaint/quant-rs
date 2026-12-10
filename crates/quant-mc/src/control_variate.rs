//! Control variate framework for MC variance reduction.

/// Compute the MC price with control variate adjustment.
///
/// `payoffs`: simulated payoff for each path.
/// `control_payoffs`: control variate value for each path.
/// `control_exact`: known exact expectation of the control variate.
///
/// Returns (adjusted_price, standard_error).
pub fn mc_with_control_variate(
    payoffs: &[f64],
    control_payoffs: &[f64],
    control_exact: f64,
) -> (f64, f64) {
    let n = payoffs.len() as f64;
    assert_eq!(payoffs.len(), control_payoffs.len());
    if payoffs.is_empty() {
        return (0.0, 0.0);
    }

    let mean_y: f64 = payoffs.iter().sum::<f64>() / n;
    let mean_c: f64 = control_payoffs.iter().sum::<f64>() / n;

    // Optimal beta: Cov(Y, C) / Var(C)
    let mut cov_yc = 0.0;
    let mut var_c = 0.0;
    for i in 0..payoffs.len() {
        let dy = payoffs[i] - mean_y;
        let dc = control_payoffs[i] - mean_c;
        cov_yc += dy * dc;
        var_c += dc * dc;
    }
    let beta = if var_c > 1e-18 { cov_yc / var_c } else { 0.0 };

    // Adjusted estimator: Y_adj = Y - beta * (C - E[C])
    let adjusted: Vec<f64> = payoffs
        .iter()
        .zip(control_payoffs.iter())
        .map(|(&y, &c)| y - beta * (c - control_exact))
        .collect();

    let adj_mean: f64 = adjusted.iter().sum::<f64>() / n;
    let adj_var: f64 =
        adjusted.iter().map(|v| (v - adj_mean).powi(2)).sum::<f64>() / (n - 1.0).max(1.0);
    let se = (adj_var / n).sqrt();

    (adj_mean, se)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn perfect_control_variate_reduces_se_to_zero() {
        // If control == payoff, SE should be ~0.
        let payoffs = vec![1.0, 2.0, 3.0, 4.0, 5.0];
        let control = payoffs.clone();
        let exact = 3.0;
        let (price, se) = mc_with_control_variate(&payoffs, &control, exact);
        assert!((price - 3.0).abs() < 1e-10);
        assert!(se < 1e-10);
    }

    #[test]
    fn uncorrelated_control_doesnt_help_much() {
        let n = 10000;
        let payoffs: Vec<f64> = (0..n).map(|i| (i as f64 * 0.01).sin() + 1.0).collect();
        let control: Vec<f64> = (0..n).map(|i| (i as f64 * 137.0).cos()).collect();
        let exact = 0.0;
        let (_, se) = mc_with_control_variate(&payoffs, &control, exact);
        assert!(se > 0.0);
    }
}
