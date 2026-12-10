/// Memory coupon amount: `H * P * (m+1)` when enabled, else `H * P`.
pub fn coupon_amount(
    has_memory: bool,
    m: u32,
    n: u32,
    had_payment: bool,
    notional: f64,
    coupon_rate: f64,
) -> f64 {
    if !has_memory {
        return notional * coupon_rate;
    }
    let memory = if had_payment { m } else { n.saturating_sub(1) };
    notional * coupon_rate * (memory + 1) as f64
}
