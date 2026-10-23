// Read new email without marking it as read. Keep large attachments out of memory.
use crate::domain::model::MailConfig;
#[path = "mail_protocol.rs"]
mod protocol;
use crate::storage::secrets::{environment_secret, get_secret};
use imap_proto::types::{
    BodyContentCommon, BodyStructure, ContentEncoding, MessageSection, SectionPath,
};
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
const MAX_HEADER_BYTES: usize = 128 * 1024;
const MAX_BODY_BYTES: usize = 2 * 1024 * 1024;
const MAX_MESSAGES_PER_BATCH: usize = 50;
const UID_WINDOW: u32 = 1_000;

struct BoundedTlsStream(protocol::CapabilityStream<TlsStream<TcpStream>>);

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
            .get_ref()
            .set_read_timeout(Some(timeout.unwrap_or(IO_TIMEOUT)))
            .map_err(imap::Error::Io)
    }
}

type RawSession = imap::Session<BoundedTlsStream>;
struct Session {
    inner: RawSession,
    #[cfg(all(
        any(target_os = "macos", target_os = "windows"),
        feature = "isolated-release"
    ))]
    _credential: Option<crate::storage::env_file::CredentialLease>,
}
impl std::ops::Deref for Session {
    type Target = RawSession;
    fn deref(&self) -> &RawSession {
        &self.inner
    }
}
impl std::ops::DerefMut for Session {
    fn deref_mut(&mut self) -> &mut RawSession {
        &mut self.inner
    }
}
#[cfg(all(
    any(target_os = "macos", target_os = "windows"),
    feature = "isolated-release"
))]
fn credential_lease(
    config: &MailConfig,
) -> Result<Option<crate::storage::env_file::CredentialLease>, String> {
    crate::storage::env_file::global()
        .ok()
        .map(|env| env.lease(&config.secret_env))
        .transpose()
}

pub(crate) type IdleSockets = Arc<Mutex<HashMap<String, TcpStream>>>;

// Live IDLE and manual original reads use separate registries. Refreshing live
// mail never interrupts an active poll or a manual original read.
struct IdleInterrupt {
    sockets: IdleSockets,
    key: String,
    epoch: Arc<AtomicU64>,
    observed_epoch: u64,
}

impl IdleInterrupt {
    fn new(
        source_id: &str,
        sockets: IdleSockets,
        epoch: Arc<AtomicU64>,
        observed_epoch: u64,
    ) -> Self {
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
        if self.requested() {
            Err("IMAP refresh requested".into())
        } else {
            Ok(())
        }
    }

    fn register(&self, stream: &TcpStream) -> Result<(), String> {
        let copy = stream
            .try_clone()
            .map_err(|_| "Could not register IMAP refresh connection".to_string())?;
        let mut sockets = self
            .sockets
            .lock()
            .map_err(|_| "IMAP refresh registry is unavailable".to_string())?;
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

pub(crate) fn validate_config(config: &MailConfig) -> Result<(), String> {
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

pub(crate) fn password(config: &MailConfig) -> Result<String, String> {
    if let Some(secret) = environment_secret(&config.secret_env) {
        return Ok(secret);
    }
    #[cfg(all(
        any(target_os = "macos", target_os = "windows"),
        feature = "isolated-release"
    ))]
    if config.credential_mode == "reference" {
        return Err("邮箱引用的环境变量尚未配置；请检查 .env 或启动环境".into());
    }
    get_secret(&format!(
        "mail:{}",
        if config.credential_id.is_empty() {
            &config.id
        } else {
            &config.credential_id
        }
    ))?
    .ok_or_else(|| "IMAP password or authorization code is not configured".into())
}

// Open a TLS connection and sign in. The polling code selects the mailbox later.
fn connect(config: &MailConfig) -> Result<Session, String> {
    connect_with_interruptor(config, None)
}

fn connect_with_interruptor(
    config: &MailConfig,
    interrupt: Option<&IdleInterrupt>,
) -> Result<Session, String> {
    protocol::guarded("建立连接", || connect_inner(config, interrupt))
}

fn connect_inner(
    config: &MailConfig,
    interrupt: Option<&IdleInterrupt>,
) -> Result<Session, String> {
    #[cfg(all(
        any(target_os = "macos", target_os = "windows"),
        feature = "isolated-release"
    ))]
    let _read = credential_lease(config)?;
    if let Some(interrupt) = interrupt {
        interrupt.check()?;
    }
    let secret = password(config)?;
    connect_authenticated(config, interrupt, &secret)
}

fn connect_authenticated(
    config: &MailConfig,
    interrupt: Option<&IdleInterrupt>,
    secret: &str,
) -> Result<Session, String> {
    #[cfg(all(
        any(target_os = "macos", target_os = "windows"),
        feature = "isolated-release"
    ))]
    let credential = credential_lease(config)?;
    validate_config(config)?;
    let addresses: Vec<_> = (config.host.as_str(), config.port)
        .to_socket_addrs()
        .map_err(|_| "IMAP DNS 解析失败，请检查服务器地址和网络".to_string())?
        .take(8)
        .collect();
    let mut connected = None;
    for address in addresses {
        if let Some(interrupt) = interrupt {
            interrupt.check()?;
        }
        if let Ok(stream) = TcpStream::connect_timeout(&address, Duration::from_secs(5)) {
            connected = Some(stream);
            break;
        }
    }
    let stream =
        connected.ok_or_else(|| "IMAP TCP 连接失败，请检查网络、代理和 TLS 端口".to_string())?;
    if let Some(interrupt) = interrupt {
        interrupt.register(&stream)?;
    }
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
    let stream = protocol::guarded("TLS 握手", || {
        tls.connect(&config.host, stream)
            .map_err(|_| "IMAP TLS 握手或证书校验失败，请检查服务器和网络代理".to_string())
    })?;
    let mut client = imap::Client::new(BoundedTlsStream(protocol::CapabilityStream::new(stream)));
    client
        .read_greeting()
        .map_err(|error| protocol::classify("服务器问候", error))?;
    let inner = protocol::guarded("认证", || {
        client
            .login(&config.username, &secret)
            .map_err(|(error, _)| protocol::classify("认证", error))
    })?;
    Ok(Session {
        inner,
        #[cfg(all(
            any(target_os = "macos", target_os = "windows"),
            feature = "isolated-release"
        ))]
        _credential: credential,
    })
}

// Move blocking email work onto a worker thread so other app tasks can continue.
pub async fn poll(config: &MailConfig, cursor: Option<&MailCursor>) -> Result<MailBatch, String> {
    log::info!(
        "IMAP_OPERATION source={} stage=poll",
        &crate::storage::db::token_hash(&config.id)[..12]
    );
    let config = config.clone();
    let cursor = cursor.cloned();
    tokio::task::spawn_blocking(move || {
        let mut session = connect(&config)?;
        let result = protocol::guarded("收取邮件", || {
            poll_session(&mut session, &config.mailbox, cursor.as_ref())
        });
        protocol::finish(&mut session, result.is_ok());
        result
    })
    .await
    .map_err(|error| protocol::worker_error("后台工作线程", error))?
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
        .map_err(|error| protocol::classify("查询服务器能力", error))?
        .has_str("IDLE");
    // EXAMINE is intentionally used everywhere. Never SELECT, STORE, or EXPUNGE.
    let mailbox = protocol::examine(session, mailbox_name)?;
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
    encoding: String,
    charset: Option<String>,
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
                    encoding: match other.transfer_encoding {
                        ContentEncoding::QuotedPrintable => "quoted-printable",
                        ContentEncoding::Base64 => "base64",
                        ContentEncoding::EightBit => "8bit",
                        ContentEncoding::Binary => "binary",
                        ContentEncoding::SevenBit => "7bit",
                        ContentEncoding::Other(value) => value,
                    }
                    .to_owned(),
                    charset: common.ty.params.as_ref().and_then(|values| {
                        values
                            .iter()
                            .find(|(key, _)| key.eq_ignore_ascii_case("charset"))
                            .map(|(_, value)| value.to_string())
                    }),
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
fn read_message<T: Read + Write>(
    session: &mut imap::Session<T>,
    uid: u32,
) -> Result<Option<MailMessage>, String> {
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
    if header.len() > MAX_HEADER_BYTES
        || (header.len() == MAX_HEADER_BYTES && !header.ends_with(b"\r\n\r\n"))
    {
        return Err("IMAP server exceeded the requested header size limit".into());
    }
    let mut result = header_message(uid, header);
    let mut parts = Vec::new();
    if let Some(structure) = message.bodystructure() {
        text_parts(structure, &[], &mut parts);
    }
    // HTML alternatives often contain real destinations missing from text/plain.
    // Convert the HTML to inert text first, with a bounded plain-text fallback.
    let selected: Vec<_> = [true, false]
        .into_iter()
        .filter_map(|html| {
            parts
                .iter()
                .find(|part| part.is_html == html && part.octets > 0)
                .cloned()
        })
        .collect();
    drop(metadata);
    if selected.is_empty() {
        result.body = "[No readable text body. Attachments were not fetched.]".into();
        return Ok(Some(result));
    }
    for part in selected {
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
            .section(&SectionPath::Part(part.path.clone(), None))
            .unwrap_or_default();
        if mime.len() > MAX_HEADER_BYTES || body.len() > MAX_BODY_BYTES {
            return Err("IMAP server exceeded the requested text size limit".into());
        }
        if let Ok(text) = decode_text_part(&part, mime, body) {
            if !text.trim().is_empty() {
                result.body = text;
                return Ok(Some(result));
            }
        }
    }
    result.body = "[Text body could not be decoded. Attachments were not fetched.]".into();
    Ok(Some(result))
}

// BODYSTRUCTURE remains authoritative when a server omits a part's MIME headers.
// Decode once from MIME metadata, never by guessing from text that resembles QP/base64.
fn decode_text_part(part: &TextPart, mime: &[u8], body: &[u8]) -> Result<String, String> {
    let headers = mailparse::parse_headers(mime)
        .map(|(h, _)| h)
        .unwrap_or_default();
    let encoding = headers
        .get_first_value("Content-Transfer-Encoding")
        .unwrap_or_else(|| part.encoding.clone())
        .trim()
        .to_ascii_lowercase();
    if !["quoted-printable", "base64", "7bit", "8bit", "binary"].contains(&encoding.as_str()) {
        return Err("unsupported transfer encoding".into());
    }
    let content_type = headers
        .get_first_value("Content-Type")
        .unwrap_or_else(|| format!("text/{}", if part.is_html { "html" } else { "plain" }));
    let parsed = mailparse::parse_content_type(&content_type);
    let charset = parsed
        .params
        .get("charset")
        .cloned()
        .or_else(|| part.charset.clone())
        .unwrap_or_else(|| "utf-8".into());
    if charset.contains(['\r', '\n', '"']) {
        return Err("invalid charset".into());
    }
    let truncated = part.octets as usize > body.len();
    let mut encoded = body.to_vec();
    if truncated && encoding == "quoted-printable" {
        if encoded.ends_with(b"=") {
            encoded.pop();
        } else if encoded.len() >= 2
            && encoded[encoded.len() - 2] == b'='
            && encoded[encoded.len() - 1].is_ascii_hexdigit()
        {
            encoded.truncate(encoded.len() - 2);
        }
    }
    if truncated && encoding == "base64" {
        encoded.retain(|b| !b.is_ascii_whitespace());
        encoded.truncate(encoded.len() / 4 * 4);
    }
    let mut raw=format!("Content-Type: text/plain; charset=\"{charset}\"\r\nContent-Transfer-Encoding: {encoding}\r\n\r\n").into_bytes();
    raw.extend_from_slice(&encoded);
    let mail = mailparse::parse_mail(&raw).map_err(|_| "invalid MIME")?;
    let mut decoded = mail
        .get_body_raw()
        .map_err(|_| "invalid transfer encoding")?;
    let decoder =
        encoding_rs::Encoding::for_label(charset.as_bytes()).ok_or("unsupported charset")?;
    if truncated && decoder == encoding_rs::UTF_8 {
        if let Err(error) = std::str::from_utf8(&decoded) {
            if error.error_len().is_none() {
                decoded.truncate(error.valid_up_to());
            }
        }
    }
    let (text, errors) = decoder.decode_without_bom_handling(&decoded);
    if errors {
        return Err("invalid charset data".into());
    }
    let text = if part.is_html {
        html_text(&text)
    } else {
        text.into_owned()
    };
    let mut excerpt: String = text
        .chars()
        .filter(|c| !c.is_control() || matches!(*c, '\n' | '\t' | '\r'))
        .collect();
    if truncated {
        excerpt.push_str("\n[Body excerpt truncated.]");
    }
    Ok(excerpt)
}

pub fn body_usable(message: &MailMessage) -> bool {
    !message
        .body
        .replace("[Body excerpt truncated.]", "")
        .trim()
        .is_empty()
        && !message.body.starts_with("[No readable text body.")
        && !message.body.starts_with("[Text body could not be decoded.")
        && !suspect_encoded_body(&message.body)
}
// Legacy cached messages may predate MIME metadata fallback. Do not decode them heuristically.
pub fn suspect_encoded_body(body: &str) -> bool {
    let bytes = body.as_bytes();
    let escaped = bytes
        .windows(3)
        .filter(|v| v[0] == b'=' && v[1].is_ascii_hexdigit() && v[2].is_ascii_hexdigit())
        .count();
    escaped >= 8 && escaped * 3 > bytes.len() / 2
}

// No HTML is rendered and no remote resources are requested.
// Turn HTML email into plain text suitable for summarizing or speaking.
fn html_text(html: &str) -> String {
    let mut result = String::new();
    let mut remaining = html;
    let mut ignored: Option<String> = None;
    let mut anchor: Option<(usize, String)> = None;
    while !remaining.is_empty() {
        if remaining.starts_with("<!--") {
            remaining = remaining
                .find("-->")
                .map_or("", |end| &remaining[end + 3..]);
        } else if remaining.starts_with('<') {
            let Some(end) = html_tag_end(remaining) else {
                break;
            };
            let raw_tag = remaining[1..end].trim();
            let tag = remaining[1..end].trim().to_ascii_lowercase();
            let name = tag
                .split_whitespace()
                .next()
                .unwrap_or("")
                .trim_end_matches('/');
            if ignored.is_none() && name == "a" {
                anchor = html_href(raw_tag).map(|url| (result.len(), url));
            } else if ignored.is_none() && name == "/a" {
                if let Some((start, url)) = anchor.take() {
                    let label = result[start..].trim().replace(['[', ']'], "");
                    result.truncate(start);
                    if label.is_empty() || label == url {
                        result.push_str(&url);
                    } else {
                        result.push_str(&format!("[{label}](<{url}>)"));
                    }
                }
            }
            if ignored.is_none() && name == "img" {
                if let Some(alt) =
                    html_attribute(raw_tag, "alt").filter(|value| !value.trim().is_empty())
                {
                    result.push_str(&alt.replace(['[', ']'], ""));
                }
            }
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
                    "br" | "p" | "/p" | "div" | "/div" | "li" | "/li" | "tr" | "footer" | "/footer"
                )
            {
                result.push('\n');
            }
            remaining = &remaining[end + 1..];
        } else {
            let end = remaining.find('<').unwrap_or(remaining.len());
            if ignored.is_none() {
                result.push_str(&decode_entities(&remaining[..end]));
            }
            remaining = &remaining[end..];
        }
    }
    result
        .lines()
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

fn html_tag_end(text: &str) -> Option<usize> {
    let mut quote = None;
    for (index, ch) in text.char_indices().skip(1) {
        if Some(ch) == quote {
            quote = None;
        } else if quote.is_none() {
            if ch == '\'' || ch == '"' {
                quote = Some(ch);
            } else if ch == '>' {
                return Some(index);
            }
        }
    }
    None
}

fn html_href(tag: &str) -> Option<String> {
    let value = html_attribute(tag, "href")?;
    let url = reqwest::Url::parse(&value).ok()?;
    (matches!(url.scheme(), "http" | "https" | "mailto")
        && url.username().is_empty()
        && url.password().is_none())
    .then_some(value)
}
fn html_attribute(tag: &str, attribute: &str) -> Option<String> {
    let bytes = tag.as_bytes();
    let mut at = 1;
    while at < bytes.len() {
        while at < bytes.len() && bytes[at].is_ascii_whitespace() {
            at += 1;
        }
        let start = at;
        while at < bytes.len() && !bytes[at].is_ascii_whitespace() && bytes[at] != b'=' {
            at += 1;
        }
        let name = &tag[start..at];
        while at < bytes.len() && bytes[at].is_ascii_whitespace() {
            at += 1;
        }
        if bytes.get(at) != Some(&b'=') {
            continue;
        }
        at += 1;
        while at < bytes.len() && bytes[at].is_ascii_whitespace() {
            at += 1;
        }
        let quote = bytes.get(at).copied().filter(|b| matches!(b, b'\'' | b'"'));
        if quote.is_some() {
            at += 1;
        }
        let start = at;
        while at < bytes.len()
            && if let Some(q) = quote {
                bytes[at] != q
            } else {
                !bytes[at].is_ascii_whitespace()
            }
        {
            at += 1;
        }
        let value = decode_entities(&tag[start..at]);
        if quote.is_some() {
            at += 1;
        }
        if name.eq_ignore_ascii_case(attribute) {
            return Some(value.trim().to_owned());
        }
    }
    None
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
    test_with_secret(config, password(config)?).await
}

pub async fn test_with_secret(config: &MailConfig, mut secret: String) -> Result<String, String> {
    log::info!(
        "IMAP_OPERATION source={} stage=connection_test",
        &crate::storage::db::token_hash(&config.id)[..12]
    );
    let config = config.clone();
    tokio::task::spawn_blocking(move || {
        let connection = protocol::guarded("测试连接", || {
            connect_authenticated(&config, None, &secret)
        });
        unsafe {
            secret.as_bytes_mut().fill(0);
        }
        let mut session = connection?;
        let result: Result<String, String> = protocol::guarded("邮箱测试", || {
            protocol::examine(&mut session, &config.mailbox)?;
            let idle = session
                .capabilities()
                .map_err(|error| protocol::classify("查询服务器能力", error))?
                .has_str("IDLE");
            Ok(if idle {
                "只读连接验证成功，支持 IDLE"
            } else {
                "只读连接验证成功，使用定时轮询"
            }
            .to_string())
        });
        protocol::finish(&mut session, result.is_ok());
        result
    })
    .await
    .map_err(|error| protocol::worker_error("后台工作线程", error))?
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
    if epoch.load(Ordering::SeqCst) != observed_epoch {
        return Ok(true);
    }
    let config = config.clone();
    let idle_epoch = epoch.clone();
    let wait_seconds = seconds.clamp(1, 60);
    let idle_result = tokio::task::spawn_blocking(move || {
        let interrupt = IdleInterrupt::new(&config.id, interrupts, idle_epoch, observed_epoch);
        let result: Result<Option<bool>, String> = (|| {
            let mut session = connect_with_interruptor(&config, Some(&interrupt))?;
            let result: Result<Option<bool>, String> = protocol::guarded("等待新邮件", || {
                interrupt.check()?;
                protocol::examine(&mut session, &config.mailbox)?;
                let supports_idle = session
                    .capabilities()
                    .map_err(|error| protocol::classify("查询服务器能力", error))?
                    .has_str("IDLE");
                interrupt.check()?;
                if !supports_idle {
                    return Ok(None);
                }
                let outcome = session
                    .idle()
                    .map_err(|_| "Could not start IMAP IDLE".to_string())?
                    .wait_with_timeout(Duration::from_secs(wait_seconds))
                    .map_err(|_| {
                        "IMAP IDLE connection ended; reconnecting is required".to_string()
                    })?;
                Ok(Some(matches!(
                    outcome,
                    imap::extensions::idle::WaitOutcome::MailboxChanged
                )))
            });
            if !interrupt.requested() {
                protocol::finish(&mut session, result.is_ok());
            }
            result
        })();
        // Socket shutdown is the successful wakeup path, not a mail failure.
        if interrupt.requested() {
            Ok(Some(true))
        } else {
            result
        }
    })
    .await
    .map_err(|error| protocol::worker_error("后台工作线程", error))?;
    if epoch.load(Ordering::SeqCst) != observed_epoch {
        return Ok(true);
    }
    match idle_result? {
        Some(changed) => Ok(changed),
        None => {
            for _ in 0..wait_seconds {
                if epoch.load(Ordering::SeqCst) != observed_epoch {
                    return Ok(true);
                }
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
        client
            .set_read_timeout(Some(Duration::from_secs(1)))
            .unwrap();
        let sockets = Arc::new(Mutex::new(HashMap::new()));
        let epoch = Arc::new(AtomicU64::new(0));
        let first = IdleInterrupt::new("mail", sockets.clone(), epoch.clone(), 0);
        first.register(&client).unwrap();
        let second = IdleInterrupt::new("mail", sockets.clone(), epoch.clone(), 0);
        second.register(&client).unwrap();
        drop(first);
        assert_eq!(sockets.lock().unwrap().len(), 1);
        epoch.fetch_add(1, Ordering::SeqCst);
        for stream in sockets.lock().unwrap().values() {
            stream.shutdown(Shutdown::Both).unwrap();
        }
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryIndex {
    pub uid_validity: u32,
    pub uids: Vec<u32>,
}
pub fn history_dates(from: &str, through: &str) -> Result<(String, String), String> {
    let start = chrono::NaiveDate::parse_from_str(from, "%Y-%m-%d").map_err(|_| "开始日期无效")?;
    let end = chrono::NaiveDate::parse_from_str(through, "%Y-%m-%d").map_err(|_| "结束日期无效")?;
    if end < start || (end - start).num_days() > 365 {
        return Err("请选择不超过366天的有效日期范围".into());
    }
    let exclusive = end.succ_opt().ok_or("日期超出范围")?;
    Ok((
        start.format("%d-%b-%Y").to_string(),
        exclusive.format("%d-%b-%Y").to_string(),
    ))
}
pub async fn history_index(
    config: &MailConfig,
    from: &str,
    through: &str,
) -> Result<HistoryIndex, String> {
    let (from, to) = history_dates(from, through)?;
    let config = config.clone();
    tokio::task::spawn_blocking(move || {
        let mut session = connect(&config)?;
        let result = protocol::guarded("历史邮件范围检查", || {
            let mailbox = protocol::examine(&mut session, &config.mailbox)?;
            let uid_validity = mailbox
                .uid_validity
                .filter(|v| *v > 0)
                .ok_or("邮箱没有提供有效的UIDVALIDITY")?;
            let found = session
                .uid_search(format!("SINCE {from} BEFORE {to}"))
                .map_err(|e| protocol::classify("历史邮件查询", e))?;
            if found.len() > 5000 {
                return Err("范围内超过5000封邮件，请缩小日期范围；尚未读取正文或调用AI".into());
            }
            let mut uids: Vec<_> = found.into_iter().collect();
            uids.sort_unstable();
            Ok(HistoryIndex { uid_validity, uids })
        });
        protocol::finish(&mut session, result.is_ok());
        result
    })
    .await
    .map_err(|e| protocol::worker_error("历史范围检查", e))?
}
pub async fn history_messages(
    config: &MailConfig,
    validity: u32,
    uids: Vec<u32>,
) -> Result<Vec<MailMessage>, String> {
    if uids.len() > 50 {
        return Err("历史读取批次过大".into());
    }
    let config = config.clone();
    tokio::task::spawn_blocking(move || {
        let mut session = connect(&config)?;
        let result = protocol::guarded("历史邮件只读读取", || {
            let mailbox = protocol::examine(&mut session, &config.mailbox)?;
            if mailbox.uid_validity != Some(validity) {
                return Err("邮箱版本已改变，请重新检查日期范围；没有修改实时游标".into());
            }
            let mut messages = Vec::new();
            for uid in uids {
                if let Some(message) = read_message(&mut session, uid)? {
                    messages.push(message);
                }
            }
            Ok(messages)
        });
        protocol::finish(&mut session, result.is_ok());
        result
    })
    .await
    .map_err(|e| protocol::worker_error("历史邮件读取", e))?
}

// Manual original reads have their own cancellation registry. A timed-out read
// closes only its socket and retains the shared permit until its worker exits.
struct OriginalReadCancel {
    sockets: IdleSockets,
    epoch: Arc<AtomicU64>,
}
impl Drop for OriginalReadCancel {
    fn drop(&mut self) {
        self.epoch.fetch_add(1, Ordering::SeqCst);
        if let Ok(sockets) = self.sockets.lock() {
            for socket in sockets.values() {
                let _ = socket.shutdown(Shutdown::Both);
            }
        }
    }
}
async fn original_worker<F>(
    permit: Arc<tokio::sync::OwnedSemaphorePermit>,
    limit: Duration,
    read: F,
) -> Result<MailMessage, String>
where
    F: FnOnce(IdleInterrupt) -> Result<MailMessage, String> + Send + 'static,
{
    let sockets = Arc::new(Mutex::new(HashMap::new()));
    let epoch = Arc::new(AtomicU64::new(0));
    let cancel = OriginalReadCancel {
        sockets: sockets.clone(),
        epoch: epoch.clone(),
    };
    let interrupt = IdleInterrupt::new("original-read", sockets, epoch, 0);
    let mut worker = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        read(interrupt)
    });
    let result = match tokio::time::timeout(limit, &mut worker).await {
        Ok(result) => result.map_err(|error| protocol::worker_error("原文读取线程", error))?,
        Err(_) => Err("邮件原文读取超时，请重试；未发起 AI 请求".into()),
    };
    drop(cancel);
    result
}
pub async fn history_original(
    config: &MailConfig,
    validity: u32,
    uid: u32,
    permit: Arc<tokio::sync::OwnedSemaphorePermit>,
) -> Result<MailMessage, String> {
    let config = config.clone();
    let started = std::time::Instant::now();
    let result = original_worker(permit, Duration::from_secs(60), move |interrupt| {
        let mut session = connect_with_interruptor(&config, Some(&interrupt))?;
        let result = protocol::guarded("邮件原文只读重读", || {
            let mailbox = protocol::examine(&mut session, &config.mailbox)?;
            if mailbox.uid_validity != Some(validity) {
                return Err("邮箱版本已改变，请重新检查日期范围；没有修改实时游标".into());
            }
            read_message(&mut session, uid)?.ok_or("邮件已从服务器移除，无法加载正文".into())
        });
        protocol::finish(&mut session, result.is_ok());
        result
    })
    .await;
    match &result {
        Ok(_) => log::info!(
            "MAIL_ORIGINAL_COMPLETED elapsed_ms={}",
            started.elapsed().as_millis()
        ),
        Err(error) => log::warn!(
            "MAIL_ORIGINAL_FAILED category={} elapsed_ms={}",
            crate::app::diagnostics::category(error),
            started.elapsed().as_millis()
        ),
    }
    result
}

#[cfg(test)]
mod history_range_tests {
    #[test]
    fn historical_dates_are_bounded_and_end_date_is_inclusive() {
        assert_eq!(
            super::history_dates("2026-10-01", "2026-10-07").unwrap(),
            ("01-Oct-2026".into(), "08-Oct-2026".into())
        );
        assert!(super::history_dates("2026-10-08", "2026-10-07").is_err());
        assert!(super::history_dates("2024-01-01", "2026-10-07").is_err());
        assert!(super::history_dates("2026-10-01\r\nSTORE", "2026-10-07").is_err());
    }
}

#[cfg(test)]
mod readonly_history_protocol_tests {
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
        let mime =
            "Content-Type: text/plain; charset=UTF-8\r\nContent-Transfer-Encoding: 7bit\r\n\r\n";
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
}

fn header_message(uid: u32, header: &[u8]) -> MailMessage {
    let headers = mailparse::parse_headers(header)
        .map(|(headers, _)| headers)
        .unwrap_or_default();
    let value = |name: &str| headers.get_first_value(name).unwrap_or_default();
    MailMessage {
        uid,
        subject: value("Subject"),
        from: value("From"),
        date: value("Date"),
        body: String::new(),
    }
}
pub async fn history_headers(
    config: &MailConfig,
    validity: u32,
    uids: Vec<u32>,
) -> Result<Vec<MailMessage>, String> {
    if uids.len() > 5000 {
        return Err("邮件范围过大".into());
    }
    if uids.is_empty() {
        return Ok(vec![]);
    }
    let config = config.clone();
    tokio::task::spawn_blocking(move || {
        let mut session = connect(&config)?;
        let result = protocol::guarded("读取邮件标题", || {
            if protocol::examine(&mut session, &config.mailbox)?.uid_validity != Some(validity) {
                return Err("邮箱版本已改变，请重新检查范围".into());
            }
            let mut output = Vec::new();
            for batch in uids.chunks(50) {
                let sequence = batch
                    .iter()
                    .map(u32::to_string)
                    .collect::<Vec<_>>()
                    .join(",");
                let records = session
                    .uid_fetch(
                        sequence,
                        format!("(UID BODY.PEEK[HEADER]<0.{MAX_HEADER_BYTES}>)"),
                    )
                    .map_err(|e| protocol::classify("读取邮件标题", e))?;
                for record in records.iter() {
                    if let Some(uid) = record.uid.filter(|id| batch.contains(id)) {
                        let header = record.header().ok_or("服务器没有返回邮件头，请重试")?;
                        if header.len() > MAX_HEADER_BYTES
                            || (header.len() == MAX_HEADER_BYTES && !header.ends_with(b"\r\n\r\n"))
                        {
                            return Err("邮件头超过读取上限，无法完整读取标题".into());
                        }
                        output.push(header_message(uid, header));
                    }
                }
            }
            Ok(output)
        });
        protocol::finish(&mut session, result.is_ok());
        result
    })
    .await
    .map_err(|e| protocol::worker_error("读取邮件标题", e))?
}

#[cfg(test)]
mod metadata_decode_tests {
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
}

#[cfg(test)]
mod mime_decoding_tests {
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
            html_text(
                r#"<a href="https://track.example.test/?x=1&amp;amp;y=2">Open</a> &amp; text"#
            ),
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
}

#[cfg(test)]
mod original_deadline_tests {
    use super::*;
    #[tokio::test]
    async fn deadline_interrupts_only_the_manual_read_and_releases_its_limiter() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (_stream, _) = listener.accept().unwrap();
            std::thread::sleep(Duration::from_millis(200));
        });
        let slots = Arc::new(tokio::sync::Semaphore::new(1));
        let permit = Arc::new(slots.clone().acquire_owned().await.unwrap());
        let result = original_worker(permit, Duration::from_millis(30), move |interrupt| {
            let mut stream = std::net::TcpStream::connect(address).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            interrupt.register(&stream).unwrap();
            let mut byte = [0; 1];
            let _ = stream.read(&mut byte);
            Err("Fixture read ended".into())
        })
        .await
        .unwrap_err();
        assert!(result.contains("超时"));
        let _reacquired =
            tokio::time::timeout(Duration::from_secs(1), slots.clone().acquire_owned())
                .await
                .unwrap()
                .unwrap();
        server.join().unwrap();
    }
}
