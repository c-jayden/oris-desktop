// A scripted IMAP peer checks the exact read-only commands used for historical mail.
use super::*;
struct Script {
    bytes: std::io::Cursor<Vec<u8>>,
    sent: Arc<Mutex<Vec<u8>>>,
}
impl Read for Script {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        self.bytes.read(out)
    }
}
impl Write for Script {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.sent.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
#[test]
fn historical_search_and_body_read_use_examine_and_peek_without_write_commands() {
    let header="Subject: Fixture\r\nFrom: fixture@example.com\r\nDate: Thu, 15 Oct 2026 10:00:00 +0000\r\n\r\n";
    let mime = "Content-Type: text/plain; charset=UTF-8\r\nContent-Transfer-Encoding: 7bit\r\n\r\n";
    let transcript=format!("* OK fixture\r\na1 OK login\r\n* 1 EXISTS\r\n* OK [UIDVALIDITY 10] valid\r\na2 OK [READ-ONLY] opened\r\n* SEARCH 7\r\na3 OK search\r\n* 1 FETCH (UID 7 BODYSTRUCTURE (\"TEXT\" \"PLAIN\" (\"CHARSET\" \"UTF-8\") NIL NIL \"7BIT\" 5 1) BODY[HEADER] {{{}}}\r\n{})\r\na4 OK metadata\r\n* 1 FETCH (UID 7 BODY[1.MIME] {{{}}}\r\n{} BODY[1] {{5}}\r\nhello)\r\na5 OK body\r\n",header.len(),header,mime.len(),mime);
    let sent = Arc::new(Mutex::new(Vec::new()));
    let stream = Script {
        bytes: std::io::Cursor::new(transcript.into_bytes()),
        sent: sent.clone(),
    };
    let mut client = imap::Client::new(stream);
    client.read_greeting().unwrap();
    let mut session = client.login("fixture", "fixture").map_err(|_| ()).unwrap();
    assert_eq!(
        protocol::examine(&mut session, "INBOX")
            .unwrap()
            .uid_validity,
        Some(10)
    );
    let (from, to) = history_dates("2026-10-09", "2026-10-15").unwrap();
    assert_eq!(
        session
            .uid_search(format!("SINCE {from} BEFORE {to}"))
            .unwrap()
            .len(),
        1
    );
    let message = read_message(&mut session, 7).unwrap().unwrap();
    assert_eq!(message.body, "hello");
    assert_eq!(message.subject, "Fixture");
    let commands = String::from_utf8(sent.lock().unwrap().clone()).unwrap();
    assert!(commands.contains("EXAMINE"));
    assert!(commands.contains("BODY.PEEK[HEADER]"));
    assert!(commands.contains("BODY.PEEK[1]"));
    for forbidden in ["SELECT ", "STORE ", "EXPUNGE", "APPEND ", "BODY[1]"] {
        assert!(!commands.contains(forbidden), "unexpected {forbidden}");
    }
}
#[test]
fn multipart_html_preserves_links_when_plain_alternative_omits_destinations() {
    let header = "Subject: Fixture\r\nFrom: fixture@example.test\r\n\r\n";
    let body = "<p>你好 <a href='https://example.test/Portal'>平台</a></p>";
    let structure=format!("((\"TEXT\" \"HTML\" (\"CHARSET\" \"UTF-8\") NIL NIL \"8BIT\" {} 1)(\"TEXT\" \"PLAIN\" (\"CHARSET\" \"UTF-8\") NIL NIL \"QUOTED-PRINTABLE\" {} 1) \"ALTERNATIVE\")",body.len(),20);
    let transcript=format!("* OK fixture\r\na1 OK login\r\n* 1 FETCH (UID 7 BODYSTRUCTURE {structure} BODY[HEADER] {{{}}}\r\n{header})\r\na2 OK metadata\r\n* 1 FETCH (UID 7 BODY[1] {{{}}}\r\n{body})\r\na3 OK body\r\n",header.len(),body.len());
    let sent = Arc::new(Mutex::new(Vec::new()));
    let mut client = imap::Client::new(Script {
        bytes: std::io::Cursor::new(transcript.into_bytes()),
        sent: sent.clone(),
    });
    client.read_greeting().unwrap();
    let mut session = client.login("fixture", "fixture").map_err(|_| ()).unwrap();
    assert_eq!(
        read_message(&mut session, 7).unwrap().unwrap().body,
        "你好 [平台](<https://example.test/Portal>)"
    );
    let commands = String::from_utf8(sent.lock().unwrap().clone()).unwrap();
    assert!(commands.contains("BODY.PEEK[1]"));
    assert!(!commands.contains("BODY.PEEK[2]"));
    assert!(!commands.contains("STORE "));
}
