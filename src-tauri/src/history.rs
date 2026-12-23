use tauri::{
    Manager, Runtime,
    plugin::{Builder, PluginHandle, TauriPlugin},
};

#[cfg(target_os = "android")]
const PLUGIN_IDENTIFIER: &str = "app.tauri.history";

pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("history")
        .setup(|app, api| {
            #[cfg(target_os = "android")]
            {
                let handle = api.register_android_plugin(PLUGIN_IDENTIFIER, "HistoryPlugin")?;
                app.manage(History(handle));
            }
            #[cfg(not(target_os = "android"))]
            let _ = (app, api);
            Ok(())
        })
        .build()
}

pub struct History<R: Runtime>(PluginHandle<R>);

impl<R: Runtime> History<R> {
    pub fn clear_history(&self) -> tauri::Result<()> {
        self.0
            .run_mobile_plugin("clearHistory", ())
            .map_err(Into::into)
    }
}
