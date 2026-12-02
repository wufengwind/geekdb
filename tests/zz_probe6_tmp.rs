#[path = "v1_storage_acceptance.rs"]
mod acc;

#[test]
fn json_decoder_roundtrip() {
    use acc::decode_row_blob;
    use geekdb::Value;
    let cases = [
        (r#"[{"BigInt":1},{"Text":"abc"}]"#, vec![Value::BigInt(1), Value::Text("abc".into())]),
        (r#"[{"BigInt":-5},{"Boolean":true},{"Text":""}]"#, vec![Value::BigInt(-5), Value::Boolean(true), Value::Text(String::new())]),
        (r#"[{"BigInt":7},"Null",{"Text":"a\"b\\c"}]"#, vec![Value::BigInt(7), Value::Text("Null".into()), Value::Text("a\"b\\c".into())]),
        (r#"[{"Text":"}]{"}]"#, vec![Value::Text("}]{" .into())]),
    ];
    for (src, want) in cases {
        let got = decode_row_blob(src.as_bytes()).unwrap_or_else(|e| panic!("{src}: {e}"));
        assert_eq!(got, want, "case {src}");
    }
    println!("EVIDENCE json decoder ok");
}
