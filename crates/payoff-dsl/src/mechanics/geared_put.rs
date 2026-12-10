/// Geared put loss with optional floor on redemption.
pub fn geared_put_redemption(
    notional: f64,
    gear_lambda: f64,
    gear_strike: f64,
    downside_perf: f64,
    floor_pct: f64,
) -> f64 {
    let loss = gear_lambda * (gear_strike - downside_perf).max(0.0) * notional;
    let raw = notional - loss;
    raw.max(floor_pct * notional)
}
