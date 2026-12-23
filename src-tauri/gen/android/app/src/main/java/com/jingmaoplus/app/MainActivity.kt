package com.jingmaoplus.app

import android.app.UiModeManager
import android.content.Context
import android.content.res.Configuration
import android.graphics.Color
import android.os.Build
import android.os.Bundle
import android.view.ViewGroup
import android.view.WindowManager
import android.webkit.JavascriptInterface
import android.webkit.WebView
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat

class MainActivity : TauriActivity() {
  private var injectedInsetTop = -1
  private var injectedInsetBottom = -1

  /** 页面（WebView）注入的 JS 桥：只用于同步明暗，能力面最小 */
  private inner class ThemeBridge {
    @JavascriptInterface
    fun setTheme(scheme: String, mode: String) {
      // 落盘到 SharedPreferences：下次冷启动在页面加载前就能用对底色，避免闪一下浅色
      prefs().edit().putString("scheme", scheme).putString("mode", mode).apply()
      runOnUiThread {
        applyNativeTheme(scheme == "dark")
        applyAppNightMode(nightModeOf(mode))
      }
    }
  }

  private var bridgedWebView: WebView? = null
  private var appliedAppNightMode = Int.MIN_VALUE

  private fun prefs() = getSharedPreferences("jm_theme", Context.MODE_PRIVATE)

  private fun systemNight(): Boolean =
    (resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK) ==
      Configuration.UI_MODE_NIGHT_YES

  private fun nightModeOf(mode: String): Int = when (mode) {
    "dark" -> UiModeManager.MODE_NIGHT_YES
    "light" -> UiModeManager.MODE_NIGHT_NO
    else -> UiModeManager.MODE_NIGHT_AUTO
  }

  /**
   * 按应用设置系统夜间模式（API 31+）：影响启动窗口底色与 WebView 的
   * prefers-color-scheme，避免「设置深色但系统浅色」时启动闪白。
   */
  private fun applyAppNightMode(target: Int) {
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) return
    if (appliedAppNightMode == target) return
    appliedAppNightMode = target
    try {
      val umm = getSystemService(Context.UI_MODE_SERVICE) as? UiModeManager ?: return
      umm.setApplicationNightMode(target)
    } catch (t: Throwable) {
      // 个别 ROM 不支持按应用设置夜间模式，忽略即可
    }
  }

  override fun onCreate(savedInstanceState: Bundle?) {
    super.onCreate(savedInstanceState)
    // wry 默认 edge-to-edge；顶部给内容容器加系统栏 inset，保证 WebView
    // 不与状态栏/摄像头区域重叠。底部不避让：WebView 延伸到手势条（小白条）
    // 后面，导航栏透明，玻璃底栏悬浮其上；安全区数值注入 WebView 的
    // --inset-bottom 变量，由页面内 CSS 消费（不依赖 WebView 的 env() 支持）
    window.attributes.layoutInDisplayCutoutMode =
      WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES
    window.navigationBarColor = Color.TRANSPARENT
    // 首帧用上一次页面报告的明暗；没有记录时退回系统明暗。
    // 页面加载后会通过 bridge 覆盖成用户设置。
    applyAppNightMode(nightModeOf(prefs().getString("mode", null) ?: "system"))
    val savedScheme = prefs().getString("scheme", null)
    applyNativeTheme(savedScheme?.let { it == "dark" } ?: systemNight())
    val content = findViewById<ViewGroup>(android.R.id.content)
    ViewCompat.setOnApplyWindowInsetsListener(content) { v, insets ->
      val bars = insets.getInsets(
        WindowInsetsCompat.Type.statusBars() or WindowInsetsCompat.Type.displayCutout() or
          WindowInsetsCompat.Type.navigationBars()
      )
      // 上下完全交给页面（CSS 变量消费），仅左右保留避让（横屏挖孔）
      v.setPadding(bars.left, 0, bars.right, 0)
      injectSafeArea(bars.top, bars.bottom)
      WindowInsetsCompat.CONSUMED
    }
    // WebView 由 Rust 侧异步创建且页面可能整页重载（如统一认证登录返回），
    // 定时补注入；注入同时写入 localStorage，页面侧启动时恢复。
    // 同时开启第三方 Cookie：内嵌 ehall/CAS iframe 依赖跨域 Cookie 维持会话，
    // 默认拦截会导致验证码绑定失败（一直报验证码错误）
    for (delay in longArrayOf(400, 1200, 2500, 5000)) {
      window.decorView.postDelayed({
        injectSafeArea(0, 0)
        enableThirdPartyCookies()
        ensureThemeBridge()
      }, delay)
    }
  }

  /** 原生配色跟随页面明暗：窗口/WebView 底色 + 状态栏与导航栏图标反色 */
  private fun applyNativeTheme(dark: Boolean) {
    val bg = Color.parseColor(if (dark) "#0F1216" else "#F5F6F8")
    window.decorView.setBackgroundColor(bg)
    findWebView(window.decorView as ViewGroup)?.setBackgroundColor(bg)
    val controller = WindowCompat.getInsetsController(window, window.decorView)
    controller.isAppearanceLightStatusBars = !dark
    controller.isAppearanceLightNavigationBars = !dark
  }

  /** 注册 JS 桥，并主动拉一次页面当前明暗（桥可能晚于首帧注入） */
  private fun ensureThemeBridge() {
    val web = findWebView(window.decorView as ViewGroup) ?: return
    if (bridgedWebView !== web) {
      web.addJavascriptInterface(ThemeBridge(), "JMNative")
      bridgedWebView = web
    }
    web.evaluateJavascript(
      "(function(){try{return document.documentElement.dataset.scheme||''}catch(e){return ''}})()"
    ) { value ->
      val mode = value?.trim()?.trim('"') ?: ""
      if (mode.isNotEmpty()) runOnUiThread { applyNativeTheme(mode == "dark") }
    }
  }

  private fun enableThirdPartyCookies() {
    val web = findWebView(window.decorView as ViewGroup) ?: return
    android.webkit.CookieManager.getInstance().setAcceptThirdPartyCookies(web, true)
    android.webkit.CookieManager.getInstance().setAcceptCookie(true)
    // 运行时设置（不修改自动生成文件，构建覆盖也无效）
    web.settings.allowFileAccess = true
    web.settings.allowContentAccess = true
    web.settings.mediaPlaybackRequiresUserGesture = false
  }

  private fun findWebView(vg: ViewGroup): WebView? {
    for (i in 0 until vg.childCount) {
      val c = vg.getChildAt(i)
      if (c is WebView) return c
      if (c is ViewGroup) findWebView(c)?.let { return it }
    }
    return null
  }

  private var lastTop = 0
  private var lastBottom = 0

  private fun injectSafeArea(topPx: Int, bottomPx: Int) {
    val top = if (topPx == 0 && lastTop > 0) lastTop else topPx
    val bottom = if (bottomPx == 0 && lastBottom > 0) lastBottom else bottomPx
    lastTop = top
    lastBottom = bottom
    injectSafeAreaInternal(top, bottom)
  }

  private fun injectSafeAreaInternal(topPx: Int, bottomPx: Int) {
    // insets 是物理像素，CSS 需要 dp（逻辑像素）：换算后再注入
    val d = resources.displayMetrics.density
    val topCss = Math.round(topPx / d)
    val bottomCss = Math.round(bottomPx / d)
    // 不做去重：页面可能在注入后才加载/重载（localStorage 恢复旧值），重试必须覆盖
    val web = findWebView(window.decorView as ViewGroup) ?: return
    web.evaluateJavascript(
      "try{localStorage.setItem('jm_inset_top','$topCss');localStorage.setItem('jm_inset_bottom','$bottomCss')}catch(e){};" +
        "document.documentElement.style.setProperty('--inset-top','${topCss}px');" +
        "document.documentElement.style.setProperty('--inset-bottom','${bottomCss}px');",
      null
    )
    injectedInsetTop = topCss
    injectedInsetBottom = bottomCss
  }

  override fun onRequestPermissionsResult(
    requestCode: Int,
    permissions: Array<out String>,
    grantResults: IntArray
  ) {
    super.onRequestPermissionsResult(requestCode, permissions, grantResults)
    if (requestCode == BeaconScanner.REQ_CODE) {
      BeaconScanner.onPermissionResult()
    }
  }
}
