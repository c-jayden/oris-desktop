// Read and decode new IMAP messages; historical range operations live in mail/history.
mod history;
use history::header_message;
#[cfg(test)]
use history::{history_dates, original_worker};
pub use history::{history_headers, history_index, history_messages, history_original};
mod body;
use body::read_message;
pub use body::{body_usable, suspect_encoded_body};
#[cfg(test)]
use body::{decode_text_part, html_text, TextPart};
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

struct XOAuth2Authenticator {
    user: String,
    access_token: String,
}

impl imap::Authenticator for XOAuth2Authenticator {
    type Response = String;

    fn process(&self, _data: &[u8]) -> Self::Response {
        format!(
            "user={}\x01auth=Bearer {}\x01\x01",
            self.user, self.access_token
        )
    }
}

pub(crate) fn validate_config(config: &MailConfig) -> Result<(), String> {
    if config.id.trim().is_empty()
        || config.host.trim().is_empty()
        || config.username.trim().is_empty()
        || config.mailboxes().is_empty()
    {
        return Err("Mail source ID, host, username, and mailbox are required".into());
    }
    if !config.auth_mode.is_empty()
        && !matches!(
            config.auth_mode.to_ascii_lowercase().as_str(),
            "password" | "xoauth2"
        )
    {
        return Err("IMAP auth_mode must be password or xoauth2".into());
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
        if config.is_xoauth2() {
            let auth = XOAuth2Authenticator {
                user: config.username.clone(),
                access_token: secret.to_owned(),
            };
            client
                .authenticate("XOAUTH2", &auth)
                .map_err(|(error, _)| protocol::classify("XOAUTH2 认证", error))
        } else {
            client
                .login(&config.username, secret)
                .map_err(|(error, _)| protocol::classify("认证", error))
        }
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
            let folders = config.mailboxes();
            for folder in &folders {
                protocol::examine(&mut session, folder)?;
            }
            let idle = session
                .capabilities()
                .map_err(|error| protocol::classify("查询服务器能力", error))?
                .has_str("IDLE");
            let base = if idle {
                "只读连接验证成功，支持 IDLE"
            } else {
                "只读连接验证成功，使用定时轮询"
            };
            Ok(if folders.len() > 1 {
                format!("{base}（已验证 {} 个文件夹）", folders.len())
            } else {
                base.to_string()
            })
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
                protocol::examine(&mut session, &config.primary_mailbox())?;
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
#[path = "mail/refresh_tests.rs"]
mod refresh_tests;

#[cfg(test)]
#[path = "mail/history_range_tests.rs"]
mod history_range_tests;

#[cfg(test)]
#[path = "mail/readonly_history_protocol_tests.rs"]
mod readonly_history_protocol_tests;

#[cfg(test)]
#[path = "mail/metadata_decode_tests.rs"]
mod metadata_decode_tests;

#[cfg(test)]
#[path = "mail/mime_decoding_tests.rs"]
mod mime_decoding_tests;

#[cfg(test)]
#[path = "mail/original_deadline_tests.rs"]
mod original_deadline_tests;

#[cfg(test)]
mod xoauth2_and_folder_tests {
    use super::*;
    use imap::Authenticator;

    #[test]
    fn xoauth2_sasl_payload_follows_rfc_7628_and_validates_auth_mode() {
        let auth = XOAuth2Authenticator {
            user: "alice@example.com".into(),
            access_token: "ya29.token".into(),
        };
        assert_eq!(
            auth.process(b""),
            "user=alice@example.com\x01auth=Bearer ya29.token\x01\x01"
        );

        let mut cfg = MailConfig {
            id: "mail-1".into(),
            host: "imap.gmail.com".into(),
            username: "alice@example.com".into(),
            mailbox: "INBOX, Work，Alerts, INBOX".into(),
            auth_mode: "xoauth2".into(),
            ..Default::default()
        };
        assert!(validate_config(&cfg).is_ok());
        assert!(cfg.is_xoauth2());
        assert_eq!(cfg.mailboxes(), vec!["INBOX", "Work", "Alerts"]);
        assert_eq!(cfg.primary_mailbox(), "INBOX");

        cfg.auth_mode = "invalid_mode".into();
        assert!(validate_config(&cfg).is_err());
    }
}
