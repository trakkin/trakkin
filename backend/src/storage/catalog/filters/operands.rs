use std::collections::BTreeMap;

use sift_query::{EntityMeta, Operator, ParamError, QueryLimits, RawParamFilter, RawParams};

use super::{attributes, references};

#[derive(Debug)]
pub(super) struct CatalogOperands;

enum Transform<'a> {
    Pattern {
        selector: bool,
    },
    List {
        selector: bool,
        values: Vec<&'a str>,
    },
}

fn like_pattern(input: &str) -> String {
    let mut result = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '*' => result.push('%'),
            '?' => result.push('_'),
            '%' | '_' => {
                result.push('\\');
                result.push(ch);
            }
            '\\' => match chars.next_if(|next| matches!(next, '*' | '?' | '\\')) {
                Some(literal @ ('*' | '?')) => result.push(literal),
                _ => result.push_str(r"\\"),
            },
            _ => result.push(ch),
        }
    }
    result
}

impl RawParamFilter for CatalogOperands {
    fn filter(
        &self,
        entity: &'static EntityMeta,
        input: &RawParams,
    ) -> Result<RawParams, ParamError> {
        self.filter_with_limits(entity, input, &QueryLimits::default())
    }

    fn filter_with_limits(
        &self,
        _: &'static EntityMeta,
        input: &RawParams,
        limits: &QueryLimits,
    ) -> Result<RawParams, ParamError> {
        let mut transforms: BTreeMap<_, _> = input
            .entries()
            .iter()
            .filter_map(|(key, op)| Some((key.strip_suffix("-op")?, Transform::for_operator(op)?)))
            .collect();
        if transforms.is_empty() {
            return Ok(input.clone());
        }

        let mut entries = Vec::with_capacity(input.len());
        for (key, value) in input.entries() {
            if let Some((base, index)) = key.rsplit_once('-')
                && index.bytes().all(|b| b.is_ascii_digit())
                && transforms.contains_key(base)
            {
                return Err(ParamError::InvalidName(key.clone()));
            }
            match transforms.get_mut(key.as_str()) {
                Some(Transform::Pattern { selector }) => {
                    let value = if std::mem::take(selector) {
                        value.clone()
                    } else {
                        like_pattern(value)
                    };
                    entries.push((key.clone(), value));
                }
                Some(Transform::List { values, .. }) => values.push(value.as_str()),
                None => entries.push((key.clone(), value.clone())),
            }
        }
        for (key, transform) in transforms {
            if let Transform::List { selector, values } = transform {
                let count = values.len().saturating_sub(usize::from(selector));
                if count > limits.max_values_per_condition {
                    return Err(ParamError::TooComplex("values per condition"));
                }
                if count == 0 || values.iter().any(|value| value.trim().is_empty()) {
                    return Err(ParamError::InvalidValue {
                        field: key.into(),
                        reason: "expected a nonempty list".into(),
                    });
                }
                entries.push((
                    key.into(),
                    serde_json::to_string(&values).expect("strings serialize"),
                ));
            }
        }
        RawParams::from_entries(entries, limits)
    }
}

impl Transform<'_> {
    fn for_operator(name: &str) -> Option<Self> {
        let attribute = attributes::operator(name);
        let custom = attribute.or_else(|| references::operator(name));
        let selector = attribute.is_some();
        match custom.or_else(|| Operator::parse(name))? {
            Operator::OrLike => Some(Self::Pattern { selector }),
            Operator::InList | Operator::NotIn if custom.is_some() => Some(Self::List {
                selector,
                values: Vec::new(),
            }),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wildcards_do_not_expose_sql_pattern_syntax() {
        assert_eq!(like_pattern("a*b?c"), "a%b_c");
        assert_eq!(like_pattern(r"100%_\*\?\\"), r"100\%\_*?\\");
        assert_eq!(like_pattern("a\\b\\"), "a\\\\b\\\\");
        assert_eq!(like_pattern("?\u{2600}*"), "_\u{2600}%");
    }
}
