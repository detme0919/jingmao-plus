package app.tauri.history

import android.app.Activity
import android.webkit.WebView
import app.tauri.annotation.Command
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.Plugin

@TauriPlugin
class HistoryPlugin(private val activity: Activity) : Plugin(activity) {
  private lateinit var webView: WebView

  override fun load(webView: WebView) {
    super.load(webView)
    this.webView = webView
  }

  @Command
  fun clearHistory(invoke: Invoke) {
    activity.runOnUiThread {
      if (::webView.isInitialized) {
        webView.clearHistory()
      }
      invoke.resolve()
    }
  }
}
