// ql_bridge.cc: cxx bridge glue.
//
// This file is compiled by cxx_build and links against ql_wrapper.
// It provides the C++ side of the #[cxx::bridge] definitions in lib.rs.

#include "ql_bridge.h"
#include <ql/quantlib.hpp>
#include <stdexcept>

namespace ql_sys {

std::unique_ptr<QlDateHandle> ql_date_new(int year, int month, int day) {
    auto h = std::make_unique<QlDateHandle>();
    h->date = QuantLib::Date(
        static_cast<QuantLib::Day>(day),
        static_cast<QuantLib::Month>(month),
        static_cast<QuantLib::Year>(year));
    return h;
}

int ql_date_year(const QlDateHandle& h)  { return h->date.year(); }
int ql_date_month(const QlDateHandle& h) { return static_cast<int>(h->date.month()); }
int ql_date_day(const QlDateHandle& h)   { return static_cast<int>(h->date.dayOfMonth()); }

std::unique_ptr<QlContextHandle> ql_context_new() {
    auto ctx = std::make_unique<QlContextHandle>();
    ctx->evaluation_date = QuantLib::Date::todaysDate();
    QuantLib::Settings::instance().evaluationDate() = ctx->evaluation_date;
    return ctx;
}

void ql_context_set_date(QlContextHandle& ctx, const QlDateHandle& d) {
    ctx.evaluation_date = d.date;
    QuantLib::Settings::instance().evaluationDate() = d.date;
}

std::unique_ptr<QlQuoteHandle> ql_quote_new(double value) {
    auto h = std::make_unique<QlQuoteHandle>();
    h->quote = std::make_shared<QuantLib::SimpleQuote>(value);
    return h;
}

double ql_quote_value(const QlQuoteHandle& h) {
    return h->quote->value();
}

std::unique_ptr<QlYtsHandle> ql_flat_forward(
    double rate, int day_count, int compounding, int frequency)
{
    auto h = std::make_unique<QlYtsHandle>();

    QuantLib::DayCounter dc;
    switch (day_count) {
        case 0: dc = QuantLib::Actual360(); break;
        case 1: dc = QuantLib::Actual365Fixed(); break;
        case 2: dc = QuantLib::Thirty360(QuantLib::Thirty360::BondBasis); break;
        case 3: dc = QuantLib::ActualActual(QuantLib::ActualActual::ISDA); break;
        default: dc = QuantLib::Actual365Fixed(); break;
    }

    QuantLib::Compounding comp;
    switch (compounding) {
        case 0: comp = QuantLib::Simple; break;
        case 1: comp = QuantLib::Compounded; break;
        case 2: comp = QuantLib::Continuous; break;
        default: comp = QuantLib::Continuous; break;
    }

    QuantLib::Frequency freq;
    switch (frequency) {
        case 1: freq = QuantLib::Annual; break;
        case 2: freq = QuantLib::Semiannual; break;
        case 3: freq = QuantLib::Quarterly; break;
        case 4: freq = QuantLib::Monthly; break;
        case 7: freq = QuantLib::Daily; break;
        default: freq = QuantLib::Annual; break;
    }

    auto quote = std::make_shared<QuantLib::SimpleQuote>(rate);
    h->yts = std::make_shared<QuantLib::FlatForward>(
        0, QuantLib::Calendar(),
        QuantLib::Handle<QuantLib::SimpleQuote>(quote),
        dc, comp, freq);

    return h;
}

std::unique_ptr<QlYtsHandle> ql_piecewise_zero_curve(
    int ref_y,
    int ref_m,
    int ref_d,
    rust::Slice<const double> pillar_years,
    rust::Slice<const double> zero_rates_cc,
    int day_count_enum)
{
    if (pillar_years.size() != zero_rates_cc.size() || pillar_years.empty()) {
        throw std::runtime_error("ql_piecewise_zero_curve: pillar length mismatch or empty");
    }

    QuantLib::DayCounter dc;
    switch (day_count_enum) {
        case 0: dc = QuantLib::Actual360(); break;
        case 1: dc = QuantLib::Actual365Fixed(); break;
        case 2: dc = QuantLib::Thirty360(QuantLib::Thirty360::BondBasis); break;
        case 3: dc = QuantLib::ActualActual(QuantLib::ActualActual::ISDA); break;
        default: dc = QuantLib::Actual365Fixed(); break;
    }

    QuantLib::Date refd(
        static_cast<QuantLib::Day>(ref_d),
        static_cast<QuantLib::Month>(ref_m),
        static_cast<QuantLib::Year>(ref_y));

    std::vector<QuantLib::Date> dates;
    std::vector<QuantLib::Rate> yields;
    QuantLib::Date prev = refd - QuantLib::Period(10, QuantLib::Years);
    for (size_t i = 0; i < pillar_years.size(); ++i) {
        int days = std::max(1, static_cast<int>(std::lround(pillar_years[i] * 365.25)));
        QuantLib::Date d = refd + QuantLib::Period(days, QuantLib::Days);
        if (d <= prev) {
            d = prev + QuantLib::Period(1, QuantLib::Days);
        }
        prev = d;
        dates.push_back(d);
        yields.push_back(zero_rates_cc[i]);
    }

    auto h = std::make_unique<QlYtsHandle>();
    auto curve = std::make_shared<QuantLib::ZeroCurve>(dates, yields, dc);
    curve->enableExtrapolation();
    h->yts = curve;
    return h;
}

double ql_yts_discount_factor(const QlYtsHandle& yts, double t_years)
{
    return yts.yts->discount(t_years);
}

std::unique_ptr<QlVtsHandle> ql_black_constant_vol(
    double volatility, int day_count, int calendar)
{
    auto h = std::make_unique<QlVtsHandle>();

    QuantLib::DayCounter dc;
    switch (day_count) {
        case 0: dc = QuantLib::Actual360(); break;
        case 1: dc = QuantLib::Actual365Fixed(); break;
        case 2: dc = QuantLib::Thirty360(QuantLib::Thirty360::BondBasis); break;
        case 3: dc = QuantLib::ActualActual(QuantLib::ActualActual::ISDA); break;
        default: dc = QuantLib::Actual365Fixed(); break;
    }

    QuantLib::Calendar cal;
    switch (calendar) {
        case 0: cal = QuantLib::UnitedStates(QuantLib::UnitedStates::Settlement); break;
        case 1: cal = QuantLib::UnitedKingdom(); break;
        case 2: cal = QuantLib::Russia(); break;
        case 3: cal = QuantLib::TARGET(); break;
        default: cal = QuantLib::NullCalendar(); break;
    }

    auto quote = std::make_shared<QuantLib::SimpleQuote>(volatility);
    h->vts = std::make_shared<QuantLib::BlackConstantVol>(
        0, cal, QuantLib::Handle<QuantLib::SimpleQuote>(quote), dc);

    return h;
}

QlEuropeanResult ql_price_european(
    int option_type, double spot, double strike, double dividend_yield,
    const QlYtsHandle& yts, const QlVtsHandle& vts)
{
    QuantLib::Option::Type type = (option_type == 0)
        ? QuantLib::Option::Call : QuantLib::Option::Put;

    auto spot_handle = QuantLib::Handle<QuantLib::Quote>(
        std::make_shared<QuantLib::SimpleQuote>(spot));

    auto q_ts = QuantLib::Handle<QuantLib::YieldTermStructure>(
        std::make_shared<QuantLib::FlatForward>(
            0, QuantLib::Calendar(),
            QuantLib::Handle<QuantLib::SimpleQuote>(
                std::make_shared<QuantLib::SimpleQuote>(dividend_yield)),
            QuantLib::Actual365Fixed(), QuantLib::Continuous));

    auto process = QuantLib::ext::make_shared<QuantLib::BlackScholesMertonProcess>(
        spot_handle, q_ts,
        QuantLib::Handle<QuantLib::YieldTermStructure>(yts.yts),
        QuantLib::Handle<QuantLib::BlackVolTermStructure>(vts.vts));

    auto payoff = QuantLib::ext::make_shared<QuantLib::PlainVanillaPayoff>(type, strike);
    auto exercise_date = yts.yts->referenceDate() + QuantLib::Period(1, QuantLib::Years);
    auto exercise = QuantLib::ext::make_shared<QuantLib::EuropeanExercise>(exercise_date);

    QuantLib::VanillaOption option(payoff, exercise);
    option.setPricingEngine(
        QuantLib::ext::make_shared<QuantLib::AnalyticEuropeanEngine>(process));

    QlEuropeanResult result{};
    result.npv    = option.NPV();
    result.delta  = option.delta();
    result.gamma  = option.gamma();
    result.vega   = option.vega();
    result.theta  = option.theta();
    result.rho    = option.rho();

    return result;
}

// ── Parity Oracle direct C++17 entry points (QuantLib v1.38) ──────────────

namespace {
QuantLib::DayCounter map_dc(int dc) {
    switch (dc) {
        case 0: return QuantLib::Actual360();
        case 1: return QuantLib::Actual365Fixed();
        case 2: return QuantLib::Thirty360(QuantLib::Thirty360::BondBasis);
        case 3: return QuantLib::ActualActual(QuantLib::ActualActual::ISDA);
        case 4: return QuantLib::ActualActual(QuantLib::ActualActual::ISMA);
        default: return QuantLib::Actual365Fixed();
    }
}

QuantLib::Calendar map_cal(int cal) {
    switch (cal) {
        case 0: return QuantLib::UnitedStates(QuantLib::UnitedStates::Settlement);
        case 1: return QuantLib::UnitedKingdom();
        case 2: return QuantLib::Russia();
        case 3: return QuantLib::TARGET();
        default: return QuantLib::NullCalendar();
    }
}

QuantLib::ext::shared_ptr<QuantLib::BlackScholesMertonProcess> make_bsm_process(
    const QuantLib::Date& today, double spot, double r, double q, double sigma)
{
    QuantLib::Settings::instance().evaluationDate() = today;
    auto dc = QuantLib::Actual365Fixed();
    auto cal = QuantLib::NullCalendar();
    auto spot_h = QuantLib::Handle<QuantLib::Quote>(
        QuantLib::ext::make_shared<QuantLib::SimpleQuote>(spot));
    auto r_ts = QuantLib::Handle<QuantLib::YieldTermStructure>(
        QuantLib::ext::make_shared<QuantLib::FlatForward>(today, r, dc, QuantLib::Continuous));
    auto q_ts = QuantLib::Handle<QuantLib::YieldTermStructure>(
        QuantLib::ext::make_shared<QuantLib::FlatForward>(today, q, dc, QuantLib::Continuous));
    auto v_ts = QuantLib::Handle<QuantLib::BlackVolTermStructure>(
        QuantLib::ext::make_shared<QuantLib::BlackConstantVol>(today, cal, sigma, dc));
    return QuantLib::ext::make_shared<QuantLib::BlackScholesMertonProcess>(
        spot_h, q_ts, r_ts, v_ts);
}
}  // namespace

double ql_year_fraction(int y1, int m1, int d1, int y2, int m2, int d2, int day_count) {
    QuantLib::Date dt1(static_cast<QuantLib::Day>(d1), static_cast<QuantLib::Month>(m1), static_cast<QuantLib::Year>(y1));
    QuantLib::Date dt2(static_cast<QuantLib::Day>(d2), static_cast<QuantLib::Month>(m2), static_cast<QuantLib::Year>(y2));
    return map_dc(day_count).yearFraction(dt1, dt2);
}

bool ql_is_business_day(int y, int m, int d, int calendar) {
    QuantLib::Date dt(static_cast<QuantLib::Day>(d), static_cast<QuantLib::Month>(m), static_cast<QuantLib::Year>(y));
    return map_cal(calendar).isBusinessDay(dt);
}

QlEuropeanResult ql_price_european_bs(
    int option_type, double spot, double strike, double r, double q, double sigma, int t_days)
{
    QuantLib::Date today(1, QuantLib::January, 2026);
    auto process = make_bsm_process(today, spot, r, q, sigma);
    QuantLib::Option::Type type = (option_type == 0) ? QuantLib::Option::Call : QuantLib::Option::Put;
    auto payoff = QuantLib::ext::make_shared<QuantLib::PlainVanillaPayoff>(type, strike);
    auto exercise = QuantLib::ext::make_shared<QuantLib::EuropeanExercise>(today + t_days);
    QuantLib::VanillaOption option(payoff, exercise);
    option.setPricingEngine(QuantLib::ext::make_shared<QuantLib::AnalyticEuropeanEngine>(process));
    QlEuropeanResult res{};
    res.npv   = option.NPV();
    res.delta = option.delta();
    res.gamma = option.gamma();
    res.vega  = option.vega();
    res.theta = option.theta();
    res.rho   = option.rho();
    return res;
}

double ql_price_black76(int option_type, double forward, double strike, double r, double sigma, double t) {
    QuantLib::Option::Type type = (option_type == 0) ? QuantLib::Option::Call : QuantLib::Option::Put;
    double df = std::exp(-r * t);
    double std_dev = sigma * std::sqrt(t);
    return QuantLib::blackFormula(type, strike, forward, std_dev, df);
}

double ql_price_bachelier(int option_type, double forward, double strike, double r, double sigma_n, double t) {
    QuantLib::Option::Type type = (option_type == 0) ? QuantLib::Option::Call : QuantLib::Option::Put;
    double df = std::exp(-r * t);
    double std_dev = sigma_n * std::sqrt(t);
    return QuantLib::bachelierBlackFormula(type, strike, forward, std_dev, df);
}

double ql_price_barrier(
    int option_type, int barrier_type, double spot, double strike, double barrier,
    double rebate, double r, double q, double sigma, int t_days)
{
    QuantLib::Date today(1, QuantLib::January, 2026);
    auto process = make_bsm_process(today, spot, r, q, sigma);
    QuantLib::Option::Type type = (option_type == 0) ? QuantLib::Option::Call : QuantLib::Option::Put;
    QuantLib::Barrier::Type btype;
    switch (barrier_type) {
        case 0: btype = QuantLib::Barrier::DownIn;  break;
        case 1: btype = QuantLib::Barrier::DownOut; break;
        case 2: btype = QuantLib::Barrier::UpIn;    break;
        default: btype = QuantLib::Barrier::UpOut;  break;
    }
    auto payoff = QuantLib::ext::make_shared<QuantLib::PlainVanillaPayoff>(type, strike);
    auto exercise = QuantLib::ext::make_shared<QuantLib::EuropeanExercise>(today + t_days);
    QuantLib::BarrierOption opt(btype, barrier, rebate, payoff, exercise);
    opt.setPricingEngine(QuantLib::ext::make_shared<QuantLib::AnalyticBarrierEngine>(process));
    return opt.NPV();
}

double ql_price_american_crr(
    int option_type, double spot, double strike, double r, double q,
    double sigma, int t_days, int steps)
{
    QuantLib::Date today(1, QuantLib::January, 2026);
    auto process = make_bsm_process(today, spot, r, q, sigma);
    QuantLib::Option::Type type = (option_type == 0) ? QuantLib::Option::Call : QuantLib::Option::Put;
    auto payoff = QuantLib::ext::make_shared<QuantLib::PlainVanillaPayoff>(type, strike);
    auto exercise = QuantLib::ext::make_shared<QuantLib::AmericanExercise>(today, today + t_days);
    QuantLib::VanillaOption opt(payoff, exercise);
    opt.setPricingEngine(
        QuantLib::ext::make_shared<QuantLib::BinomialVanillaEngine<QuantLib::CoxRossRubinstein>>(
            process, static_cast<QuantLib::Size>(steps)));
    return opt.NPV();
}

double ql_price_american_fdm(
    int option_type, double spot, double strike, double r, double q,
    double sigma, int t_days, int t_grid, int x_grid)
{
    QuantLib::Date today(1, QuantLib::January, 2026);
    auto process = make_bsm_process(today, spot, r, q, sigma);
    QuantLib::Option::Type type = (option_type == 0) ? QuantLib::Option::Call : QuantLib::Option::Put;
    auto payoff = QuantLib::ext::make_shared<QuantLib::PlainVanillaPayoff>(type, strike);
    auto exercise = QuantLib::ext::make_shared<QuantLib::AmericanExercise>(today, today + t_days);
    QuantLib::VanillaOption opt(payoff, exercise);
    opt.setPricingEngine(
        QuantLib::ext::make_shared<QuantLib::FdBlackScholesVanillaEngine>(
            process, static_cast<QuantLib::Size>(t_grid), static_cast<QuantLib::Size>(x_grid)));
    return opt.NPV();
}

double ql_price_fixed_rate_bond(
    int val_y, int val_m, int val_d,
    int issue_y, int issue_m, int issue_d,
    int mat_y, int mat_m, int mat_d,
    double face, double coupon, int freq, int day_count, double flat_rate)
{
    QuantLib::Date val(static_cast<QuantLib::Day>(val_d), static_cast<QuantLib::Month>(val_m), static_cast<QuantLib::Year>(val_y));
    QuantLib::Date issue(static_cast<QuantLib::Day>(issue_d), static_cast<QuantLib::Month>(issue_m), static_cast<QuantLib::Year>(issue_y));
    QuantLib::Date mat(static_cast<QuantLib::Day>(mat_d), static_cast<QuantLib::Month>(mat_m), static_cast<QuantLib::Year>(mat_y));
    QuantLib::Settings::instance().evaluationDate() = val;

    auto dc = map_dc(day_count);
    auto cal = QuantLib::NullCalendar();
    QuantLib::Frequency ql_freq = (freq == 2) ? QuantLib::Semiannual
                                : (freq == 4) ? QuantLib::Quarterly
                                : QuantLib::Annual;
    QuantLib::Schedule sched(
        issue, mat, QuantLib::Period(ql_freq), cal,
        QuantLib::Unadjusted, QuantLib::Unadjusted,
        QuantLib::DateGeneration::Backward, false);

    QuantLib::FixedRateBond bond(0, face, sched, std::vector<QuantLib::Rate>{coupon}, dc);
    auto disc = QuantLib::Handle<QuantLib::YieldTermStructure>(
        QuantLib::ext::make_shared<QuantLib::FlatForward>(val, flat_rate, dc, QuantLib::Continuous));
    bond.setPricingEngine(QuantLib::ext::make_shared<QuantLib::DiscountingBondEngine>(disc));
    return bond.NPV();
}

double ql_price_cds_midpoint(
    double running_spread, double recovery, double hazard_rate,
    double flat_rate, int tenor_years)
{
    QuantLib::Date today(1, QuantLib::January, 2026);
    QuantLib::Settings::instance().evaluationDate() = today;
    auto dc = QuantLib::Actual365Fixed();
    auto cal = QuantLib::NullCalendar();
    QuantLib::Date mat = today + QuantLib::Period(tenor_years, QuantLib::Years);
    QuantLib::Schedule sched(
        today, mat, QuantLib::Period(QuantLib::Quarterly), cal,
        QuantLib::Following, QuantLib::Unadjusted,
        QuantLib::DateGeneration::TwentiethIMM, false);

    QuantLib::CreditDefaultSwap cds(
        QuantLib::Protection::Buyer, 1.0, running_spread, sched,
        QuantLib::Following, dc);
    auto disc = QuantLib::Handle<QuantLib::YieldTermStructure>(
        QuantLib::ext::make_shared<QuantLib::FlatForward>(today, flat_rate, dc, QuantLib::Continuous));
    auto hazard = QuantLib::Handle<QuantLib::DefaultProbabilityTermStructure>(
        QuantLib::ext::make_shared<QuantLib::FlatHazardRate>(today, hazard_rate, dc));
    cds.setPricingEngine(
        QuantLib::ext::make_shared<QuantLib::MidPointCdsEngine>(hazard, recovery, disc));
    return cds.NPV();
}

}  // namespace ql_sys
