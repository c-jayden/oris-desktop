// Compare camera face features with one saved owner profile, entirely on this computer.
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::Mutex;
use std::time::Instant;

type OwnerProfile = Vec<[f32; EMBEDDING_DIM]>;
// Cache errors too: polling must not retry an authorization request every second.
static OWNER_CACHE: Mutex<Option<Result<Option<OwnerProfile>, String>>> = Mutex::new(None);
static IDENTITY_OPERATION: Mutex<()> = Mutex::new(());
const EMBEDDING_DIM: usize = 128;
const MAX_POSE_SAMPLES: usize = 5;
const MIN_USABLE_FRAMES: usize = 3;
// More conservative than SFace's reference LFW threshold (0.363). This is a
// presence convenience signal, not liveness detection or an authentication factor.
// Require every captured face to reach this similarity score. It is not a percentage.
const OWNER_THRESHOLD: f32 = 0.48;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FaceResult {
    pub outcome: String,
    pub detail: String,
    pub enrolled: bool,
    #[serde(default)]
    pub elapsed_ms: u64,
    pub captured_frames: usize,
    pub detected_frames: usize,
    pub usable_frames: usize,
    pub enhanced_frames: usize,
    pub profile_count: usize,
}

fn result(outcome: &str, detail: impl Into<String>, enrolled: bool) -> FaceResult {
    FaceResult {
        outcome: outcome.into(),
        detail: detail.into(),
        enrolled,
        elapsed_ms: 0,
        captured_frames: 0,
        detected_frames: 0,
        usable_frames: 0,
        enhanced_frames: 0,
        profile_count: 0,
    }
}

// Average the face vectors, then scale the result to a standard length for comparison.
fn normalized_mean(features: &[[f32; EMBEDDING_DIM]]) -> Result<[f32; EMBEDDING_DIM], String> {
    if features.is_empty() {
        return Err("未获取到人脸特征，请检查摄像头画面".into());
    }
    let mut mean = [0.0_f32; EMBEDDING_DIM];
    for feature in features {
        for (target, value) in mean.iter_mut().zip(feature) {
            *target += value;
        }
    }
    let norm = mean.iter().map(|x| x * x).sum::<f32>().sqrt();
    if !norm.is_finite() || norm <= f32::EPSILON {
        return Err("人脸特征无效，请重新录入".into());
    }
    for value in &mut mean {
        *value /= norm;
    }
    Ok(mean)
}

// Compare two normalized face vectors. A higher score means a closer match, not a probability.
fn similarity(a: &[f32; EMBEDDING_DIM], b: &[f32; EMBEDDING_DIM]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

// Read the old single-pose format as well as the new bounded list of poses.
fn decode_profile(bytes: &[u8]) -> Result<Vec<[f32; EMBEDDING_DIM]>, String> {
    let (count, offset) = if bytes.starts_with(b"ORISFACE\x01") {
        (1, 9)
    } else if bytes.starts_with(b"ORISFACE\x02") && bytes.len() >= 13 {
        (
            u32::from_le_bytes(bytes[9..13].try_into().map_err(|_| "身份档案无效")?) as usize,
            13,
        )
    } else {
        return Err("身份档案格式不兼容，请移除后重新录入".into());
    };
    if !(1..=MAX_POSE_SAMPLES).contains(&count) || bytes.len() != offset + count * EMBEDDING_DIM * 4
    {
        return Err("身份档案数据异常，请重新录入".into());
    }
    bytes[offset..]
        .chunks_exact(EMBEDDING_DIM * 4)
        .map(|raw| {
            let mut feature = [0.0; EMBEDDING_DIM];
            for (index, chunk) in raw.chunks_exact(4).enumerate() {
                feature[index] = f32::from_le_bytes(chunk.try_into().map_err(|_| "身份档案无效")?);
            }
            normalized_mean(&[feature])
        })
        .collect()
}

fn encode_profile(features: &[[f32; EMBEDDING_DIM]]) -> Result<Vec<u8>, String> {
    if !(1..=MAX_POSE_SAMPLES).contains(&features.len()) {
        return Err("身份角度样本数量无效".into());
    }
    let mut bytes = b"ORISFACE\x02".to_vec();
    bytes.extend_from_slice(&(features.len() as u32).to_le_bytes());
    for feature in features {
        for value in normalized_mean(&[*feature])? {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
    }
    Ok(bytes)
}

// Every usable frame must match an enrolled pose; one good frame is not enough.
fn matches_owner(features: &[[f32; EMBEDDING_DIM]], owner: &[[f32; EMBEDDING_DIM]]) -> bool {
    features.len() >= MIN_USABLE_FRAMES
        && features.iter().all(|feature| {
            owner
                .iter()
                .any(|sample| similarity(feature, sample) >= OWNER_THRESHOLD)
        })
}
fn recent_sample(last: Option<usize>, captured: usize) -> bool {
    captured >= MIN_USABLE_FRAMES
        && last.is_some_and(|index| index < captured && index >= captured.saturating_sub(2))
}

#[cfg(target_os = "macos")]
pub(crate) fn read_legacy_owner_bytes(allow_ui: bool) -> Result<Option<Vec<u8>>, String> {
    use crate::platform::native::ffi;
    let mut pointer = std::ptr::null_mut();
    let mut size = 0;
    let status = unsafe { ffi::oris_identity_read(&mut pointer, &mut size, i32::from(allow_ui)) };
    if status == -25300 {
        return Ok(None);
    }
    if status != 0 {
        return Err(format!("旧身份档案尚未获系统授权（状态码 {status}）"));
    }
    if pointer.is_null() {
        return Err("旧身份档案为空".into());
    }
    if !(0..=8192).contains(&size) {
        unsafe {
            ffi::oris_native_free(pointer);
        }
        return Err("旧身份档案大小异常".into());
    }
    let bytes = unsafe { std::slice::from_raw_parts(pointer.cast::<u8>(), size as usize) }.to_vec();
    unsafe {
        std::ptr::write_bytes(pointer.cast::<u8>(), 0, size as usize);
        ffi::oris_native_free(pointer);
    }
    Ok(Some(bytes))
}

#[cfg(all(target_os = "macos", not(feature = "isolated-release")))]
fn load_owner(allow_ui: bool) -> Result<Option<OwnerProfile>, String> {
    read_legacy_owner_bytes(allow_ui)?
        .map(|mut bytes| {
            let result = decode_profile(&bytes);
            bytes.fill(0);
            result
        })
        .transpose()
}

#[cfg(all(any(target_os = "macos", windows), feature = "isolated-release"))]
pub(crate) fn validate_profile_bytes(bytes: &[u8]) -> Result<(), String> {
    decode_profile(bytes).map(|_| ())
}

#[cfg(all(target_os = "macos", feature = "isolated-release"))]
fn load_owner(allow_ui: bool) -> Result<Option<OwnerProfile>, String> {
    use crate::storage::{legacy_credentials, paths, private_files};
    let path = paths::mac_data_dir()?.join("identity/owner.bin");
    if private_files::read(&path, 8192)?.is_none() && legacy_credentials::pending("identity:owner")
    {
        if !allow_ui {
            return Err("旧身份档案尚未迁移；请显式迁移一次或重新录入".into());
        }
        legacy_credentials::retry_one("identity:owner")?;
    }
    private_files::read(&path, 8192)?
        .map(|mut bytes| {
            let result = if bytes.is_empty() {
                Ok(None)
            } else {
                decode_profile(&bytes).map(Some)
            };
            bytes.fill(0);
            result
        })
        .transpose()
        .map(Option::flatten)
}

#[cfg(all(target_os = "windows", not(feature = "isolated-release")))]
fn load_owner(_allow_ui: bool) -> Result<Option<OwnerProfile>, String> {
    super::windows::read_protected("identity:owner")?
        .map(|mut bytes| {
            let result = decode_profile(&bytes);
            bytes.fill(0);
            result
        })
        .transpose()
}

#[cfg(all(windows, feature = "isolated-release"))]
fn load_owner(_allow_ui: bool) -> Result<Option<OwnerProfile>, String> {
    let path = crate::storage::paths::service_data_dir()?.join("identity/owner.dpapi");
    crate::storage::private_files::read(&path, 65536)?
        .map(|bytes| {
            let mut clear = super::windows_credentials::open_identity(&bytes)?;
            let result = if clear.is_empty() {
                Ok(None)
            } else {
                decode_profile(&clear).map(Some)
            };
            clear.fill(0);
            result
        })
        .transpose()
        .map(Option::flatten)
}
#[cfg(all(windows, feature = "isolated-release"))]
fn save_owner(bytes: &[u8]) -> Result<(), String> {
    decode_profile(bytes)?;
    let path = crate::storage::paths::service_data_dir()?.join("identity/owner.dpapi");
    crate::storage::private_files::put(&path, &super::windows_credentials::seal_identity(bytes)?)
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
fn read_owner() -> Result<Option<OwnerProfile>, String> {
    let mut cache = OWNER_CACHE.lock().map_err(|_| "身份档案暂不可读")?;
    cache.get_or_insert_with(|| load_owner(false)).clone()
}
pub fn identity_profile_status() -> Result<usize, String> {
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    {
        read_owner().map(|profile| profile.map_or(0, |p| p.len()))
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        Ok(0)
    }
}
// Only this explicit UI action may show a Keychain authorization dialog.
pub fn unlock_identity() -> Result<usize, String> {
    let _guard = IDENTITY_OPERATION.lock().map_err(|_| "身份操作正在进行")?;
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    {
        let mut cache = OWNER_CACHE.lock().map_err(|_| "身份档案暂不可读")?;
        let result = load_owner(true);
        *cache = Some(result.clone());
        result.map(|profile| profile.map_or(0, |p| p.len()))
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        Err("身份档案仅支持 macOS".into())
    }
}

pub fn forget_identity() -> Result<(), String> {
    let _guard = IDENTITY_OPERATION
        .lock()
        .map_err(|_| "身份服务暂时不可用，请重试")?;
    #[cfg(all(target_os = "windows", not(feature = "isolated-release")))]
    {
        super::windows::delete_protected("identity:owner")?;
        *OWNER_CACHE
            .lock()
            .map_err(|_| "Identity cache is unavailable")? = Some(Ok(None));
        return Ok(());
    }
    #[cfg(all(windows, feature = "isolated-release"))]
    {
        let path = crate::storage::paths::service_data_dir()?.join("identity/owner.dpapi");
        crate::storage::private_files::put(
            &path,
            &super::windows_credentials::seal_identity(&[])?,
        )?;
        *OWNER_CACHE
            .lock()
            .map_err(|_| "Identity cache unavailable")? = Some(Ok(None));
        return Ok(());
    }
    #[cfg(all(target_os = "macos", feature = "isolated-release"))]
    {
        let path = crate::storage::paths::mac_data_dir()?.join("identity/owner.bin");
        crate::storage::private_files::put(&path, &[])?;
        crate::storage::legacy_credentials::mark_replaced("identity:owner");
        *OWNER_CACHE.lock().map_err(|_| "身份档案暂不可读")? = Some(Ok(None));
        return Ok(());
    }
    #[cfg(all(target_os = "macos", not(feature = "isolated-release")))]
    {
        let status = unsafe { crate::platform::native::ffi::oris_identity_forget() };
        if status != 0 {
            return Err(format!("无法删除钥匙串中的身份档案（状态码 {status}）"));
        }
        *OWNER_CACHE.lock().map_err(|_| "身份档案暂不可读")? = Some(Ok(None));
        Ok(())
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        Err("身份录入需要 macOS 钥匙串".into())
    }
}

// Allow only one enrollment or verification at a time and measure its actual duration.
pub fn verify_identity(
    action: &str,
    resource_dir: &Path,
    device_id: &str,
) -> Result<FaceResult, String> {
    let started = Instant::now();
    if !matches!(action, "verify" | "enroll" | "enroll_add") {
        return Err("未知的身份操作".into());
    }
    let _guard = IDENTITY_OPERATION
        .try_lock()
        .map_err(|_| "身份操作正在进行，请稍后")?;
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    let response = verify_native(action, resource_dir, device_id);
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let response: Result<FaceResult, String> = {
        let _ = (resource_dir, device_id);
        Ok(result("unavailable", "人脸核验仅支持 macOS", false))
    };
    response.map(|mut response| {
        response.elapsed_ms = started.elapsed().as_millis() as u64;
        response.profile_count = identity_profile_status().unwrap_or_default();
        response
    })
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
fn verify_native(action: &str, resources: &Path, device_id: &str) -> Result<FaceResult, String> {
    #[cfg(target_os = "macos")]
    use crate::platform::native::ffi;
    #[cfg(target_os = "windows")]
    use crate::platform::windows::ffi;
    use std::ffi::{CStr, CString};
    let owner = read_owner()?;
    let enrolled = owner.is_some();
    if action == "verify" && !enrolled {
        return Ok(result("unenrolled", "请先录入本人身份，再进行核验", false));
    }
    if action == "enroll_add" && !enrolled {
        return Err("请先录入本人身份，再补充角度".into());
    }
    if action == "enroll_add" && owner.as_ref().is_some_and(|p| p.len() >= MAX_POSE_SAMPLES) {
        return Err("已保存 5 组角度样本，暂不再添加；如需重建档案，请移除后重新录入".into());
    }
    if action == "enroll" && enrolled {
        return Err("已存在身份档案，请先移除后再重新录入".into());
    }
    let locate = |name: &str| -> Result<CString, String> {
        let path = resources.join("models").join(name);
        #[cfg(debug_assertions)]
        let path = if path.is_file() {
            path
        } else {
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("resources/models")
                .join(name)
        };
        if !path.is_file() {
            return Err(format!("缺少人脸模型文件：{name}"));
        }
        CString::new(path.to_string_lossy().as_bytes()).map_err(|_| "人脸模型路径无效".into())
    };
    let detector = locate("face_detection_yunet_2023mar.onnx")?;
    let recognizer = locate("face_recognition_sface_2021dec.onnx")?;
    let frames = match capture_frames(device_id) {
        Ok(frames) => frames,
        Err(detail) => return Ok(result("unavailable", detail, enrolled)),
    };
    let (width, height, count) = (frames.width, frames.height, frames.count);
    // A longer burst tolerates missed detections without treating them as identity matches.
    let frame_size = width as usize * height as usize * 4;
    let mut features = Vec::new();
    let mut detected = 0;
    let mut enhanced = 0;
    let mut last_valid = None;
    let mut quality_reason = String::new();
    let captured = count as usize;
    for index in 0..captured {
        let mut feature = [0_f32; EMBEDDING_DIM];
        let mut metrics = [0_f32; 4];
        let mut error = [0_i8; 1024];
        let status = unsafe {
            ffi::oris_face_embedding(
                frames.bytes.as_ptr().add(index * frame_size),
                width,
                height,
                detector.as_ptr(),
                recognizer.as_ptr(),
                feature.as_mut_ptr(),
                metrics.as_mut_ptr(),
                error.as_mut_ptr(),
                error.len() as i32,
            )
        };
        if metrics[3] > 0.0 {
            detected += 1;
        }
        if metrics[2] > 0.0 {
            enhanced += 1;
        }
        match status {
            0 => {
                features.push(normalized_mean(&[feature])?);
                last_valid = Some(index);
            }
            1 => {}
            2 => {
                return Ok(result(
                    "multiple",
                    "采样中检测到多个人脸，请确保只有你一人在镜头前后重试",
                    enrolled,
                ))
            }
            3 => {
                let detail = unsafe { CStr::from_ptr(error.as_ptr()) }.to_string_lossy();
                quality_reason = match detail.as_ref() {
                    "too_small" => "人脸在画面中太小，请稍微靠近摄像头",
                    "too_dark" => "五官信息过暗或对比度过低，请适当补光",
                    "cropped_face" => "人脸未完整入镜，请调整坐姿，让额头到下巴都在画面中",
                    "extreme_pose" => "当前角度遮住了过多五官，请让双眼和鼻子保持可见",
                    _ => "部分画面质量不足，请保持当前姿势后重试",
                }
                .into();
            }
            _ => {
                log::warn!("FACE_MODEL_FAILED details=redacted");
                return Ok(result(
                    "unavailable",
                    "人脸模型处理失败，请检查模型文件后重试",
                    enrolled,
                ));
            }
        }
    }
    let summary = format!(
        "已采集 {captured} 帧，{detected} 帧检测到人脸，{} 帧可用于比对",
        features.len()
    );
    let finish = |outcome: &str, detail: String, is_enrolled: bool| {
        let mut value = result(outcome, detail, is_enrolled);
        value.captured_frames = captured;
        value.detected_frames = detected;
        value.usable_frames = features.len();
        value.enhanced_frames = enhanced;
        Ok(value)
    };
    if features.len() < MIN_USABLE_FRAMES {
        let hint = if quality_reason.is_empty() {
            "请先检查预览。可用日常坐姿录入，低位摄像头无需搬到正前方；如果五官太暗或未完整入镜，请补光或微调角度".to_string()
        } else {
            quality_reason
        };
        return finish(
            if detected == 0 {
                "absent"
            } else {
                "unavailable"
            },
            format!("{summary}，至少需要 3 帧。{hint}。"),
            enrolled,
        );
    }
    if !recent_sample(last_valid, captured) {
        return finish(
            "unavailable",
            format!("{summary}，但最后的画面未检测到可用人脸，请保持当前姿势直到采样结束。"),
            enrolled,
        );
    }
    let mean = normalized_mean(&features)?;
    if features
        .iter()
        .any(|feature| similarity(feature, &mean) < 0.70)
    {
        return finish(
            "unavailable",
            format!("{summary}，但样本差异较大。每次保持一个角度，左右或仰拍角度请分次补充。"),
            enrolled,
        );
    }
    if action == "verify" || action == "enroll_add" {
        let owner = owner.as_ref().ok_or("身份档案已被移除，请重新录入")?;
        if !matches_owner(&features, owner) {
            return finish("stranger", format!("{summary}，但未能稳定匹配本人。补充角度时请从已有角度逐步调整；身份匹配标准不会自动降低。"), true);
        }
    }
    if action == "enroll" || action == "enroll_add" {
        let mut profile = owner.unwrap_or_default();
        profile.push(mean);
        let samples = profile.len();
        let mut bytes = encode_profile(&profile)?;
        let saved = save_owner(&bytes);
        bytes.fill(0);
        saved?;
        *OWNER_CACHE.lock().map_err(|_| "身份档案暂不可读")? = Some(Ok(Some(profile)));
        return finish(
            if action == "enroll" {
                "enrolled"
            } else {
                "updated"
            },
            format!("{summary}。身份样本已保存，当前共 {samples} 组角度；未保存照片。"),
            true,
        );
    }
    finish("owner", format!("{summary}，身份核验通过。"), true)
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
struct CapturedFrames {
    bytes: Vec<u8>,
    width: i32,
    height: i32,
    count: usize,
}

#[cfg(target_os = "windows")]
fn capture_frames(device_id: &str) -> Result<CapturedFrames, String> {
    let device_id = super::camera::resolve_device(device_id)?;
    let frames = super::windows_camera::burst(&device_id)?;
    Ok(CapturedFrames {
        bytes: frames.bytes,
        width: frames.width,
        height: frames.height,
        count: frames.count,
    })
}

#[cfg(target_os = "macos")]
fn capture_frames(device_id: &str) -> Result<CapturedFrames, String> {
    use crate::platform::native::ffi;
    let device_id = super::camera::resolve_device(device_id)?;
    let device = std::ffi::CString::new(device_id).map_err(|_| "Invalid camera identifier")?;
    let mut pointer = std::ptr::null_mut();
    let (mut width, mut height, mut count) = (0, 0, 0);
    let status = unsafe {
        ffi::oris_camera_burst(
            device.as_ptr(),
            &mut pointer,
            &mut width,
            &mut height,
            &mut count,
        )
    };
    if status != 0 {
        return Err(super::camera::error_text(status).into());
    }
    if pointer.is_null() {
        return Err("Camera returned no frames".into());
    }
    let result = if (1..=1920).contains(&width)
        && (1..=1920).contains(&height)
        && (3..=8).contains(&count)
    {
        let length = width as usize * height as usize * 4 * count as usize;
        Ok(CapturedFrames {
            bytes: unsafe { std::slice::from_raw_parts(pointer.cast::<u8>(), length) }.to_vec(),
            width,
            height,
            count: count as usize,
        })
    } else {
        Err("Camera returned invalid frame dimensions".into())
    };
    unsafe {
        ffi::oris_native_free(pointer);
    }
    result
}

#[cfg(all(target_os = "windows", not(feature = "isolated-release")))]
fn save_owner(bytes: &[u8]) -> Result<(), String> {
    super::windows::write_protected("identity:owner", bytes)
}

#[cfg(all(target_os = "macos", not(feature = "isolated-release")))]
fn save_owner(bytes: &[u8]) -> Result<(), String> {
    let status = unsafe {
        crate::platform::native::ffi::oris_identity_write(bytes.as_ptr().cast(), bytes.len() as i32)
    };
    if status != 0 {
        return Err(format!("Could not save identity profile (code {status})"));
    }
    Ok(())
}

#[cfg(all(target_os = "macos", feature = "isolated-release"))]
fn save_owner(bytes: &[u8]) -> Result<(), String> {
    validate_profile_bytes(bytes)?;
    crate::storage::private_files::put(
        &crate::storage::paths::mac_data_dir()?.join("identity/owner.bin"),
        bytes,
    )?;
    crate::storage::legacy_credentials::mark_replaced("identity:owner");
    Ok(())
}

#[cfg(test)]
mod tests {
    #[cfg(target_os = "macos")]
    #[test]
    fn a_cached_keychain_error_is_not_an_empty_profile() {
        let _guard = super::IDENTITY_OPERATION.lock().unwrap();
        let old = super::OWNER_CACHE
            .lock()
            .unwrap()
            .replace(Err("access denied".into()));
        for _ in 0..3 {
            assert_eq!(
                super::identity_profile_status(),
                Err("access denied".into())
            );
        }
        *super::OWNER_CACHE.lock().unwrap() = old;
    }

    use super::*;
    #[test]
    fn profile_versions_are_compatible_and_bounded() {
        let mut value = [0.0; EMBEDDING_DIM];
        value[0] = 2.0;
        let decoded = decode_profile(&encode_profile(&[value]).unwrap()).unwrap();
        assert_eq!(decoded[0][0], 1.0);
        let mut legacy = b"ORISFACE\x01".to_vec();
        for v in value {
            legacy.extend_from_slice(&v.to_le_bytes());
        }
        assert_eq!(decode_profile(&legacy).unwrap().len(), 1);
        assert!(encode_profile(&vec![value; 6]).is_err());
        assert!(decode_profile(&[0; 128]).is_err());
        let mut corrupt = encode_profile(&[value]).unwrap();
        corrupt[9..13].copy_from_slice(&99_u32.to_le_bytes());
        assert!(decode_profile(&corrupt).is_err());
    }
    #[test]
    fn all_usable_samples_must_match_and_a_recent_sample_is_required() {
        let mut owner = [0.0; EMBEDDING_DIM];
        owner[0] = 1.0;
        let mut stranger = [0.0; EMBEDDING_DIM];
        stranger[1] = 1.0;
        assert!(matches_owner(&[owner; 3], &[owner]));
        assert!(!matches_owner(&[owner; 2], &[owner]));
        assert!(!matches_owner(&[owner, owner, owner, stranger], &[owner]));
        assert!(!recent_sample(Some(4), 8));
        assert!(recent_sample(Some(6), 8));
        assert!(!recent_sample(None, 8));
    }
    #[test]
    fn corrupt_embeddings_fail_closed() {
        assert!(normalized_mean(&[[0.0; EMBEDDING_DIM]]).is_err());
        assert!(normalized_mean(&[[f32::NAN; EMBEDDING_DIM]]).is_err());
    }
    #[test]
    fn orthogonal_faces_do_not_match() {
        let mut a = [0.0; EMBEDDING_DIM];
        a[0] = 1.0;
        let mut b = [0.0; EMBEDDING_DIM];
        b[1] = 1.0;
        assert!(similarity(&a, &b) < OWNER_THRESHOLD);
        assert!(similarity(&a, &a) >= OWNER_THRESHOLD);
    }
}

#[cfg(all(target_os = "macos", feature = "isolated-release"))]
pub fn refresh_file_identity() -> Result<(), String> {
    let _guard = IDENTITY_OPERATION.lock().map_err(|_| "身份操作正在进行")?;
    *OWNER_CACHE.lock().map_err(|_| "身份档案暂不可读")? = None;
    Ok(())
}
