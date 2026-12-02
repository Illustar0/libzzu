use rust_decimal::Decimal;
use serde::{Deserialize, Deserializer, de};
use serde_json::Value;

use crate::{Error, Result};

fn parse_decimal_value<E: de::Error>(value: Value) -> std::result::Result<Decimal, E> {
    let text = match value {
        Value::String(text) => text,
        Value::Number(number) => number.to_string(),
        _ => return Err(E::custom("金额必须为十进制数字或字符串")),
    };
    let text = text.trim();
    match text.split_once(['e', 'E']) {
        Some((base, _)) => {
            Decimal::from_str_exact(base).and_then(|_| Decimal::from_scientific(text))
        }
        None => Decimal::from_str_exact(text),
    }
    .map_err(E::custom)
}

pub(crate) fn deserialize_decimal<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<Decimal, D::Error> {
    parse_decimal_value(Value::deserialize(deserializer)?)
}

pub(crate) fn deserialize_optional_decimal<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<Option<Decimal>, D::Error> {
    match Value::deserialize(deserializer)? {
        Value::Null => Ok(None),
        value => parse_decimal_value(value).map(Some),
    }
}

pub(crate) fn deserialize_decimal_vec<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<Vec<Decimal>, D::Error> {
    Vec::<Value>::deserialize(deserializer)?
        .into_iter()
        .map(parse_decimal_value)
        .collect()
}

/// 校验充值金额（单位：元）大于 0 且有效小数位不超过 2 位，返回去除尾随零后的规范值。
pub(crate) fn validate_recharge_amount(amount: Decimal) -> Result<Decimal> {
    let normalized = amount.normalize();
    if normalized <= Decimal::ZERO || normalized.scale() > 2 {
        return Err(Error::invalid_input(
            "充值金额必须大于 0 元且最多保留两位小数".into(),
        ));
    }
    Ok(normalized)
}

/// 将大于 0 且有效小数位不超过 2 位的金额（单位：元）精确换算为整数分；不满足条件时返回 `None`。
pub(crate) fn recharge_amount_fen(amount: Decimal) -> Option<u128> {
    let normalized = amount.normalize();
    if normalized <= Decimal::ZERO || normalized.scale() > 2 {
        return None;
    }
    let mantissa = u128::try_from(normalized.mantissa()).ok()?;
    let factor = 10_u128.pow(2 - normalized.scale());
    mantissa.checked_mul(factor)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_amounts_preserve_decimal_precision_and_scale() {
        assert_eq!(deserialize_optional_decimal(&Value::Null).unwrap(), None);
        assert_eq!(
            deserialize_optional_decimal(&Value::String("0.57".into()))
                .unwrap()
                .unwrap()
                .to_string(),
            "0.57"
        );
        assert!(deserialize_optional_decimal(&Value::String(String::new())).is_err());

        for (json, expected) in [
            ("90071992547409.93", "90071992547409.93"),
            ("\"90071992547409.93\"", "90071992547409.93"),
            ("9.007199254740993e13", "90071992547409.93"),
            ("\"12.3400\"", "12.3400"),
            ("-0.01", "-0.01"),
            ("0.001", "0.001"),
            ("1e-28", "0.0000000000000000000000000001"),
            (
                "79228162514264337593543950335",
                "79228162514264337593543950335",
            ),
        ] {
            let value: Value = serde_json::from_str(json).unwrap();
            let amount = deserialize_decimal(&value).unwrap();
            assert_eq!(amount.to_string(), expected, "{json}");
            assert_eq!(
                serde_json::to_string(&amount).unwrap(),
                format!("\"{expected}\"")
            );
        }
    }

    #[test]
    fn json_amounts_reject_rounding_overflow_and_invalid_types() {
        for json in [
            "true",
            "null",
            "{}",
            "[]",
            "\"\"",
            "\"NaN\"",
            "\"Infinity\"",
            "1e-29",
            "1.00000000000000000000000000001",
            "1.00000000000000000000000000001e0",
            "79228162514264337593543950336",
            "-79228162514264337593543950336",
            "1e1000000000",
        ] {
            let value: Value = serde_json::from_str(json).unwrap();
            assert!(deserialize_decimal(&value).is_err(), "{json}");
        }
    }

    #[test]
    fn recharge_amount_validation_enforces_positive_two_decimal_places_and_exact_fen() {
        for (input, expected_text, expected_fen) in [
            ("0.01", "0.01", 1_u128),
            ("0.1", "0.1", 10),
            ("0.10", "0.1", 10),
            ("10", "10", 1000),
            ("10.00", "10", 1000),
            ("10.50", "10.5", 1050),
            ("10.500", "10.5", 1050),
            ("10.25", "10.25", 1025),
            ("10.2500", "10.25", 1025),
        ] {
            let amount = Decimal::from_str_exact(input).unwrap();
            let normalized = validate_recharge_amount(amount).unwrap();
            assert_eq!(normalized.to_string(), expected_text, "{input}");
            assert_eq!(recharge_amount_fen(amount), Some(expected_fen), "{input}");
        }
        assert_eq!(
            recharge_amount_fen(Decimal::MAX),
            Some(7_922_816_251_426_433_759_354_395_033_500_u128)
        );

        for invalid in [
            "0", "-0", "-0.00", "-0.01", "-10", "0.001", "1.234", "10.005", "0.0001",
        ] {
            let amount = Decimal::from_str_exact(invalid).unwrap();
            assert!(
                validate_recharge_amount(amount)
                    .unwrap_err()
                    .is_invalid_input(),
                "{invalid}"
            );
            assert_eq!(recharge_amount_fen(amount), None, "{invalid}");
        }
    }
}
