//! cxx FFI bridge to QuantLib C++ v1.38 (compiled only when `feature = "build-ql"` is enabled).
//!
//! Kept in its own file without a top-level `#[cfg]` on `#[cxx::bridge]` so
//! `cxx_build::bridge("src/bridge.rs")` always emits all C++ bridge symbols.

#[cxx::bridge(namespace = "ql_sys")]
pub mod ffi {
    pub struct QlEuropeanResult {
        pub npv: f64,
        pub delta: f64,
        pub gamma: f64,
        pub vega: f64,
        pub theta: f64,
        pub rho: f64,
    }

    pub struct QlSwapResult {
        pub npv: f64,
        pub fair_rate: f64,
    }

    unsafe extern "C++" {
        include!("quantlib-sys/src/ql_bridge.h");

        type QlDateHandle;
        type QlYtsHandle;
        type QlVtsHandle;
        type QlQuoteHandle;
        type QlContextHandle;

        fn ql_date_new(year: i32, month: i32, day: i32) -> Result<UniquePtr<QlDateHandle>>;
        fn ql_date_year(h: &QlDateHandle) -> i32;
        fn ql_date_month(h: &QlDateHandle) -> i32;
        fn ql_date_day(h: &QlDateHandle) -> i32;

        fn ql_context_new() -> Result<UniquePtr<QlContextHandle>>;
        fn ql_context_set_date(ctx: Pin<&mut QlContextHandle>, d: &QlDateHandle);

        fn ql_quote_new(value: f64) -> Result<UniquePtr<QlQuoteHandle>>;
        fn ql_quote_value(h: &QlQuoteHandle) -> f64;

        fn ql_flat_forward(
            rate: f64,
            day_count: i32,
            compounding: i32,
            frequency: i32,
        ) -> Result<UniquePtr<QlYtsHandle>>;

        fn ql_piecewise_zero_curve(
            ref_y: i32,
            ref_m: i32,
            ref_d: i32,
            pillar_years: &[f64],
            zero_rates_cc: &[f64],
            day_count: i32,
        ) -> Result<UniquePtr<QlYtsHandle>>;

        fn ql_yts_discount_factor(yts: &QlYtsHandle, t_years: f64) -> f64;

        fn ql_black_constant_vol(
            volatility: f64,
            day_count: i32,
            calendar: i32,
        ) -> Result<UniquePtr<QlVtsHandle>>;

        fn ql_price_european(
            option_type: i32,
            spot: f64,
            strike: f64,
            dividend_yield: f64,
            yts: &QlYtsHandle,
            vts: &QlVtsHandle,
        ) -> QlEuropeanResult;

        fn ql_year_fraction(
            y1: i32,
            m1: i32,
            d1: i32,
            y2: i32,
            m2: i32,
            d2: i32,
            day_count: i32,
        ) -> f64;

        fn ql_is_business_day(y: i32, m: i32, d: i32, calendar: i32) -> bool;

        fn ql_price_european_bs(
            option_type: i32,
            spot: f64,
            strike: f64,
            r: f64,
            q: f64,
            sigma: f64,
            t_days: i32,
        ) -> QlEuropeanResult;

        fn ql_price_black76(
            option_type: i32,
            forward: f64,
            strike: f64,
            r: f64,
            sigma: f64,
            t: f64,
        ) -> f64;

        fn ql_price_bachelier(
            option_type: i32,
            forward: f64,
            strike: f64,
            r: f64,
            sigma_n: f64,
            t: f64,
        ) -> f64;

        fn ql_price_barrier(
            option_type: i32,
            barrier_type: i32,
            spot: f64,
            strike: f64,
            barrier: f64,
            rebate: f64,
            r: f64,
            q: f64,
            sigma: f64,
            t_days: i32,
        ) -> f64;

        fn ql_price_american_crr(
            option_type: i32,
            spot: f64,
            strike: f64,
            r: f64,
            q: f64,
            sigma: f64,
            t_days: i32,
            steps: i32,
        ) -> f64;

        fn ql_price_american_fdm(
            option_type: i32,
            spot: f64,
            strike: f64,
            r: f64,
            q: f64,
            sigma: f64,
            t_days: i32,
            t_grid: i32,
            x_grid: i32,
        ) -> f64;

        #[allow(clippy::too_many_arguments)]
        fn ql_price_fixed_rate_bond(
            val_y: i32,
            val_m: i32,
            val_d: i32,
            issue_y: i32,
            issue_m: i32,
            issue_d: i32,
            mat_y: i32,
            mat_m: i32,
            mat_d: i32,
            face: f64,
            coupon: f64,
            freq: i32,
            day_count: i32,
            flat_rate: f64,
        ) -> f64;

        fn ql_price_cds_midpoint(
            running_spread: f64,
            recovery: f64,
            hazard_rate: f64,
            flat_rate: f64,
            tenor_years: i32,
        ) -> f64;

        fn ql_price_american_bs2002(
            option_type: i32,
            spot: f64,
            strike: f64,
            r: f64,
            q: f64,
            sigma: f64,
            t_days: i32,
        ) -> f64;

        #[allow(clippy::too_many_arguments)]
        fn ql_price_vanilla_swap(
            val_y: i32,
            val_m: i32,
            val_d: i32,
            tenor_years: i32,
            notional: f64,
            fixed_rate: f64,
            fixed_freq: i32,
            float_freq: i32,
            flat_rate: f64,
        ) -> QlSwapResult;

        fn ql_price_swaption_black(
            is_payer: bool,
            expiry_years: i32,
            tenor_years: i32,
            strike: f64,
            flat_rate: f64,
            vol: f64,
        ) -> f64;

        fn ql_price_swaption_bachelier(
            is_payer: bool,
            expiry_years: i32,
            tenor_years: i32,
            strike: f64,
            flat_rate: f64,
            vol_n: f64,
        ) -> f64;

        fn ql_price_asian_geometric(
            option_type: i32,
            spot: f64,
            strike: f64,
            r: f64,
            q: f64,
            sigma: f64,
            t_days: i32,
        ) -> f64;

        fn ql_price_lookback_floating(
            option_type: i32,
            spot: f64,
            minmax: f64,
            r: f64,
            q: f64,
            sigma: f64,
            t_days: i32,
        ) -> f64;

        fn ql_price_lookback_fixed(
            option_type: i32,
            spot: f64,
            strike: f64,
            r: f64,
            q: f64,
            sigma: f64,
            t_days: i32,
        ) -> f64;

        #[allow(clippy::too_many_arguments)]
        fn ql_price_heston_analytic(
            option_type: i32,
            spot: f64,
            strike: f64,
            r: f64,
            q: f64,
            v0: f64,
            kappa: f64,
            theta: f64,
            sigma_v: f64,
            rho: f64,
            t_days: i32,
        ) -> f64;

        fn ql_price_cap_black(
            is_cap: bool,
            tenor_years: i32,
            strike: f64,
            flat_rate: f64,
            vol: f64,
        ) -> f64;

        fn ql_implied_vol_bs(
            option_type: i32,
            target_price: f64,
            spot: f64,
            strike: f64,
            r: f64,
            q: f64,
            t_days: i32,
        ) -> f64;

        #[allow(clippy::too_many_arguments)]
        fn ql_price_quanto_vanilla(
            option_type: i32,
            spot: f64,
            strike: f64,
            r_dom: f64,
            r_for: f64,
            q: f64,
            sigma_s: f64,
            sigma_fx: f64,
            rho_s_fx: f64,
            t_days: i32,
        ) -> f64;

        #[allow(clippy::too_many_arguments)]
        fn ql_price_double_barrier(
            option_type: i32,
            is_knock_out: bool,
            spot: f64,
            strike: f64,
            lower_barrier: f64,
            upper_barrier: f64,
            rebate: f64,
            r: f64,
            q: f64,
            sigma: f64,
            t_days: i32,
        ) -> f64;

        #[allow(clippy::too_many_arguments)]
        fn ql_price_bates(
            option_type: i32,
            spot: f64,
            strike: f64,
            r: f64,
            q: f64,
            v0: f64,
            kappa: f64,
            theta: f64,
            sigma_v: f64,
            rho: f64,
            lambda: f64,
            nu: f64,
            delta: f64,
            t_days: i32,
        ) -> f64;

        fn ql_price_simple_chooser(
            spot: f64,
            strike: f64,
            r: f64,
            q: f64,
            sigma: f64,
            choose_days: i32,
            mat_days: i32,
        ) -> f64;

        #[allow(clippy::too_many_arguments)]
        fn ql_price_forward_start(
            option_type: i32,
            spot: f64,
            moneyness: f64,
            r: f64,
            q: f64,
            sigma: f64,
            reset_days: i32,
            mat_days: i32,
        ) -> f64;
    }
}
