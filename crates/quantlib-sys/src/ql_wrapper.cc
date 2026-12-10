// ql_wrapper.cc: C++ implementation for the quantlib-sys cxx bridge.
//
// Each function wraps a small piece of the QuantLib API.  All QuantLib
// objects are created on the stack or in shared_ptr and passed back to
// Rust via opaque pointers (Box<T> on the Rust side).

#include <ql/quantlib.hpp>
#include <memory>
#include <string>
#include <cmath>

namespace ql = QuantLib;

// ── Opaque handle types (mirrored as cxx OpaqueType in Rust) ──────────────

struct QlDateHandle     { ql::Date date; };
struct QlYtsHandle      { std::shared_ptr<ql::YieldTermStructure> yts; };
struct QlVtsHandle      { std::shared_ptr<ql::BlackVolTermStructure> vts; };
struct QlQuoteHandle    { std::shared_ptr<ql::SimpleQuote> quote; };
struct QlOptionHandle   { std::unique_ptr<ql::VanillaOption> option; };
struct QlContextHandle  { ql::Date evaluation_date; };

// ── Date ──────────────────────────────────────────────────────────────────

std::unique_ptr<QlDateHandle> ql_date_new(int year, int month, int day) {
    auto h = std::make_unique<QlDateHandle>();
    h->date = ql::Date(static_cast<ql::Day>(day),
                        static_cast<ql::Month>(month),
                        static_cast<ql::Year>(year));
    return h;
}

int  ql_date_year (const QlDateHandle& h) { return h->date.year(); }
int  ql_date_month(const QlDateHandle& h) { return static_cast<int>(h->date.month()); }
int  ql_date_day  (const QlDateHandle& h) { return static_cast<int>(h->date.dayOfMonth()); }

// ── Context ───────────────────────────────────────────────────────────────

std::unique_ptr<QlContextHandle> ql_context_new() {
    auto ctx = std::make_unique<QlContextHandle>();
    ctx->evaluation_date = ql::Date::todaysDate();
    ql::Settings::instance().evaluationDate() = ctx->evaluation_date;
    return ctx;
}

void ql_context_set_date(QlContextHandle& ctx, const QlDateHandle& d) {
    ctx.evaluation_date = d.date;
    ql::Settings::instance().evaluationDate() = d.date;
}

// ── Quote ─────────────────────────────────────────────────────────────────

std::unique_ptr<QlQuoteHandle> ql_quote_new(double value) {
    auto h = std::make_unique<QlQuoteHandle>();
    h->quote = std::make_shared<ql::SimpleQuote>(value);
    return h;
}

double ql_quote_value(const QlQuoteHandle& h) {
    return h->quote->value();
}

// ── Flat forward yield term structure ─────────────────────────────────────

std::unique_ptr<QlYtsHandle> ql_flat_forward(
    double rate,
    int day_count,    // 0=Act360, 1=Act365f, 2=30/360, 3=ActActISDA
    int compounding,  // 0=Simple, 1=Compounded, 2=Continuous
    int frequency     // 0=NoFrequency..7=Daily
) {
    auto h = std::make_unique<QlYtsHandle>();

    ql::DayCounter dc;
    switch (day_count) {
        case 0: dc = ql::Actual360();       break;
        case 1: dc = ql::Actual365Fixed();  break;
        case 2: dc = ql::Thirty360(ql::Thirty360::BondBasis); break;
        case 3: dc = ql::ActualActual(ql::ActualActual::ISDA); break;
        default: dc = ql::Actual365Fixed(); break;
    }

    ql::Compounding comp;
    switch (compounding) {
        case 0: comp = ql::Simple;           break;
        case 1: comp = ql::Compounded;       break;
        case 2: comp = ql::Continuous;       break;
        default: comp = ql::Continuous;      break;
    }

    ql::Frequency freq;
    switch (frequency) {
        case 0: freq = ql::NoFrequency;  break;
        case 1: freq = ql::Annual;       break;
        case 2: freq = ql::Semiannual;   break;
        case 3: freq = ql::Quarterly;    break;
        case 4: freq = ql::Monthly;      break;
        case 7: freq = ql::Daily;        break;
        default: freq = ql::Annual;      break;
    }

    h->yts = std::make_shared<ql::FlatForward>(
        0, ql::Calendar(), ql::QuoteHandle(ql::ext::shared_ptr<ql::Quote>()),
        dc, comp, freq);
    // Reconstruct with rate directly.
    auto quote = std::make_shared<ql::SimpleQuote>(rate);
    h->yts = std::make_shared<ql::FlatForward>(
        0, ql::Calendar(),
        ql::Handle<ql::SimpleQuote>(quote),
        dc, comp, freq);

    return h;
}

// ── Black constant vol surface ────────────────────────────────────────────

std::unique_ptr<QlVtsHandle> ql_black_constant_vol(
    double volatility,
    int day_count,
    int calendar
) {
    auto h = std::make_unique<QlVtsHandle>();

    ql::DayCounter dc;
    switch (day_count) {
        case 0: dc = ql::Actual360();       break;
        case 1: dc = ql::Actual365Fixed();  break;
        case 2: dc = ql::Thirty360(ql::Thirty360::BondBasis); break;
        case 3: dc = ql::ActualActual(ql::ActualActual::ISDA); break;
        default: dc = ql::Actual365Fixed(); break;
    }

    ql::Calendar cal;
    switch (calendar) {
        case 0: cal = ql::UnitedStates(ql::UnitedStates::Settlement); break;
        case 1: cal = ql::UnitedKingdom();   break;
        case 2: cal = ql::Russia();          break;
        case 3: cal = ql::TARGET();          break;
        default: cal = ql::NullCalendar();   break;
    }

    auto quote = std::make_shared<ql::SimpleQuote>(volatility);
    h->vts = std::make_shared<ql::BlackConstantVol>(
        0, cal, ql::Handle<ql::SimpleQuote>(quote), dc);

    return h;
}

// ── European option pricer ────────────────────────────────────────────────

struct QlEuropeanResult {
    double npv;
    double delta;
    double gamma;
    double vega;
    double theta;
    double rho;
};

QlEuropeanResult ql_price_european(
    int option_type,  // 0=Call, 1=Put
    double spot,
    double strike,
    double dividend_yield,
    const QlYtsHandle& yts,
    const QlVtsHandle& vts
) {
    ql::Option::Type type = (option_type == 0)
        ? ql::Option::Call
        : ql::Option::Put;

    auto spot_handle = ql::Handle<ql::Quote>(
        std::make_shared<ql::SimpleQuote>(spot));

    auto q_ts = ql::Handle<ql::YieldTermStructure>(
        std::make_shared<ql::FlatForward>(
            0, ql::Calendar(),
            ql::Handle<ql::SimpleQuote>(
                std::make_shared<ql::SimpleQuote>(dividend_yield)),
            ql::Actual365Fixed(), ql::Continuous));

    ql::BlackScholesMertonProcess process(
        spot_handle, q_ts, yts.yts, vts.vts);

    auto payoff = std::make_shared<ql::PlainVanillaPayoff>(type, strike);
    // Use the latest evaluation date from the yts reference date.
    auto exercise_date = yts.yts->referenceDate() + ql::Period(1, ql::Years);
    // For a proper implementation, maturity_date would be passed in.
    // Here we use 1 year as default from valuation date.
    auto exercise = std::make_shared<ql::EuropeanExercise>(exercise_date);

    ql::VanillaOption option(payoff, exercise);
    option.setPricingEngine(
        std::make_shared<ql::AnalyticEuropeanEngine>(process));

    QlEuropeanResult result{};
    result.npv   = option.NPV();
    result.delta  = option.delta();
    result.gamma  = option.gamma();
    result.vega   = option.vega();
    result.theta  = option.theta();
    result.rho    = option.rho();

    return result;
}
