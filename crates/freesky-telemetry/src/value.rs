//! What a measurement can say.

use freesky_api::telemetry::ModelName;
use serde_json::json;

/// The only text here is written in the source of FreeSky, except for the names of public models, which have a
/// type of their own. Whatever else comes from the user, their screen, a file or a server is not `'static`, so it
/// does not fit in, and the compiler says so.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Value {
    Word(&'static str),
    Words(Vec<&'static str>),
    Count(u64),
    Number(f64),
    Flag(bool),
    Version(u8, Option<u8>),
    Model(ModelName),
    Counts(Vec<(&'static str, u64)>),
}

pub(crate) type Attributes = Vec<(&'static str, Value)>;

/// Two decimals say enough about everything measured here.
pub(crate) fn rounded(number: f64) -> Value {
    Value::Number((number * 100.0).round() / 100.0)
}

fn version(major: u8, minor: Option<u8>) -> String {
    minor.map_or(major.to_string(), |minor| format!("{major}.{minor}"))
}

impl Value {
    pub fn plain(&self) -> serde_json::Value {
        match self {
            Self::Word(word) => json!(word),
            Self::Words(words) => json!(words),
            Self::Count(count) => json!(count),
            Self::Number(number) => json!(number),
            Self::Flag(flag) => json!(flag),
            Self::Version(major, minor) => json!(version(*major, *minor)),
            Self::Model(name) => json!(name.as_str()),
            Self::Counts(counts) => counts.iter().map(|(name, count)| (name.to_string(), json!(count))).collect(),
        }
    }

    /// The `AnyValue` of OpenTelemetry. Its JSON writes whole numbers as text.
    pub fn any(&self) -> serde_json::Value {
        match self {
            Self::Word(word) => json!({"stringValue": word}),
            Self::Words(words) => {
                json!({"arrayValue": {"values": words.iter().map(|word| json!({"stringValue": word})).collect::<Vec<_>>()}})
            }
            Self::Count(count) => json!({"intValue": count.to_string()}),
            Self::Number(number) => json!({"doubleValue": number}),
            Self::Flag(flag) => json!({"boolValue": flag}),
            Self::Version(major, minor) => json!({"stringValue": version(*major, *minor)}),
            Self::Model(name) => json!({"stringValue": name.as_str()}),
            Self::Counts(counts) => {
                let counts = counts.iter().map(|(name, count)| (*name, Self::Count(*count))).collect();
                json!({"kvlistValue": {"values": any(&counts)}})
            }
        }
    }
}

pub(crate) fn any(attributes: &Attributes) -> serde_json::Value {
    attributes.iter().map(|(key, value)| json!({"key": key, "value": value.any()})).collect()
}
