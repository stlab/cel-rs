//! Calculates fixed-rate, monthly loan estimates without rounding model values.
//!
//! Validate untrusted inputs with `estimate`; `payment_factor` accepts validated terms.

/// Returns monthly payment per unit principal for nonnegative finite annual percent.
///
/// - Precondition: The rate is finite and nonnegative, and `months` is positive.
pub(super) fn payment_factor(annual_percent: f64, months: u32) -> f64 {
    debug_assert!(terms_valid(annual_percent, months));
    let r = annual_percent / 1200.0;
    if r == 0.0 {
        1.0 / f64::from(months)
    } else {
        r / -(-f64::from(months) * r.ln_1p()).exp_m1()
    }
}

/// Contains representable loan values or a diagnostic, never substitute numeric defaults.
#[derive(Clone, PartialEq, Debug)]
pub(super) enum LoanEstimate {
    /// Contains full-precision values for a positive loan with valid terms.
    Valid {
        principal: f64,
        annual_percent: f64,
        months: u32,
        payment: f64,
        total: f64,
        interest: f64,
    },
    /// Explains why no estimate is available.
    Invalid(&'static str),
}

impl Default for LoanEstimate {
    /// Represents an estimate that has not been evaluated.
    fn default() -> Self {
        Self::Invalid("Enter valid loan terms.")
    }
}

/// Reports whether terms admit fixed-rate monthly payment calculation.
pub(super) fn terms_valid(annual_percent: f64, months: u32) -> bool {
    annual_percent.is_finite() && annual_percent >= 0.0 && months > 0
}

/// Reports whether an amount is finite and strictly positive.
pub(super) fn positive(value: f64) -> bool {
    value.is_finite() && value > 0.0
}

/// Returns a loan estimate or a diagnostic for invalid inputs or unrepresentable totals.
pub(super) fn estimate(
    principal: f64,
    annual_percent: f64,
    months: u32,
    payment: f64,
) -> LoanEstimate {
    if !terms_valid(annual_percent, months) {
        return LoanEstimate::Invalid("Use a finite nonnegative rate and a positive term.");
    }
    if !positive(principal) || !positive(payment) {
        return LoanEstimate::Invalid("Principal and payment must be finite and positive.");
    }
    let count = f64::from(months);
    let limit = f64::MAX / count;
    // Division can round the limit upward; the fused residual checks that boundary.
    if payment > limit || (payment == limit && payment.mul_add(count, -f64::MAX) > 0.0) {
        return LoanEstimate::Invalid("The total repayment exceeds the supported numeric range.");
    }
    let total = payment * count;
    LoanEstimate::Valid {
        principal,
        annual_percent,
        months,
        payment,
        total,
        interest: total - principal,
    }
}

/// Reports whether an estimate contains available values.
pub(super) fn is_valid(estimate: &LoanEstimate) -> bool {
    matches!(estimate, LoanEstimate::Valid { .. })
}

/// Formats two fractional digits, removing a minus sign only from rounded zero.
///
/// - Precondition: `value` is finite.
/// - Complexity: O(formatted bytes) time and space.
pub(super) fn money(value: f64) -> String {
    debug_assert!(value.is_finite());
    let text = format!("{value:.2}");
    if text == "-0.00" { "0.00".into() } else { text }
}

/// Returns a human-readable estimate or an explicit unavailable diagnostic.
///
/// - Complexity: O(formatted bytes) time and space.
pub(super) fn summary(estimate: &LoanEstimate) -> String {
    match estimate {
        LoanEstimate::Invalid(diagnostic) => format!("Unavailable: {diagnostic}"),
        LoanEstimate::Valid {
            principal,
            annual_percent,
            months,
            payment,
            total,
            interest,
        } => {
            format!(
                "Principal: ${}\nAnnual nominal rate: {annual_percent}%\nTerm: {months} months\nMonthly payment: ${}\nTotal repayment: ${}\nTotal interest: ${}\nIllustrative estimate only; excludes fees, taxes, and insurance. Not a credit approval.",
                money(*principal),
                money(*payment),
                money(*total),
                money(*interest),
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rejects domain failures and unrepresentable totals before displaying an estimate.
    #[test]
    fn estimate_rejects_invalid_terms_amounts_and_overflow() {
        for (principal, rate, months, payment) in [
            (20_000.0, -1.0, 60, 386.0),
            (20_000.0, 6.0, 0, 386.0),
            (0.0, 6.0, 60, 386.0),
            (20_000.0, 6.0, 60, -1.0),
            (f64::INFINITY, 6.0, 60, 386.0),
            (20_000.0, f64::NAN, 60, 386.0),
            (20_000.0, 6.0, 60, f64::MAX),
            (1.0, 0.0, 3, f64::MAX / 3.0),
        ] {
            let result = estimate(principal, rate, months, payment);
            assert!(matches!(result, LoanEstimate::Invalid(_)));
            assert!(summary(&result).contains("Unavailable"));
        }
    }

    /// Presents rounded money without changing accepted full-precision values.
    #[test]
    fn summary_formats_totals_and_normalizes_only_rounded_signed_zero() {
        let payment = 386.6560305885584;
        let result = estimate(20_000.0, 6.0, 60, payment);
        assert!(is_valid(&result));
        let text = summary(&result);
        assert!(text.contains("386.66"));
        assert!(text.contains("23199.36"));
        assert!(text.contains("3199.36"));
        let LoanEstimate::Valid { payment: exact, .. } = result else {
            panic!()
        };
        assert_eq!(exact, payment);
        assert_eq!(money(-0.001), "0.00");
        assert_eq!(money(-0.0), "0.00");
        assert_eq!(money(-0.01), "-0.01");
        assert!(summary(&estimate(60.0, 0.0, 60, 1.0)).contains("0.00"));
        assert!(is_valid(&estimate(1.0, 0.0, 1, f64::MAX)));
    }
}
