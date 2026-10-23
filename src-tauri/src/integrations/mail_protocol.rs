// Sanitize server errors and handle legal untagged status messages without panicking.
use imap_proto::{MailboxDatum, Response, ResponseCode, Status};
use std::io::{BufRead, BufReader, Cursor, Read, Write};

pub(super) fn classify(stage: &str, error: imap::Error) -> String {
    let category = match error {
        imap::Error::Io(ref e)
            if matches!(
                e.kind(),
                std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
            ) =>
        {
            "网络超时，请检查网络或代理"
        }
        imap::Error::Io(_) | imap::Error::ConnectionLost => "网络连接中断，请重试",
        imap::Error::Tls(_) | imap::Error::TlsHandshake(_) => "TLS 握手或证书校验失败",
        imap::Error::No(_) if stage == "认证" => {
            "服务器拒绝认证，请检查账号、专用授权码及 IMAP 是否已启用"
        }
        imap::Error::No(_) => "服务器拒绝请求，请检查邮箱权限或文件夹设置",
        imap::Error::Bad(_) => "服务器返回 BAD，拒绝了命令（IMAP_SERVER_BAD）",
        imap::Error::Parse(_) => "客户端无法解析服务器协议响应（IMAP_PARSE）",
        imap::Error::Validate(_) => "参数格式无效",
        _ => "协议处理失败",
    };
    // Never include the server's raw response: it may contain account or message data.
    log::warn!("IMAP_ERROR stage={stage} category={category}");
    format!("IMAP {stage}：{category}")
}

// Tencent's authenticated CAPABILITY response ends with one extra space before
// CRLF. imap-proto 0.10 rejects it before the tagged OK can be consumed. Normalize
// only CAPABILITY command responses, below BOTH of the upstream parsing layers.
pub(super) struct CapabilityStream<T: Read> {
    inner: BufReader<T>,
    pending: Cursor<Vec<u8>>,
    prefix: Vec<u8>,
    prefix_spaces: usize,
    capability: bool,
}

impl<T: Read> CapabilityStream<T> {
    pub(super) fn new(inner: T) -> Self {
        Self {
            inner: BufReader::new(inner),
            pending: Cursor::new(vec![]),
            prefix: vec![],
            prefix_spaces: 0,
            capability: false,
        }
    }
    pub(super) fn get_ref(&self) -> &T {
        self.inner.get_ref()
    }
}

impl<T: Read> Read for CapabilityStream<T> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        if self.pending.position() < self.pending.get_ref().len() as u64 {
            return self.pending.read(buffer);
        }
        if !self.capability {
            return self.inner.read(buffer);
        }
        let mut line = Vec::new();
        self.inner
            .by_ref()
            .take(65537)
            .read_until(b'\n', &mut line)?;
        if line.len() > 65536 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "IMAP capability response exceeds limit",
            ));
        }
        if line.starts_with(b"* CAPABILITY ") && line.ends_with(b"\r\n") {
            let original = line.len() - 2;
            let mut end = original;
            while end > 13 && line[end - 1] == b' ' {
                end -= 1;
            }
            if end != original {
                line.truncate(end);
                line.extend_from_slice(b"\r\n");
                log::info!("IMAP_CAPABILITY_COMPAT trailing_spaces={}", original - end);
            }
        }
        self.pending = Cursor::new(line);
        self.pending.read(buffer)
    }
}

impl<T: Read + Write> Write for CapabilityStream<T> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let written = self.inner.get_mut().write(bytes)?;
        for &byte in &bytes[..written] {
            if byte == b'\n' {
                self.capability = self
                    .prefix
                    .split(|b| b.is_ascii_whitespace())
                    .filter(|p| !p.is_empty())
                    .nth(1)
                    .is_some_and(|word| word.eq_ignore_ascii_case(b"CAPABILITY"));
                self.prefix.clear();
                self.prefix_spaces = 0;
            } else if self.prefix_spaces < 2 && self.prefix.len() < 64 {
                // Keep only the tag/command prefix, never LOGIN credentials or FETCH arguments.
                self.prefix.push(byte);
                if byte == b' ' {
                    self.prefix_spaces += 1;
                }
            }
        }
        Ok(written)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.get_mut().flush()
    }
}

pub(super) fn guarded<T>(
    stage: &str,
    work: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)) {
        Ok(result) => {
            if result.is_err() {
                log::warn!("IMAP_OPERATION_FAILED stage={stage}; response omitted");
            }
            result
        }
        Err(_) => {
            log::error!("IMAP_INTERNAL_PANIC stage={stage}; panic payload redacted");
            Err(format!(
                "IMAP 程序内部异常（{stage}），不是已确认的密码错误；请保留此阶段信息"
            ))
        }
    }
}

pub(super) fn worker_error(action: &str, error: tokio::task::JoinError) -> String {
    let kind = if error.is_panic() {
        "内部异常"
    } else {
        "任务被取消"
    };
    log::error!("IMAP_WORKER_ERROR action={action} kind={kind}; payload redacted");
    format!("IMAP {action}：{kind}，请重试；重复出现时请反馈此阶段信息")
}

pub(super) fn finish<T: Read + Write>(session: &mut imap::Session<T>, successful: bool) {
    // A failed read may leave the previous tagged response in the socket. LOGOUT
    // would then trigger imap 2.4's tag assertion and hide the original failure.
    if successful {
        let _ = guarded("结束会话", || {
            session.logout().map_err(|e| classify("结束会话", e))
        });
    }
}

pub(super) fn examine<T: Read + Write>(
    session: &mut imap::Session<T>,
    name: &str,
) -> Result<imap::types::Mailbox, String> {
    if name.is_empty() || name.chars().any(char::is_control) {
        return Err("IMAP 文件夹名称无效".into());
    }
    let quoted = name.replace('\\', "\\\\").replace('"', "\\\"");
    guarded("只读打开邮箱", || {
        let response = session
            .run_command_and_read_response(format!("EXAMINE \"{quoted}\""))
            .map_err(|e| classify("只读打开邮箱", e))?;
        parse_mailbox(&response)
    })
}

fn parse_mailbox(mut bytes: &[u8]) -> Result<imap::types::Mailbox, String> {
    let mut mailbox = imap::types::Mailbox::default();
    while !bytes.is_empty() {
        let (rest, response) = imap_proto::parse_response(bytes)
            .map_err(|_| "IMAP 只读打开邮箱：无法解析服务器响应".to_owned())?;
        if rest.len() >= bytes.len() {
            return Err("IMAP 响应解析未前进".into());
        }
        bytes = rest;
        match response {
            Response::Data {
                status: Status::Bye,
                ..
            } => return Err("IMAP 只读打开邮箱：服务器关闭了连接".into()),
            // An untagged NO/BAD can be a warning even when the tagged command succeeds.
            // imap 2.4.1 parse_mailbox instead calls unreachable!() for these responses.
            Response::Data {
                status: Status::No | Status::Bad,
                ..
            } => {
                log::warn!("IMAP_EXAMINE_WARNING untagged status; server text redacted");
            }
            Response::Data {
                status: Status::Ok,
                code,
                ..
            } => match code {
                Some(ResponseCode::UidValidity(value)) => mailbox.uid_validity = Some(value),
                Some(ResponseCode::UidNext(value)) => mailbox.uid_next = Some(value),
                Some(ResponseCode::Unseen(value)) => mailbox.unseen = Some(value),
                Some(ResponseCode::PermanentFlags(flags)) => mailbox.permanent_flags.extend(
                    flags
                        .into_iter()
                        .map(String::from)
                        .map(imap::types::Flag::from),
                ),
                _ => {}
            },
            Response::MailboxData(MailboxDatum::Exists(value)) => mailbox.exists = value,
            Response::MailboxData(MailboxDatum::Recent(value)) => mailbox.recent = value,
            Response::MailboxData(MailboxDatum::Flags(flags)) => mailbox.flags.extend(
                flags
                    .into_iter()
                    .map(String::from)
                    .map(imap::types::Flag::from),
            ),
            Response::MailboxData(_) | Response::Expunge(_) => {}
            _ => return Err("IMAP 只读打开邮箱：收到不兼容的服务器响应".into()),
        }
    }
    Ok(mailbox)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::io::Cursor;
    use std::sync::{Arc, Mutex};

    struct Exchange {
        ready: Cursor<Vec<u8>>,
        replies: VecDeque<Vec<u8>>,
    }
    impl Read for Exchange {
        fn read(&mut self, bytes: &mut [u8]) -> std::io::Result<usize> {
            self.ready.read(bytes)
        }
    }
    impl Write for Exchange {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            if bytes.contains(&b'\n') {
                self.ready = Cursor::new(self.replies.pop_front().unwrap_or_default());
            }
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    fn tencent_exchange() -> Exchange {
        Exchange { ready: Cursor::new(b"* OK ready\r\n".to_vec()), replies: VecDeque::from([
            b"a1 OK login\r\n".to_vec(),
            // Exact public capability tokens/framing observed after real authentication.
            b"* CAPABILITY IMAP4 IMAP4rev1 XLIST MOVE IDLE XAPPLEPUSHSERVICE NAMESPACE CHILDREN ID UIDPLUS \r\na2 OK completed\r\n".to_vec(),
            b"* 2 EXISTS\r\n* OK [UIDVALIDITY 7] valid\r\na3 OK [READ-ONLY] selected\r\n".to_vec(),
        ]) }
    }

    #[test]
    fn real_tencent_capability_framing_passes_both_parsers_and_preserves_the_next_tag() {
        let mut old = imap::Client::new(tencent_exchange());
        old.read_greeting().unwrap();
        let mut old = old.login("fixture", "fixture").map_err(|_| ()).unwrap();
        assert!(matches!(old.capabilities(), Err(imap::Error::Parse(_))));
        let mut fixed = imap::Client::new(CapabilityStream::new(tencent_exchange()));
        fixed.read_greeting().unwrap();
        let mut fixed = fixed.login("fixture", "fixture").map_err(|_| ()).unwrap();
        assert!(fixed.capabilities().unwrap().has_str("IDLE"));
        assert_eq!(examine(&mut fixed, "INBOX").unwrap().uid_validity, Some(7));
    }

    #[test]
    fn compatibility_filter_never_rewrites_fetch_message_content_or_stores_login_arguments() {
        let bytes = b"* CAPABILITY body text ending in spaces  \r\n".to_vec();
        let mut stream = CapabilityStream::new(Fixture {
            response: Cursor::new(bytes.clone()),
            sent: Arc::new(Mutex::new(vec![])),
        });
        stream
            .write_all(b"a1 LOGIN \"fixture-user\" \"fixture-secret\"\r\n")
            .unwrap();
        assert!(stream.prefix.is_empty());
        stream.write_all(b"a2 FETCH 1 BODY.PEEK[]\r\n").unwrap();
        let mut result = vec![];
        stream.read_to_end(&mut result).unwrap();
        assert_eq!(result, bytes);
    }
    struct Fixture {
        response: Cursor<Vec<u8>>,
        sent: Arc<Mutex<Vec<u8>>>,
    }
    impl Read for Fixture {
        fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
            self.response.read(b)
        }
    }
    impl Write for Fixture {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.sent.lock().unwrap().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    fn session(status: &str) -> imap::Session<Fixture> {
        session_with_capture(status).0
    }
    fn session_with_capture(status: &str) -> (imap::Session<Fixture>, Arc<Mutex<Vec<u8>>>) {
        let wire = format!("* OK ready\r\na1 OK login\r\n{status}* 2 EXISTS\r\n* OK [UIDVALIDITY 7] valid\r\n* OK [UIDNEXT 9] next\r\na2 OK [READ-ONLY] done\r\n");
        let sent = Arc::new(Mutex::new(vec![]));
        let mut client = imap::Client::new(Fixture {
            response: Cursor::new(wire.into_bytes()),
            sent: sent.clone(),
        });
        client.read_greeting().unwrap();
        (
            client.login("fixture", "fixture").map_err(|_| ()).unwrap(),
            sent,
        )
    }
    #[test]
    fn reproduces_upstream_examine_panic_and_handles_the_same_response() {
        let warning = "* NO [ALERT] fixture warning\r\n";
        assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(
            || session(warning).examine("INBOX")
        ))
        .is_err());
        let mailbox = examine(&mut session(warning), "INBOX").unwrap();
        assert_eq!(
            (mailbox.exists, mailbox.uid_validity, mailbox.uid_next),
            (2, Some(7), Some(9))
        );
    }
    #[test]
    fn refuses_bye_malformed_responses_and_command_injection() {
        assert!(parse_mailbox(b"* BYE closing\r\n").is_err());
        assert!(parse_mailbox(b"not IMAP\r\n").is_err());
        assert!(examine(&mut session(""), "INBOX\r\nSTORE 1 +FLAGS \\Seen").is_err());
    }
    #[test]
    fn failed_reads_are_not_masked_by_a_second_panic_during_logout() {
        let mut old = session("malformed response\r\n");
        assert!(old.examine("INBOX").is_err());
        assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| old.logout())).is_err());
        let (mut fixed, sent) = session_with_capture("malformed response\r\n");
        let original = examine(&mut fixed, "INBOX").unwrap_err();
        finish(&mut fixed, false);
        assert!(original.contains("协议响应"));
        assert!(!String::from_utf8(sent.lock().unwrap().clone())
            .unwrap()
            .contains("LOGOUT"));
    }
    #[test]
    fn network_failures_are_not_misreported_as_bad_passwords() {
        let secret = "sensitive fixture";
        assert!(!classify("认证", imap::Error::No(secret.into())).contains(secret));
        let network = classify("认证", imap::Error::ConnectionLost);
        assert!(network.contains("网络"));
        assert!(!network.contains("授权码"));
        let error = guarded::<()>("TLS 握手", || panic!("sensitive fixture")).unwrap_err();
        assert!(error.contains("TLS 握手"));
        assert!(!error.contains(secret));
    }
}
