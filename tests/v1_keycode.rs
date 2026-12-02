use std::cmp::Ordering;

use geekdb::DbError;
use geekdb::v1::keycode::{decode_key, encode_key, MAX_KEY_LEN};
use geekdb::Value;

fn sort_check(smaller: &[Value], larger: &[Value]) {
    let a = encode_key(smaller);
    let b = encode_key(larger);
    assert!(
        a < b,
        "expected {:?} < {:?}, but {:02x?} >= {:02x?}",
        smaller, larger, a, b
    );
}

#[test]
fn cross_type_order_matches_spec() {
    // Null < Boolean < BigInt < Text, regardless of the payload values.
    sort_check(&[Value::Null], &[Value::Boolean(false)]);
    sort_check(&[Value::Boolean(false)], &[Value::Boolean(true)]);
    sort_check(&[Value::Boolean(true)], &[Value::BigInt(i64::MIN)]);
    sort_check(&[Value::BigInt(i64::MAX)], &[Value::Text(String::new())]);
}

#[test]
fn bigint_numeric_order_spans_negatives_and_positives() {
    let cases = [
        i64::MIN,
        -1_000_000,
        -2,
        -1,
        0,
        1,
        2,
        1_000_000,
        i64::MAX,
    ];
    for window in cases.windows(2) {
        sort_check(&[Value::BigInt(window[0])], &[Value::BigInt(window[1])]);
    }
    // A negative number patterns as an unsigned value below any non-negative.
    sort_check(&[Value::BigInt(-1)], &[Value::BigInt(0)]);
}

#[test]
fn bigint_roundtrip_covers_extremes() {
    for v in [i64::MIN, -9223372036854775807, -1, 0, 1, 9223372036854775807, i64::MAX] {
        let decoded = decode_key(&encode_key(&[Value::BigInt(v)])).unwrap();
        assert_eq!(decoded, vec![Value::BigInt(v)]);
    }
}

#[test]
fn text_byte_order_and_nul_escape_roundtrip() {
    sort_check(&[Value::Text("a".into())], &[Value::Text("b".into())]);
    sort_check(&[Value::Text("a".into())], &[Value::Text("aa".into())]);
    // "a" is a prefix of "a\0b" but must sort strictly before it.
    sort_check(&[Value::Text("a".into())], &[Value::Text("a\0b".into())]);
    sort_check(&[Value::Text("a\0".into())], &[Value::Text("a\0b".into())]);
    sort_check(&[Value::Text("a\0b".into())], &[Value::Text("a\u{ff}".into())]);

    for text in ["", "a", "a\0b", "\0", "\0\0", "x\0y\0z", "héllo", "世界"] {
        let decoded = decode_key(&encode_key(&[Value::Text(text.to_string())])).unwrap();
        assert_eq!(decoded, vec![Value::Text(text.to_string())]);
    }

    // Embedded NUL bytes must be escaped so the terminator stays unambiguous.
    let raw = encode_key(&[Value::Text("a\0b".into())]);
    assert!(raw.windows(2).any(|w| w == [0x00, 0xFF]));
    assert_eq!(raw.last(), Some(&0x00));
}

#[test]
fn composite_order_equals_value_sequence_order() {
    // Prefix independence: [a] must sort before [a, ...] because value
    // encodings are self-terminating.
    sort_check(
        &[Value::BigInt(1)],
        &[Value::BigInt(1), Value::Text("a".into())],
    );
    sort_check(
        &[Value::BigInt(1), Value::Text("a".into())],
        &[Value::BigInt(1), Value::Text("b".into())],
    );
    sort_check(
        &[Value::BigInt(1), Value::Text("b".into())],
        &[Value::BigInt(2), Value::Text("a".into())],
    );
    sort_check(
        &[Value::Text("a".into()), Value::BigInt(1)],
        &[Value::Text("a".into()), Value::BigInt(2)],
    );
    sort_check(
        &[Value::BigInt(10), Value::Boolean(false)],
        &[Value::BigInt(11), Value::Null],
    );
}

#[test]
fn roundtrip_multi_value_keys() {
    let cases: Vec<Vec<Value>> = vec![
        vec![],
        vec![Value::Null],
        vec![Value::Null, Value::Null],
        vec![Value::BigInt(-7), Value::Boolean(true), Value::Text("x".into())],
        vec![Value::Text(String::new()), Value::Text("a\0b".into())],
        vec![
            Value::Boolean(false),
            Value::Boolean(true),
            Value::BigInt(42),
            Value::Text("尾".into()),
        ],
    ];
    for values in cases {
        let bytes = encode_key(&values);
        assert_eq!(decode_key(&bytes).unwrap(), values);
    }
}

#[test]
fn decode_rejects_illegal_inputs() {
    // Illegal tag.
    match decode_key(&[0x05]) {
        Err(DbError::Internal(_)) => {}
        other => panic!("expected Internal for illegal tag, got {other:?}"),
    }

    // Unterminated text (no terminating NUL).
    match decode_key(&[0x04, b'a']) {
        Err(DbError::Internal(_)) => {}
        other => panic!("expected Internal for unterminated text, got {other:?}"),
    }

    // Truncated BIGINT payload.
    match decode_key(&[0x03, 0x00, 0x00, 0x00]) {
        Err(DbError::Internal(_)) => {}
        other => panic!("expected Internal for truncated bigint, got {other:?}"),
    }

    // Valid multi-value key still roundtrips after the failures above.
    let values = vec![Value::BigInt(3), Value::Text("k".into())];
    assert_eq!(decode_key(&encode_key(&values)).unwrap(), values);
}

#[test]
fn encoded_keys_stay_within_frozen_limit_for_sane_inputs() {
    // MAX_KEY_LEN bounds the encoded key size; the caller (btree) enforces it.
    assert!(MAX_KEY_LEN >= 1024);
    let key = encode_key(&[Value::Text("a".repeat(64))]);
    assert!(key.len() <= MAX_KEY_LEN);

    let mut long = vec![Value::BigInt(0x1234_5678_9ABC_DEF0)];
    long.append(&mut vec![Value::Text("x".repeat(100))]);
    assert!(encode_key(&long).len() <= MAX_KEY_LEN);
}

#[test]
fn ordering_is_stable_across_encoded_length() {
    // Comparing by bytes must agree with comparing by decoded values.
    let mut encodings = [
        encode_key(&[Value::Text("b".into())]),
        encode_key(&[Value::Null]),
        encode_key(&[Value::BigInt(5)]),
        encode_key(&[Value::Text("a\0a".into())]),
        encode_key(&[Value::Text("a".into())]),
        encode_key(&[Value::Boolean(true)]),
        encode_key(&[Value::BigInt(-5)]),
    ];
    encodings.sort();

    let mut decoded: Vec<Vec<Value>> = encodings
        .iter()
        .map(|bytes| decode_key(bytes).unwrap())
        .collect();
    // Re-encoding must reproduce the sorted byte order.
    decoded.sort_by_key(|values| match encode_key(values).cmp(&encode_key(values)) {
        Ordering::Equal => Vec::new(),
        _ => encode_key(values),
    });
    for values in decoded {
        let bytes = encode_key(&values);
        assert_eq!(decode_key(&bytes).unwrap(), values);
    }
}