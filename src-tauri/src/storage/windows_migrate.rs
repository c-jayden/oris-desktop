//! Copy-once Windows legacy cutover into explicit fresh development data.
//! Installed startup/supervision/package publication remains a separate gate.
use super::{
    private_files,
    recovery::{self, Report},
    windows_import,
};
use crate::platform::{windows_legacy::Fence, windows_runtime};
use std::{collections::BTreeMap, fs, path::Path};

pub async fn migrate(
    source: &Path,
    target: &Path,
    executable: &Path,
    credentials: &Path,
) -> Result<Report, String> {
    migrate_mode(source, target, executable, credentials, None).await
}
pub async fn migrate_production(
    source: &Path,
    target: &Path,
    executable: &Path,
    credentials: &Path,
    signer: &str,
) -> Result<Report, String> {
    migrate_mode(source, target, executable, credentials, Some(signer)).await
}
async fn migrate_mode(
    source: &Path,
    target: &Path,
    executable: &Path,
    credentials: &Path,
    signer: Option<&str>,
) -> Result<Report, String> {
    crate::platform::windows_files::validate(credentials)?;
    let credentials_owned = if credentials.exists() {
        crate::platform::windows_files::owned_path(credentials, true)?;
        credentials
            .canonicalize()
            .map_err(|_| "Legacy credential directory unavailable")?
    } else {
        credentials.to_owned()
    };
    let credentials = credentials_owned.as_path();
    recovery::path(source, false)?;
    if signer.is_some() {
        crate::platform::windows_preparation::destination(target)?;
    } else {
        windows_runtime::validate_development_path(target)?;
    }
    let source_owned = source
        .canonicalize()
        .map_err(|_| "Legacy source unavailable")?;
    let source = source_owned.as_path();
    let target_name = target.file_name().ok_or("Migration target name required")?;
    let parent = target.parent().ok_or("Migration parent required")?;
    recovery::path(parent, false)?;
    let parent_owned = parent
        .canonicalize()
        .map_err(|_| "Migration parent unavailable")?;
    let parent = parent_owned.as_path();
    let target_owned = parent.join(target_name);
    let target = target_owned.as_path();
    if target.exists() || target.starts_with(source) || source.starts_with(target) {
        return Err("Migration requires a new directory outside its legacy source".into());
    }
    let fence = Fence::acquire(executable, None)?;
    let _source_lock =
        crate::instance::acquire_lock(source).map_err(|_| "Legacy storage is already owned")?;
    if recovery::receipt(source)?.is_some()
        || super::replay_fence::read(source)?.is_some()
        || source.join("control/windows-development.json").exists()
        || source.join("control/windows-preparation.json").exists()
        || source.join("control/windows-deployment.json").exists()
        || source.join("control/windows-publication.json").exists()
        || source.join("control/windows-install-journal.json").exists()
        || source.join("control/windows-uninstall.json").exists()
    {
        return Err("Managed datasets must be upgraded in place, never cloned".into());
    }
    let backup = recovery::snapshot_locked(source)?;
    let stage = parent.join(format!(".oris-windows-migration-{}", uuid::Uuid::new_v4()));
    // Claim before copying business files; preflight cannot adopt an unmarked
    // old dataset. The copied stage is the only place conversions can write.
    private_files::directory(&stage)?;
    if let Some(signer) = signer {
        crate::platform::windows_preparation::claim(&stage, signer)?;
    } else {
        windows_runtime::claim(&stage)?;
    }
    let mut safe_cleanup = true;
    let result = async {
        recovery::copy_tree(&backup, &stage, &backup, &mut BTreeMap::new())?;
        let database = stage.join("oris.sqlite");
        fs::copy(backup.join("oris.sqlite"), &database)
            .map_err(|_| "Cannot copy consistent Windows database")?;
        recovery::protect_copy(&database)?;
        recovery::sync_copied_file(&database)?;
        fs::remove_file(stage.join("manifest.json"))
            .map_err(|_| "Cannot finalize Windows snapshot copy")?;
        // Read Source declarations from the stopped snapshot, not from a GUI.
        let connection = rusqlite::Connection::open_with_flags(
            &database,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )
        .map_err(|_| "Cannot inspect legacy source references")?;
        let mut query = connection
            .prepare("SELECT data FROM sources ORDER BY id")
            .map_err(|_| "Unsupported legacy source schema")?;
        let sources = query
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(|_| "Cannot read legacy source references")?
            .map(|raw| {
                serde_json::from_str::<crate::domain::model::Source>(
                    &raw.map_err(|_| "Invalid legacy source row")?,
                )
                .map_err(|_| "Invalid legacy source configuration".to_owned())
            })
            .collect::<Result<Vec<_>, String>>()?;
        drop(query);
        drop(connection);
        windows_import::import(&stage, &sources, credentials)?;
        let launch = stage.join("control/launch.json");
        if launch.exists() {
            fs::remove_file(launch).map_err(|_| "Cannot reset legacy launch metadata")?;
        }
        safe_cleanup = false;
        let mut report = recovery::prepare(&stage).await?;
        safe_cleanup = true;
        let mut receipt = recovery::validate(&stage)?;
        receipt.legacy_data_dir = Some(source.to_owned());
        receipt.legacy_executable = Some(fence.executable.clone());
        receipt.legacy_executable_sha256 = Some(fence.sha256.clone());
        receipt.legacy_source_sha256 = Some(recovery::source_fingerprint(source)?);
        receipt.legacy_credentials_dir = Some(credentials.to_owned());
        receipt.backup = backup.clone();
        private_files::put(
            &stage.join("control/installation.json"),
            &serde_json::to_vec_pretty(&receipt)
                .map_err(|_| "Cannot encode Windows migration receipt")?,
        )?;
        if signer.is_some() {
            crate::platform::windows_preparation::finish(&stage)?;
            crate::platform::windows_preparation::publish(&stage, target)?;
        } else {
            windows_runtime::relocate_development(&stage, target)?;
            windows_runtime::publish_development(&stage, target)?;
        }
        report.backup = backup;
        Ok(report)
    }
    .await;
    if safe_cleanup && stage.exists() {
        let _ = fs::remove_dir_all(&stage);
    }
    result.map_err(|error|if !safe_cleanup && stage.exists() {
        format!("Migration preparation failed; retain private stage {} until database closure is confirmed: {error}",stage.display())
    }else{error})
}
