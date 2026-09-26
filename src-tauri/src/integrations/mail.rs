// Read new email without marking it as read. Keep large attachments out of memory.
use crate::domain::model::MailConfig;
use crate::storage::secrets::{environment_secret, get_secret};
use imap_proto::types::{BodyContentCommon, BodyStructure, MessageSection, SectionPath};
use mailparse::MailHeaderMap;
use native_tls::{TlsConnector, TlsStream};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{Shutdown, TcpStream, ToSocketAddrs};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc, Mutex,
};
use std::time::Duration;

const IO_TIMEOUT: Duration = Duration::from_secs(20);
const MAX_HEADER_BYTES: usize = 16 * 1024;
const MAX_BODY_BYTES: usize = 64 * 1024;
const MAX_MESSAGES_PER_BATCH: usize = 50;
const UID_WINDOW: u32 = 1_000;

struct BoundedTlsStream(TlsStream<TcpStream>);

impl Read for BoundedTlsStream {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.0.read(buffer)
    }
}

impl Write for BoundedTlsStream {
    fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
        self.0.write(buffer)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.0.flush()
    }
}

impl imap::extensions::idle::SetReadTimeout for BoundedTlsStream {
    fn set_read_timeout(&mut self, timeout: Option<Duration>) -> imap::Result<()> {
        // imap 2.4 clears the timeout before IDLE's Drop sends DONE. Retain a
        // finite bound for DONE/LOGOUT even when the library requests None.
        self.0
            .get_ref()
            .set_read_timeout(Some(timeout.unwrap_or(IO_TIMEOUT)))
            .map_err(imap::Error::Io)
    }
}

type Session = imap::Session<BoundedTlsStream>;

pub(crate) type IdleSockets = Arc<Mutex<HashMap<String, TcpStream>>>;

// Only the IDLE connection is registered. Refreshing never interrupts an active
// poll, so one worker remains the sole writer of each mailbox cursor.
struct IdleInterrupt {
    sockets: IdleSockets,
    key: String,
    epoch: Arc<AtomicU64>,
    observed_epoch: u64,
}

impl IdleInterrupt {
    fn new(source_id: &str, sockets: IdleSockets, epoch: Arc<AtomicU64>, observed_epoch: u64) -> Self {
        Self {
            sockets,
            key: format!("{source_id}:{}", uuid::Uuid::new_v4()),
            epoch,
            observed_epoch,
        }
    }

    fn requested(&self) -> bool {
        self.epoch.load(Ordering::SeqCst) != self.observed_epoch
    }

    fn check(&self) -> Result<(), String> {
        if self.requested() { Err("IMAP refresh requested".into()) } else { Ok(()) }
    }

    fn register(&self, stream: &TcpStream) -> Result<(), String> {
        let copy = stream.try_clone().map_err(|_| "Could not register IMAP refresh connection".to_string())?;
        let mut sockets = self.sockets.lock().map_err(|_| "IMAP refresh registry is unavailable".to_string())?;
        // Refresh increments the epoch before locking this map. It either sees
        // this socket or this check observes the already requested refresh.
        if self.requested() {
            let _ = stream.shutdown(Shutdown::Both);
            return Err("IMAP refresh requested".into());
        }
        sockets.insert(self.key.clone(), copy);
        Ok(())
    }
}

impl Drop for IdleInterrupt {
    fn drop(&mut self) {
        if let Ok(mut sockets) = self.sockets.lock() {
            // A unique registration key cannot remove a later wait's socket.
            sockets.remove(&self.key);
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
// Saved mailbox progress: the mailbox version and the last processed message ID.
pub struct MailCursor {
    pub uid_validity: u32,
    pub last_uid: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MailMessage {
    pub uid: u32,
    pub subject: String,
    pub from: String,
    pub date: String,
    pub body: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MailBatch {
    pub cursor: MailCursor,
    pub messages: Vec<MailMessage>,
    pub supports_idle: bool,
    pub initialized: bool,
    pub warning: Option<String>,
    pub has_more: bool,
}

pub fn validate_config(config: &MailConfig) -> Result<(), String> {
    if config.id.trim().is_empty()
        || config.host.trim().is_empty()
        || config.username.trim().is_empty()
        || config.mailbox.trim().is_empty()
    {
        return Err("Mail source ID, host, username, and mailbox are required".into());
    }
    if config.port == 0
        || config.host.len() > 253
        || config
            .host
            .chars()
            .any(|character| character.is_whitespace() || matches!(character, '/' | '\\' | '@'))
    {
        return Err("IMAP host or TLS port is invalid".into());
    }
    if [&config.username, &config.mailbox]
        .iter()
        .any(|value| value.len() > 1024 || value.chars().any(char::is_control))
    {
        return Err("IMAP username or mailbox is invalid".into());
    }
    if !config.secret_env.is_empty()
        && (!config.secret_env.starts_with("ORIS_")
            || !config
                .secret_env
                .chars()
                .all(|character| character.is_ascii_alphanumeric() || character == '_'))
    {
        return Err("Mail secret environment variable must use an ORIS_ name".into());
    }
    Ok(())
}

fn password(config: &MailConfig) -> Result<String, String> {
    if let Some(secret) = environment_secret(&config.secret_env) {
        return Ok(secret);
    }
    get_secret(&format!("mail:{}", config.id))?
        .ok_or_else(|| "IMAP password or authorization code is not configured".into())
}

// Open a TLS connection and sign in. The polling code selects the mailbox later.
fn connect(config: &MailConfig) -> Result<Session, String> {
    connect_with_interruptor(config, None)
}

fn connect_with_interruptor(config: &MailConfig, interrupt: Option<&IdleInterrupt>) -> Result<Session, String> {
    if let Some(interrupt) = interrupt { interrupt.check()?; }
    validate_config(config)?;
    let secret = password(config)?;
    let addresses: Vec<_> = (config.host.as_str(), config.port)
        .to_socket_addrs()
        .map_err(|_| "Could not resolve IMAP host".to_string())?
        .take(8)
        .collect();
    let mut connected = None;
    for address in addresses {
        if let Some(interrupt) = interrupt { interrupt.check()?; }
        if let Ok(stream) = TcpStream::connect_timeout(&address, Duration::from_secs(5)) {
            connected = Some(stream);
            break;
        }
    }
    let stream = connected.ok_or_else(|| "Could not connect to IMAP server".to_string())?;
    if let Some(interrupt) = interrupt { interrupt.register(&stream)?; }
    stream
        .set_read_timeout(Some(IO_TIMEOUT))
        .map_err(|_| "Could not set IMAP read timeout".to_string())?;
    stream
        .set_write_timeout(Some(IO_TIMEOUT))
        .map_err(|_| "Could not set IMAP write timeout".to_string())?;
    let tls = TlsConnector::builder()
        .min_protocol_version(Some(native_tls::Protocol::Tlsv12))
        .build()
        .map_err(|_| "Could not initialize IMAP TLS".to_string())?;
    let stream = tls
        .connect(&config.host, stream)
        .map_err(|_| "IMAP TLS connection or certificate verification failed".to_string())?;
    let mut client = imap::Client::new(BoundedTlsStream(stream));
    client
        .read_greeting()
        .map_err(|_| "IMAP server did not return a valid greeting".to_string())?;
    client.login(&config.username, &secret).map_err(|_| {
        "IMAP authentication failed; check the account and authorization code".to_string()
    })
}

// Move blocking email work onto a worker thread so other app tasks can continue.
pub async fn poll(config: &MailConfig, cursor: Option<&MailCursor>) -> Result<MailBatch, String> {
    let config = config.clone();
    let cursor = cursor.cloned();
    tokio::task::spawn_blocking(move || {
        let mut session = connect(&config)?;
        let result = poll_session(&mut session, &config.mailbox, cursor.as_ref());
        let _ = session.logout();
        result
    })
    .await
    .map_err(|_| "IMAP worker ended unexpectedly".to_string())?
}

fn newest_uid(session: &mut Session, mailbox: &imap::types::Mailbox) -> Result<u32, String> {
    if let Some(next) = mailbox.uid_next {
        return Ok(next.saturating_sub(1));
    }
    if mailbox.exists == 0 {
        return Ok(0);
    }
    let messages = session
        .fetch(mailbox.exists.to_string(), "UID")
        .map_err(|_| "Could not establish the IMAP new-message baseline".to_string())?;
    messages
        .iter()
        .filter_map(|message| message.uid)
        .max()
        .ok_or_else(|| "IMAP server did not supply a message UID".into())
}

// The first connection starts at the current newest message; later calls read newer messages.
fn poll_session(
    session: &mut Session,
    mailbox_name: &str,
    cursor: Option<&MailCursor>,
) -> Result<MailBatch, String> {
    let supports_idle = session
        .capabilities()
        .map_err(|_| "Could not read IMAP capabilities".to_string())?
        .has_str("IDLE");
    // EXAMINE is intentionally used everywhere. Never SELECT, STORE, or EXPUNGE.
    let mailbox = session
        .examine(mailbox_name)
        .map_err(|_| "Could not open the IMAP mailbox read-only".to_string())?;
    let validity = mailbox
        .uid_validity
        .filter(|value| *value != 0)
        .ok_or_else(|| "IMAP server did not supply a valid UIDVALIDITY".to_string())?;
    let mut newest = newest_uid(session, &mailbox)?;
    let reset = cursor.is_some_and(|saved| saved.uid_validity != validity);
    if cursor.is_none() || reset {
        return Ok(MailBatch {
            cursor: MailCursor { uid_validity: validity, last_uid: newest },
            messages: Vec::new(), supports_idle, initialized: true, has_more: false,
            warning: reset.then(|| "IMAP UIDVALIDITY changed. The mailbox baseline was reset; existing messages were not imported. Only mail arriving after this new baseline will be collected.".into()),
        });
    }
    let saved = cursor.expect("cursor presence was checked");
    if newest < saved.last_uid && mailbox.uid_next.is_some() {
        // UIDNEXT must not move backwards within an unchanged UIDVALIDITY.
        return Err("IMAP UIDNEXT moved backwards without a UIDVALIDITY change; collection is paused until the server state is consistent".into());
    }
    newest = newest.max(saved.last_uid);
    let mut batch = MailBatch {
        cursor: saved.clone(),
        messages: Vec::new(),
        supports_idle,
        initialized: false,
        warning: None,
        has_more: false,
    };
    if newest == saved.last_uid {
        return Ok(batch);
    }
    let upper = newest.min(saved.last_uid.saturating_add(UID_WINDOW));
    let lower = saved
        .last_uid
        .checked_add(1)
        .ok_or_else(|| "IMAP UID range is exhausted".to_string())?;
    let found = session
        .uid_search(format!("UID {lower}:{upper}"))
        .map_err(|_| "Could not search for new IMAP messages".to_string())?;
    let mut ids: Vec<u32> = found
        .into_iter()
        .filter(|uid| *uid >= lower && *uid <= upper)
        .collect();
    ids.sort_unstable();
    let selected_count = ids.len().min(MAX_MESSAGES_PER_BATCH);
    for uid in ids.iter().take(selected_count) {
        if let Some(message) = read_message(session, *uid)? {
            batch.messages.push(message);
        }
        batch.cursor.last_uid = *uid;
    }
    if selected_count == ids.len() {
        batch.cursor.last_uid = upper;
    }
    batch.has_more = batch.cursor.last_uid < newest;
    Ok(batch)
}

#[derive(Clone)]
struct TextPart {
    path: Vec<u32>,
    is_html: bool,
    octets: u32,
}

fn attachment(common: &BodyContentCommon<'_>) -> bool {
    let named = |parameters: &imap_proto::types::BodyParams<'_>| {
        parameters.as_ref().is_some_and(|values| {
            values.iter().any(|(name, _)| {
                let name = name.to_ascii_lowercase();
                name == "name"
                    || name.starts_with("name*")
                    || name == "filename"
                    || name.starts_with("filename*")
            })
        })
    };
    named(&common.ty.params)
        || common.disposition.as_ref().is_some_and(|disposition| {
            !disposition.ty.eq_ignore_ascii_case("inline") || named(&disposition.params)
        })
}

// Find text sections in the email structure, skipping attachment sections.
fn text_parts(structure: &BodyStructure<'_>, path: &[u32], output: &mut Vec<TextPart>) {
    if path.len() > 16 || output.len() >= 100 {
        return;
    }
    match structure {
        BodyStructure::Text { common, other, .. } if !attachment(common) => {
            if common.ty.subtype.eq_ignore_ascii_case("plain")
                || common.ty.subtype.eq_ignore_ascii_case("html")
            {
                output.push(TextPart {
                    path: if path.is_empty() {
                        vec![1]
                    } else {
                        path.to_vec()
                    },
                    is_html: common.ty.subtype.eq_ignore_ascii_case("html"),
                    octets: other.octets,
                });
            }
        }
        BodyStructure::Multipart { common, bodies, .. } if !attachment(common) => {
            for (index, body) in bodies.iter().take(100).enumerate() {
                let mut nested = path.to_vec();
                nested.push(index as u32 + 1);
                text_parts(body, &nested, output);
            }
        }
        // Attached messages and all non-text parts are deliberately ignored.
        _ => {}
    }
}

// Fetch limited header and text data without marking the message as read.
fn read_message(session: &mut Session, uid: u32) -> Result<Option<MailMessage>, String> {
    let metadata = session
        .uid_fetch(
            uid.to_string(),
            format!("(UID BODYSTRUCTURE BODY.PEEK[HEADER]<0.{MAX_HEADER_BYTES}>)"),
        )
        .map_err(|_| "Could not fetch IMAP message metadata".to_string())?;
    let Some(message) = metadata.iter().find(|message| message.uid == Some(uid)) else {
        // A message deleted between SEARCH and FETCH does not block the cursor.
        return Ok(None);
    };
    let header = message.header().unwrap_or_default();
    if header.len() > MAX_HEADER_BYTES {
        return Err("IMAP server exceeded the requested header size limit".into());
    }
    let headers = mailparse::parse_headers(header)
        .map(|(headers, _)| headers)
        .unwrap_or_default();
    let header_text = |name: &str, fallback: &str| {
        headers
            .get_first_value(name)
            .unwrap_or_else(|| fallback.to_string())
            .chars()
            .take(500)
            .collect::<String>()
    };
    let mut result = MailMessage {
        uid,
        subject: header_text("Subject", "(No subject)"),
        from: header_text("From", "Unknown sender"),
        date: header_text("Date", ""),
        body: String::new(),
    };
    let mut parts = Vec::new();
    if let Some(structure) = message.bodystructure() {
        text_parts(structure, &[], &mut parts);
    }
    let selected = parts
        .iter()
        .find(|part| !part.is_html)
        .or_else(|| parts.first())
        .cloned();
    drop(headers);
    drop(metadata);
    let Some(part) = selected else {
        result.body = "[No readable text body. Attachments were not fetched.]".into();
        return Ok(Some(result));
    };
    let section = part
        .path
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(".");
    let content = session.uid_fetch(uid.to_string(), format!("(UID BODY.PEEK[{section}.MIME]<0.{MAX_HEADER_BYTES}> BODY.PEEK[{section}]<0.{MAX_BODY_BYTES}>)"))
        .map_err(|_| "Could not fetch IMAP text body".to_string())?;
    let Some(message) = content.iter().find(|message| message.uid == Some(uid)) else {
        return Ok(None);
    };
    let mime = message
        .section(&SectionPath::Part(
            part.path.clone(),
            Some(MessageSection::Mime),
        ))
        .unwrap_or_default();
    let body = message
        .section(&SectionPath::Part(part.path, None))
        .unwrap_or_default();
    if mime.len() > MAX_HEADER_BYTES || body.len() > MAX_BODY_BYTES {
        return Err("IMAP server exceeded the requested text size limit".into());
    }
    let mut raw = mime.to_vec();
    if !raw.ends_with(b"\r\n\r\n") && !raw.ends_with(b"\n\n") {
        raw.extend_from_slice(b"\r\n\r\n");
    }
    raw.extend_from_slice(body);
    let decoded = mailparse::parse_mail(&raw)
        .ok()
        .and_then(|mail| mail.get_body().ok());
    result.body = match decoded {
        Some(decoded) => {
            let text = if part.is_html {
                html_text(&decoded)
            } else {
                decoded
            };
            let mut excerpt: String = text
                .chars()
                .filter(|character| !character.is_control() || matches!(*character, '\n' | '\t'))
                .take(8_000)
                .collect();
            if part.octets as usize > MAX_BODY_BYTES || text.chars().count() > 8_000 {
                excerpt.push_str("\n[Body excerpt truncated.]");
            }
            excerpt
        }
        None => "[Text body could not be decoded. Attachments were not fetched.]".into(),
    };
    Ok(Some(result))
}

// No HTML is rendered and no remote resources are requested.
// Turn HTML email into plain text suitable for summarizing or speaking.
fn html_text(html: &str) -> String {
    let mut result = String::new();
    let mut remaining = html;
    let mut ignored: Option<String> = None;
    while !remaining.is_empty() {
        if remaining.starts_with("<!--") {
            remaining = remaining
                .find("-->")
                .map_or("", |end| &remaining[end + 3..]);
        } else if remaining.starts_with('<') {
            let Some(end) = remaining.find('>') else {
                break;
            };
            let tag = remaining[1..end].trim().to_ascii_lowercase();
            let name = tag
                .split_whitespace()
                .next()
                .unwrap_or("")
                .trim_end_matches('/');
            if matches!(name, "script" | "style" | "head") {
                ignored = Some(name.to_string());
            } else if ignored
                .as_ref()
                .is_some_and(|name| tag.starts_with(&format!("/{name}")))
            {
                ignored = None;
            } else if ignored.is_none()
                && matches!(
                    name,
                    "br" | "p" | "/p" | "div" | "/div" | "li" | "/li" | "tr"
                )
            {
                result.push('\n');
            }
            remaining = &remaining[end + 1..];
        } else {
            let end = remaining.find('<').unwrap_or(remaining.len());
            if ignored.is_none() {
                result.push_str(&remaining[..end]);
            }
            remaining = &remaining[end..];
        }
    }
    decode_entities(&result)
        .lines()
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

fn decode_entities(text: &str) -> String {
    let mut output = String::new();
    let mut rest = text;
    while let Some(index) = rest.find('&') {
        output.push_str(&rest[..index]);
        rest = &rest[index..];
        let Some(end) = rest.find(';').filter(|end| *end < 12) else {
            output.push('&');
            rest = &rest[1..];
            continue;
        };
        let entity = &rest[1..end];
        let decoded = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" | "#39" => Some('\''),
            "nbsp" => Some(' '),
            value if value.starts_with("#x") || value.starts_with("#X") => {
                u32::from_str_radix(&value[2..], 16)
                    .ok()
                    .and_then(char::from_u32)
            }
            value if value.starts_with('#') => value[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        };
        if let Some(character) = decoded {
            output.push(character);
        } else {
            output.push_str(&rest[..=end]);
        }
        rest = &rest[end + 1..];
    }
    output.push_str(rest);
    output
}

pub async fn test(config: &MailConfig) -> Result<String, String> {
    let config = config.clone();
    tokio::task::spawn_blocking(move || {
        let mut session = connect(&config)?;
        let result: Result<String, String> = (|| {
            session
                .examine(&config.mailbox)
                .map_err(|_| "Could not open the IMAP mailbox read-only".to_string())?;
            let idle = session
                .capabilities()
                .map_err(|_| "Could not read IMAP capabilities".to_string())?
                .has_str("IDLE");
            Ok(if idle {
                "IMAP read-only connection succeeded; IDLE is supported"
            } else {
                "IMAP read-only connection succeeded; polling every 60 seconds"
            }
            .to_string())
        })();
        let _ = session.logout();
        result
    })
    .await
    .map_err(|_| "IMAP worker ended unexpectedly".to_string())?
}

/// Returns when an IDLE update arrives or its bounded keepalive expires.
/// Servers without IDLE use a 60-second fallback interval.
// Wait for the mail server to report a change, with a time limit.
pub async fn wait_for_change(
    config: &MailConfig,
    seconds: u64,
    interrupts: IdleSockets,
    epoch: Arc<AtomicU64>,
    observed_epoch: u64,
) -> Result<bool, String> {
    if epoch.load(Ordering::SeqCst) != observed_epoch { return Ok(true); }
    let config = config.clone();
    let idle_epoch = epoch.clone();
    let wait_seconds = seconds.clamp(1, 60);
    let idle_result = tokio::task::spawn_blocking(move || {
        let interrupt = IdleInterrupt::new(&config.id, interrupts, idle_epoch, observed_epoch);
        let result: Result<Option<bool>, String> = (|| {
            let mut session = connect_with_interruptor(&config, Some(&interrupt))?;
            let result: Result<Option<bool>, String> = (|| {
                interrupt.check()?;
                session
                    .examine(&config.mailbox)
                    .map_err(|_| "Could not open the IMAP mailbox read-only".to_string())?;
                let supports_idle = session
                    .capabilities()
                    .map_err(|_| "Could not read IMAP capabilities".to_string())?
                    .has_str("IDLE");
                interrupt.check()?;
                if !supports_idle { return Ok(None); }
                let outcome = session
                    .idle()
                    .map_err(|_| "Could not start IMAP IDLE".to_string())?
                    .wait_with_timeout(Duration::from_secs(wait_seconds))
                    .map_err(|_| "IMAP IDLE connection ended; reconnecting is required".to_string())?;
                Ok(Some(matches!(outcome, imap::extensions::idle::WaitOutcome::MailboxChanged)))
            })();
            if !interrupt.requested() { let _ = session.logout(); }
            result
        })();
        // Socket shutdown is the successful wakeup path, not a mail failure.
        if interrupt.requested() { Ok(Some(true)) } else { result }
    })
    .await
    .map_err(|_| "IMAP worker ended unexpectedly".to_string())?;
    if epoch.load(Ordering::SeqCst) != observed_epoch { return Ok(true); }
    match idle_result? {
        Some(changed) => Ok(changed),
        None => {
            for _ in 0..wait_seconds {
                if epoch.load(Ordering::SeqCst) != observed_epoch { return Ok(true); }
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
            Ok(epoch.load(Ordering::SeqCst) != observed_epoch)
        }
    }
}

#[cfg(test)]
mod refresh_tests {
    use super::*;
    use std::net::TcpListener;

    // Loopback sockets exercise shutdown ownership without an IMAP account.
    #[test]
    fn refresh_shuts_down_the_registered_socket_and_cleanup_is_scoped() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (_server, _) = listener.accept().unwrap();
        client.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
        let sockets = Arc::new(Mutex::new(HashMap::new()));
        let epoch = Arc::new(AtomicU64::new(0));
        let first = IdleInterrupt::new("mail", sockets.clone(), epoch.clone(), 0);
        first.register(&client).unwrap();
        let second = IdleInterrupt::new("mail", sockets.clone(), epoch.clone(), 0);
        second.register(&client).unwrap();
        drop(first);
        assert_eq!(sockets.lock().unwrap().len(), 1);
        epoch.fetch_add(1, Ordering::SeqCst);
        for stream in sockets.lock().unwrap().values() { stream.shutdown(Shutdown::Both).unwrap(); }
        let mut byte = [0_u8];
        assert!(!matches!(client.read(&mut byte), Ok(count) if count > 0));
        assert!(second.requested());
        drop(second);
        assert!(sockets.lock().unwrap().is_empty());
    }

    #[test]
    fn refresh_before_registration_cannot_be_lost() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (_server, _) = listener.accept().unwrap();
        let sockets = Arc::new(Mutex::new(HashMap::new()));
        let epoch = Arc::new(AtomicU64::new(1));
        let interrupt = IdleInterrupt::new("mail", sockets.clone(), epoch, 0);
        assert!(interrupt.register(&client).is_err());
        assert!(sockets.lock().unwrap().is_empty());
    }
}
