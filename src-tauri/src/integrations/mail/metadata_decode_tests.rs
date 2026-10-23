#[test]
fn headers_decode_mime_subjects_without_inventing_a_subject() {
    let message=super::header_message(1,b"Subject: =?UTF-8?B?5rWL6K+V6YKu5Lu2?=\r\nFrom: sender@example.test\r\nDate: Thu, 15 Oct 2026 10:00:00 +0000\r\n\r\n");
    assert_eq!(message.subject, "测试邮件");
    assert!(message.body.is_empty());
    assert_eq!(
        super::header_message(2, b"From: sender@example.test\r\n\r\n").subject,
        ""
    );
}
