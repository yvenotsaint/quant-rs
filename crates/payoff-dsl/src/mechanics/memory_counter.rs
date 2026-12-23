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
    notional * coupon_rate * (f64::from(memory) + 1.0)
}

/// One-based number of the period at `idx`.
pub(crate) fn period_number(idx: usize) -> u32 {
    u32::try_from(idx).unwrap_or(u32::MAX).saturating_add(1)
}

/// A periodic coupon and its unpaid periods.
pub(crate) struct MemoryCoupon {
    pub(crate) has_memory: bool,
    pub(crate) missed: u32,
    pub(crate) had_payment: bool,
    pub(crate) notional: f64,
    pub(crate) rate: f64,
}

impl MemoryCoupon {
    /// Amount due if period `n` pays.
    pub(crate) fn amount(&self, n: u32) -> f64 {
        coupon_amount(
            self.has_memory,
            self.missed,
            n,
            self.had_payment,
            self.notional,
            self.rate,
        )
    }

    /// Pays period `n` and clears the unpaid ones.
    pub(crate) fn pay(&mut self, n: u32) -> f64 {
        let amount = self.amount(n);
        self.had_payment = true;
        self.missed = 0;
        amount
    }

    pub(crate) fn miss(&mut self) {
        self.missed = self.missed.saturating_add(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_memory_counter_does_not_overflow() {
        let mut coupon = MemoryCoupon {
            has_memory: true,
            missed: u32::MAX,
            had_payment: true,
            notional: 1.0,
            rate: 1.0,
        };
        coupon.miss();
        assert_eq!(coupon.pay(1), 4_294_967_296.0);
        assert_eq!(coupon.pay(2), 1.0);
    }
}
