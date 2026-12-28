//! The filter language of both lists: `host:example.com status:4xx -method:GET words`.
//!
//! All parts have to hold. A dash in front turns a part around. Values may be quoted,
//! contain `*`, and for numbers start with `>` or `<`.

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum FilterError {
    #[error("There is no field “{0}”. Use one of: {1}")]
    Field(String, String),
    #[error("“{0}:” needs a value")]
    Value(String),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Filter {
    terms: Vec<Term>,
}

#[derive(Debug, Clone, PartialEq)]
struct Term {
    negated: bool,
    /// `None` searches everything.
    field: Option<String>,
    test: Test,
}

#[derive(Debug, Clone, PartialEq)]
enum Test {
    Above(f64),
    Below(f64),
    /// Lower case, with `*` for anything.
    Text(String),
}

impl Filter {
    pub fn parse(text: &str, fields: &[&str]) -> Result<Self, FilterError> {
        let terms = words(text)
            .into_iter()
            .map(|word| {
                let (negated, word) = match word.strip_prefix('-') {
                    Some(rest) if !rest.is_empty() => (true, rest),
                    _ => (false, word.as_str()),
                };
                // Only a plain word before the colon is a field, so that addresses such as
                // `2001:db8::1` and `https://…` can be searched for.
                let named = word.split_once(':').filter(|(name, rest)| {
                    name.chars().all(|c| c.is_ascii_alphabetic() || c == '_')
                        && !name.is_empty()
                        && !rest.starts_with("//")
                });
                let Some((name, value)) = named else {
                    return Ok(Term {
                        negated,
                        field: None,
                        test: Test::Text(unquote(word)),
                    });
                };
                let field = name.to_ascii_lowercase();
                if !fields.contains(&field.as_str()) {
                    return Err(FilterError::Field(field, fields.join(", ")));
                }
                let value = unquote(value);
                if value.is_empty() {
                    return Err(FilterError::Value(field));
                }
                let number = |sign| value.strip_prefix(sign).and_then(|n| n.parse().ok());
                let test = number('>')
                    .map(Test::Above)
                    .or_else(|| number('<').map(Test::Below))
                    .unwrap_or(Test::Text(value));
                Ok(Term {
                    negated,
                    field: Some(field),
                    test,
                })
            })
            .collect::<Result<_, _>>()?;
        Ok(Self { terms })
    }

    /// `value` gives the values of a field, and all searchable text for `None`.
    pub fn matches(&self, value: impl Fn(Option<&str>) -> Vec<String>) -> bool {
        self.terms.iter().all(|term| {
            let whole = term.field.is_some();
            let found = value(term.field.as_deref())
                .iter()
                .any(|actual| term.test.holds(actual, whole));
            found != term.negated
        })
    }

    pub fn is_empty(&self) -> bool {
        self.terms.is_empty()
    }
}

impl Test {
    fn holds(&self, actual: &str, field: bool) -> bool {
        let number = || actual.parse::<f64>().ok();
        match self {
            Self::Above(limit) => number().is_some_and(|n| n > *limit),
            Self::Below(limit) => number().is_some_and(|n| n < *limit),
            Self::Text(wanted) => {
                let actual = actual.to_lowercase();
                if field && number().is_some() {
                    // `4xx` stands for a class of status codes.
                    match wanted.strip_suffix("xx") {
                        Some(class) => actual.len() == 3 && actual.starts_with(class),
                        None => glob(wanted, &actual),
                    }
                } else if wanted.contains('*') {
                    glob(wanted, &actual)
                } else {
                    actual.contains(wanted.as_str())
                }
            }
        }
    }
}

/// Splits at spaces outside of quotes.
fn words(text: &str) -> Vec<String> {
    let mut words = vec![String::new()];
    let mut quoted = false;
    for c in text.chars() {
        quoted ^= c == '"';
        if c.is_whitespace() && !quoted {
            words.push(String::new());
        } else if let Some(word) = words.last_mut() {
            word.push(c);
        }
    }
    words.retain(|word| !word.is_empty());
    words
}

fn unquote(text: &str) -> String {
    text.replace('"', "").to_lowercase()
}

/// Whether `text` fits a pattern with `*` for any text. Takes linear time per star.
pub(crate) fn glob(pattern: &str, text: &str) -> bool {
    let mut parts = pattern.split('*');
    let first = parts.next().unwrap_or_default();
    let Some(mut rest) = text.strip_prefix(first) else {
        return false;
    };
    let mut parts: Vec<_> = parts.collect();
    let Some(last) = parts.pop() else {
        return rest.is_empty();
    };
    for part in parts {
        match rest.find(part) {
            Some(at) => rest = &rest[at + part.len()..],
            None => return false,
        }
    }
    rest.ends_with(last)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matches(filter: &str) -> bool {
        let filter = Filter::parse(filter, &["host", "status", "size"]).unwrap_or_default();
        filter.matches(|field| {
            vec![
                match field {
                    Some("host") => "www.Example.com",
                    Some("status") => "404",
                    Some("size") => "1500",
                    _ => "GET https://www.example.com/a b?ip=2001:db8::1",
                }
                .to_owned(),
            ]
        })
    }

    #[test]
    fn all_parts_have_to_hold() {
        for holds in [
            "",
            "host:example",
            "host:*.example.com status:4xx",
            "status:404 -host:other",
            "size:>1000 size:<2000",
            "2001:db8::1",
            "https://www",
            "\"a b\"",
            "-post",
        ] {
            assert!(matches(holds), "{holds}");
        }
        for fails in [
            "status:40",
            "status:5xx",
            "host:*.org",
            "size:>1500",
            "-get",
        ] {
            assert!(!matches(fails), "{fails}");
        }
    }

    #[test]
    fn mistakes_are_explained() {
        let error = |text| Filter::parse(text, &["host"]).map_err(|e| e.to_string());
        assert!(error("hots:a").is_err_and(|e| e.contains("Use one of: host")));
        assert!(error("host:").is_err_and(|e| e.contains("needs a value")));
    }

    #[test]
    fn patterns_match_whole_text() {
        assert!(glob("*.example.*", "a.example.com") && glob("*", "") && glob("a", "a"));
        assert!(!glob("a*b", "a") && !glob("ab*b", "ab") && !glob("a", "ab"));
    }
}
