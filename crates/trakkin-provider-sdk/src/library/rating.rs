use rust_decimal::{Decimal, RoundingStrategy};

use super::RatingScale;

fn decimal(value: &str) -> Option<Decimal> {
    if value.len() > 64 {
        return None;
    }
    let digits = value.strip_prefix(['-', '+']).unwrap_or(value);
    if !digits.bytes().all(|b| b.is_ascii_digit() || b == b'.')
        || !digits.bytes().any(|b| b.is_ascii_digit())
    {
        return None;
    }
    Decimal::from_str_exact(value).ok()
}

pub fn canonical_rating(value: &str) -> Option<String> {
    Some(decimal(value)?.normalize().to_string())
}

impl RatingScale {
    fn bounds(&self) -> Option<(Decimal, Decimal, Decimal)> {
        let min = decimal(&self.minimum)?;
        let max = decimal(&self.maximum)?;
        let step = decimal(&self.step)?;
        let span = max.checked_sub(min)?;
        (span > Decimal::ZERO && step > Decimal::ZERO && span.checked_rem(step)?.is_zero())
            .then_some((min, max, step))
    }

    pub fn is_valid(&self) -> bool {
        self.bounds().is_some()
    }

    pub fn convert(&self, value: &str, to: &Self) -> Option<String> {
        let value = decimal(value)?;
        let (low, high, unit) = self.bounds()?;
        if !(low..=high).contains(&value) || (self.minimum_exclusive && value == low) {
            return None;
        }
        let offset = value.checked_sub(low)?;
        if !offset.checked_rem(unit)?.is_zero() {
            return None;
        }
        let (min, max, step) = to.bounds()?;
        let steps = max.checked_sub(min)?.checked_div(step)?;
        let count = offset
            .checked_div(high.checked_sub(low)?)?
            .checked_mul(steps)?
            .round_dp_with_strategy(0, RoundingStrategy::MidpointAwayFromZero);
        if count.is_zero() && to.minimum_exclusive {
            return None;
        }
        let score = min.checked_add(count.checked_mul(step)?)?;
        (score <= max).then(|| score.normalize().to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_is_not_a_clear_and_scale_origin_is_not_the_first_score() {
        let ten = RatingScale {
            minimum: "0".into(),
            maximum: "10".into(),
            step: "0.1".into(),
            minimum_exclusive: true,
        };
        let hundred = RatingScale {
            maximum: "100".into(),
            step: "1".into(),
            ..ten.clone()
        };
        for (a, b) in [("0.1", "1"), ("8.0", "80"), ("10", "100")] {
            assert_eq!(ten.convert(a, &hundred).as_deref(), Some(b));
            assert_eq!(hundred.convert(b, &ten), canonical_rating(a));
        }
        for value in ["", "0", "0.01", "11", "-1", "1e1", "NaN", "1_0"] {
            assert!(ten.convert(value, &ten).is_none());
        }
        let zero = RatingScale {
            minimum_exclusive: false,
            ..ten.clone()
        };
        assert_eq!(zero.convert("0", &zero).as_deref(), Some("0"));
        assert_eq!(zero.convert("0", &hundred), None);
        let bad = RatingScale {
            step: "0".into(),
            ..ten.clone()
        };
        assert!(!bad.is_valid());
    }
}
