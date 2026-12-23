//! 前端 invoke 命令层：参数校验、存储读写、错误字符串

use serde_json::{Value, json};
use tauri::{AppHandle, Manager, State};

use crate::kq::KqAuth;
use crate::store::{Store, generate_openid};

// ---------- 应用信息 ----------

#[tauri::command]
pub fn app_info() -> Value {
    json!({
        "name": env!("CARGO_PKG_NAME"),
        "version": env!("CARGO_PKG_VERSION"),
        "school": crate::config::SCHOOL_NAME,
    })
}

// ---------- 私有存储 ----------

#[tauri::command]
pub fn store_get(store: State<'_, Store>, key: String) -> Result<Value, String> {
    Ok(store.get(&key)?.unwrap_or(Value::Null))
}

#[tauri::command]
pub fn store_set(store: State<'_, Store>, key: String, value: Value) -> Result<(), String> {
    store.set(&key, value)
}

#[tauri::command]
pub async fn store_clear_all(store: State<'_, Store>) -> Result<(), String> {
    store.clear_all()?;
    crate::cas::clear_runtime();
    crate::ehall::clear_runtime().await;
    Ok(())
}

#[tauri::command]
pub async fn auth_logout(store: State<'_, Store>) -> Result<(), String> {
    for key in ["login_token", "person", "cas_cred"] {
        store.set(key, Value::Null)?;
    }
    crate::cas::clear_runtime();
    crate::ehall::clear_runtime().await;
    Ok(())
}

// ---------- 课程表 ----------

#[tauri::command]
pub async fn course_fetch_colleges() -> Result<Value, String> {
    let items = crate::course::fetch_colleges().await?;
    Ok(json!(
        items
            .iter()
            .map(|i| json!({"value": i.value, "label": i.label}))
            .collect::<Vec<_>>()
    ))
}

#[tauri::command]
pub async fn course_fetch_classes(college_value: String) -> Result<Value, String> {
    let items = crate::course::fetch_classes(&college_value).await?;
    Ok(json!(
        items
            .iter()
            .map(|i| json!({"value": i.value, "label": i.label}))
            .collect::<Vec<_>>()
    ))
}

#[tauri::command]
pub async fn course_query_table(
    store: State<'_, Store>,
    college_value: String,
    class_value: String,
) -> Result<Value, String> {
    let table = crate::course::query_table(&college_value, &class_value).await?;
    let mut record = serde_json::to_value(&table).map_err(|e| e.to_string())?;
    record["classValue"] = json!(class_value);
    record["pv"] = json!(2);
    record["savedAt"] = json!(now_ms());
    store.set("course_cache", record.clone())?;
    Ok(record)
}

#[tauri::command]
pub async fn course_fetch_by_link(store: State<'_, Store>, url: String) -> Result<Value, String> {
    if !crate::config::is_allowed_host(&url) {
        return Err("不是学校课表链接".into());
    }
    let table = crate::course::fetch_by_link(&url).await?;
    let mut record = serde_json::to_value(&table).map_err(|e| e.to_string())?;
    record["pv"] = json!(2);
    record["savedAt"] = json!(now_ms());
    store.set("course_cache", record.clone())?;
    Ok(record)
}

#[tauri::command]
pub fn course_parse_link_text(text: String) -> Value {
    match crate::course_parse::parse_course_link(&text) {
        Some((url, wxid)) => json!({"ok": true, "url": url, "wxid": wxid}),
        None => json!({"ok": false}),
    }
}

// ---------- 打卡考勤 ----------

fn kq_auth_from(store: &Store) -> Result<KqAuth, String> {
    store
        .get("kq_auth")?
        .and_then(|v| serde_json::from_value(v).ok())
        .ok_or_else(|| "尚未登录考勤".into())
}

#[tauri::command]
pub async fn kq_login(
    app: AppHandle,
    username: String,
    password: String,
    remember: bool,
) -> Result<Value, String> {
    let store = app.state::<Store>();
    if username.trim().is_empty() || password.is_empty() {
        return Err("请输入账号和密码".into());
    }
    // 稳定 openid：首次生成后保存复用
    let openid = match store.get("kq_openid")? {
        Some(v) if v.is_string() => v.as_str().unwrap().to_string(),
        _ => {
            let id = generate_openid();
            store.set("kq_openid", json!(id))?;
            id
        }
    };

    let result = crate::kq::login(username.trim(), &password, &openid).await?;
    let now = now_ms();
    let expires_at = result.expires_at.unwrap_or(now + 24 * 3600 * 1000);
    store.set(
        "kq_auth",
        json!({"token": result.token, "savedAt": now, "expiresAt": expires_at}),
    )?;
    if remember {
        // 仅保存在应用私有目录；混淆不等于加密，文档已注明
        store.set(
            "kq_cred",
            json!({"username": username.trim(), "pwd": password, "openid": openid}),
        )?;
    } else {
        store.set("kq_cred", Value::Null)?;
    }

    // 立即拉取个人信息，返回给前端渲染
    let auth = kq_auth_from(&store)?;
    let profile = crate::kq::profile(&auth)
        .await
        .unwrap_or_else(|_| crate::kq::KqProfile {
            idnum: String::new(),
            name: result.name.clone(),
            class_name: result.class_name.clone(),
            academy: String::new(),
        });
    Ok(json!({
        "name": profile.name,
        "className": profile.class_name,
        "academy": profile.academy,
        "hasIdnum": !profile.idnum.is_empty(),
    }))
}

#[tauri::command]
pub async fn kq_profile(app: AppHandle) -> Result<Value, String> {
    let store = app.state::<Store>();
    let auth = kq_auth_from(&store)?;
    let p = crate::kq::profile(&auth).await?;
    serde_json::to_value(&p).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn kq_today(app: AppHandle) -> Result<Value, String> {
    let store = app.state::<Store>();
    let auth = kq_auth_from(&store)?;
    let list = crate::kq::today(&auth).await?;
    Ok(json!(list))
}

/// 打卡记录（任意时间范围，服务端分页）：供「查看完整打卡记录」页使用
#[tauri::command]
pub async fn kq_records(
    app: AppHandle,
    begin: String,
    end: String,
    page: Option<u32>,
    page_size: Option<u32>,
) -> Result<Value, String> {
    let store = app.state::<Store>();
    let auth = kq_auth_from(&store)?;
    let p = crate::kq::records(
        &auth,
        &begin,
        &end,
        page.unwrap_or(1),
        page_size.unwrap_or(30),
    )
    .await?;
    Ok(serde_json::to_value(&p).map_err(|e| e.to_string())?)
}

#[tauri::command]
pub async fn kq_current_week(app: AppHandle) -> Result<Value, String> {
    let store = app.state::<Store>();
    let auth = match store.get("kq_auth")? {
        Some(v) => v,
        None => return Ok(json!({"week": 0, "total": 20, "ok": false})),
    };
    let auth: KqAuth = serde_json::from_value(auth).map_err(|e| e.to_string())?;
    match crate::kq::current_week(&auth).await {
        Ok((week, total)) => Ok(json!({"week": week, "total": total, "ok": true})),
        Err(_) => Ok(json!({"week": 0, "total": 20, "ok": false})),
    }
}

#[tauri::command]
pub fn kq_logout(app: AppHandle) -> Result<(), String> {
    let store = app.state::<Store>();
    store.set("kq_auth", Value::Null)?;
    store.set("kq_cred", Value::Null)?;
    store.set("kq_last_pos", Value::Null)?;
    Ok(())
}

#[tauri::command]
pub fn kq_saved_cred(app: AppHandle) -> Result<Value, String> {
    let store = app.state::<Store>();
    let cred = store.get("kq_cred")?.unwrap_or(Value::Null);
    Ok(json!({
        "remember": !cred.is_null(),
        "username": cred.get("username").cloned().unwrap_or(Value::Null),
    }))
}

/// 打卡：读取凭证 → 定位（GCJ-02）→ 提交。
/// 只应由用户点击「立即打卡」触发。
#[tauri::command]
pub async fn kq_punch(app: AppHandle) -> Result<Value, String> {
    let store = app.state::<Store>();
    let auth = kq_auth_from(&store)?;
    let profile = crate::kq::profile(&auth).await?;
    if profile.idnum.is_empty() {
        return Err("考勤个人信息缺少学号，无法打卡".into());
    }
    // 蓝牙信标优先（学校「教学楼精准定位」）；GPS 后台预取，无信标时直接取结果
    // （串行等待会导致 BLE 5s + GPS 9s + GPS 7s = 21s 超时）
    let app_gps = app.clone();
    let gps_handle =
        tauri::async_runtime::spawn(async move { crate::geo_device::locate_gcj02(&app_gps).await });

    let scan = crate::ble::scan_ibeaconstr(&app, 5_000).await;

    let (position, ibeaconstr, mode, diag) = match scan.ibeaconstr {
        Some(s) => {
            // 蓝牙信标先到：取消 GPS，用信标
            gps_handle.abort();
            (
                String::new(),
                s,
                "蓝牙信标",
                (scan.total, scan.school, scan.status),
            )
        }
        None => {
            // BLE 没有信标（或失败），等 GPS 结果（GPS 已在后台跑了 5 秒）
            match gps_handle.await {
                Ok(Ok(pos)) => (
                    pos.clone(),
                    String::new(),
                    "GPS",
                    (scan.total, scan.school, scan.status),
                ),
                Ok(Err(gps_err)) => {
                    let retry = crate::ble::scan_ibeaconstr(&app, 10_000).await;
                    match retry.ibeaconstr {
                        Some(s) => (
                            String::new(),
                            s,
                            "蓝牙信标",
                            (retry.total, retry.school, retry.status),
                        ),
                        None => {
                            return Err(format!(
                                "定位失败：教室内 GPS 无信号，且未扫到教室蓝牙信标（状态 {}，扫到 {} 个蓝牙设备）。请确认蓝牙已开启并授予「附近的设备」权限。原始错误：{}",
                                retry.status, retry.total, gps_err
                            ));
                        }
                    }
                }
                Err(e) => return Err(format!("定位任务异常：{e}")),
            }
        }
    };
    let (ble_total, ble_school, ble_status) = diag;
    crate::kq::punch(&auth, &profile.idnum, &position, &ibeaconstr).await?;
    Ok(json!({
        "mode": mode,
        "ibeacon": !ibeaconstr.is_empty(),
        "bleTotal": ble_total,
        "bleSchool": ble_school,
        "bleStatus": ble_status
    }))
}

// ---------- 出校登记 ----------

/// 有效登录态：token + 该次登录的保存时间。
/// 优先统一认证 token，其次登记链接 token（均校验有效期）。
fn auth_token_record(store: &Store) -> Result<(String, i64), String> {
    for key in ["login_token", "register_link"] {
        if let Some(v) = store.get(key)? {
            let token = v.get("token").and_then(Value::as_str).unwrap_or("");
            let saved_at = v.get("savedAt").and_then(Value::as_i64).unwrap_or(0);
            let expire = v.get("expire").and_then(Value::as_i64).unwrap_or(86400);
            if !token.is_empty() && now_ms() < saved_at + expire * 1000 {
                return Ok((token.to_string(), saved_at));
            }
        }
    }
    Err("尚未登录，请先在「我的」完成统一认证登录".into())
}

/// 出校登记 token
fn leave_token(store: &Store) -> Result<String, String> {
    auth_token_record(store).map(|(token, _)| token)
}

#[tauri::command]
pub async fn leave_list(app: AppHandle, status: String, page: u32) -> Result<Value, String> {
    let store = app.state::<Store>();
    let token = leave_token(&store)?;
    let page = crate::leave::list(&token, &status, page).await?;
    serde_json::to_value(&page).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn leave_config(app: AppHandle) -> Result<Value, String> {
    let store = app.state::<Store>();
    let token = leave_token(&store)?;
    let cfg = crate::leave::config(&token).await?;
    serde_json::to_value(&cfg).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn leave_detail(app: AppHandle, id: String) -> Result<Value, String> {
    let store = app.state::<Store>();
    let token = leave_token(&store)?;
    let record = crate::leave::detail(&token, &id).await?;
    serde_json::to_value(&record).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn leave_submit(
    app: AppHandle,
    begin_time: String,
    end_time: String,
    reason: String,
    traffic_way: String,
    destination: String,
) -> Result<(), String> {
    let store = app.state::<Store>();
    let token = leave_token(&store)?;
    if reason.trim().is_empty() {
        return Err("请填写外出事由".into());
    }
    if reason.chars().count() > 30 {
        return Err("外出事由不能超过 30 字".into());
    }
    if destination.trim().is_empty() {
        return Err("请填写前往地址".into());
    }
    if destination.chars().count() > 20 {
        return Err("前往地址不能超过 20 字".into());
    }
    crate::leave::submit(
        &token,
        &begin_time,
        &end_time,
        reason.trim(),
        &traffic_way,
        destination.trim(),
    )
    .await
}

// ---------- 个人信息 ----------

#[tauri::command]
pub async fn person_detail(app: AppHandle) -> Result<Value, String> {
    let store = app.state::<Store>();
    let (token, saved_at) = auth_token_record(&store)?;
    let person = crate::person::detail(&token).await?;
    let mut record = serde_json::to_value(&person).map_err(|e| e.to_string())?;
    // 只记录「这份个人信息属于哪一次登录」的时间戳，绝不把 token 复制进缓存或下发前端（B28）
    record["savedAt"] = json!(saved_at);
    store.set("person", record.clone())?;
    Ok(record)
}

// ---------- 统一认证登录 ----------

#[tauri::command]
pub async fn cas_open_login(app: AppHandle, force: Option<bool>) -> Result<Value, String> {
    let force = force.unwrap_or(false);
    match crate::cas::open_login(app.clone(), force).await {
        Ok(record) => {
            let _ = crate::ehall::import_webview_session(&app).await;
            if crate::cas::record_has_token(&record) {
                let store = app.state::<Store>();
                store.set("login_token", record.clone())?;
            }
            Ok(record)
        }
        Err(e) if e == "__cancelled__" => Err("__cancelled__".into()),
        Err(e) => Err(e),
    }
}

// ---------- 剪贴板 ----------

#[tauri::command]
pub async fn clipboard_detect_register_link(app: AppHandle) -> Result<Value, String> {
    use tauri_plugin_clipboard_manager::ClipboardExt;
    let text = app.clipboard().read_text().unwrap_or_default();
    Ok(parse_register_link(&text))
}

/// 识别登记链接（smartlock 域名 + token 参数）
pub fn parse_register_link(text: &str) -> Value {
    let re = regex::Regex::new(
        r#"(?i)https?://smartlock\.(?:henetc\.edu\.cn|hnjmxy\.cn)[^\s"'<>，。；]+"#,
    )
    .unwrap();
    let url = match re.find(text) {
        Some(m) => m.as_str().to_string(),
        None => return json!({"ok": false}),
    };
    let token = extract_any_param(&url, "token").unwrap_or_default();
    if token.len() < 8 {
        return json!({"ok": false});
    }
    let expire: i64 = extract_any_param(&url, "expire")
        .and_then(|v| v.parse().ok())
        .unwrap_or(86400);
    json!({
        "ok": true,
        "url": url,
        "token": token,
        "expire": expire,
        "savedAt": now_ms(),
    })
}

/// 提取 URL 任意位置的参数（含 fragment 内）
fn extract_any_param(url: &str, key: &str) -> Option<String> {
    for part in url.split(['?', '&']) {
        if let Some(v) = part.strip_prefix(&format!("{key}=")) {
            return Some(v.split('&').next().unwrap_or("").to_string());
        }
    }
    None
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

// ---------- 学校原生界面地址（内嵌 WebView 使用） ----------

#[tauri::command]
pub fn official_url(app: AppHandle, target: String) -> Result<String, String> {
    let store = app.state::<Store>();
    match target.as_str() {
        "kq" => {
            let token = store.get("kq_auth")?.and_then(|v| {
                let expired = v
                    .get("expiresAt")
                    .and_then(Value::as_i64)
                    .map(|e| e <= now_ms())
                    .unwrap_or(false);
                if expired {
                    None
                } else {
                    v.get("token")
                        .and_then(Value::as_str)
                        .map(|s| s.to_string())
                }
            });
            Ok(match token {
                Some(t) => format!("{}&token={}", crate::config::KQ_SIGN_PAGE, t),
                None => crate::config::KQ_SIGN_PAGE.to_string(),
            })
        }
        "leave" => {
            // 内嵌页面统一走 https，避免混合内容被 WebView 拦截
            let base = crate::config::PERREGISTER_URL.replace("http://", "https://");
            Ok(match leave_token(&store) {
                Ok(t) => format!("{}?token={}&expire=86400", base, t),
                Err(_) => base,
            })
        }
        "qj" => {
            // 学生请假（ehall）：入口走 https，登录链路交给 CAS；
            // WebView 已持有统一认证会话 Cookie 时免登直达
            Ok(crate::config::EHALL_QJ_URL.replace("http://", "https://"))
        }
        _ => Err("未知的页面".into()),
    }
}

// ---------- 学生请假（ehall 网上办事大厅，见 ehall.rs） ----------

/// 请假记录列表（自动 CAS 直登，失败自动重登一次）
#[tauri::command]
pub async fn qj_records(app: AppHandle) -> Result<Vec<crate::ehall::QjRecord>, String> {
    crate::ehall::records(&app).await
}

/// 是否允许发起请假申请
#[tauri::command]
pub async fn qj_can_apply(app: AppHandle) -> Result<bool, String> {
    crate::ehall::can_apply(&app).await
}

/// 请假类型 / 性质字典
#[tauri::command]
pub async fn qj_dicts(app: AppHandle) -> Result<crate::ehall::QjDicts, String> {
    crate::ehall::dicts(&app).await
}

#[tauri::command]
pub async fn qj_upload_material(
    app: AppHandle,
    file_name: String,
    mime_type: String,
    data_base64: String,
    existing_token: String,
) -> Result<String, String> {
    crate::ehall::upload_material(&app, &file_name, &mime_type, &data_base64, &existing_token).await
}

/// 发起请假申请
#[tauri::command]
pub async fn qj_apply(app: AppHandle, params: crate::ehall::QjApplyParams) -> Result<(), String> {
    crate::ehall::apply(&app, &params).await
}

/// 撤回请假申请
#[tauri::command]
pub async fn qj_recall(app: AppHandle, sqbh: String) -> Result<(), String> {
    crate::ehall::recall(&app, &sqbh).await
}

/// 原生登录第一步（需要验证码时返回图片）
#[tauri::command]
pub async fn qj_login_start(app: AppHandle) -> Result<crate::ehall::LoginStart, String> {
    crate::ehall::login_start(&app).await
}

/// 原生登录第二步：提交图形验证码
#[tauri::command]
pub async fn qj_login_captcha(app: AppHandle, code: String) -> Result<(), String> {
    crate::ehall::login_captcha(&app, &code).await
}

/// 直接打开学校请假页面（主 WebView 导航，注入返回按钮）
#[tauri::command]
pub async fn qj_open_page(app: AppHandle) -> Result<(), String> {
    crate::cas::open_qj_page(app).await
}
