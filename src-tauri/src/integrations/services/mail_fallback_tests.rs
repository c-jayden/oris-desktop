use super::*;
use crate::{domain::mail_review::Analysis, integrations::mail::MailMessage};
fn mail() -> MailMessage {
    MailMessage {
        uid: 1,
        subject: "历史通知".into(),
        from: "sender@example.test".into(),
        date: "2026-10-01".into(),
        body: "Original body".into(),
    }
}
fn result() -> Analysis {
    Analysis {
        presentation: None,
        output_language: "zh".into(),
        purpose: None,
        verification: None,
        basis: "body".into(),
        fallback_reason: None,
        category: "important".into(),
        summary: "历史通知".into(),
        reason: "标题依据".into(),
        evidence: "历史通知".into(),
        deadline: None,
    }
}
#[tokio::test]
async fn content_failure_retries_full_body_without_downgrading_evidence() {
    let mut calls = Vec::new();
    let value = analyze_with_fallback(&mail(), |m, headers| {
        calls.push((m, headers));
        std::future::ready(if calls.len() == 2 {
            Ok(result())
        } else {
            Err(MailAnalysisError::content("invalid evidence"))
        })
    })
    .await
    .unwrap();
    assert_eq!(calls.len(), 2);
    assert!(calls
        .iter()
        .all(|(m, headers)| !headers && m.body == "Original body"));
    assert_eq!(value.basis, "body");
    let mut count = 0;
    assert!(analyze_with_fallback(&mail(), |m, headers| {
        count += 1;
        assert!(!headers && !m.body.is_empty());
        std::future::ready(Err(MailAnalysisError::content("still invalid")))
    })
    .await
    .is_err());
    assert_eq!(count, 2);
}
#[tokio::test]
async fn service_failures_never_retry_and_bad_body_skips_full_request() {
    for failure in [
        "Provider returned HTTP 401",
        "Provider returned HTTP 429",
        "Provider returned HTTP 503",
        "Provider request timed out",
    ] {
        let mut count = 0;
        assert!(analyze_with_fallback(&mail(), |_, _| {
            count += 1;
            std::future::ready(Err(MailAnalysisError::service(failure)))
        })
        .await
        .is_err());
        assert_eq!(count, 1);
    }
    let mut m = mail();
    m.body = "[Text body could not be decoded. Attachments were not fetched.]".into();
    let mut count = 0;
    assert!(analyze_with_fallback(&m, |sent, headers| {
        count += 1;
        assert!(headers);
        assert!(sent.body.is_empty());
        std::future::ready(Err(MailAnalysisError::content("invalid answer")))
    })
    .await
    .is_err());
    assert_eq!(count, 1);
}
