use super::*;
#[test]
fn model_budgets_and_atomic_links_are_explicit() {
    assert_eq!(model_chunk_bytes(4096), 1024);
    assert_eq!(model_chunk_bytes(16384), 4000);
    let link = format!(
        "[portal](<https://example.test/path?token={}>)",
        "x".repeat(5000)
    );
    let text = format!("{}{}。尾部不得付款。", "介绍。".repeat(400), link);
    let all = chunks(&text, CHUNK_BYTES);
    assert_eq!(
        all.iter()
            .map(|c| &text[c.start..c.end])
            .collect::<String>(),
        text
    );
    assert!(all
        .iter()
        .any(|c| text[c.start..c.end].contains("https://example.test/path?token=")));
}
