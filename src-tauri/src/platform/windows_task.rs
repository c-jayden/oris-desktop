//! A UUID-scoped, least-privilege interactive task. Every native action must
//! inspect actual action/principal/trigger/settings against this contract first.
#[cfg(windows)]
use super::windows_binding::Binding;
use serde::{Deserialize, Serialize};
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Definition {
    pub name: String,
    pub user_sid: String,
    pub executable: String,
    pub arguments: String,
    pub working_directory: String,
    pub marker: String,
}
fn quote(value: &str) -> Result<String, String> {
    if value.chars().any(char::is_control) || value.contains('%') {
        return Err("Task arguments cannot contain control or environment expansion".into());
    }
    let mut output = String::from("\"");
    let mut slashes = 0;
    for value in value.chars() {
        if value == '\\' {
            slashes += 1;
            continue;
        }
        if value == '"' {
            output.extend(std::iter::repeat_n('\\', slashes * 2 + 1));
        } else {
            output.extend(std::iter::repeat_n('\\', slashes));
        }
        slashes = 0;
        output.push(value);
    }
    output.extend(std::iter::repeat_n('\\', slashes * 2));
    output.push('"');
    Ok(output)
}
fn xml(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}
impl Definition {
    #[cfg(windows)]
    pub fn for_binding(binding: &Binding) -> Result<Self, String> {
        binding.metadata()?;
        let spec = binding.spec();
        let mut arguments = spec.arguments();
        if !binding.workers {
            arguments.push("--no-workers".into());
        }
        let arguments = arguments
            .iter()
            .map(|value| quote(value.to_str().ok_or("Task paths must be Unicode")?))
            .collect::<Result<Vec<_>, _>>()?
            .join(" ");
        let executable = spec
            .service_binary
            .to_str()
            .ok_or("Task executable must be Unicode")?
            .to_owned();
        let working_directory = binding
            .package
            .to_str()
            .ok_or("Task directory must be Unicode")?
            .to_owned();
        quote(&executable)?;
        quote(&working_directory)?;
        Ok(Self {
            name: binding.task_name(),
            user_sid: binding.user_sid.clone(),
            executable,
            arguments,
            working_directory,
            marker: format!(
                "ORIS:{}:{}:{}",
                binding.installation_id, binding.database_id, binding.manifest_sha256
            ),
        })
    }
    pub fn xml(&self, login: bool) -> String {
        format!(
            r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.3" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task"><RegistrationInfo><URI>\{}</URI></RegistrationInfo><Triggers><LogonTrigger><Enabled>{}</Enabled><UserId>{}</UserId></LogonTrigger></Triggers><Principals><Principal id="Owner"><UserId>{}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal></Principals><Settings><MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy><DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries><StopIfGoingOnBatteries>false</StopIfGoingOnBatteries><AllowHardTerminate>true</AllowHardTerminate><StartWhenAvailable>false</StartWhenAvailable><RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable><Enabled>false</Enabled><Hidden>false</Hidden><RunOnlyIfIdle>false</RunOnlyIfIdle><WakeToRun>false</WakeToRun><ExecutionTimeLimit>PT0S</ExecutionTimeLimit><RestartOnFailure><Interval>PT1M</Interval><Count>3</Count></RestartOnFailure></Settings><Data>{}</Data><Actions Context="Owner"><Exec><Command>{}</Command><Arguments>{}</Arguments><WorkingDirectory>{}</WorkingDirectory></Exec></Actions></Task>"#,
            xml(&self.name),
            login,
            xml(&self.user_sid),
            xml(&self.user_sid),
            xml(&self.marker),
            xml(&self.executable),
            xml(&self.arguments),
            xml(&self.working_directory)
        )
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn windows_argument_quoting_preserves_spaces_quotes_and_trailing_slashes() {
        assert_eq!(quote("a b").unwrap(), "\"a b\"");
        assert_eq!(quote("a\\").unwrap(), "\"a\\\\\"");
        assert_eq!(quote("a\"b").unwrap(), "\"a\\\"b\"");
        assert!(quote("%UNTRUSTED%").is_err());
        assert!(quote("bad\npath").is_err());
    }
    #[test]
    fn task_xml_has_no_shell_password_or_elevated_principal() {
        let definition = Definition {
            name: "ORIS-Service-id".into(),
            user_sid: "S-1-5-21-1".into(),
            executable: r"C:\User path\oris-service.exe".into(),
            arguments: "--background".into(),
            working_directory: r"C:\User path".into(),
            marker: "private & marker".into(),
        };
        let output = definition.xml(false);
        assert!(
            output.contains("InteractiveToken")
                && output.contains("LeastPrivilege")
                && output.contains("<Enabled>false</Enabled>")
                && output.contains("private &amp; marker")
        );
        assert!(
            !output.contains("Password")
                && !output.contains("cmd.exe")
                && !output.contains("HighestAvailable")
        );
    }
}
