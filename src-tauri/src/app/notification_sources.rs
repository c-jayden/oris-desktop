// Resolve selected system apps without accepting editable display names or identifiers.
use crate::domain::model::{now_ms, Source};
use serde_json::{json, Value};
use std::collections::HashSet;

pub fn plan(
    existing: &[Source],
    ids: &[String],
    edit: Option<&str>,
    catalog: &[Value],
    options: Option<&crate::domain::notification_policy::NotificationOptions>,
) -> Result<Vec<Source>, String> {
    if let Some(options) = options {
        options.validate()?;
    }
    if ids.is_empty() || ids.len() > 100 || (edit.is_some() && ids.len() != 1) {
        return Err("请选择系统应用，编辑时只能选择一个应用".into());
    }
    let original = edit
        .map(|id| {
            existing
                .iter()
                .find(|s| s.id == id && s.kind == "notification")
                .ok_or("通知来源不存在")
        })
        .transpose()?;
    let mut seen = HashSet::new();
    let mut output = Vec::new();
    for id in ids {
        if !seen.insert(id) {
            continue;
        }
        let app = catalog
            .iter()
            .find(|a| a["bundle_id"].as_str() == Some(id))
            .ok_or("所选应用已不在系统列表中，请重新读取列表")?;
        let name = app["name"]
            .as_str()
            .filter(|n| !n.trim().is_empty())
            .ok_or("系统应用名称不可用")?;
        if existing.iter().any(|s| {
            s.kind == "notification"
                && Some(s.id.as_str()) != edit
                && s.config["bundle_id"].as_str() == Some(id)
        }) {
            if edit.is_some() {
                return Err("此应用已添加，请编辑已有来源".into());
            }
            continue;
        }
        let mut source = original.cloned().unwrap_or_else(|| Source {
            revision: 0,
            id: uuid::Uuid::new_v4().to_string(),
            name: String::new(),
            kind: "notification".into(),
            enabled: true,
            sensitivity: "normal".into(),
            summary_enabled: false,
            token_hint: None,
            config: json!({}),
            created_at: now_ms(),
        });
        source.name = name.into();
        source.config["bundle_id"] = json!(id);
        if let Some(options) = options {
            options.apply(&mut source);
        }
        output.push(source);
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn selection_is_idempotent_and_edit_preserves_source_policy() {
        let apps = vec![
            json!({"bundle_id":"com.example.a","name":"A"}),
            json!({"bundle_id":"com.example.b","name":"B"}),
        ];
        let mut sources = plan(
            &[],
            &["com.example.a".into(), "com.example.a".into()],
            None,
            &apps,
            None,
        )
        .unwrap();
        assert_eq!(sources.len(), 1);
        sources[0].enabled = false;
        sources[0].summary_enabled = true;
        sources[0].config["include_keywords"] = json!(["keep"]);
        assert!(plan(&sources, &["com.example.a".into()], None, &apps, None)
            .unwrap()
            .is_empty());
        let edited = plan(
            &sources,
            &["com.example.b".into()],
            Some(&sources[0].id),
            &apps,
            None,
        )
        .unwrap();
        assert_eq!(edited[0].id, sources[0].id);
        assert!(!edited[0].enabled);
        assert!(edited[0].summary_enabled);
        assert_eq!(edited[0].config["include_keywords"], json!(["keep"]));
        assert_eq!(edited[0].name, "B");
        assert!(plan(&[], &["not-installed".into()], None, &apps, None).is_err());
    }
}
