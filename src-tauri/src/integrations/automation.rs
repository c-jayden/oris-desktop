// Run only scripts the user has configured. Pass message data through stdin.
use crate::domain::model::AutomationRule;
use serde::Serialize;
use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;

const MAX_INPUT_BYTES: usize = 128 * 1024;
const MAX_OUTPUT_BYTES: usize = 64 * 1024;

// Clean up the child process group when this run ends or is cancelled.
struct ProcessGroupGuard(Option<u32>);

impl Drop for ProcessGroupGuard {
    fn drop(&mut self) {
        #[cfg(unix)]
        if let Some(id) = self.0 {
            // A negative PID addresses only the process group created below.
            unsafe {
                libc::kill(-(id as i32), libc::SIGKILL);
            }
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ScriptResult {
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub duration_ms: u64,
    pub success: bool,
}

// Require a real executable path chosen by the user, not a command from message text.
pub fn validate_script(rule: &AutomationRule) -> Result<(), String> {
    let path = Path::new(&rule.executable);
    if !path.is_absolute() {
        return Err("请选择脚本或填写完整路径".into());
    }
    let metadata = std::fs::metadata(path).map_err(|_| "找不到所选脚本，请重新选择".to_string())?;
    if !metadata.is_file() {
        return Err("请选择文件，不能选择文件夹".into());
    }
    #[cfg(target_os = "windows")]
    if !path
        .extension()
        .and_then(|value| value.to_str())
        .is_some_and(|value| value.eq_ignore_ascii_case("exe") || value.eq_ignore_ascii_case("com"))
    {
        return Err("On Windows, select an executable or interpreter such as powershell.exe or python.exe, then add the script path to its arguments.".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o111 == 0 {
            return Err("所选文件没有执行权限，请先为脚本添加执行权限".into());
        }
    }
    if rule.args.len() > 32 || rule.args.iter().any(|argument| argument.len() > 4096) {
        return Err("脚本参数过多或过长".into());
    }
    if !(1..=120).contains(&rule.timeout_seconds) {
        return Err("执行时限应为 1–120 秒".into());
    }
    Ok(())
}

// Stop collecting output when it grows beyond the allowed size.
async fn read_bounded(mut reader: impl AsyncRead + Unpin) -> Result<Vec<u8>, String> {
    let mut output = Vec::new();
    let mut buffer = [0_u8; 4096];
    loop {
        let count = reader
            .read(&mut buffer)
            .await
            .map_err(|_| "Could not read script output".to_string())?;
        if count == 0 {
            return Ok(output);
        }
        if output.len() + count > MAX_OUTPUT_BYTES {
            return Err("Script output exceeded 64 KB; process was stopped".into());
        }
        output.extend_from_slice(&buffer[..count]);
    }
}

/// The caller authorizes the rule. Event/model content is data on stdin only.
// Start the fixed program directly and send JSON through its standard input.
pub async fn run_script(
    rule: &AutomationRule,
    payload: serde_json::Value,
) -> Result<ScriptResult, String> {
    validate_script(rule)?;
    let mut input = serde_json::to_vec(&payload).map_err(|error| error.to_string())?;
    if input.len() > MAX_INPUT_BYTES {
        return Err("Script JSON input exceeded 128 KB".into());
    }
    input.push(b'\n');
    let mut command = Command::new(&rule.executable);
    command
        .args(&rule.args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .env_clear();
    for name in [
        "PATH",
        "HOME",
        "TMPDIR",
        "LANG",
        "LC_ALL",
        "SystemRoot",
        "WINDIR",
        "TEMP",
        "TMP",
        "USERPROFILE",
    ] {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    #[cfg(unix)]
    command.process_group(0);
    #[cfg(target_os = "windows")]
    command.creation_flags(0x08000004); // CREATE_NO_WINDOW | CREATE_SUSPENDED
    let started = Instant::now();
    let mut child = command
        .spawn()
        .map_err(|error| format!("Could not start script: {error}"))?;
    #[cfg(target_os = "windows")]
    let _windows_job = match child
        .id()
        .ok_or_else(|| "Script process has no ID".to_string())
        .and_then(crate::platform::windows::ChildJob::attach)
    {
        Ok(job) => job,
        Err(error) => {
            let _ = child.kill().await;
            return Err(error);
        }
    };
    let mut process_group = ProcessGroupGuard(child.id());
    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| "Script input is unavailable".to_string())?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "Script output is unavailable".to_string())?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| "Script error output is unavailable".to_string())?;
    let completion = tokio::time::timeout(Duration::from_secs(rule.timeout_seconds), async {
        tokio::try_join!(
            async {
                stdin
                    .write_all(&input)
                    .await
                    .map_err(|_| "Script closed its JSON input".to_string())?;
                stdin
                    .shutdown()
                    .await
                    .map_err(|_| "Could not close script input".to_string())?;
                drop(stdin);
                Ok::<(), String>(())
            },
            read_bounded(stdout),
            read_bounded(stderr),
            async {
                child
                    .wait()
                    .await
                    .map_err(|_| "Could not wait for script".to_string())
            },
        )
    })
    .await;
    match completion {
        Ok(Ok(((), stdout, stderr, status))) => {
            process_group.0 = None;
            Ok(ScriptResult {
                exit_code: status.code(),
                stdout: String::from_utf8_lossy(&stdout).into_owned(),
                stderr: String::from_utf8_lossy(&stderr).into_owned(),
                duration_ms: started.elapsed().as_millis() as u64,
                success: status.success(),
            })
        }
        failed => {
            // Stop descendants too, including processes retaining output pipes.
            drop(process_group);
            let _ = child.kill().await;
            match failed {
                Ok(Err(error)) => Err(error),
                Err(_) => Err(format!(
                    "Script exceeded its {} second timeout; process was stopped",
                    rule.timeout_seconds
                )),
                _ => unreachable!(),
            }
        }
    }
}
