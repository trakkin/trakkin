use std::{collections::BTreeMap, fmt};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Statement {
    pub left: Selection,
    pub operator: Operator,
    pub right: Selection,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Operator {
    Equals,
    Implies,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Selection {
    pub reference: String,
    pub selector: Option<Selector>,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Selector {
    pub target: String,
    pub predicates: BTreeMap<String, Value>,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Value {
    Scalar(u32),
    Range { lower: u32, upper: Option<u32> },
}

impl Selection {
    pub fn whole(reference: impl Into<String>) -> Self {
        Self {
            reference: reference.into(),
            selector: None,
        }
    }

    pub fn position(reference: impl Into<String>, axis: &str, position: u32) -> Self {
        let predicates = BTreeMap::from([(axis.to_owned(), Value::Scalar(position))]);
        Self {
            reference: reference.into(),
            selector: Some(Selector {
                target: axis.to_owned(),
                predicates,
            }),
        }
    }

    // The position on an axis that has no other coordinates, such as `episode(episode=3)`.
    pub fn position_on(&self, axis: &str) -> Option<u32> {
        let selector = self.selector.as_ref()?;
        match selector.predicates.first_key_value()? {
            (name, Value::Scalar(position))
                if selector.target == axis && name == axis && selector.predicates.len() == 1 =>
            {
                Some(*position)
            }
            _ => None,
        }
    }

    pub fn range(&self) -> Option<(u32, Option<u32>)> {
        self.selector
            .iter()
            .flat_map(|selector| selector.predicates.values())
            .find_map(|value| match *value {
                Value::Scalar(_) => None,
                Value::Range { lower, upper } => Some((lower, upper)),
            })
    }
}

impl fmt::Display for Selection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.reference)?;
        let Some(selector) = &self.selector else {
            return Ok(());
        };
        write!(f, " :: {}(", selector.target)?;
        for (index, (name, value)) in selector.predicates.iter().enumerate() {
            let separator = if index == 0 { "" } else { ", " };
            write!(f, "{separator}{name}={value}")?;
        }
        f.write_str(")")
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Scalar(value) => write!(f, "{value}"),
            Self::Range { lower, upper } => {
                write!(f, "{lower}..")?;
                upper.iter().try_for_each(|upper| write!(f, "{upper}"))
            }
        }
    }
}
