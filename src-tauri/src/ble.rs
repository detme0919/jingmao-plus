//! 蓝牙 iBeacon 扫描（教室/教学楼精准定位）
//!
//! Android 端由 Kotlin `BeaconScanner` 执行扫描，这里通过 wry 的 JNI handle 调用。
//! 打卡时若扫描到学校信标，按官方格式组装 iBeaconstr 并将 position 置空；
//! 无信标/无权限时回退 GPS 定位。

#[cfg(target_os = "android")]
use std::sync::mpsc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::AppHandle;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Beacon {
    pub uuid: String,
    pub major: i32,
    pub minor: i32,
    pub rssi: i32,
    #[serde(default)]
    pub txpower: i32,
    #[serde(default)]
    pub address: String,
    #[serde(default)]
    pub name: String,
}

#[cfg(target_os = "android")]
fn exec_on_activity<F>(app: &AppHandle, f: F) -> Result<(), String>
where
    F: FnOnce(&mut jni::JNIEnv, &jni::objects::JObject) + Send + 'static,
{
    use tauri::Manager;
    let window = app
        .get_webview_window("main")
        .ok_or_else(|| "主窗口不可用".to_string())?;
    window
        .with_webview(move |w| {
            w.jni_handle().exec(move |env, activity, _webview| {
                f(env, activity);
            });
        })
        .map_err(|e| format!("调用原生蓝牙失败：{e}"))
}

#[cfg(target_os = "android")]
async fn call_start(app: &AppHandle) -> Result<i32, String> {
    let (tx, rx) = mpsc::channel::<Result<i32, String>>();
    exec_on_activity(app, move |env, activity| {
        let res = (|| -> Result<i32, String> {
            let class = env
                .find_class("com/jingmaoplus/app/BeaconScanner")
                .map_err(|e| e.to_string())?;
            let value = env
                .call_static_method(
                    class,
                    "start",
                    "(Landroid/app/Activity;)I",
                    &[activity.into()],
                )
                .map_err(|e| e.to_string())?;
            value.i().map_err(|e| e.to_string())
        })();
        let _ = env.exception_clear();
        let _ = tx.send(res);
    })?;
    tauri::async_runtime::spawn_blocking(move || rx.recv_timeout(Duration::from_secs(10)))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|_| "调用原生蓝牙超时".to_string())?
}

#[cfg(target_os = "android")]
async fn call_stop(app: &AppHandle) -> Result<Vec<Beacon>, String> {
    let (tx, rx) = mpsc::channel::<Result<String, String>>();
    exec_on_activity(app, move |env, _activity| {
        let res = (|| -> Result<String, String> {
            let class = env
                .find_class("com/jingmaoplus/app/BeaconScanner")
                .map_err(|e| e.to_string())?;
            let value = env
                .call_static_method(class, "stop", "()Ljava/lang/String;", &[])
                .map_err(|e| e.to_string())?;
            let obj = value.l().map_err(|e| e.to_string())?;
            let jstr: jni::objects::JString = obj.into();
            let text: String = env.get_string(&jstr).map_err(|e| e.to_string())?.into();
            Ok(text)
        })();
        let _ = env.exception_clear();
        let _ = tx.send(res);
    })?;
    let json =
        tauri::async_runtime::spawn_blocking(move || rx.recv_timeout(Duration::from_secs(10)))
            .await
            .map_err(|e| e.to_string())?
            .map_err(|_| "调用原生蓝牙超时".to_string())??;
    serde_json::from_str::<Vec<Beacon>>(&json).map_err(|e| format!("解析信标数据失败：{e}"))
}

/// 开始扫描。返回值：0=已开始，1=权限未授予，2=蓝牙未开启，3=设备不支持
pub async fn start_scan(app: &AppHandle) -> Result<i32, String> {
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Err("蓝牙扫描仅在 Android App 内可用".into())
    }
    #[cfg(target_os = "android")]
    {
        let status = call_start(app).await?;
        // status 1 = 权限未授权（Kotlin 侧不再弹窗），打卡流程直接跳过走 GPS
        if status != 0 {
            return Ok(status);
        }
        Ok(0)
    }
}

/// 停止扫描并返回收集到的信标（按 RSSI 从强到弱）
pub async fn stop_scan(app: &AppHandle) -> Result<Vec<Beacon>, String> {
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Err("蓝牙扫描仅在 Android App 内可用".into())
    }
    #[cfg(target_os = "android")]
    {
        call_stop(app).await
    }
}

/// 组装官方格式的 iBeaconstr：`{"uuid&major&minor":rssi,...}`（按 RSSI 降序）。
/// 有学校信标（UUID 匹配）才参与；没有学校信标时不构造（走 GPS 兜底）。
fn build_ibeaconstr(beacons: &[Beacon]) -> Option<String> {
    let school: Vec<&Beacon> = beacons
        .iter()
        .filter(|b| {
            b.uuid
                .eq_ignore_ascii_case(crate::config::SCHOOL_IBEACON_UUID)
        })
        .collect();
    if school.is_empty() {
        return None;
    }
    let mut sorted = school;
    sorted.sort_by_key(|b| std::cmp::Reverse(b.rssi));
    let mut obj = serde_json::Map::new();
    for b in sorted {
        obj.insert(
            format!("{}&{}&{}", b.uuid, b.major, b.minor),
            serde_json::json!(b.rssi),
        );
    }
    Some(serde_json::Value::Object(obj).to_string())
}

/// 轮询查看当前信标（不停止扫描）
#[cfg(target_os = "android")]
async fn call_get_beacons(app: &AppHandle) -> Result<Vec<Beacon>, String> {
    let (tx, rx) = mpsc::channel::<Result<String, String>>();
    exec_on_activity(app, move |env, _activity| {
        let res = (|| -> Result<String, String> {
            let class = env
                .find_class("com/jingmaoplus/app/BeaconScanner")
                .map_err(|e| e.to_string())?;
            let value = env
                .call_static_method(class, "getBeacons", "()Ljava/lang/String;", &[])
                .map_err(|e| e.to_string())?;
            let obj = value.l().map_err(|e| e.to_string())?;
            let jstr: jni::objects::JString = obj.into();
            let text: String = env.get_string(&jstr).map_err(|e| e.to_string())?.into();
            Ok(text)
        })();
        let _ = env.exception_clear();
        let _ = tx.send(res);
    })?;
    let json =
        tauri::async_runtime::spawn_blocking(move || rx.recv_timeout(Duration::from_secs(5)))
            .await
            .map_err(|e| e.to_string())?
            .map_err(|_| "调用原生蓝牙超时".to_string())??;
    serde_json::from_str::<Vec<Beacon>>(&json).map_err(|e| format!("解析信标数据失败：{e}"))
}

#[cfg(not(target_os = "android"))]
async fn call_get_beacons(_app: &AppHandle) -> Result<Vec<Beacon>, String> {
    Err("not available".into())
}

/// 扫描结果（含诊断信息，便于教室定位问题排查）
#[derive(Debug, Clone)]
pub struct ScanOutcome {
    /// 组装好的 iBeaconstr（无学校信标时为 None）
    pub ibeaconstr: Option<String>,
    /// 本次扫描到的全部 BLE 设备数
    pub total: usize,
    /// 匹配学校 UUID 的信标数
    pub school: usize,
    /// 扫描状态：0=正常 1=权限未授予 2=蓝牙未开启 3=不支持
    pub status: i32,
}

/// 打卡用：每 500ms 轮询信标，检测到学校信标立即返回（教室 1~2s），
/// 超时未检测到返回 None（调用方走 GPS 兜底）。
pub async fn scan_ibeaconstr(app: &AppHandle, max_ms: u64) -> ScanOutcome {
    let status = start_scan(app).await.unwrap_or(3);
    if status != 0 {
        return ScanOutcome {
            ibeaconstr: None,
            total: 0,
            school: 0,
            status,
        };
    }
    let deadline = tokio::time::Instant::now() + Duration::from_millis(max_ms);
    let mut last_total;
    let mut last_school;
    loop {
        tokio::time::sleep(Duration::from_millis(500)).await;
        let beacons = call_get_beacons(app).await.unwrap_or_default();
        last_total = beacons.len();
        last_school = beacons
            .iter()
            .filter(|b| {
                b.uuid
                    .eq_ignore_ascii_case(crate::config::SCHOOL_IBEACON_UUID)
            })
            .count();
        if let Some(s) = build_ibeaconstr(&beacons) {
            let _ = stop_scan(app).await;
            return ScanOutcome {
                ibeaconstr: Some(s),
                total: last_total,
                school: last_school,
                status: 0,
            };
        }
        if tokio::time::Instant::now() >= deadline {
            let _ = stop_scan(app).await;
            return ScanOutcome {
                ibeaconstr: None,
                total: last_total,
                school: last_school,
                status: 0,
            };
        }
    }
}

/// 命令封装（调试界面可用）
#[tauri::command]
pub async fn ble_start(app: AppHandle) -> Result<i32, String> {
    start_scan(&app).await
}

#[tauri::command]
pub async fn ble_stop(app: AppHandle) -> Result<Vec<Beacon>, String> {
    stop_scan(&app).await
}

#[cfg(target_os = "android")]
async fn call_status(app: &AppHandle) -> Result<i32, String> {
    let (tx, rx) = mpsc::channel::<Result<i32, String>>();
    exec_on_activity(app, move |env, activity| {
        let res = (|| -> Result<i32, String> {
            let class = env
                .find_class("com/jingmaoplus/app/BeaconScanner")
                .map_err(|e| e.to_string())?;
            let value = env
                .call_static_method(
                    class,
                    "status",
                    "(Landroid/app/Activity;)I",
                    &[activity.into()],
                )
                .map_err(|e| e.to_string())?;
            value.i().map_err(|e| e.to_string())
        })();
        let _ = env.exception_clear();
        let _ = tx.send(res);
    })?;
    tauri::async_runtime::spawn_blocking(move || rx.recv_timeout(Duration::from_secs(5)))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|_| "调用原生蓝牙超时".to_string())?
}

#[cfg(not(target_os = "android"))]
async fn call_status(_app: &AppHandle) -> Result<i32, String> {
    Err("蓝牙仅 Android 可用".into())
}

#[cfg(target_os = "android")]
async fn call_request_permission(app: &AppHandle) -> Result<i32, String> {
    let (tx, rx) = mpsc::channel::<Result<i32, String>>();
    exec_on_activity(app, move |env, activity| {
        let res = (|| -> Result<i32, String> {
            let class = env
                .find_class("com/jingmaoplus/app/BeaconScanner")
                .map_err(|e| e.to_string())?;
            let value = env
                .call_static_method(
                    class,
                    "requestPermission",
                    "(Landroid/app/Activity;)I",
                    &[activity.into()],
                )
                .map_err(|e| e.to_string())?;
            value.i().map_err(|e| e.to_string())
        })();
        let _ = env.exception_clear();
        let _ = tx.send(res);
    })?;
    tauri::async_runtime::spawn_blocking(move || rx.recv_timeout(Duration::from_secs(5)))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|_| "调用原生蓝牙超时".to_string())?
}

#[cfg(not(target_os = "android"))]
async fn call_request_permission(_app: &AppHandle) -> Result<i32, String> {
    Err("蓝牙仅 Android 可用".into())
}

/// 蓝牙状态：0=正常 1=权限未授予 2=蓝牙未开启 3=设备不支持
#[tauri::command]
pub async fn ble_status(app: AppHandle) -> Result<i32, String> {
    call_status(&app).await
}

/// 主动请求蓝牙权限
#[tauri::command]
pub async fn ble_request_permission(app: AppHandle) -> Result<i32, String> {
    call_request_permission(&app).await
}

#[cfg(target_os = "android")]
async fn call_get_diagnostics(app: &AppHandle) -> Result<Vec<serde_json::Value>, String> {
    let (tx, rx) = mpsc::channel::<Result<String, String>>();
    exec_on_activity(app, move |env, _activity| {
        let res = (|| -> Result<String, String> {
            let class = env
                .find_class("com/jingmaoplus/app/BeaconScanner")
                .map_err(|e| e.to_string())?;
            let value = env
                .call_static_method(class, "getDiagnostics", "()Ljava/lang/String;", &[])
                .map_err(|e| e.to_string())?;
            let obj = value.l().map_err(|e| e.to_string())?;
            let jstr: jni::objects::JString = obj.into();
            let text: String = env.get_string(&jstr).map_err(|e| e.to_string())?.into();
            Ok(text)
        })();
        let _ = env.exception_clear();
        let _ = tx.send(res);
    })?;
    let json =
        tauri::async_runtime::spawn_blocking(move || rx.recv_timeout(Duration::from_secs(5)))
            .await
            .map_err(|e| e.to_string())?
            .map_err(|_| "调用原生蓝牙超时".to_string())??;
    serde_json::from_str::<Vec<serde_json::Value>>(&json)
        .map_err(|e| format!("解析诊断数据失败：{e}"))
}

#[cfg(not(target_os = "android"))]
async fn call_get_diagnostics(_app: &AppHandle) -> Result<Vec<serde_json::Value>, String> {
    Err("蓝牙仅 Android 可用".into())
}

/// 蓝牙诊断：扫描 10 秒，返回所有 BLE 设备（含是否 iBeacon / 制造商 ID）
#[tauri::command]
pub async fn ble_diagnose(app: AppHandle) -> Result<serde_json::Value, String> {
    let status = call_status(&app).await.unwrap_or(3);
    if status != 0 {
        return Ok(serde_json::json!({ "status": status, "devices": [] }));
    }
    match start_scan(&app).await {
        Ok(0) => {}
        Ok(st) => return Ok(serde_json::json!({ "status": st, "devices": [] })),
        Err(e) => return Err(e),
    }
    tokio::time::sleep(Duration::from_secs(10)).await;
    let devices = call_get_diagnostics(&app).await.unwrap_or_default();
    let _ = stop_scan(&app).await;
    Ok(serde_json::json!({ "status": 0, "devices": devices }))
}
