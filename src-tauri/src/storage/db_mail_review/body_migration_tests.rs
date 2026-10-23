use super::*;
#[test]
fn upgrades_existing_ledger_without_losing_cached_mail_or_analysis() {
    let conn = Connection::open_in_memory().unwrap();
    initialize(&conn).unwrap();
    conn.execute_batch("DROP VIEW mail_review_localized; DROP TABLE mail_language_cache; ALTER TABLE mail_ledger DROP COLUMN header_json; ALTER TABLE mail_ledger DROP COLUMN body_state; ALTER TABLE mail_ledger DROP COLUMN body_error;").unwrap();
    let message = MailMessage {
        uid: 7,
        subject: "Previous title".into(),
        from: "fixture@example.test".into(),
        date: "fixture".into(),
        body: "Cached original".into(),
    };
    conn.execute("INSERT INTO mail_ledger(key,account,mailbox,uid_validity,uid,message_json,analysis_state) VALUES ('legacy','fixture','INBOX',1,7,?1,'done')",[serde_json::to_string(&message).unwrap()]).unwrap();
    initialize(&conn).unwrap();
    initialize(&conn).unwrap();
    let (header, body, state): (String, String, String) = conn
        .query_row(
            "SELECT header_json,message_json,analysis_state FROM mail_ledger WHERE key='legacy'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(
        serde_json::from_str::<MailMessage>(&header).unwrap().body,
        ""
    );
    assert_eq!(
        serde_json::from_str::<MailMessage>(&body).unwrap().body,
        "Cached original"
    );
    assert_eq!(state, "done");
}
