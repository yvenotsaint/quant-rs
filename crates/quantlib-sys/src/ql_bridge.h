// ql_bridge.h: C++ declarations for the cxx bridge.
//
// This header is included by the cxx-generated code. It declares the
// opaque handle types and free functions that Rust calls.

#pragma once

#include <memory>
#include <rust/cxx.h>
#include <ql/quantlib.hpp>

namespace ql_sys {

// Opaque handle types
struct QlDateHandle {
    QuantLib::Date date;
};

struct QlYtsHandle {
    QuantLib::ext::shared_ptr<QuantLib::YieldTermStructure> yts;
};

struct QlVtsHandle {
    QuantLib::ext::shared_ptr<QuantLib::BlackVolTermStructure> vts;
};

struct QlQuoteHandle {
    QuantLib::ext::shared_ptr<QuantLib::SimpleQuote> quote;
};

struct QlContextHandle {
    QuantLib::Date evaluation_date;
};

#ifndef CXXBRIDGE1_STRUCT_ql_sys$QlEuropeanResult
#define CXXBRIDGE1_STRUCT_ql_sys$QlEuropeanResult
struct QlEuropeanResult final {
    double npv;
    double delta;
    double gamma;
    double vega;
    double theta;
    double rho;

    using IsRelocatable = ::std::true_type;
};
#endif // CXXBRIDGE1_STRUCT_ql_sys$QlEuropeanResult

#ifndef CXXBRIDGE1_STRUCT_ql_sys$QlSwapResult
#define CXXBRIDGE1_STRUCT_ql_sys$QlSwapResult
struct QlSwapResult final {
    double npv;
    double fair_rate;

    using IsRelocatable = ::std::true_type;
};
#endif // CXXBRIDGE1_STRUCT_ql_sys$QlSwapResult

// Date
std::unique_ptr<QlDateHandle> ql_date_new(int year, int month, int day);
int  ql_date_year (const QlDateHandle& h);
int  ql_date_month(const QlDateHandle& h);
int  ql_date_day  (const QlDateHandle& h);

// Context
std::unique_ptr<QlContextHandle> ql_context_new();
void ql_context_set_date(QlContextHandle& ctx, const QlDateHandle& d);

// Quote
std::unique_ptr<QlQuoteHandle> ql_quote_new(double value);
double ql_quote_value(const QlQuoteHandle& h);

// Yield term structure
std::unique_ptr<QlYtsHandle> ql_flat_forward(
    double rate, int day_count, int compounding, int frequency);

/// Piecewise zero curve (continuously-compounded zeros at pillar year fractions).
/// Uses `Settings::instance().evaluationDate()` as the curve reference date.
std::unique_ptr<QlYtsHandle> ql_piecewise_zero_curve(
    int ref_y,
    int ref_m,
    int ref_d,
    rust::Slice<const double> pillar_years,
    rust::Slice<const double> zero_rates_cc,
    int day_count);

double ql_yts_discount_factor(const QlYtsHandle& yts, double t_years);

// Vol surface
std::unique_ptr<QlVtsHandle> ql_black_constant_vol(
    double volatility, int day_count, int calendar);

// European option pricer (handle-based)
QlEuropeanResult ql_price_european(
    int option_type, double spot, double strike, double dividend_yield,
    const QlYtsHandle& yts, const QlVtsHandle& vts);

// ── Parity Oracle direct C++17 entry points (QuantLib v1.38) ──────────────

double ql_year_fraction(
    int y1, int m1, int d1, int y2, int m2, int d2, int day_count);

bool ql_is_business_day(int y, int m, int d, int calendar);

QlEuropeanResult ql_price_european_bs(
    int option_type, double spot, double strike, double r, double q,
    double sigma, int t_days);

double ql_price_black76(
    int option_type, double forward, double strike, double r, double sigma, double t);

double ql_price_bachelier(
    int option_type, double forward, double strike, double r, double sigma_n, double t);

double ql_price_barrier(
    int option_type, int barrier_type, double spot, double strike, double barrier,
    double rebate, double r, double q, double sigma, int t_days);

double ql_price_american_crr(
    int option_type, double spot, double strike, double r, double q,
    double sigma, int t_days, int steps);

double ql_price_american_fdm(
    int option_type, double spot, double strike, double r, double q,
    double sigma, int t_days, int t_grid, int x_grid);

double ql_price_fixed_rate_bond(
    int val_y, int val_m, int val_d,
    int issue_y, int issue_m, int issue_d,
    int mat_y, int mat_m, int mat_d,
    double face, double coupon, int freq, int day_count, double flat_rate);

double ql_price_cds_midpoint(
    double running_spread, double recovery, double hazard_rate,
    double flat_rate, int tenor_years);

double ql_price_american_bs2002(
    int option_type, double spot, double strike, double r, double q,
    double sigma, int t_days);

QlSwapResult ql_price_vanilla_swap(
    int val_y, int val_m, int val_d,
    int tenor_years, double notional, double fixed_rate,
    int fixed_freq, int float_freq, double flat_rate);

double ql_price_swaption_black(
    bool is_payer, int expiry_years, int tenor_years,
    double strike, double flat_rate, double vol);

double ql_price_swaption_bachelier(
    bool is_payer, int expiry_years, int tenor_years,
    double strike, double flat_rate, double vol_n);

double ql_price_asian_geometric(
    int option_type, double spot, double strike, double r, double q,
    double sigma, int t_days);

double ql_price_lookback_floating(
    int option_type, double spot, double minmax, double r, double q,
    double sigma, int t_days);

double ql_price_lookback_fixed(
    int option_type, double spot, double strike, double r, double q,
    double sigma, int t_days);

double ql_price_heston_analytic(
    int option_type, double spot, double strike, double r, double q,
    double v0, double kappa, double theta, double sigma_v, double rho, int t_days);

double ql_price_cap_black(
    bool is_cap, int tenor_years, double strike, double flat_rate, double vol);

double ql_implied_vol_bs(
    int option_type, double target_price, double spot, double strike,
    double r, double q, int t_days);

double ql_price_quanto_vanilla(
    int option_type, double spot, double strike, double r_dom, double r_for, double q,
    double sigma_s, double sigma_fx, double rho_s_fx, int t_days);

double ql_price_double_barrier(
    int option_type, bool is_knock_out, double spot, double strike,
    double lower_barrier, double upper_barrier, double rebate,
    double r, double q, double sigma, int t_days);

double ql_price_bates(
    int option_type, double spot, double strike, double r, double q,
    double v0, double kappa, double theta, double sigma_v, double rho,
    double lambda, double nu, double delta, int t_days);

double ql_price_simple_chooser(
    double spot, double strike, double r, double q, double sigma,
    int choose_days, int mat_days);

double ql_price_forward_start(
    int option_type, double spot, double moneyness, double r, double q, double sigma,
    int reset_days, int mat_days);

}  // namespace ql_sys
