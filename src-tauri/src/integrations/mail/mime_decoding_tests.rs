// Build MIME examples to verify body decoding and explicit handling of unreadable content.
use super::*;
fn part(encoding: &str, charset: &str, size: usize) -> TextPart {
    TextPart {
        path: vec![1],
        is_html: false,
        octets: size as u32,
        encoding: encoding.into(),
        charset: Some(charset.into()),
    }
}
#[test]
fn missing_mime_uses_bodystructure_encoding_and_charset_once() {
    let qp = b"=E4=BD=A0=E5=A5=BD=\r\n=EF=BC=81";
    assert_eq!(
        decode_text_part(&part("quoted-printable", "utf-8", qp.len()), b"", qp).unwrap(),
        "你好！"
    );
    let encoded = b"5L2g5aW977yB";
    assert_eq!(
        decode_text_part(&part("base64", "utf-8", encoded.len()), b"", encoded).unwrap(),
        "你好！"
    );
    let literal = b"Example =E4=BD=A0 remains literal.";
    assert_eq!(
        decode_text_part(&part("7bit", "utf-8", literal.len()), b"", literal).unwrap(),
        String::from_utf8_lossy(literal)
    );
    let latin = b"caf=E9";
    assert_eq!(
        decode_text_part(
            &part("quoted-printable", "iso-8859-1", latin.len()),
            b"",
            latin
        )
        .unwrap(),
        "café"
    );
}
#[test]
fn complete_long_body_and_header_keep_tail_constraints() {
    let body = format!(
        "{}\nDo not pay $500 unless approved by 2026-10-25.",
        "ordinary context. ".repeat(1400)
    );
    assert_eq!(
        decode_text_part(&part("8bit", "utf-8", body.len()), b"", body.as_bytes()).unwrap(),
        body
    );
    let subject = format!("{} tail subject", "long subject ".repeat(60));
    let sender = format!("{} <team@example.test>", "display name ".repeat(60));
    let header = format!("Subject: {subject}\r\nFrom: {sender}\r\n\r\n");
    let message = header_message(1, header.as_bytes());
    assert_eq!(message.subject, subject);
    assert_eq!(message.from, sender);
}
#[test]
fn bounded_transfer_and_utf8_tails_do_not_leak_encoded_fragments() {
    let qp = b"=E4=BD=A0=E5=A5=BD=E";
    let p = part("quoted-printable", "utf-8", qp.len() + 10);
    assert_eq!(
        decode_text_part(&p, b"", qp).unwrap(),
        "你好\n[Body excerpt truncated.]"
    );
    let qp = b"=E4=BD=A0=E5";
    assert_eq!(
        decode_text_part(&part("quoted-printable", "utf-8", 100), b"", qp).unwrap(),
        "你\n[Body excerpt truncated.]"
    );
    assert!(decode_text_part(&part("base64", "utf-8", 4), b"", b"!!!!").is_err());
    assert!(decode_text_part(&part("7bit", "unknown-charset", 1), b"", b"x").is_err());
    let encoded = b"5L2g5aW977";
    assert_eq!(
        decode_text_part(&part("base64", "utf-8", 100), b"", encoded).unwrap(),
        "你好\n[Body excerpt truncated.]"
    );
}
#[test]
fn html_links_keep_readable_labels_and_exact_destinations_without_active_html() {
    let html = r#"<p>Visit <a title="x > y" HREF="https://example.test/Portal?a=1&amp;b=2">Solution <b>Provider</b> Portal</a>.</p><a href='javascript:bad()'>unsafe</a><script>bad()</script><img src='https://tracker.test/a'>"#;
    let text = html_text(html);
    assert!(text.contains("[Solution Provider Portal](<https://example.test/Portal?a=1&b=2>)"));
    assert!(text.contains("unsafe"));
    assert!(!text.contains("javascript:"));
    assert!(!text.contains("bad()"));
    assert!(!text.contains("tracker.test"));
    assert_eq!(
        html_text("<a href='mailto:support@example.test'>Contact us</a>"),
        "[Contact us](<mailto:support@example.test>)"
    );
}
#[test]
fn link_attributes_are_entity_decoded_exactly_once() {
    assert_eq!(
        html_text(r#"<a href="https://track.example.test/?x=1&amp;amp;y=2">Open</a> &amp; text"#),
        "[Open](<https://track.example.test/?x=1&amp;y=2>) & text"
    );
}
#[test]
fn linked_image_alt_is_preserved_without_loading_or_guessing_redirects() {
    let html = r#"<a href="https://track.example.test/click?x=exact"><img src="https://remote.example.test/image" alt="Download on the App Store"></a>"#;
    let text = html_text(html);
    assert_eq!(
        text,
        "[Download on the App Store](<https://track.example.test/click?x=exact>)"
    );
    assert!(!text.contains("remote.example"));
}
#[test]
fn html_is_text_only_and_plaintext_decoding_remains_literal() {
    let html=b"<head><style>x</style></head><p>Hello</p><script>bad()</script><p>world &amp; team</p><img src='https://fixture.invalid/image'>";
    let mut p = part("8bit", "utf-8", html.len());
    p.is_html = true;
    let value = decode_text_part(&p, b"", html).unwrap();
    assert_eq!(value, "Hello\nworld & team");
    assert!(!value.contains("bad"));
    assert!(!value.contains("http"));
    let qp = "=E4=BD=A0=E5=A5=BD=E4=BD=A0=E5=A5=BD";
    assert!(suspect_encoded_body(qp));
    assert!(!suspect_encoded_body(
        "正常说明：示例编码 =E4=BD=A0，不应再次解码。"
    ));
}
