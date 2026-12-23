//! ehall 网上办事大厅（学生请假 swmxsqjapp）
//!
//! 会话建立（纯 Rust，无需 WebView）：
//! 1. GET 应用入口 → 302 到 auth.henetc.edu.cn CAS 登录页；
//! 2. POST `Login/checkLogin.do` 做真实密码校验——请求体是学校页面的
//!    「DES 加密」（实测算法：`token=<md5>&_wd=<md5>&_wf=<DES-ECB hex>`，
//!    密钥取 _wd 的第 [10,5,31,2,19,22,14,28] 位，时间戳只验 20 分钟窗口）；
//! 3. 校验通过返回人员工号 rygh，再按 fm1 表单提交 `username=<rygh>` 完成
//!    CAS 登录（fm1 的密码框没有 name，不会提交密码）；
//! 4. 跟随 302 链回到 ehall 拿到会话 Cookie，调接口验证。
//!
//! 接口（见 docs/api-notes.md §12）：getStudentLeaveRecords.do 等，
//! 表单参数统一为 `data=<urlencoded json>`。

use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use des::Des;
use des::cipher::generic_array::GenericArray;
use des::cipher::{BlockDecrypt, BlockEncrypt, KeyInit};
use md5::{Digest, Md5};
use regex::Regex;
use reqwest::cookie::Jar;
use serde::Serialize;
use serde_json::Value;
use tauri::{AppHandle, Manager};

use crate::config::{EHALL_QJ_URL, is_allowed_host};
use crate::store::Store;

const CAS_ORIGIN: &str = "http://auth.henetc.edu.cn";
const CHECK_LOGIN_URL: &str = "http://auth.henetc.edu.cn/GGSCASServer/Login/checkLogin.do";
const APP_BASE: &str = "http://ehall.henetc.edu.cn";
const APP_CODE: &str = "swmxsqjapp";

/// checkLogin.do 成功码：(4001 + 2022) * 2022（学校前端 JS 里的常量）
const CODE_OK: i64 = 12_178_506;
/// 账号或密码错误：(2001 + 2022) * 2022 / (2002 + 2022) * 2022
const CODE_BAD_CRED: [i64; 2] = [8_134_506, 8_136_528];
/// 验证码错误/需要验证码：(2003 + 2022) * 2022 / (2004 + 2022) * 2022
const CODE_CAPTCHA: [i64; 2] = [8_138_550, 8_140_572];
/// 账号未激活：(3001 + 2022) * 2022
const CODE_INACTIVE: i64 = 10_156_506;

// ---------------------------------------------------------------------------
// 学校「加密」复刻：token/_wd/_wf
// ---------------------------------------------------------------------------

/// JS encodeURIComponent：仅 A-Za-z0-9-_.!~*'() 不转义，其余按 UTF-8 %XX
fn js_encode_uri_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.as_bytes() {
        match b {
            b'A'..=b'Z'
            | b'a'..=b'z'
            | b'0'..=b'9'
            | b'-'
            | b'_'
            | b'.'
            | b'!'
            | b'~'
            | b'*'
            | b'\''
            | b'('
            | b')' => {
                out.push(*b as char);
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn md5_hex(s: &str) -> String {
    let mut h = Md5::new();
    h.update(s.as_bytes());
    let d = h.finalize();
    d.iter().map(|b| format!("{b:02x}")).collect()
}

fn random_hex(n: usize) -> String {
    let mut buf = vec![0u8; n];
    let _ = getrandom::getrandom(&mut buf);
    buf.iter().map(|b| format!("{b:02x}")).collect::<String>()
}

fn des_ecb_encrypt_pkcs7(data: &[u8], key: &[u8]) -> Result<Vec<u8>, String> {
    let cipher = Des::new(GenericArray::from_slice(key));
    let pad = 8 - (data.len() % 8);
    let mut buf = data.to_vec();
    buf.resize(data.len() + pad, pad as u8);
    for chunk in buf.chunks_mut(8) {
        cipher.encrypt_block(GenericArray::from_mut_slice(chunk));
    }
    Ok(buf)
}

fn des_ecb_decrypt_pkcs7(data: &[u8], key: &[u8]) -> Result<Vec<u8>, String> {
    if data.is_empty() || !data.len().is_multiple_of(8) {
        return Err("密文长度异常".into());
    }
    let cipher = Des::new(GenericArray::from_slice(key));
    let mut buf = data.to_vec();
    for chunk in buf.chunks_mut(8) {
        cipher.decrypt_block(GenericArray::from_mut_slice(chunk));
    }
    let pad = *buf.last().unwrap_or(&0) as usize;
    if pad == 0 || pad > 8 || buf.len() < pad {
        return Err("填充异常".into());
    }
    buf.truncate(buf.len() - pad);
    Ok(buf)
}

/// DES 密钥：32 位 hex 串的第 [10,5,31,2,19,22,14,28] 位字符（学校固定置换表）
fn derive_pwd(key_hex: &str) -> Result<String, String> {
    let pwd: String = [10usize, 5, 31, 2, 19, 22, 14, 28]
        .iter()
        .filter_map(|&i| key_hex.chars().nth(i))
        .collect();
    if pwd.len() != 8 {
        return Err("密钥长度异常".into());
    }
    Ok(pwd)
}

/// 构造 checkLogin.do 请求体：`token=..&_wd=..&_wf=..`
fn encrypt_payload(payload: &str, stime_ms: i64) -> Result<String, String> {
    let uuid = random_hex(16);
    let b64 = B64.encode(payload.as_bytes());
    let inner = format!(r#"{{"token":"{uuid}","timeStamp":{stime_ms},"data":"{b64}"}}"#);
    let key_hex = md5_hex(&js_encode_uri_component(&inner));
    let pwd = derive_pwd(&key_hex)?;
    let token = md5_hex(&format!("{key_hex}{uuid}{stime_ms}"));
    let wf = des_ecb_encrypt_pkcs7(inner.as_bytes(), pwd.as_bytes())?;
    let wf_hex: String = wf.iter().map(|b| format!("{b:02x}")).collect();
    Ok(format!("token={token}&_wd={key_hex}&_wf={wf_hex}"))
}

/// 解密 checkLogin.do 响应（结构同请求，解出 data 的 base64 即业务 JSON）
fn decrypt_response(text: &str) -> Result<String, String> {
    let json: Value =
        serde_json::from_str(text.trim()).map_err(|_| "统一认证响应格式异常".to_string())?;
    let wd = json.get("_wd").and_then(Value::as_str).unwrap_or("");
    let wf = json.get("_wf").and_then(Value::as_str).unwrap_or("");
    let token = json.get("token").and_then(Value::as_str).unwrap_or("");
    if wd.len() < 32 || wf.is_empty() || token.is_empty() {
        return Err("统一认证响应缺少字段".into());
    }
    let pwd = derive_pwd(wd)?;
    let raw = hex_decode(wf)?;
    let mw = des_ecb_decrypt_pkcs7(&raw, pwd.as_bytes())?;
    let mw = String::from_utf8_lossy(&mw).into_owned();
    // 完整性：md5(encodeURIComponent(_mw)) == _wd
    if md5_hex(&js_encode_uri_component(&mw)) != wd {
        return Err("统一认证响应校验失败".into());
    }
    let inner: Value = serde_json::from_str(&mw).map_err(|_| "统一认证响应解密异常".to_string())?;
    let inner_token = inner.get("token").and_then(Value::as_str).unwrap_or("");
    let ts = match inner.get("timeStamp") {
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::String(s)) => s.clone(),
        _ => String::new(),
    };
    if md5_hex(&js_encode_uri_component(&format!("{wd}{inner_token}{ts}"))) != token {
        return Err("统一认证响应签名不符".into());
    }
    let data = inner.get("data").and_then(Value::as_str).unwrap_or("");
    let plain = B64
        .decode(data.replace(['\r', '\n'], ""))
        .map_err(|e| format!("响应 data 解码失败：{e}"))?;
    String::from_utf8(plain).map_err(|e| format!("响应 data 编码异常：{e}"))
}

fn hex_decode(s: &str) -> Result<Vec<u8>, String> {
    if !s.len().is_multiple_of(2) {
        return Err("hex 长度异常".into());
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).map_err(|e| e.to_string()))
        .collect()
}

// ---------------------------------------------------------------------------
// 会话管理
// ---------------------------------------------------------------------------

struct Cached {
    client: reqwest::Client,
    saved_at: i64,
}

static SESSION: tokio::sync::Mutex<Option<Cached>> = tokio::sync::Mutex::const_new(None);
const SESSION_TTL_MS: i64 = 25 * 60 * 1000;

fn build_client(jar: Arc<Jar>) -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .user_agent(crate::util::CLIENT_UA)
        .cookie_provider(jar)
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| format!("HTTP 客户端创建失败：{e}"))
}

pub async fn clear_runtime() {
    *SESSION.lock().await = None;
    *PENDING.lock().await = None;
}

/// 复用 WebView 中已完成的 ehall 登录会话，避免返回 App 后再次输入验证码。
async fn webview_session_client(app: &AppHandle) -> Result<reqwest::Client, String> {
    let window = app
        .get_webview_window("main")
        .ok_or_else(|| "主窗口不可用".to_string())?;
    let jar = Arc::new(Jar::default());
    let mut cookie_count = 0;
    let cas_url = crate::config::CAS_LOGIN_URL.to_string();
    // HTTPS 查询才能取到 Secure 会话 Cookie；随后按学校 HTTP 接口域名写入 reqwest。
    let ehall_cookie_url = EHALL_QJ_URL.replacen("http://", "https://", 1);
    for (raw_url, cookie_base) in [
        (ehall_cookie_url.as_str(), APP_BASE),
        (cas_url.as_str(), CAS_ORIGIN),
    ] {
        let webview_url = tauri::Url::parse(raw_url).map_err(|e| e.to_string())?;
        let cookies = window
            .cookies_for_url(webview_url)
            .map_err(|e| format!("读取学校会话失败：{e}"))?;
        let cookie_url =
            reqwest::Url::parse(&format!("{cookie_base}/")).map_err(|e| e.to_string())?;
        for cookie in cookies {
            jar.add_cookie_str(
                &format!("{}={}", cookie.name(), cookie.value()),
                &cookie_url,
            );
            cookie_count += 1;
        }
    }
    if cookie_count == 0 {
        return Err("学校会话为空".into());
    }
    let client = build_client(jar)?;
    let resp = client
        .get(EHALL_QJ_URL)
        .header("Referer", &format!("{CAS_ORIGIN}/GGSCASServer/login"))
        .send()
        .await
        .map_err(|e| format!("ehall 会话建立失败：{e}"))?;
    let page_url = resp.url().to_string();
    let html = resp
        .text()
        .await
        .map_err(|e| format!("ehall 会话建立失败：{e}"))?;
    if is_cas_login_response(&page_url, &html) {
        return Err("ehall 会话建立失败：WebView 认证会话已失效".into());
    }
    // 可否申请接口可能单独返回 403，会话有效性由实际业务请求判断。
    Ok(client)
}

pub async fn import_webview_session(app: &AppHandle) -> Result<(), String> {
    let client = webview_session_client(app).await?;
    *SESSION.lock().await = Some(Cached {
        client,
        saved_at: chrono::Utc::now().timestamp_millis(),
    });
    Ok(())
}

/// 统一认证凭据：优先 cas_cred（统一认证页捕获），兜底 kq_cred（同一账号体系）
fn read_creds(app: &AppHandle) -> Result<(String, String, String), String> {
    let store = app.state::<Store>();
    for (key, src) in [("cas_cred", "统一认证"), ("kq_cred", "考勤兜底")] {
        if let Ok(Some(v)) = store.get(key) {
            let u = v
                .get("username")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            let p = v
                .get("pwd")
                .or_else(|| v.get("password"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if !u.is_empty() && !p.is_empty() {
                return Ok((u, p, src.to_string()));
            }
        }
    }
    if let Some((u, p)) = crate::cas::session_creds() {
        return Ok((u, p, "本次登录".to_string()));
    }
    Err("尚未保存统一认证账号密码，请先到「我的」完成统一认证登录，或在设置中开启凭据记住".into())
}

fn fm1_field(html: &str, name: &str) -> Option<String> {
    let re = Regex::new(&format!(r#"name="{name}"\s*value="([^"]*)""#)).ok()?;
    Some(re.captures(html)?.get(1)?.as_str().to_string())
}

/// 验证码等待中的登录会话（CAS 每次登录都要求图形验证码，分两步完成）
struct PendingLogin {
    client: reqwest::Client,
    action_url: String,
    lt: String,
    execution: String,
    page_url: String,
    dlfs: String,
}

static PENDING: tokio::sync::Mutex<Option<PendingLogin>> = tokio::sync::Mutex::const_new(None);

/// 需要图形验证码的错误标记（前端据此弹出验证码输入）
pub const ERR_CAPTCHA: &str = "CAPTCHA_REQUIRED";

#[derive(Debug, Clone, serde::Serialize)]
pub struct LoginStart {
    #[serde(rename = "needCaptcha")]
    pub need_captcha: bool,
    /// 验证码图片 data URI（needCaptcha 时有效）
    pub image: String,
}

/// 打开 CAS 登录页并解析 fm1
async fn open_cas_page(
    client: &reqwest::Client,
) -> Result<(String, String, String, String, String), String> {
    let entry = EHALL_QJ_URL.to_string();
    if !is_allowed_host(&entry) {
        return Err("入口地址不在白名单".into());
    }
    let resp = client
        .get(&entry)
        .send()
        .await
        .map_err(|e| format!("连接学校服务器失败：{e}"))?;
    let page_url = resp.url().to_string();
    let html = resp
        .text()
        .await
        .map_err(|e| format!("读取登录页失败：{e}"))?;
    let action_rel = Regex::new(r#"<form id="fm1"[^>]*action="([^"]*)""#)
        .unwrap()
        .captures(&html)
        .and_then(|c| c.get(1).map(|m| m.as_str().to_string()))
        .ok_or_else(|| "统一认证页面解析失败".to_string())?;
    let action_url = if action_rel.starts_with("http") {
        action_rel
    } else {
        format!("{CAS_ORIGIN}{action_rel}")
    };
    let lt = fm1_field(&html, "lt").ok_or("登录表单缺少 lt")?;
    let execution = fm1_field(&html, "execution").ok_or("登录表单缺少 execution")?;

    // dlfs（登录方式）：登录页运行时由 getInfo.do 填充，服务端校验该值，
    // 缺失会被当作"用户名或密码错误"拒绝
    let dlfs = match client
        .post(format!(
            "{CAS_ORIGIN}/GGSCASServer/Login/getInfo.do?date={}",
            chrono::Utc::now().timestamp_millis()
        ))
        .header("X-Requested-With", "XMLHttpRequest")
        .header("Referer", &page_url)
        .send()
        .await
    {
        Ok(r) => match r.text().await {
            Ok(t) => Regex::new(r"'dlfs':'([^']*)'")
                .ok()
                .and_then(|re| re.captures(&t))
                .and_then(|c| c.get(1).map(|m| m.as_str().to_string()))
                .unwrap_or_default(),
            Err(_) => String::new(),
        },
        Err(_) => String::new(),
    };

    Ok((action_url, lt, execution, page_url, dlfs))
}

/// checkLogin.do 预检，返回 (code, msg, rygh)
async fn check_login(
    client: &reqwest::Client,
    page_url: &str,
    username: &str,
    password: &str,
    verifycode: &str,
    dlfs: &str,
) -> Result<(i64, String, String), String> {
    let payload = format!(
        "{{\"username\":{},\"password\":{},\"verifycode\":{},\"dlfs\":{},\"rememberme\":true}}",
        serde_json::to_string(username).unwrap_or_else(|_| "\"\"".into()),
        serde_json::to_string(password).unwrap_or_else(|_| "\"\"".into()),
        serde_json::to_string(verifycode).unwrap_or_else(|_| "\"\"".into()),
        serde_json::to_string(dlfs).unwrap_or_else(|_| "\"\"".into()),
    );
    let stime = chrono::Utc::now().timestamp_millis();
    let body = encrypt_payload(&payload, stime)?;
    let resp = client
        .post(CHECK_LOGIN_URL)
        .header("X-Requested-With", "XMLHttpRequest")
        .header("Referer", page_url)
        .header(
            "Content-Type",
            "application/x-www-form-urlencoded; charset=UTF-8",
        )
        .body(body)
        .send()
        .await
        .map_err(|e| format!("统一认证请求失败：{e}"))?;
    let text = resp
        .text()
        .await
        .map_err(|e| format!("统一认证响应读取失败：{e}"))?;
    let plain = decrypt_response(&text)?;
    let v: Value =
        serde_json::from_str(&plain).map_err(|e| format!("统一认证结果解析失败：{e}"))?;
    let code = v
        .get("code")
        .and_then(Value::as_i64)
        .or_else(|| {
            v.get("code")
                .and_then(Value::as_str)
                .and_then(|s| s.parse().ok())
        })
        .unwrap_or(0);
    let msg = v
        .get("msg")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let rygh = v
        .get("rygh")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    Ok((code, msg, rygh))
}

/// fm1 CAS 提交（username=rygh；密码框无 name 不提交）
async fn cas_fm1(
    client: &reqwest::Client,
    action_url: &str,
    page_url: &str,
    rygh: &str,
    lt: &str,
    execution: &str,
    captcha: &str,
) -> Result<(), String> {
    let form = [
        ("username", rygh.to_string()),
        ("lt", lt.to_string()),
        ("execution", execution.to_string()),
        ("_eventId", "submit".to_string()),
        ("rememberMe", "true".to_string()),
        ("captcha", captcha.to_string()),
    ];
    let resp = client
        .post(action_url)
        .header("Referer", page_url)
        .form(&form)
        .send()
        .await
        .map_err(|e| format!("CAS 登录提交失败：{e}"))?;
    let _ = resp.text().await;
    Ok(())
}

async fn bootstrap_ehall_session(client: &reqwest::Client) -> Result<(), String> {
    let resp = client
        .get(EHALL_QJ_URL)
        .header("Referer", &format!("{CAS_ORIGIN}/GGSCASServer/login"))
        .send()
        .await
        .map_err(|e| format!("ehall 会话建立失败：{e}"))?;
    let page_url = resp.url().to_string();
    let html = resp
        .text()
        .await
        .map_err(|e| format!("ehall 会话建立失败：{e}"))?;
    if is_cas_login_response(&page_url, &html) {
        return Err("ehall 会话建立失败：CAS 登录回跳未完成，请重新获取验证码后重试".into());
    }
    Ok(())
}

fn is_cas_login_response(url: &str, html: &str) -> bool {
    let cas_login = url
        .parse::<reqwest::Url>()
        .map(|url| {
            url.host_str() == Some("auth.henetc.edu.cn")
                && url.path().starts_with("/GGSCASServer/login")
        })
        .unwrap_or(false);
    cas_login || html.contains("id=\"fm1\"")
}

/// 会话验证
async fn verify_session(client: &reqwest::Client) -> Result<(), String> {
    match api_post(
        client,
        &format!(
            "{APP_BASE}/xsfw/sys/{APP_CODE}/MobileServiceStudentApply/checkWhetherStudentCanApply.do"
        ),
        "{}",
    )
    .await
    {
        Ok(v)
            if v.get("code").and_then(Value::as_str) == Some("0")
                || v.get("code").and_then(Value::as_i64) == Some(0) =>
        {
            Ok(())
        }
        Ok(v) => Err(format!(
            "ehall 会话建立失败：{}",
            v.get("msg").and_then(Value::as_str).unwrap_or("未知错误")
        )),
        Err(e) => Err(format!("ehall 会话建立失败：{}", clean_api_error(&e))),
    }
}

/// 拉取 CAS 图形验证码，返回 data URI
async fn fetch_captcha(client: &reqwest::Client, page_url: &str) -> Result<String, String> {
    let t = chrono::Utc::now().timestamp_millis();
    let url = format!("{CAS_ORIGIN}/GGSCASServer/Login/getVerifyCode?time={t}");
    let resp = client
        .get(&url)
        .header("Referer", page_url)
        .send()
        .await
        .map_err(|e| format!("验证码获取失败：{e}"))?;
    let ctype = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("image/gif")
        .to_string();
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| format!("验证码读取失败：{e}"))?;
    if bytes.len() < 64 {
        return Err("验证码图片为空".into());
    }
    Ok(format!("data:{ctype};base64,{}", B64.encode(&bytes)))
}

/// 登录第一步：打开 CAS 页、解析表单并拉取验证码图片，等待用户输入。
/// 注意：不能先发空验证码的预检——那会消耗掉这张验证码。
pub async fn login_start(app: &AppHandle) -> Result<LoginStart, String> {
    read_creds(app)?;
    let jar = Arc::new(Jar::default());
    let client = build_client(jar)?;
    let (action_url, lt, execution, page_url, dlfs) = open_cas_page(&client).await?;
    let image = fetch_captcha(&client, &page_url).await?;
    *PENDING.lock().await = Some(PendingLogin {
        client,
        action_url,
        lt,
        execution,
        page_url,
        dlfs,
    });
    Ok(LoginStart {
        need_captcha: true,
        image,
    })
}

/// 登录第二步：提交图形验证码
pub async fn login_captcha(app: &AppHandle, code_input: &str) -> Result<(), String> {
    let (username, password, cred_src_local) = read_creds(app)?;
    let pending = PENDING.lock().await.take();
    let Some(p) = pending else {
        return Err(ERR_CAPTCHA.into());
    };
    let (code, _msg, rygh) = check_login(
        &p.client,
        &p.page_url,
        &username,
        &password,
        code_input,
        &p.dlfs,
    )
    .await?;
    if CODE_CAPTCHA.contains(&code) {
        return Err("验证码错误，请重新获取".into());
    }
    if code != CODE_OK {
        return Err(if CODE_BAD_CRED.contains(&code) {
            format!(
                "统一认证账号或密码不正确（凭据来源：{}，本机密码长度 {}；若你的打卡密码与统一认证密码不同，请到「我的」重新登录一次统一认证）",
                cred_src_local,
                password.len()
            )
        } else if !_msg.is_empty() {
            format!("统一认证登录失败：{_msg}")
        } else {
            format!("统一认证登录失败（代码 {code}）")
        });
    }
    if rygh.is_empty() {
        return Err("统一认证校验通过但未返回用户编号".into());
    }
    cas_fm1(
        &p.client,
        &p.action_url,
        &p.page_url,
        &rygh,
        &p.lt,
        &p.execution,
        code_input,
    )
    .await?;
    bootstrap_ehall_session(&p.client).await?;
    verify_session(&p.client).await?;
    *SESSION.lock().await = Some(Cached {
        client: p.client.clone(),
        saved_at: chrono::Utc::now().timestamp_millis(),
    });
    Ok(())
}

/// 自动路径：空验证码预检（学校未强制验证码时可用），需要验证码则返回标记
async fn login(app: &AppHandle) -> Result<reqwest::Client, String> {
    let (username, password, _cred_src) = read_creds(app)?;
    let jar = Arc::new(Jar::default());
    let client = build_client(jar)?;
    let (action_url, lt, execution, page_url, dlfs) = open_cas_page(&client).await?;
    let (code, msg, rygh) =
        check_login(&client, &page_url, &username, &password, "", &dlfs).await?;
    if CODE_CAPTCHA.contains(&code) {
        return Err(ERR_CAPTCHA.into());
    }
    if code != CODE_OK {
        return Err(if CODE_BAD_CRED.contains(&code) {
            format!(
                "统一认证账号或密码不正确（本机保存的密码长度 {}，重新登录一次即可更新）",
                password.len()
            )
        } else if code == CODE_INACTIVE {
            "统一认证账号未激活，请先在学校官网完成激活".into()
        } else if msg.is_empty() {
            format!("统一认证登录失败（代码 {code}）")
        } else {
            format!("统一认证登录失败：{msg}")
        });
    }
    if rygh.is_empty() {
        return Err("统一认证校验通过但未返回用户编号".into());
    }
    cas_fm1(&client, &action_url, &page_url, &rygh, &lt, &execution, "").await?;
    bootstrap_ehall_session(&client).await?;
    verify_session(&client).await?;
    *SESSION.lock().await = Some(Cached {
        client: client.clone(),
        saved_at: chrono::Utc::now().timestamp_millis(),
    });
    Ok(client)
}

/// 取会话（过期自动重登）
async fn get_client(app: &AppHandle) -> Result<reqwest::Client, String> {
    let mut guard = SESSION.lock().await;
    if let Some(c) = guard.as_ref()
        && chrono::Utc::now().timestamp_millis() - c.saved_at < SESSION_TTL_MS
    {
        return Ok(c.client.clone());
    }
    if let Ok(client) = webview_session_client(app).await {
        *guard = Some(Cached {
            client: client.clone(),
            saved_at: chrono::Utc::now().timestamp_millis(),
        });
        return Ok(client);
    }
    let client = login(app).await?;
    *guard = Some(Cached {
        client: client.clone(),
        saved_at: chrono::Utc::now().timestamp_millis(),
    });
    Ok(client)
}

async fn refresh_client(app: &AppHandle) -> Result<reqwest::Client, String> {
    let client = match webview_session_client(app).await {
        Ok(client) => client,
        Err(_) => login(app).await?,
    };
    let mut guard = SESSION.lock().await;
    *guard = Some(Cached {
        client: client.clone(),
        saved_at: chrono::Utc::now().timestamp_millis(),
    });
    Ok(client)
}

/// 业务接口调用：POST data=<json>，返回解析后的 JSON；非 JSON（会话失效跳登录页）报错
async fn api_post(client: &reqwest::Client, url: &str, data_json: &str) -> Result<Value, String> {
    let resp = client
        .post(url)
        .header("Accept", "application/json, text/javascript, */*; q=0.01")
        .header("Accept-Language", "zh-CN,zh;q=0.9")
        .header("Origin", APP_BASE)
        .header("X-Requested-With", "XMLHttpRequest")
        .header("Sec-Fetch-Site", "same-origin")
        .header("Sec-Fetch-Mode", "cors")
        .header("Sec-Fetch-Dest", "empty")
        .header(
            "Referer",
            &format!("{APP_BASE}/xsfw/sys/{APP_CODE}/*default/index.do"),
        )
        .form(&[("data", data_json)])
        .send()
        .await
        .map_err(|e| format!("__network__网络请求失败：{e}"))?;
    let text = resp
        .text()
        .await
        .map_err(|e| format!("__network__响应读取失败：{e}"))?;
    serde_json::from_str(&text).map_err(|_| "__session__ehall 会话已失效".to_string())
}

async fn call_with_retry<T, F, Fut>(app: &AppHandle, call_fn: F) -> Result<T, String>
where
    F: Fn(reqwest::Client) -> Fut,
    Fut: std::future::Future<Output = Result<T, String>>,
{
    match get_client(app).await {
        Ok(client) => match call_fn(client.clone()).await {
            Ok(v) => return Ok(v),
            Err(e) if e.starts_with("__session__") => {}
            Err(e) => return Err(clean_api_error(&e)),
        },
        Err(e) => return Err(e),
    }
    let client = refresh_client(app).await?;
    call_fn(client).await.map_err(|e| clean_api_error(&e))
}

fn clean_api_error(error: &str) -> String {
    error
        .strip_prefix("__session__")
        .or_else(|| error.strip_prefix("__network__"))
        .unwrap_or(error)
        .to_string()
}

fn uncertain_write_error(action: &str, error: &str) -> String {
    let clean = clean_api_error(error);
    if error.starts_with("__network__") || error.starts_with("__session__") {
        format!("{action}结果不确定：{clean}。请先刷新记录确认，不要重复提交。")
    } else {
        clean
    }
}

// ---------------------------------------------------------------------------
// 业务：请假记录 / 能否申请
// ---------------------------------------------------------------------------

fn s(v: &Value, key: &str) -> String {
    v.get(key)
        .map(|x| match x {
            Value::String(t) => t.clone(),
            other => other.to_string(),
        })
        .unwrap_or_default()
}

#[derive(Debug, Clone, Serialize)]
pub struct QjRecord {
    /// 申请编号
    pub sqbh: String,
    /// 请假类型（如「病假（离校）」）
    #[serde(rename = "leaveType")]
    pub leave_type: String,
    /// 请假性质（因私/因公）
    pub nature: String,
    /// 开始日期 YYYY-MM-DD
    #[serde(rename = "beginDate")]
    pub begin_date: String,
    /// 结束日期 YYYY-MM-DD
    #[serde(rename = "endDate")]
    pub end_date: String,
    /// 开始时间（如 21:40）
    #[serde(rename = "beginTime")]
    pub begin_time: String,
    /// 结束时间（如 23:59）
    #[serde(rename = "endTime")]
    pub end_time: String,
    /// 请假天数
    pub days: f64,
    /// 请假事由
    pub reason: String,
    /// 审核状态（草稿/待审核/通过…）
    pub audit: String,
    /// 是否被退回
    pub returned: bool,
    /// 销假状态（未销假/已销假…）
    #[serde(rename = "cancelStatus")]
    pub cancel_status: String,
    /// 申请日期
    #[serde(rename = "applyDate")]
    pub apply_date: String,
    /// 学年
    pub year: String,
    /// 学期
    pub term: String,
}

async fn fetch_records(client: reqwest::Client) -> Result<Vec<QjRecord>, String> {
    let url = format!(
        "{APP_BASE}/xsfw/sys/{APP_CODE}/MobileServiceStudentApply/getStudentLeaveRecords.do"
    );
    let v = api_post(&client, &url, "{}").await?;
    if v.get("code").and_then(Value::as_str) != Some("0")
        && v.get("code").and_then(Value::as_i64) != Some(0)
    {
        return Err(v
            .get("msg")
            .and_then(Value::as_str)
            .unwrap_or("请假记录查询失败")
            .to_string());
    }
    let list = v
        .get("data")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    Ok(list
        .iter()
        .map(|r| QjRecord {
            sqbh: s(r, "SQBH"),
            leave_type: s(r, "QJLX_DISPLAY"),
            nature: s(r, "QJXZ_DISPLAY"),
            begin_date: s(r, "QJKSRQ"),
            end_date: s(r, "QJJSRQ"),
            begin_time: s(r, "YL1"),
            end_time: s(r, "YL2"),
            days: r.get("QJTS").and_then(Value::as_f64).unwrap_or(0.0),
            reason: s(r, "QJSY"),
            audit: s(r, "SHZT_DISPLAY"),
            returned: s(r, "THZT") == "1",
            cancel_status: s(r, "XJZT_DISPLAY"),
            apply_date: s(r, "SQRQ"),
            year: s(r, "XN_DISPLAY"),
            term: s(r, "XQ_DISPLAY"),
        })
        .collect())
}

/// 今日请假记录（原生页）
pub async fn records(app: &AppHandle) -> Result<Vec<QjRecord>, String> {
    call_with_retry(app, |c| async move { fetch_records(c).await }).await
}

/// 是否允许发起申请
pub async fn can_apply(app: &AppHandle) -> Result<bool, String> {
    call_with_retry(app, |c| async move {
        let url = format!("{APP_BASE}/xsfw/sys/{APP_CODE}/MobileServiceStudentApply/checkWhetherStudentCanApply.do");
        let v = api_post(&c, &url, "{}").await?;
        if v.get("code").and_then(Value::as_str) != Some("0") && v.get("code").and_then(Value::as_i64) != Some(0) {
            return Err(v
                .get("msg")
                .and_then(Value::as_str)
                .unwrap_or("查询失败")
                .to_string());
        }
        Ok(v.pointer("/data/applicable").and_then(Value::as_bool).unwrap_or(false))
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_cas_login_after_session_bootstrap() {
        assert!(is_cas_login_response(
            "http://auth.henetc.edu.cn/GGSCASServer/login?service=ehall",
            "<html></html>"
        ));
        assert!(is_cas_login_response(
            "http://ehall.henetc.edu.cn/xsfw/sys/swmxsqjapp/",
            "<form id=\"fm1\"></form>"
        ));
        assert!(!is_cas_login_response(
            "http://ehall.henetc.edu.cn/xsfw/sys/swmxsqjapp/",
            "<html>学生请假</html>"
        ));
    }

    #[test]
    fn dictionary_rows_accept_common_response_shapes() {
        let expected = vec![("1".to_string(), "因私请假".to_string())];
        assert_eq!(
            rows_of(&serde_json::json!({"datas":{"code":{"rows":[{"id":"1","name":"因私请假"}]}}})),
            expected
        );
        assert_eq!(
            rows_of(&serde_json::json!({"data":[{"id":"1","name":"因私请假"}]})),
            expected
        );
        assert_eq!(
            rows_of(&serde_json::json!({"rows":[{"id":"1","name":"因私请假"}]})),
            expected
        );
        assert_eq!(
            rows_of(&serde_json::json!([{"id":"1","name":"因私请假"}])),
            expected
        );
        assert_eq!(
            rows_of(&serde_json::json!({"code":"0","data":{}})),
            Vec::new()
        );
    }

    #[test]
    fn payload_roundtrip() {
        let payload =
            r#"{"username":"u","password":"p","verifycode":"","dlfs":"","rememberme":true}"#;
        let body = encrypt_payload(payload, 1_793_377_021_643).unwrap();
        let parts: Vec<&str> = body.split('&').collect();
        assert_eq!(parts.len(), 3);
        let wd = parts[1].trim_start_matches("_wd=");
        let wf = parts[2].trim_start_matches("_wf=");
        // 解密 _wf 得到 inner JSON，再解出 data（与 decrypt_response 同路径）
        let pwd = derive_pwd(wd).unwrap();
        let mw = des_ecb_decrypt_pkcs7(&hex_decode(wf).unwrap(), pwd.as_bytes()).unwrap();
        let inner: Value = serde_json::from_str(&String::from_utf8_lossy(&mw)).unwrap();
        assert_eq!(inner["timeStamp"], 1_793_377_021_643i64);
        let data = inner["data"].as_str().unwrap();
        assert_eq!(B64.decode(data).unwrap(), payload.as_bytes());
    }

    #[test]
    fn des_roundtrip() {
        let key = b"abcd1234";
        for plain in ["", "a", "8bytes!!", "longer than one block for sure ok"] {
            let enc = des_ecb_encrypt_pkcs7(plain.as_bytes(), key).unwrap();
            let dec = des_ecb_decrypt_pkcs7(&enc, key).unwrap();
            assert_eq!(String::from_utf8_lossy(&dec), plain);
        }
    }

    #[test]
    fn uri_component() {
        assert_eq!(js_encode_uri_component("a b+c/d"), "a%20b%2Bc%2Fd");
        assert_eq!(js_encode_uri_component("中文"), "%E4%B8%AD%E6%96%87");
        assert_eq!(js_encode_uri_component("!*'()"), "!*'()");
    }

    fn apply_params() -> QjApplyParams {
        QjApplyParams {
            qjlx: "type".into(),
            qjlx_name: "病假".into(),
            qjxz: "nature".into(),
            qjxz_name: "因私".into(),
            start_date: "2026-12-06".into(),
            start_time: "08:00".into(),
            end_date: "2026-12-06".into(),
            end_time: "18:00".into(),
            reason: "复诊".into(),
            phone: "13800000000".into(),
            zmcl: String::new(),
        }
    }

    #[test]
    fn material_validation_and_attachment_tokens() {
        assert!(validate_material("proof.jpg", "image/jpeg", &[0xff, 0xd8, 0xff, 0]).is_ok());
        assert!(validate_material("proof.png", "image/png", b"\x89PNG\r\n\x1a\n").is_ok());
        assert!(validate_material("proof.jpg", "image/jpeg", b"not an image").is_err());
        assert!(validate_material("proof.jpg", "application/pdf", &[0xff, 0xd8, 0xff]).is_err());
        assert!(
            validate_material("proof.jpg", "image/jpeg", &vec![0xff; MATERIAL_MAX_BYTES]).is_err()
        );
        let (scope, token) = material_token("");
        assert!(scope.ends_with(&token[..token.len() - 1]));
        assert_eq!(token, format!("{scope}1"));
        assert_eq!(material_token(&token), (scope, token));
        assert_eq!(parse_upload_response(r#"{"success":true}"#), Ok(()));
        assert!(
            parse_upload_response(r#"{"success":false,"errMsg":"拒绝"}"#)
                .unwrap_err()
                .contains("拒绝")
        );
        assert!(parse_upload_response("<html>login</html>").is_err());
    }

    #[test]
    fn apply_zmcl_is_preserved() {
        let mut value: QjApplyParams = serde_json::from_value(serde_json::json!({
            "qjlx":"type", "qjlxName":"病假", "qjxz":"nature", "qjxzName":"因私",
            "startDate":"2026-12-06", "startTime":"08:00", "endDate":"2026-12-06",
            "endTime":"18:00", "reason":"复诊", "phone":"13800000000", "zmcl":"17922443512412611"
        }))
        .unwrap();
        assert_eq!(value.zmcl, "17922443512412611");
        assert!(validate_apply_params(&value).is_ok());
        value.zmcl = "invalid".into();
        assert!(validate_apply_params(&value).is_err());
    }

    #[test]
    fn apply_validation_rejects_bad_input_without_panicking() {
        let mut p = apply_params();
        p.start_date = "中文".into();
        assert!(validate_apply_params(&p).is_err());
        p = apply_params();
        p.end_time = "08:00".into();
        assert!(validate_apply_params(&p).is_err());
        p = apply_params();
        p.phone = "123".into();
        assert!(validate_apply_params(&p).is_err());
        assert!(validate_apply_params(&apply_params()).is_ok());
    }

    #[test]
    fn write_uncertainty_is_explicit() {
        assert!(uncertain_write_error("提交", "__network__超时").contains("不要重复提交"));
        assert!(uncertain_write_error("提交", "__session__响应异常").contains("不要重复提交"));
        assert_eq!(uncertain_write_error("撤回", "业务拒绝"), "业务拒绝");
        assert_eq!(clean_api_error("__network__失败"), "失败");
    }
}

// ---------------------------------------------------------------------------
// 业务：请假申请（字典 / 时间校验 / 保存 / 撤回）
// ---------------------------------------------------------------------------

/// 字典项（请假类型 / 性质）
#[derive(Debug, Clone, Serialize)]
pub struct QjDictItem {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct QjDicts {
    #[serde(rename = "leaveTypes")]
    pub leave_types: Vec<QjDictItem>,
    pub natures: Vec<QjDictItem>,
}

fn dict_item(v: &Value) -> Option<(String, String)> {
    let text = |value: &Value| match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    };
    let id = ["id", "code", "value", "DM", "dm", "key"]
        .iter()
        .find_map(|key| v.get(*key).map(text).filter(|value| !value.is_empty()))?;
    let name = ["name", "text", "label", "MC", "mc", "display"]
        .iter()
        .find_map(|key| v.get(*key).map(text).filter(|value| !value.is_empty()))?;
    Some((id, name))
}

fn collect_dict_rows(v: &Value, rows: &mut Vec<(String, String)>) {
    match v {
        Value::Array(items) => {
            for item in items {
                if let Some(pair) = dict_item(item) {
                    if !rows.contains(&pair) {
                        rows.push(pair);
                    }
                } else {
                    collect_dict_rows(item, rows);
                }
            }
        }
        Value::Object(map) => {
            if let Some(pair) = dict_item(v) {
                if !rows.contains(&pair) {
                    rows.push(pair);
                }
                return;
            }
            for value in map.values() {
                collect_dict_rows(value, rows);
            }
        }
        _ => {}
    }
}

fn rows_of(v: &Value) -> Vec<(String, String)> {
    let mut rows = Vec::new();
    collect_dict_rows(v, &mut rows);
    rows
}

const DEFAULT_NATURES: &[(&str, &str)] = &[("1", "因私请假"), ("2", "因公请假")];

/// GET 版接口调用
async fn api_get(client: &reqwest::Client, url: &str) -> Result<Value, String> {
    let resp = client
        .get(url)
        .header("Accept", "application/json, text/javascript, */*; q=0.01")
        .header("Accept-Language", "zh-CN,zh;q=0.9")
        .header("X-Requested-With", "XMLHttpRequest")
        .header("Sec-Fetch-Site", "same-origin")
        .header("Sec-Fetch-Mode", "cors")
        .header("Sec-Fetch-Dest", "empty")
        .send()
        .await
        .map_err(|e| format!("__network__网络请求失败：{e}"))?;
    let text = resp
        .text()
        .await
        .map_err(|e| format!("__network__响应读取失败：{e}"))?;
    serde_json::from_str(&text).map_err(|_| "__session__ehall 会话已失效".to_string())
}

/// 请假类型 / 性质字典
pub async fn dicts(app: &AppHandle) -> Result<QjDicts, String> {
    call_with_retry(app, |c| async move {
        let types = api_post(
            &c,
            &format!(
                "{APP_BASE}/xsfw/sys/{APP_CODE}/MobileServiceStudentApply/getDictionaryOfLeaveType.do"
            ),
            "{}",
        )
        .await?;
        let natures = api_get(
            &c,
            &format!("{APP_BASE}/xsfw/code/67dbb4e6-5283-4da2-ae0c-37414988b50b/QJXZ.do"),
        )
        .await?;
        let natures = rows_of(&natures);
        let natures = if natures.is_empty() {
            DEFAULT_NATURES
                .iter()
                .map(|(id, name)| ((*id).to_string(), (*name).to_string()))
                .collect::<Vec<_>>()
        } else {
            natures
        };
        Ok(QjDicts {
            leave_types: rows_of(&types)
                .into_iter()
                .map(|(id, name)| QjDictItem { id, name })
                .collect(),
            natures: natures
                .into_iter()
                .map(|(id, name)| QjDictItem { id, name })
                .collect(),
        })
    })
    .await
}

const MATERIAL_MAX_BYTES: usize = 5000 * 1024;
const MATERIAL_UPLOAD_URL: &str =
    "http://ehall.henetc.edu.cn/xsfw/sys/emapcomponent/file/uploadTempFileAsAttachment.do";

fn material_token(existing: &str) -> (String, String) {
    if existing.is_empty() {
        let scope = format!(
            "{}{:02}",
            chrono::Utc::now().timestamp_millis(),
            random_hex(1).parse::<u8>().unwrap_or(0) % 100
        );
        (scope.clone(), format!("{scope}1"))
    } else {
        let scope = existing.strip_suffix('1').unwrap_or(existing).to_string();
        (scope, existing.to_string())
    }
}

fn validate_material(file_name: &str, mime_type: &str, bytes: &[u8]) -> Result<(), String> {
    if file_name.trim().is_empty() {
        return Err("证明材料文件名为空".into());
    }
    if !["image/jpeg", "image/png", "image/gif", "image/bmp"].contains(&mime_type) {
        return Err("证明材料仅支持 JPG、PNG、GIF、BMP 图片".into());
    }
    if bytes.len() >= MATERIAL_MAX_BYTES {
        return Err("每张证明材料必须小于 5000 KB".into());
    }
    let valid = match mime_type {
        "image/jpeg" => bytes.starts_with(&[0xff, 0xd8, 0xff]),
        "image/png" => bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
        "image/gif" => bytes.starts_with(b"GIF8"),
        "image/bmp" => bytes.starts_with(b"BM"),
        _ => false,
    };
    if !valid {
        return Err("证明材料内容与图片格式不符".into());
    }
    Ok(())
}

fn parse_upload_response(text: &str) -> Result<(), String> {
    let response: Value =
        serde_json::from_str(text.trim()).map_err(|_| "证明材料上传响应格式异常".to_string())?;
    if response.get("success").and_then(Value::as_bool) == Some(true) {
        return Ok(());
    }
    let message = response
        .get("msg")
        .or_else(|| response.get("errMsg"))
        .and_then(Value::as_str)
        .filter(|message| !message.trim().is_empty())
        .unwrap_or("学校拒绝了证明材料");
    Err(format!("证明材料上传失败：{message}"))
}

pub async fn upload_material(
    app: &AppHandle,
    file_name: &str,
    mime_type: &str,
    data_base64: &str,
    token: &str,
) -> Result<String, String> {
    let bytes = B64
        .decode(data_base64.replace(['\r', '\n'], ""))
        .map_err(|_| "证明材料读取失败".to_string())?;
    validate_material(file_name, mime_type, &bytes)?;
    if !token.is_empty()
        && (!token.ends_with('1') || !token.chars().all(|c| c.is_ascii_digit()) || token.len() > 64)
    {
        return Err("证明材料附件编号无效".into());
    }
    let client = get_client(app).await?;
    let (scope, file_token) = material_token(token);
    let part = reqwest::multipart::Part::bytes(bytes)
        .file_name(format!("{file_token}.jpeg"))
        .mime_str(mime_type)
        .map_err(|e| format!("证明材料格式错误：{e}"))?;
    let form = reqwest::multipart::Form::new()
        .text("scope", scope)
        .text("fileToken", file_token.clone())
        .text("storeId", "image")
        .part("files", part);
    let response = client
        .post(MATERIAL_UPLOAD_URL)
        .header("X-Requested-With", "XMLHttpRequest")
        .header(
            "Referer",
            &format!("{APP_BASE}/xsfw/sys/{APP_CODE}/*default/index.do"),
        )
        .multipart(form)
        .send()
        .await
        .map_err(|e| format!("证明材料上传结果不确定：{e}。请重新选择图片后再试。"))?;
    let text = response
        .text()
        .await
        .map_err(|e| format!("证明材料上传结果不确定：{e}。请重新选择图片后再试。"))?;
    parse_upload_response(&text)?;
    Ok(file_token)
}

#[derive(serde::Deserialize)]
pub struct QjApplyParams {
    pub qjlx: String,
    #[serde(rename = "qjlxName")]
    pub qjlx_name: String,
    pub qjxz: String,
    #[serde(rename = "qjxzName")]
    pub qjxz_name: String,
    #[serde(rename = "startDate")]
    pub start_date: String,
    #[serde(rename = "startTime")]
    pub start_time: String,
    #[serde(rename = "endDate")]
    pub end_date: String,
    #[serde(rename = "endTime")]
    pub end_time: String,
    pub reason: String,
    pub phone: String,
    pub zmcl: String,
}

/// 从已有请假记录取学籍字段（XSBH/XN/XQ/SJH），无记录时返回 None
async fn student_base(client: &reqwest::Client) -> Result<Option<Value>, String> {
    let url = format!(
        "{APP_BASE}/xsfw/sys/{APP_CODE}/MobileServiceStudentApply/getStudentLeaveRecords.do"
    );
    let v = api_post(client, &url, "{}").await?;
    let first = v.pointer("/data/0").cloned().unwrap_or(Value::Null);
    Ok(if first.is_null() { None } else { Some(first) })
}

fn validate_apply_params(p: &QjApplyParams) -> Result<(), String> {
    if p.qjlx.trim().is_empty() || p.qjxz.trim().is_empty() {
        return Err("请选择请假类型和性质".into());
    }
    if p.reason.trim().is_empty() {
        return Err("请填写请假事由".into());
    }
    if !p.phone.trim().chars().all(|c| c.is_ascii_digit()) || p.phone.trim().len() != 11 {
        return Err("请填写正确的 11 位手机号".into());
    }
    if !p.zmcl.is_empty()
        && (!p.zmcl.ends_with('1')
            || !p.zmcl.chars().all(|c| c.is_ascii_digit())
            || p.zmcl.len() > 64)
    {
        return Err("证明材料附件编号无效".into());
    }
    let start = chrono::NaiveDateTime::parse_from_str(
        &format!("{} {}", p.start_date, p.start_time),
        "%Y-%m-%d %H:%M",
    )
    .map_err(|_| "开始时间无效".to_string())?;
    let end = chrono::NaiveDateTime::parse_from_str(
        &format!("{} {}", p.end_date, p.end_time),
        "%Y-%m-%d %H:%M",
    )
    .map_err(|_| "结束时间无效".to_string())?;
    if end <= start {
        return Err("结束时间必须晚于开始时间".into());
    }
    Ok(())
}

/// 发起请假申请（含时间校验与保存）；写操作只发送一次。
pub async fn apply(app: &AppHandle, p: &QjApplyParams) -> Result<(), String> {
    validate_apply_params(p)?;
    let client = get_client(app).await?;
    apply_inner(&client, p)
        .await
        .map_err(|e| clean_api_error(&e))
}

async fn apply_inner(client: &reqwest::Client, p: &QjApplyParams) -> Result<(), String> {
    // 1. 时间校验：服务端计算天数
    let url_time =
        format!("{APP_BASE}/xsfw/sys/{APP_CODE}/MobileServiceStudentApply/getStudentTime.do");
    let tv = api_post(
        client,
        &url_time,
        &serde_json::json!({
            "KSSJ": format!("{} {}", p.start_date, p.start_time),
            "JSSJ": format!("{} {}", p.end_date, p.end_time)
        })
        .to_string(),
    )
    .await?;
    let ts = tv
        .pointer("/data/TS")
        .map(|x| match x {
            Value::String(t) => t.clone(),
            other => other.to_string(),
        })
        .unwrap_or_default();
    if ts.is_empty() {
        return Err(format!("时间校验失败：{}", s(&tv, "msg")));
    }

    // 2. 学籍字段：优先取已有记录
    let base = student_base(client).await?;
    let xsbh = base
        .as_ref()
        .map(|r| s(r, "XSBH"))
        .filter(|x| !x.is_empty())
        .unwrap_or_default();
    let mut xn = base.as_ref().map(|r| s(r, "XN")).unwrap_or_default();
    let mut xn_display = base
        .as_ref()
        .map(|r| s(r, "XN_DISPLAY"))
        .unwrap_or_default();
    let mut xq = base.as_ref().map(|r| s(r, "XQ")).unwrap_or_default();
    let mut xq_display = base
        .as_ref()
        .map(|r| s(r, "XQ_DISPLAY"))
        .unwrap_or_default();
    let mut phone = base.as_ref().map(|r| s(r, "SJH")).unwrap_or_default();
    if xsbh.is_empty() {
        return Err("无法获取学号，请先提交过一次请假或在「打卡考勤」登录".into());
    }
    if xn.is_empty() {
        let year = p.start_date[..4].parse::<i32>().unwrap_or(2026);
        let month = p
            .start_date
            .get(5..7)
            .and_then(|m| m.parse::<i32>().ok())
            .unwrap_or(9);
        xn = year.to_string();
        xn_display = format!("{year}-{}学年", year + 1);
        let first = month >= 9 || month == 1;
        xq = if first { "1" } else { "2" }.to_string();
        xq_display = if first {
            "第一学期"
        } else {
            "第二学期"
        }
        .to_string();
    }
    if phone.is_empty() {
        phone = p.phone.clone();
    }

    // 3. 日期串与展示字段
    let start = chrono::NaiveDate::parse_from_str(&p.start_date, "%Y-%m-%d")
        .map_err(|e| format!("开始日期无效：{e}"))?;
    let end = chrono::NaiveDate::parse_from_str(&p.end_date, "%Y-%m-%d")
        .map_err(|e| format!("结束日期无效：{e}"))?;
    if end < start {
        return Err("结束日期不能早于开始日期".into());
    }
    let mut dates = Vec::new();
    let mut cur = start;
    loop {
        dates.push(cur.format("%Y-%m-%d").to_string());
        if cur >= end {
            break;
        }
        cur = cur.succ_opt().unwrap_or(end);
    }
    let qjrq = dates.join(",");
    let is_series = end > start;
    let qjrq_show = format!(
        "{} {} 至 {} {}",
        p.start_date, p.start_time, p.end_date, p.end_time
    );
    let today = chrono::Local::now();
    let czrq = today.format("%b %-d, %Y %-I:%M:%S %p").to_string();
    let sqrq = today.format("%Y-%m-%d").to_string();

    // 4. 保存
    let payload = serde_json::json!({
        "QJJSRQ": p.end_date, "QJSY": p.reason.trim(),
        "XQ_DISPLAY": xq_display, "LYLX_DISPLAY": "学生申请", "KHDBS": "MOBILE",
        "XN_DISPLAY": xn_display, "XSBH": xsbh, "YL2": p.end_time,
        "CZZ": xsbh, "YL1": p.start_time, "LYLX": "1", "CZRQ": czrq,
        "SHZT_DISPLAY": "草稿", "SQBH": "", "XQ": xq, "WID": "", "SJH": phone,
        "XJZT": "0", "SFLKSZD_DISPLAY": "", "XN": xn,
        "QJXZ_DISPLAY": p.qjxz_name, "CZZXM": xsbh, "ZMCL": p.zmcl,
        "QJKSRQ": p.start_date, "THZT": "0", "XJLX_DISPLAY": "", "QJTS": ts,
        "SFSXJSQ_DISPLAY": "", "SQRQ": sqrq, "LXQX_DISPLAY": "",
        "QJRQSHOW": qjrq_show, "QJLX": p.qjlx, "SHZT": "0", "QJXZ": p.qjxz,
        "XJZT_DISPLAY": "未销假", "QJLX_DISPLAY": p.qjlx_name, "SFLX_DISPLAY": "",
        "IS_SERIES": is_series, "QJRQ": qjrq
    });
    let url_save = format!(
        "{APP_BASE}/xsfw/sys/{APP_CODE}/MobileServiceStudentApply/saveStudentLeaveRecord.do"
    );
    let v = api_post(client, &url_save, &payload.to_string())
        .await
        .map_err(|e| uncertain_write_error("提交", &e))?;
    if v.get("code").and_then(Value::as_str) == Some("0")
        || v.get("code").and_then(Value::as_i64) == Some(0)
    {
        Ok(())
    } else {
        Err(v
            .get("msg")
            .and_then(Value::as_str)
            .unwrap_or("提交失败")
            .to_string())
    }
}

/// 撤回请假申请；写操作只发送一次，超时不自动重试。
pub async fn recall(app: &AppHandle, sqbh: &str) -> Result<(), String> {
    if sqbh.trim().is_empty() {
        return Err("申请编号不能为空".into());
    }
    let client = get_client(app).await?;
    let url =
        format!("{APP_BASE}/xsfw/sys/{APP_CODE}/MobileServiceStudentApply/recallApplyInfo.do");
    let v = api_post(
        &client,
        &url,
        &serde_json::json!({ "SQBH": sqbh }).to_string(),
    )
    .await
    .map_err(|e| uncertain_write_error("撤回", &e))?;
    if v.get("code").and_then(Value::as_str) == Some("0")
        || v.get("code").and_then(Value::as_i64) == Some(0)
    {
        Ok(())
    } else {
        Err(clean_api_error(
            v.get("msg").and_then(Value::as_str).unwrap_or("撤回失败"),
        ))
    }
}
