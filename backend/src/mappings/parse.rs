use std::{collections::BTreeMap, str::FromStr};

use super::ast::{Operator, Selection, Selector, Statement, Value};

type Result<T> = std::result::Result<T, &'static str>;

struct Cursor<'a>(&'a str);

pub fn statement(line: &str) -> Result<Statement> {
    let mut cursor = Cursor(line.trim());
    let left = cursor.selection()?;
    let operator = if cursor.eat("<=>") {
        Operator::Equals
    } else if cursor.eat("=>") {
        Operator::Implies
    } else {
        return Err("expected `<=>` or `=>`");
    };
    let right = cursor.selection()?;
    if !cursor.0.is_empty() {
        return Err("expected the end of the line");
    }
    let statement = Statement {
        left,
        operator,
        right,
    };
    align(&statement)?;
    Ok(statement)
}

impl FromStr for Selection {
    type Err = &'static str;

    fn from_str(text: &str) -> Result<Self> {
        let mut cursor = Cursor(text.trim());
        let selection = cursor.selection()?;
        if cursor.0.is_empty() {
            Ok(selection)
        } else {
            Err("expected a single selection")
        }
    }
}

impl<'a> Cursor<'a> {
    fn selection(&mut self) -> Result<Selection> {
        let reference = self.take_while(|character| !character.is_whitespace());
        if !reference
            .split_once("://")
            .is_some_and(|(namespace, path)| !namespace.is_empty() && !path.is_empty())
        {
            return Err("expected a reference such as `co.anilist://media/1`");
        }
        let selector = self.eat("::").then(|| self.selector()).transpose()?;
        Ok(Selection {
            reference: reference.to_owned(),
            selector,
        })
    }

    fn selector(&mut self) -> Result<Selector> {
        let target = self.name()?.to_owned();
        self.require("(", "expected `(` after the target")?;
        let mut predicates = BTreeMap::new();
        loop {
            let name = self.name()?.to_owned();
            self.require("=", "expected `=` after the name")?;
            if predicates.insert(name, self.value()?).is_some() {
                return Err("a name can only be used once");
            }
            if self.eat(")") {
                break;
            }
            self.require(",", "expected `,` or `)`")?;
        }
        let ranges = predicates
            .values()
            .filter(|value| matches!(value, Value::Range { .. }));
        if ranges.count() > 1 {
            return Err("only one value can be a range");
        }
        Ok(Selector { target, predicates })
    }

    fn value(&mut self) -> Result<Value> {
        let lower = self.number()?;
        if !self.eat("..") {
            return Ok(Value::Scalar(lower));
        }
        let open = !self
            .0
            .starts_with(|character: char| character.is_ascii_digit());
        let upper = if open { None } else { Some(self.number()?) };
        if upper.is_some_and(|upper| upper < lower) {
            return Err("a range must end after it starts");
        }
        Ok(Value::Range { lower, upper })
    }

    fn name(&mut self) -> Result<&'a str> {
        match self.take_while(|character| character.is_ascii_alphanumeric() || character == '_') {
            "" => Err("expected a name such as `episode`"),
            name => Ok(name),
        }
    }

    fn number(&mut self) -> Result<u32> {
        self.take_while(|character| character.is_ascii_digit())
            .parse()
            .map_err(|_| "expected a number")
    }

    fn take_while(&mut self, test: impl Fn(char) -> bool) -> &'a str {
        let end = self.0.find(|character| !test(character));
        let (token, rest) = self.0.split_at(end.unwrap_or(self.0.len()));
        self.0 = rest.trim_start();
        token
    }

    fn eat(&mut self, token: &str) -> bool {
        let rest = self.0.strip_prefix(token).map(str::trim_start);
        self.0 = rest.unwrap_or(self.0);
        rest.is_some()
    }

    fn require(&mut self, token: &str, message: &'static str) -> Result<()> {
        self.eat(token).then_some(()).ok_or(message)
    }
}

fn align(statement: &Statement) -> Result<()> {
    let length = |(lower, upper): (u32, Option<u32>)| upper.map(|upper| upper - lower);
    match (statement.left.range(), statement.right.range()) {
        (None, None) => Ok(()),
        (Some(left), Some(right)) if length(left) == length(right) => Ok(()),
        _ => Err("both sides must cover the same number of positions"),
    }
}
