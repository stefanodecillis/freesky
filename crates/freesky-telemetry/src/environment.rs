//! What the environment decides over the settings, for people who start FreeSky from a shell or manage
//! computers for others.

use std::collections::BTreeMap;

use freesky_api::{config::UsageLevel, telemetry::Signal};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Environment {
    pub(crate) usage: Option<UsageLevel>,
    /// Where these signals go, whatever the settings say. Empty for nowhere.
    pub(crate) receivers: BTreeMap<Signal, String>,
    /// For a receiver that wants to know who sends. Settings are not kept in a safe place, so they have none.
    pub(crate) headers: Vec<(String, String)>,
    /// What the user wants to tell their computers apart by. Goes only to their own receiver.
    pub(crate) attributes: Vec<(String, String)>,
    pub(crate) usage_host: Option<String>,
}

impl Environment {
    pub fn read() -> Self {
        Self::from(|name| std::env::var(name).ok())
    }

    pub fn from(get: impl Fn(&str) -> Option<String>) -> Self {
        let get = |name: &str| get(name).map(|value| value.trim().to_string()).filter(|value| !value.is_empty());
        let is_on = |name: &str| get(name).is_some_and(|value| !matches!(value.to_lowercase().as_str(), "0" | "false"));
        let usage = if is_on("DO_NOT_TRACK") {
            Some(UsageLevel::Off)
        } else if let Some(level) = get("FREESKY_TELEMETRY") {
            // A word nobody knows is a wish that was not understood, and most likely one for less.
            let known = |known: &&UsageLevel| known.name() == level.to_lowercase();
            Some(UsageLevel::ALL.iter().find(known).copied().unwrap_or(UsageLevel::Off))
        } else {
            // Tests are not people who use FreeSky.
            is_on("CI").then_some(UsageLevel::Off)
        };
        let disabled = get("OTEL_SDK_DISABLED").is_some_and(|value| value.eq_ignore_ascii_case("true"));
        let receiver = |signal: &Signal| {
            let name = signal.name().to_uppercase();
            let none = get(&format!("OTEL_{name}_EXPORTER")).is_some_and(|value| value.eq_ignore_ascii_case("none"));
            if disabled || none {
                return Some((*signal, String::new()));
            }
            // The general one says where `/v1/traces` and the others begin.
            let general = || {
                let base = get("OTEL_EXPORTER_OTLP_ENDPOINT")?;
                Some(format!("{}/v1/{}", base.trim_end_matches('/'), signal.name()))
            };
            Some((*signal, get(&format!("OTEL_EXPORTER_OTLP_{name}_ENDPOINT")).or_else(general)?))
        };
        Self {
            usage,
            receivers: Signal::ALL.iter().filter_map(receiver).collect(),
            headers: pairs(get("OTEL_EXPORTER_OTLP_HEADERS")),
            attributes: pairs(get("OTEL_RESOURCE_ATTRIBUTES")),
            usage_host: get("FREESKY_USAGE_HOST"),
        }
    }
}

/// `key=value,other=value`, with `%2C` and the like in the values.
fn pairs(text: Option<String>) -> Vec<(String, String)> {
    let text = text.unwrap_or_default();
    text.split(',')
        .filter_map(|pair| pair.split_once('='))
        .map(|(key, value)| (key.trim().to_string(), decoded(value.trim())))
        .filter(|(key, _)| !key.is_empty())
        .collect()
}

fn decoded(text: &str) -> String {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let Some((&first, after)) = rest.split_first() {
        let hex = after.get(..2).and_then(|hex| std::str::from_utf8(hex).ok());
        match hex.and_then(|hex| u8::from_str_radix(hex, 16).ok()) {
            Some(byte) if first == b'%' => {
                bytes.push(byte);
                rest = &after[2..];
            }
            _ => {
                bytes.push(first);
                rest = after;
            }
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(set: &[(&str, &str)]) -> Environment {
        Environment::from(|name| set.iter().find(|(known, _)| *known == name).map(|(_, value)| value.to_string()))
    }

    #[test]
    fn whoever_does_not_want_to_be_tracked_is_not() {
        let usage = |set: &[(&str, &str)]| with(set).usage;
        assert_eq!(usage(&[]), None);
        assert_eq!(usage(&[("DO_NOT_TRACK", "1"), ("FREESKY_TELEMETRY", "full")]), Some(UsageLevel::Off));
        assert_eq!(usage(&[("DO_NOT_TRACK", "0")]), None);
        assert_eq!(usage(&[("FREESKY_TELEMETRY", "Full")]), Some(UsageLevel::Full));
        assert_eq!(usage(&[("FREESKY_TELEMETRY", "no")]), Some(UsageLevel::Off));
        assert_eq!(usage(&[("CI", "true")]), Some(UsageLevel::Off));
        assert_eq!(usage(&[("CI", "true"), ("FREESKY_TELEMETRY", "minimal")]), Some(UsageLevel::Minimal));
    }

    #[test]
    fn the_usual_names_of_opentelemetry_are_understood() {
        let environment = with(&[
            ("OTEL_EXPORTER_OTLP_ENDPOINT", " https://otel.example:4318 "),
            ("OTEL_EXPORTER_OTLP_HEADERS", "Authorization=Basic%20YTpi, x-team = 7,,broken"),
            ("OTEL_RESOURCE_ATTRIBUTES", "host.name=desk,note=100%"),
            ("OTEL_EXPORTER_OTLP_LOGS_ENDPOINT", "http://logs.example/in"),
            ("OTEL_METRICS_EXPORTER", "none"),
        ]);
        let receivers: Vec<_> = environment.receivers.values().map(String::as_str).collect();
        assert_eq!(receivers, ["https://otel.example:4318/v1/traces", "", "http://logs.example/in"]);
        let pair = |key: &str, value: &str| (key.to_string(), value.to_string());
        assert_eq!(environment.headers, [pair("Authorization", "Basic YTpi"), pair("x-team", "7")]);
        assert_eq!(environment.attributes, [pair("host.name", "desk"), pair("note", "100%")]);
        let disabled = with(&[("OTEL_SDK_DISABLED", "TRUE"), ("OTEL_EXPORTER_OTLP_ENDPOINT", "http://x")]).receivers;
        assert!(disabled.len() == 3 && disabled.values().all(String::is_empty));
        assert!(with(&[]).receivers.is_empty(), "Then the settings say it");
    }
}
