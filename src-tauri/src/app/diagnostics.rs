// Log stable categories, never arbitrary provider responses or secret-bearing strings.
pub fn category(error: &str) -> &'static str {
    let text = error.to_ascii_lowercase();
    if text.contains("timeout") || text.contains("timed out") || text.contains("超时") {
        "timeout"
    } else if text.contains("tls") || text.contains("certificate") {
        "tls"
    } else if text.contains("401") || text.contains("authentication") || text.contains("认证") {
        "authentication"
    } else if text.contains("permission") || text.contains("denied") || text.contains("权限") {
        "permission"
    } else if text.contains("sqlite") || text.contains("database") || text.contains("数据库") {
        "storage"
    } else if text.contains("config") || text.contains("配置") {
        "configuration"
    } else {
        "redacted_error"
    }
}

pub fn install_panic_logging() {
    std::panic::set_hook(Box::new(|info| {
        if let Some(location) = info.location() {
            let file = location.file().rsplit('/').next().unwrap_or("unknown");
            log::error!(
                "RUST_PANIC file={file} line={} payload=redacted",
                location.line()
            );
        } else {
            log::error!("RUST_PANIC location=unknown payload=redacted");
        }
    }));
}

#[cfg(test)]
mod tests {
    #[test]
    fn diagnostics_do_not_return_sensitive_error_contents() {
        for error in [
            "token=fixture-secret",
            "401 authorization fixture-secret",
            "mail body fixture-secret",
            "https://fixture.invalid/?key=fixture-secret",
        ] {
            assert!(!super::category(error).contains("fixture-secret"));
        }
    }
}
