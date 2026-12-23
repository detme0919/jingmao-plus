//! 统一认证（CAS）登录流程（单窗口 URL 切换方案）：
//!
//! 登录时把主 WebView 导航到统一认证入口，Rust 每秒轮询当前 URL 抓取 token；
//! 抓到后保存凭证并导航回应用页面（页面重载后自动读取已保存的登录态）。
//! wry 在 Android 上无法关闭第二个窗口（close 为空操作），因此不使用子窗口。

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use tauri::{AppHandle, Emitter, Manager, WebviewWindow};

use crate::config::{
    CAS_LOGIN_URL, EHALL_QJ_URL, PERREGISTER_URL, is_allowed_host, parse_login_token,
    unify_auth_login_url,
};
use crate::store::Store;

static LOGIN_ACTIVE: AtomicBool = AtomicBool::new(false);
static CAPTURED_CREDS: Mutex<Option<(String, String)>> = Mutex::new(None);
const TIMEOUT_SECS: u64 = 360;

/// 凭据只通过应用 IPC 从登录表单交给 Rust，不进入 URL、localStorage 或日志。
pub const INIT_SCRIPT: &str = r#"
(function () {
  if (window.__jmFlowInit) return;
  window.__jmFlowInit = true;
  function extractToken() {
    try {
      var m = (location.href || '').match(/[?&]token=([A-Za-z0-9._-]{8,})/);
      if (m) return m[1];
      var t = localStorage.getItem('token') || localStorage.getItem('access_token');
      if (t && /^[A-Za-z0-9._-]{8,}$/.test(t)) return t;
    } catch (e) {}
    return null;
  }
  setInterval(function () {
    try {
      var h = location.hostname || '';
      if (h === 'auth.henetc.edu.cn') {
        var el = document.getElementById('chk_rememberMe');
        if (el && !el.checked) el.checked = true;
        var sendCreds = function () {
          try {
            var unEl = document.getElementById('username');
            var pwEl = document.getElementById('password') || document.querySelector('input[type="password"]');
            var u = String((unEl && unEl.value) || '').replace(/^\s+|\s+$/g, '');
            var p = String((pwEl && pwEl.value) || '');
            if (u && p && window.__TAURI_INTERNALS__ && window.__jmCredDirty !== false) {
              window.__jmCredDirty = false;
              window.__TAURI_INTERNALS__.invoke('cas_capture_creds', { username: u, password: p }).catch(function () { window.__jmCredDirty = true; });
            }
          } catch (e) {}
        };
        if (!window.__jmInputHook) {
          window.__jmInputHook = true;
          document.addEventListener('input', function () { window.__jmCredDirty = true; }, true);
        }
        sendCreds();
        if (!window.__jmSubmitHook) {
          window.__jmSubmitHook = true;
          document.addEventListener('click', function (e) {
            if (e.target && e.target.id === 'submit1') sendCreds();
          }, true);
        }
        var fm = document.getElementById('fm1');
        if (fm && !fm.__jmCaptureBound) {
          fm.__jmCaptureBound = true;
          fm.addEventListener('submit', sendCreds, true);
        }
        if (window.jQuery && !window.__jmAjaxHook) {
          window.__jmAjaxHook = true;
          var origAjax = window.jQuery.ajax;
          var setLoginStatus = function (busy, message) {
            var button = document.getElementById('submit1');
            if (button) {
              button.disabled = busy;
              button.textContent = busy ? '登录中…' : '登录';
            }
            var status = document.getElementById('__jmLoginStatus');
            if (message) {
              if (!status) {
                status = document.createElement('div');
                status.id = '__jmLoginStatus';
                status.style.cssText = 'color:#fff3cd;font-size:13px;line-height:1.6;text-align:center;padding:8px 4px 0';
                var box = button && button.parentNode;
                if (box && box.parentNode) box.parentNode.insertBefore(status, box.nextSibling);
              }
              status.textContent = message;
            } else if (status) {
              status.textContent = '';
            }
          };
          var finishLogin = function (message) {
            if (window.__jmCasSubmitting) return;
            window.clearTimeout(window.__jmLoginTimer);
            window.__jmLoginPending = false;
            var code = document.getElementById('verifycode');
            if (code) code.value = '';
            setLoginStatus(false, message || '');
          };
          window.jQuery.ajax = function () {
            try {
              var opt = arguments[0];
              var url = typeof opt === 'string' ? opt : (opt && opt.url) || '';
              if (String(url).indexOf('checkLogin.do') >= 0) {
                if (window.__jmLoginPending) return false;
                sendCreds();
                window.__jmLoginPending = true;
                window.__jmAjaxAborted = false;
                setLoginStatus(true, '');
                window.clearTimeout(window.__jmLoginTimer);
                window.__jmLoginTimer = window.setTimeout(function () {
                  if (window.__jmLoginPending) {
                    window.__jmAjaxAborted = true;
                    finishLogin('登录响应超时，请检查网络后重新输入验证码');
                    if (typeof window.changeCode === 'function') window.changeCode();
                  }
                }, 30000);
                var complete = opt.complete;
                var error = opt.error;
                opt.timeout = 30000;
                opt.error = function () {
                  window.__jmAjaxAborted = true;
                  finishLogin('登录请求未完成，请检查网络后重新输入验证码');
                  if (typeof window.changeCode === 'function') window.changeCode();
                  if (typeof error === 'function') return error.apply(this, arguments);
                };
                opt.complete = function () {
                  if (!window.__jmAjaxAborted) finishLogin();
                  if (typeof complete === 'function') return complete.apply(this, arguments);
                };
              }
            } catch (e) {}
            return origAjax.apply(this, arguments);
          };
          document.addEventListener('click', function (e) {
            if (!window.__jmLoginPending) return;
            var target = e.target;
            if (target && (target.id === 'submit1' || target.id === 'codeImg')) {
              e.preventDefault();
              e.stopImmediatePropagation();
            }
          }, true);
          var form = document.getElementById('fm1');
          if (form) form.addEventListener('submit', function (e) {
            if (window.__jmCasSubmitting) {
              e.preventDefault();
              e.stopImmediatePropagation();
              return;
            }
            if (!window.__jmLoginPending) return;
            window.__jmCasSubmitting = true;
            window.clearTimeout(window.__jmLoginTimer);
            setLoginStatus(true, '正在进入学校…');
            window.__jmLoginTimer = window.setTimeout(function () {
              window.__jmCasSubmitting = false;
              finishLogin('学校页面跳转超时，正在重新打开登录页');
              window.setTimeout(function () { window.location.reload(); }, 1200);
            }, 45000);
          }, true);
        }
      }
      if (h === 'auth.henetc.edu.cn' || h.endsWith('.henetc.edu.cn') || h.endsWith('.hnjmxy.cn')) {
        var t = extractToken();
        var u = location.href || '';
        if (t && u.indexOf('token=') < 0) {
          var base = u.split('#')[0];
          history.replaceState(null, '', base + (base.indexOf('?') < 0 ? '?' : '&') + 'token=' + t + (u.indexOf('#') >= 0 ? u.slice(u.indexOf('#')) : ''));
        }
      }
    } catch (e) {}
  }, 800);
})();
"#;

fn is_cas_login_url(raw: &str) -> bool {
    raw.parse::<tauri::Url>()
        .map(|url| {
            matches!(url.scheme(), "http" | "https") && url.host_str() == Some("auth.henetc.edu.cn")
        })
        .unwrap_or(false)
}

fn forced_ehall_login_url() -> String {
    let service = urlencoding::encode(EHALL_QJ_URL);
    let adapter = format!("http://ehall.henetc.edu.cn/amp-auth-adapter/login?service={service}");
    format!(
        "{CAS_LOGIN_URL}?service={}&renew=true",
        urlencoding::encode(&adapter)
    )
}

#[tauri::command]
pub fn cas_capture_creds(
    window: WebviewWindow,
    username: String,
    password: String,
) -> Result<(), String> {
    let url = window.url().map_err(|e| e.to_string())?.to_string();
    if !LOGIN_ACTIVE.load(Ordering::SeqCst) || !is_cas_login_url(&url) {
        return Err("当前不在统一认证登录页".into());
    }
    let username = username.trim().to_string();
    if username.is_empty() || password.is_empty() {
        return Err("账号密码不能为空".into());
    }
    *CAPTURED_CREDS.lock().unwrap() = Some((username, password));
    Ok(())
}

fn clear_session_credentials() {
    *CAPTURED_CREDS.lock().unwrap() = None;
}

#[cfg(target_os = "android")]
fn clear_webview_history(app: &AppHandle) {
    if let Some(history) = app.try_state::<crate::history::History<tauri::Wry>>() {
        let _ = history.clear_history();
    }
}

#[cfg(not(target_os = "android"))]
fn clear_webview_history(_app: &AppHandle) {}

/// 清理统一认证运行时状态，不触碰用户选择保留的课表。
pub fn clear_runtime() {
    clear_session_credentials();
    LOGIN_ACTIVE.store(false, Ordering::SeqCst);
}

/// 打开学生请假页面（主 WebView 直接导航，注入悬浮返回按钮）
pub async fn open_qj_page(app: AppHandle) -> Result<(), String> {
    let window = app
        .get_webview_window("main")
        .ok_or_else(|| "主窗口不可用".to_string())?;
    let app_url = window
        .url()
        .map_err(|e| format!("读取当前页面失败：{e}"))?
        .to_string();

    // 入口：amp-auth-adapter（生成 sessionToken，CAS 回跳后建立 ehall 会话）
    let service = urlencoding::encode(EHALL_QJ_URL);
    let entry = format!("http://ehall.henetc.edu.cn/amp-auth-adapter/login?service={service}");
    let entry_url: tauri::Url = entry.parse().map_err(|e| format!("地址无效：{e}"))?;
    window
        .navigate(entry_url)
        .map_err(|e| format!("无法打开请假页面：{e}"))?;

    // 注入悬浮返回按钮 + 轮询检测登录完成
    let window2 = window.clone();
    let app_url2 = app_url.clone();
    std::thread::spawn(move || {
        let mut injected = false;
        let mut logged_in = false;
        for _ in 0..300 {
            std::thread::sleep(Duration::from_millis(1000));
            let raw = match window2.url() {
                Ok(u) => u.to_string(),
                Err(_) => continue,
            };
            // 已落到 ehall 应用页：注入返回按钮
            if !injected && raw.contains("/xsfw/sys/") {
                injected = true;
                logged_in = true;
                // 每次轮询都注入：学校系统内跳转子页面后样式会丢失，持续补注入。
                // 直接设 DOM margin（比 CSS 规则更可靠，不会被框架样式覆盖）
                let _ = window2.eval(
                    "document.documentElement.style.paddingTop='48px';var a=document.getElementById('app');if(a)a.style.marginTop='48px';",
                );
            }
            // 返回按钮点击 → 回到应用
            if injected && logged_in {
                let _ = window2.eval(
                    "if(window.__jmBackToApp) { window.__jmBackToApp = false; 'back'; } else { 'stay'; }",
                );
                // 通过 URL 检测不行，改用：轮询 eval 结果不可行（eval 无返回值通道），
                // 简化方案：检测用户按了系统返回键（URL 变回 app origin）
            }
            // 用户按系统返回键回应用
            if raw.starts_with(app_url2.split('#').next().unwrap_or("")) && injected {
                break;
            }
        }
    });
    Ok(())
}

pub fn session_creds() -> Option<(String, String)> {
    CAPTURED_CREDS.lock().unwrap().clone()
}

fn login_record(token: &str, base: &str) -> serde_json::Value {
    serde_json::json!({
        "token": token,
        "url": base,
        "expire": 86400,
        "savedAt": chrono::Utc::now().timestamp_millis()
    })
}

fn existing_login_record(app: &AppHandle) -> serde_json::Value {
    let store = app.state::<Store>();
    store.get("login_token").ok().flatten().unwrap_or_else(|| {
        serde_json::json!({
            "token": "",
            "url": "",
            "expire": 0,
            "savedAt": chrono::Utc::now().timestamp_millis()
        })
    })
}

pub(crate) fn record_has_token(record: &serde_json::Value) -> bool {
    record
        .get("token")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .len()
        >= 8
}

async fn complete_login(
    app: &AppHandle,
    mut record: serde_json::Value,
    remember: bool,
) -> Result<serde_json::Value, String> {
    let store = app.state::<Store>();

    let captured = session_creds();
    let creds = captured.or_else(|| {
        let v = store.get("cas_cred").ok().flatten()?;
        let username = v.get("username")?.as_str()?.trim().to_string();
        let password = v.get("pwd")?.as_str()?.to_string();
        if username.is_empty() || password.is_empty() {
            None
        } else {
            Some((username, password))
        }
    });
    if remember {
        if let Some((username, password)) = &creds {
            store.set(
                "cas_cred",
                serde_json::json!({"username": username, "pwd": password}),
            )?;
        }
    } else {
        store.set("cas_cred", serde_json::Value::Null)?;
        store.set("kq_cred", serde_json::Value::Null)?;
    }

    let mut kq_auto = false;
    if let Some((username, password)) = creds {
        let openid = match store.get("kq_openid") {
            Ok(Some(v)) if v.is_string() => v.as_str().unwrap().to_string(),
            _ => crate::store::generate_openid(),
        };
        let _ = store.set("kq_openid", serde_json::json!(openid));
        match crate::kq::login(&username, &password, &openid).await {
            Ok(res) => {
                let now = chrono::Utc::now().timestamp_millis();
                let expires_at = res.expires_at.unwrap_or(now + 24 * 3600 * 1000);
                let _ = store.set(
                    "kq_auth",
                    serde_json::json!({"token": res.token, "savedAt": now, "expiresAt": expires_at}),
                );
                if remember {
                    let _ = store.set(
                        "kq_cred",
                        serde_json::json!({"username": username, "pwd": password, "openid": openid}),
                    );
                }
                kq_auto = true;
            }
            Err(_) => eprintln!("[cas] 考勤自动登录失败，可在打卡页手动登录"),
        }
    }

    record["kqAutoLogin"] = serde_json::json!(kq_auto);
    record["rememberCredentials"] = serde_json::json!(remember);
    if record_has_token(&record) {
        store.set("login_token", record.clone())?;
    }
    Ok(record)
}

/// 进入登录流程：主窗口跳转到统一认证入口，阻塞等待 token / 取消 / 超时。
/// 返回 Ok(record) 时凭证已写入私有存储，且主窗口已导航回应用页面。
/// force_form：通过 CAS renew 强制认证并在 ehall 回跳后结束，用于捕获本次凭据。
pub async fn open_login(app: AppHandle, force_form: bool) -> Result<serde_json::Value, String> {
    if LOGIN_ACTIVE.load(Ordering::SeqCst) {
        return Err("__active__".into());
    }
    let window = app
        .get_webview_window("main")
        .ok_or_else(|| "主窗口不可用".to_string())?;

    // 记住登录前的应用地址，登录结束后跳回
    let app_url = window
        .url()
        .map_err(|e| format!("读取当前页面失败：{e}"))?
        .to_string();
    let app_origin = app_url.split('#').next().unwrap_or("").to_string();

    clear_session_credentials();
    LOGIN_ACTIVE.store(true, Ordering::SeqCst);

    let store = app.state::<Store>();
    let remember = match store.get("remember_unified") {
        Ok(v) => v.and_then(|v| v.as_bool()).unwrap_or(false),
        Err(e) => {
            LOGIN_ACTIVE.store(false, Ordering::SeqCst);
            clear_session_credentials();
            return Err(e);
        }
    };
    let entry = if force_form {
        forced_ehall_login_url()
    } else {
        unify_auth_login_url(PERREGISTER_URL)
    };
    let entry_url = match entry.parse() {
        Ok(u) => u,
        Err(e) => {
            LOGIN_ACTIVE.store(false, Ordering::SeqCst);
            return Err(format!("入口地址无效：{e}"));
        }
    };
    if let Err(e) = window.navigate(entry_url) {
        LOGIN_ACTIVE.store(false, Ordering::SeqCst);
        return Err(format!("无法打开登录页面：{e}"));
    }

    let (tx, rx) = mpsc::channel::<Result<String, String>>();
    {
        let window2 = window.clone();
        let app2 = app.clone();
        std::thread::spawn(move || {
            loop {
                std::thread::sleep(Duration::from_millis(1000));
                if !LOGIN_ACTIVE.load(Ordering::SeqCst) {
                    break;
                }
                if window2.eval(INIT_SCRIPT).is_err() {
                    eprintln!("[cas] 登录脚本注入失败");
                }
                let raw = match window2.url() {
                    Ok(u) => u.to_string(),
                    Err(_) => continue,
                };
                if is_allowed_host(&raw) {
                    if force_form && raw.contains("/xsfw/sys/") {
                        let _ = tx.send(Ok(existing_login_record(&app2).to_string()));
                        break;
                    }
                    if raw.contains("token=")
                        && let Some((token, base)) = parse_login_token(&raw)
                    {
                        let _ = tx.send(Ok(login_record(&token, &base).to_string()));
                        break;
                    }
                } else if raw.starts_with(app_origin.as_str()) {
                    let _ = tx.send(Err("__cancelled__".into()));
                    break;
                }
            }
        });
    }

    // 超时看护
    {
        let window2 = window.clone();
        let app_url2 = app_url.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(TIMEOUT_SECS));
            if LOGIN_ACTIVE.swap(false, Ordering::SeqCst) {
                if let Ok(u) = app_url2.parse() {
                    let _ = window2.navigate(u);
                }
                let _ = window2.emit("login-error", "登录超时，请重试");
            }
        });
    }

    let outcome = rx.recv_timeout(Duration::from_secs(TIMEOUT_SECS + 5));
    LOGIN_ACTIVE.store(false, Ordering::SeqCst);

    let result = match outcome {
        Ok(Ok(json)) => match serde_json::from_str::<serde_json::Value>(&json) {
            Ok(record) => complete_login(&app, record, remember).await,
            Err(e) => Err(format!("登录结果解析失败：{e}")),
        },
        Ok(Err(msg)) => Err(msg),
        Err(_) => Err("登录超时，请重试".into()),
    };

    if result.is_err() {
        clear_session_credentials();
    }

    // 无论如何都把主窗口导回应用页面（页面重载后自动读取登录态）
    if let Ok(u) = app_url.parse() {
        let _ = window.navigate(u);
    }
    clear_webview_history(&app);
    let history_app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(800));
        clear_webview_history(&history_app);
    });

    match &result {
        Ok(record) => {
            let _ = app.emit("login-token", record.clone());
        }
        Err(e) if e != "__cancelled__" && e != "__active__" => {
            let _ = app.emit("login-error", e.clone());
        }
        Err(_) => {}
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credential_capture_is_limited_to_cas_login_page() {
        assert!(is_cas_login_url(
            "http://auth.henetc.edu.cn/GGSCASServer/login"
        ));
        assert!(is_cas_login_url("https://auth.henetc.edu.cn/login"));
        assert!(!is_cas_login_url(
            "http://auth.henetc.edu.cn.evil.example/login"
        ));
        assert!(!is_cas_login_url("http://ehall.henetc.edu.cn/login"));
        assert!(!is_cas_login_url("not a url"));
    }

    #[test]
    fn forced_login_uses_renew_and_ehall_adapter() {
        let raw = forced_ehall_login_url();
        let url = raw.parse::<tauri::Url>().unwrap();
        assert_eq!(url.host_str(), Some("auth.henetc.edu.cn"));
        assert!(!raw.contains("logout"));
        let params: std::collections::HashMap<_, _> = url.query_pairs().collect();
        assert_eq!(params.get("renew").map(|v| v.as_ref()), Some("true"));
        let adapter = tauri::Url::parse(params.get("service").unwrap()).unwrap();
        assert_eq!(adapter.host_str(), Some("ehall.henetc.edu.cn"));
        assert_eq!(adapter.path(), "/amp-auth-adapter/login");
        let service: std::collections::HashMap<_, _> = adapter.query_pairs().collect();
        assert_eq!(
            service.get("service").map(|v| v.as_ref()),
            Some(EHALL_QJ_URL)
        );
    }

    #[test]
    fn empty_forced_record_does_not_replace_login_token() {
        assert!(!record_has_token(&serde_json::json!({"token": ""})));
        assert!(!record_has_token(&serde_json::json!({})));
        assert!(record_has_token(&serde_json::json!({"token": "12345678"})));
    }

    #[test]
    fn login_script_does_not_put_password_in_url_or_storage() {
        assert!(INIT_SCRIPT.contains("cas_capture_creds"));
        assert!(INIT_SCRIPT.contains("document.addEventListener('click'"));
        assert!(INIT_SCRIPT.contains("fm.addEventListener('submit'"));
        assert!(INIT_SCRIPT.contains("checkLogin.do"));
        assert!(INIT_SCRIPT.contains("__jmLoginPending"));
        assert!(INIT_SCRIPT.contains("__jmCasSubmitting"));
        assert!(INIT_SCRIPT.contains("opt.timeout = 30000"));
        assert!(INIT_SCRIPT.contains("e.stopImmediatePropagation()"));
        assert!(!INIT_SCRIPT.contains("__jmCreds"));
        assert!(!INIT_SCRIPT.contains("jmc="));
        assert!(!INIT_SCRIPT.contains("localStorage.setItem"));
    }
}
