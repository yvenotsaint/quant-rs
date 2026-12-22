//! Index arithmetic on uniform grids, exact and without casts.

/// `n` as a float, rounded to nearest exactly as an `as f64` cast would.
pub(crate) fn count_to_f64(n: usize) -> f64 {
    u32::try_from(n).map_or_else(
        |_| {
            // Both halves are exact, so the sum is the only rounding.
            let wide = u64::try_from(n).unwrap_or(u64::MAX);
            let high = u32::try_from(wide >> 32).unwrap_or(u32::MAX);
            let low = u32::try_from(wide & 0xFFFF_FFFF).unwrap_or(u32::MAX);
            f64::from(high) * 4_294_967_296.0 + f64::from(low)
        },
        f64::from,
    )
}

/// The node numbers `first, first + 1, ...` as floats.
pub(crate) fn node_numbers(first: f64) -> impl Iterator<Item = f64> {
    std::iter::successors(Some(first), |i| Some(i + 1.0))
}

/// Largest node number in `0..=max` at or below `position`; 0 if `position` is negative or NaN.
pub(crate) fn node_below(position: f64, max: usize) -> usize {
    node_numbers(1.0)
        .take(max)
        .take_while(|&i| i <= position)
        .count()
}

/// Neighbouring values `(values[idx], values[idx + 1])`.
pub(crate) fn neighbours(values: &[f64], idx: usize) -> Option<(f64, f64)> {
    Some((*values.get(idx)?, *values.get(idx.checked_add(1)?)?))
}

/// Linear interpolation of grid values with spacing `dx` at `s`, flat past the last node.
pub(crate) fn interpolate_uniform(values: &[f64], dx: f64, s: f64) -> f64 {
    let idx = node_below(s / dx, values.len().saturating_sub(1));
    match neighbours(values, idx) {
        Some((left, right)) => {
            let frac = (s - count_to_f64(idx) * dx) / dx;
            left * (1.0 - frac) + right * frac
        }
        None => values.last().copied().unwrap_or(0.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn count_to_f64_matches_the_cast() {
        let edges = [
            0,
            1,
            4_294_967_295,
            4_294_967_296,
            4_294_967_297,
            (1 << 53) + 1,
            (1 << 53) + 3,
            (1 << 60) + 129,
            usize::MAX - 1024,
            usize::MAX,
        ];
        for n in edges {
            assert_eq!(count_to_f64(n).to_bits(), (n as f64).to_bits(), "{n}");
        }
    }

    #[test]
    fn node_below_is_a_clamped_floor() {
        assert_eq!(node_below(2.9, 10), 2);
        assert_eq!(node_below(3.0, 10), 3);
        assert_eq!(node_below(-1.0, 10), 0);
        assert_eq!(node_below(f64::NAN, 10), 0);
        assert_eq!(node_below(f64::INFINITY, 10), 10);
    }

    #[test]
    fn interpolation_is_flat_past_the_last_node() {
        let values = [1.0, 2.0, 4.0];
        assert_eq!(interpolate_uniform(&values, 0.5, 0.75), 3.0);
        assert_eq!(interpolate_uniform(&values, 0.5, 9.0), 4.0);
        assert_eq!(interpolate_uniform(&values, 0.5, f64::INFINITY), 4.0);
    }
}
