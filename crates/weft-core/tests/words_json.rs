//! `words.json` and `asks_first.json`, which the web app reads, are the words
//! table and the acts that ask first as they are.

/// Kept beside this crate and copied into the web app.
/// `WEFT_WRITE_WORDS=1 cargo test -p weft-core --test words_json` writes both again.
#[test]
fn what_the_web_app_reads_is_the_tables() {
    for (name, now) in [
        ("words.json", weft_core::words::json()),
        ("asks_first.json", weft_core::asks_first::json()),
    ] {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(name);
        if std::env::var_os("WEFT_WRITE_WORDS").is_some() {
            std::fs::write(&path, &now).unwrap();
        }
        let kept = std::fs::read_to_string(&path).unwrap_or_default();
        assert!(
            kept == now,
            "{name} is stale: WEFT_WRITE_WORDS=1 cargo test -p weft-core --test words_json"
        );
    }
}
