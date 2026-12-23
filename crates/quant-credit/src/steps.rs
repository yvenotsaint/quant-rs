//! Counts and step numbers as floats, without casts.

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

/// The step numbers `1, 2, ..., n` for a whole `n`; none if `n` is below 1 or NaN.
pub(crate) fn step_numbers(n: f64) -> impl Iterator<Item = f64> {
    std::iter::successors(Some(1.0), |k| Some(k + 1.0)).take_while(move |&k| k <= n)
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
    fn step_numbers_count_from_one() {
        assert_eq!(step_numbers(3.0).collect::<Vec<_>>(), [1.0, 2.0, 3.0]);
        assert_eq!(step_numbers(0.0).count(), 0);
        assert_eq!(step_numbers(f64::NAN).count(), 0);
    }
}
