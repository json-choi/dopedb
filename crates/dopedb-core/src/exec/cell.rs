//! One value of a result, close to how the database itself writes it.

use std::borrow::Cow;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Column {
    pub name: String,
    /// The type as the database names it, in lower case. Empty when it is unknown.
    pub type_name: String,
}

impl Column {
    pub(super) fn new(name: &str, type_name: &str) -> Self {
        Self {
            name: name.to_owned(),
            // Drivers use these for "no type" and "a type without a name".
            type_name: match type_name {
                "NULL" | "?" => String::new(),
                other => other.to_lowercase(),
            },
        }
    }

    /// Numbers line up on the right.
    pub fn is_number(&self) -> bool {
        let name = self.type_name.as_str();
        [
            "int", "float", "double", "decimal", "numeric", "real", "money",
        ]
        .iter()
        .any(|number| name.contains(number))
            && !["interval", "point", "range", "[]"]
                .iter()
                .any(|other| name.contains(other))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Cell {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    /// Everything without a type of its own here: text, exact decimals, dates, arrays.
    Text(String),
    /// The database's own JSON text.
    Json(String),
    Bytes(Vec<u8>),
}

impl Cell {
    /// The value as text to show, copy or export. `NULL` has none.
    pub fn text(&self) -> Option<Cow<'_, str>> {
        match self {
            Self::Null => None,
            Self::Bool(value) => Some(if *value { "true" } else { "false" }.into()),
            Self::Int(value) => Some(value.to_string().into()),
            Self::Float(value) => Some(float_text(*value).into()),
            Self::Text(value) | Self::Json(value) => Some(value.as_str().into()),
            Self::Bytes(value) => Some(format!("0x{}", hex::encode_upper(value)).into()),
        }
    }

    /// Roughly how much memory the value takes.
    pub(super) fn size(&self) -> usize {
        std::mem::size_of::<Self>()
            + match self {
                Self::Text(value) | Self::Json(value) => value.len(),
                Self::Bytes(value) => value.len(),
                _ => 0,
            }
    }

    /// A number the database wrote as text. JSON-like notation keeps `1e300` short.
    pub(super) fn number(text: &str) -> Self {
        match text.parse::<f64>() {
            Ok(value) if value.is_finite() => Self::Float(value),
            _ => Self::Text(text.to_owned()),
        }
    }

    pub(super) fn float(value: f64) -> Self {
        if value.is_finite() {
            Self::Float(value)
        } else {
            Self::Text(value.to_string())
        }
    }

    pub(super) fn int(text: &str) -> Self {
        text.parse()
            .map_or_else(|_| Self::Text(text.to_owned()), Self::Int)
    }
}

fn float_text(value: f64) -> String {
    serde_json::Number::from_f64(value)
        .map_or_else(|| value.to_string(), |number| number.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_told_from_types_that_only_sound_like_them() {
        let is_number = |name| Column::new("a", name).is_number();
        for name in [
            "INT4",
            "BIGINT UNSIGNED",
            "NUMERIC",
            "DOUBLE",
            "REAL",
            "MONEY",
        ] {
            assert!(is_number(name), "{name}");
        }
        for name in ["INTERVAL", "POINT", "INT4RANGE", "INT4[]", "TEXT", "NULL"] {
            assert!(!is_number(name), "{name}");
        }
    }
}
