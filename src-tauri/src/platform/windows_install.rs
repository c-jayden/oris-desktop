//! Immutable package/data preparation and journaled installed publication.
//! Runtime contract gating is distinct from native/release acceptance.
use super::{
    windows_binding as binding, windows_package as package, windows_preparation,
    windows_publication::{self, Publication},
    windows_runtime, windows_scheduler, windows_security, windows_task,
};
use crate::storage::{private_files, recovery};
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
};
#[derive(Clone)]
pub struct Legacy {
    pub data: PathBuf,
    pub executable: PathBuf,
    pub credentials: PathBuf,
}
pub struct Options {
    pub development: bool,
    pub workers: bool,
    pub activate: bool,
    pub rollback: bool,
    pub legacy: Option<Legacy>,
}
pub(super) fn default_guard(
    development: bool,
) -> Result<Option<super::windows_discovery::Guard>, String> {
    if development {
        return Ok(None);
    }
    if crate::runtime_identity("service")["installation_contract"] != 1 {
        return Err("Windows production installation remains unavailable in this build".into());
    }
    super::windows_discovery::installation_lock().map(Some)
}
fn copy_package(source: &Path, target: &Path, development: bool) -> Result<(), String> {
    let checked = package::inspect(source, development)?;
    super::windows_files::validate(target)?;
    let parent = target
        .parent()
        .ok_or("Windows package destination parent missing")?;
    super::windows_files::owned_path(parent, true)?;
    if target.exists() || target.starts_with(source) || source.starts_with(target) {
        return Err("Windows package publication requires a new nonoverlapping directory".into());
    }
    let stage = parent.join(format!(".oris-package-install-{}", uuid::Uuid::new_v4()));
    private_files::directory(&stage)?;
    let result = (|| {
        for name in checked
            .manifest
            .files
            .keys()
            .map(String::as_str)
            .chain(std::iter::once("service-package.json"))
            .chain(if checked.signer_sha256.is_some() {
                Some("service-package.cat")
            } else {
                None
            })
        {
            let destination = stage.join(name);
            private_files::directory(destination.parent().ok_or("Package parent missing")?)?;
            fs::copy(source.join(name), &destination)
                .map_err(|_| "Cannot copy verified Windows package")?;
            super::windows_files::protect_copy(&destination)?;
            recovery::sync_copied_file(&destination)?;
        }
        let copied = package::inspect(&stage, development)?;
        if copied.manifest_sha256 != checked.manifest_sha256
            || copied.catalog_sha256 != checked.catalog_sha256
            || copied.signer_sha256 != checked.signer_sha256
        {
            return Err("Windows package changed during copy".into());
        }
        if development {
            windows_runtime::publish_development(&stage, target)?;
        } else {
            windows_runtime::publish_exclusive(&stage, target)?;
        }
        Ok(())
    })();
    if stage.exists() {
        let _ = fs::remove_dir_all(stage);
    }
    result
}
const PUBLICATION: &str = "control/windows-publication.json";
fn read_publication(data: &Path) -> Result<Option<Publication>, String> {
    let Some(bytes) = private_files::read(&data.join(PUBLICATION), 256 * 1024)? else {
        return Ok(None);
    };
    let record: Publication =
        serde_json::from_slice(&bytes).map_err(|_| "Invalid Windows publication intent")?;
    record.validate()?;
    if record.user_sid != windows_security::current_identity()?.user_sid
        || record.data_dir
            != data
                .canonicalize()
                .map_err(|_| "Publication data unavailable")?
    {
        return Err("Publication intent belongs to another user/dataset".into());
    }
    Ok(Some(record))
}
fn save_publication(data: &Path, record: &Publication) -> Result<(), String> {
    record.validate()?;
    let bytes = serde_json::to_vec_pretty(record)
        .map_err(|_| "Cannot encode Windows publication intent")?;
    if bytes.len() > 256 * 1024 {
        return Err("Publication intent exceeds its reader bound".into());
    }
    private_files::put(&data.join(PUBLICATION), &bytes)
}
pub fn publication_pending(data: &Path) -> Result<bool, String> {
    Ok(read_publication(data)?.is_some_and(|record| record.phase != "ready"))
}
fn key(path: &Path) -> String {
    path.to_string_lossy()
        .trim_start_matches(r"\\?\")
        .replace('/', r"\")
        .to_uppercase()
}
fn legacy_matches(data: &Path, input: &Legacy) -> Result<(), String> {
    let receipt = recovery::receipt(data)?.ok_or("Prepared migration receipt missing")?;
    for (actual, expected) in [
        (Some(&input.data), receipt.legacy_data_dir.as_ref()),
        (Some(&input.executable), receipt.legacy_executable.as_ref()),
        (
            Some(&input.credentials),
            receipt.legacy_credentials_dir.as_ref(),
        ),
    ] {
        let actual = actual.ok_or("Explicit legacy input missing")?;
        super::windows_files::validate(actual)?;
        let actual = if actual.exists() {
            actual
                .canonicalize()
                .map_err(|_| "Legacy input unavailable")?
        } else {
            actual.to_owned()
        };
        if expected.is_none_or(|expected| key(expected) != key(&actual)) {
            return Err(
                "Legacy inputs differ from already prepared migration; nothing was recopied".into(),
            );
        }
    }
    Ok(())
}
async fn data_for_install(
    data: &Path,
    checked: &package::Verified,
    options: &Options,
) -> Result<PathBuf, String> {
    if options.development {
        if options.legacy.is_some() {
            return Err(
                "Developer migration remains the separate explicit service migrate command".into(),
            );
        }
        return windows_runtime::preflight_for_install(data);
    }
    let signer = checked
        .signer_sha256
        .as_deref()
        .ok_or("Production signer required")?;
    if data.exists() {
        if options.legacy.is_some() && binding::read(data)?.is_some() {
            return Err(
                "Legacy inputs apply only to first migration, never an installed upgrade".into(),
            );
        }
        if options.legacy.is_none()
            && binding::read(data)?.is_none()
            && windows_runtime::is_retained_user_data(data)?
        {
            windows_preparation::prepare_retained(data, signer).await?;
        }
        let prepared = windows_preparation::for_install(data, signer)?;
        if let Some(input) = &options.legacy {
            legacy_matches(&prepared, input)?;
        }
        return Ok(prepared);
    }
    if let Some(input) = &options.legacy {
        crate::storage::windows_migrate::migrate_production(
            &input.data,
            data,
            &input.executable,
            &input.credentials,
            signer,
        )
        .await?;
        return windows_preparation::for_install(data, signer);
    }
    windows_preparation::initialize(data, signer).await
}
fn code_target(target: &Path, production: bool) -> Result<PathBuf, String> {
    super::windows_files::validate(target)?;
    let parent = target.parent().ok_or("Windows target parent missing")?;
    super::windows_files::owned_path(parent, true)?;
    let target = parent
        .canonicalize()
        .map_err(|_| "Windows target parent unavailable")?
        .join(target.file_name().ok_or("Windows target name required")?);
    if production {
        super::windows_uninstall::retained_outside(
            std::slice::from_ref(&target),
            &super::windows_discovery::local_data_directory()?.join("Packages"),
        )?;
    }
    Ok(target)
}
pub async fn apply(
    data: &Path,
    source: &Path,
    target: &Path,
    options: Options,
) -> Result<Value, String> {
    let source = source
        .canonicalize()
        .map_err(|_| "Windows package source unavailable")?;
    let checked = package::inspect(&source, options.development)?;
    windows_publication::mode(
        options.development,
        options.workers,
        crate::runtime_identity("service")["installation_contract"]
            .as_u64()
            .unwrap_or(0) as u32,
        &checked,
    )?;
    let global = default_guard(options.development)?;
    let target = code_target(target, !options.development)?;
    let selected_data = if data.exists() {
        super::windows_files::owned_path(data, true)?;
        data.canonicalize()
            .map_err(|_| "Selected data directory unavailable")?
    } else {
        code_target(data, !options.development)?
    };
    if target.starts_with(&selected_data)
        || selected_data.starts_with(&target)
        || source.starts_with(&selected_data)
        || selected_data.starts_with(&source)
    {
        return Err("Windows code and business data must not overlap".into());
    }
    if selected_data.exists()
        && binding::read(&selected_data)?
            .is_some_and(|owner| owner.phase == "uninstalled" && owner.package == target)
    {
        return Err("Choose a distinct new code directory when reinstalling retained data".into());
    }
    let data = data_for_install(&selected_data, &checked, &options).await?;
    let installation = super::windows_files::installation_lock(&data)?;
    let receipt = recovery::receipt(&data)?.ok_or("Prepare data before developer install")?;
    let request = Publication {
        schema: 1,
        operation_id: uuid::Uuid::new_v4().to_string(),
        phase: "planned".into(),
        user_sid: windows_security::current_identity()?.user_sid,
        data_dir: data.clone(),
        database_id: receipt.database_id,
        source,
        target,
        manifest_sha256: checked.manifest_sha256.clone(),
        catalog_sha256: checked.catalog_sha256.clone(),
        signer_sha256: checked.signer_sha256.clone(),
        development: options.development,
        workers: options.workers,
        rollback: options.rollback,
        build_id: checked.manifest.build_id.clone(),
        version: checked.manifest.version.clone(),
    };
    request.validate()?;
    let mut record = match read_publication(&data)? {
        Some(old) if old.phase != "ready" => {
            old.same_request(&request)?;
            old
        }
        Some(old) if old.same_request(&request).is_ok() => old,
        _ => {
            if request.target.exists() {
                return Err("Choose a new exclusive code directory for this installation".into());
            }
            request
        }
    };
    let ready = if record.phase == "ready" {
        let ready = binding::load(&data)?;
        record.binding_matches(&ready)?;
        ready
    } else {
        save_publication(&data, &record)?;
        forward(&data, &mut record, global.as_ref(), false).await?
    };
    drop(installation);
    drop(global);
    activate(&data, ready, options.activate).await
}
async fn forward(
    data: &Path,
    record: &mut Publication,
    global: Option<&super::windows_discovery::Guard>,
    retry_identity: bool,
) -> Result<binding::Binding, String> {
    if let Some(current) = binding::read(data)? {
        if current.phase == "ready" {
            windows_scheduler::quiesce(&windows_task::Definition::for_binding(&current)?)?;
            crate::control::lifecycle::stop(data).await?;
        } else if !matches!(current.phase.as_str(), "changing" | "uninstalled") {
            return Err("Removal is pending; publication cannot adopt it".into());
        }
    }
    {
        let _owner = crate::instance::acquire_lock(data)
            .map_err(|_| "Executor stop is unconfirmed; publication remains pending")?;
        let _legacy = recovery::legacy_lock(data)?;
        if recovery::validate(data)?.database_id != record.database_id {
            return Err("Prepared database changed since publication intent".into());
        }
    }
    let checked = if record.target.exists() {
        let checked = package::inspect(&record.target, record.development)?;
        record.package_matches(&checked)?;
        checked
    } else {
        let checked = package::inspect(&record.source, record.development)?;
        record.package_matches(&checked)?;
        copy_package(&record.source, &record.target, record.development)?;
        package::inspect(&record.target, record.development)?
    };
    record.package_matches(&checked)?;
    windows_publication::mode(
        record.development,
        record.workers,
        crate::runtime_identity("service")["installation_contract"]
            .as_u64()
            .unwrap_or(0) as u32,
        &checked,
    )?;
    record.phase = "copied".into();
    save_publication(data, record)?;
    if !binding::staged_for_publication(data, record)? {
        if binding::read(data)?
            .is_some_and(|current| current.phase == "changing" || current.package == record.target)
        {
            return Err("Binding recovery journal is missing/different; do not restage an unknown installed owner".into());
        }
        binding::stage(
            data,
            &record.target,
            record.development,
            record.workers,
            record.rollback,
            global,
        )?;
    }
    record.phase = "binding-staged".into();
    save_publication(data, record)?;
    let ready = binding::commit_stopped_with_identity_retry(data, retry_identity, global)?;
    record.binding_matches(&ready)?;
    record.phase = "ready".into();
    save_publication(data, record)?;
    Ok(ready)
}
async fn activate(data: &Path, ready: binding::Binding, start: bool) -> Result<Value, String> {
    if start {
        let started = crate::control::lifecycle::start(data, Default::default()).await?;
        Ok(json!({"binding":ready,"started":started,"production_accepted":false}))
    } else {
        Ok(json!({"binding":ready,"started":false,"production_accepted":false}))
    }
}
pub async fn reconcile(data: &Path, start: bool, retry_identity: bool) -> Result<Value, String> {
    let data = data
        .canonicalize()
        .map_err(|_| "Windows installed dataset unavailable")?;
    let record = read_publication(&data)?;
    let development = match record.as_ref() {
        Some(record) => record.development,
        None => binding::staged_development(&data)?,
    };
    let global = default_guard(development)?;
    let installation = super::windows_files::installation_lock(&data)?;
    let ready = if let Some(mut record) = record {
        if record.phase == "ready" && !retry_identity {
            let ready = binding::load(&data)?;
            record.binding_matches(&ready)?;
            ready
        } else {
            forward(&data, &mut record, global.as_ref(), retry_identity).await?
        }
    } else {
        binding::commit_stopped_with_identity_retry(&data, retry_identity, global.as_ref())?
    };
    drop(installation);
    drop(global);
    activate(&data, ready, start).await
}
