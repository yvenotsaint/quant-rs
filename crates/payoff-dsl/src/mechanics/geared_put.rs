/// Geared put loss with a floor on redemption.
pub(crate) struct GearedPut {
    pub(crate) notional: f64,
    pub(crate) gear_lambda: f64,
    pub(crate) strike_pct: f64,
    pub(crate) floor_pct: f64,
}

impl GearedPut {
    pub(crate) fn redemption(&self, downside_perf: f64) -> f64 {
        let loss = self.gear_lambda * (self.strike_pct - downside_perf).max(0.0) * self.notional;
        let raw = self.notional - loss;
        raw.max(self.floor_pct * self.notional)
    }
}
