//! Backward-compatible parameter decoding without silently discarding errors.
use anyhow::{ensure, Context, Result};
use serde::{de::DeserializeOwned, Serialize};
use serde_json::Value;

/// Fill missing fields from the strategy's actual Default implementation.
/// Explicit values, including null and invalid types, are never replaced.
pub fn decode_params<T: Default + Serialize + DeserializeOwned>(input: &Value) -> Result<T> {
    ensure!(
        input.is_object(),
        "Strategy parameters must be a JSON object"
    );
    let mut merged = serde_json::to_value(T::default())?;
    merge(&mut merged, input);
    serde_json::from_value(merged).context("Invalid strategy parameters")
}

fn merge(target: &mut Value, source: &Value) {
    if let (Some(to), Some(from)) = (target.as_object_mut(), source.as_object()) {
        for (key, value) in from {
            if let Some(existing) = to.get_mut(key) {
                merge(existing, value);
            } else {
                to.insert(key.clone(), value.clone());
            }
        }
    } else {
        *target = source.clone();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ThreePlusTwoParams;
    #[test]
    fn missing_fields_keep_real_defaults_and_nested_overrides() {
        let p: ThreePlusTwoParams =
            decode_params(&serde_json::json!({"feed_rate":321., "spring_pass":{"enabled":true}}))
                .unwrap();
        assert_eq!(p.feed_rate, 321.);
        assert_eq!(p.step_down, ThreePlusTwoParams::default().step_down);
        assert!(p.spring_pass.enabled);
        assert_eq!(p.spring_pass.feed_fraction, 0.5);
    }
    #[test]
    fn explicit_invalid_fields_are_errors() {
        for value in [
            serde_json::json!({"feed_rate":"fast"}),
            serde_json::json!({"step_down":null}),
            serde_json::json!([]),
        ] {
            assert!(decode_params::<ThreePlusTwoParams>(&value).is_err());
        }
    }
}
