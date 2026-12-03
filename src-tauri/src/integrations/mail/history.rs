//! Read-only history ranges and cancellable original-message retrieval.
use super::*;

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
            let mailbox = protocol::examine(&mut session, &config.primary_mailbox())?;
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
            let mailbox = protocol::examine(&mut session, &config.primary_mailbox())?;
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
pub(super) async fn original_worker<F>(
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
            let mailbox = protocol::examine(&mut session, &config.primary_mailbox())?;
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

pub(super) fn header_message(uid: u32, header: &[u8]) -> MailMessage {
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
            if protocol::examine(&mut session, &config.primary_mailbox())?.uid_validity
                != Some(validity)
            {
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
