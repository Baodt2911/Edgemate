//! Windows toasts. Name and logo are those of the installed Start Menu shortcut, found by the
//! application id both installers write on it.
use super::{Desktop, OnClick};
use tauri_winrt_notification::{Duration, Toast};

pub struct Windows {
    /// None: a dev build, which has no shortcut (the toast then shows under PowerShell's name).
    app_id: Option<String>,
    on_click: OnClick,
}

impl Windows {
    pub(super) fn new(app_id: Option<String>, on_click: OnClick) -> Self {
        Self { app_id, on_click }
    }
}

impl Desktop for Windows {
    fn show(&mut self, conv: &str, body: &str) {
        let (conv, on_click) = (conv.to_string(), self.on_click.clone());
        // Long (25 s on screen): Windows may not report a click on a toast that has moved to its
        // notification center.
        let toast = Toast::new(self.app_id.as_deref().unwrap_or(Toast::POWERSHELL_APP_ID)).title("Edgemate").text1(body).duration(Duration::Long).on_activated(move |_| {
            on_click(&conv);
            Ok(())
        });
        if let Err(e) = toast.show() {
            eprintln!("edgemate: notifications: {e}");
        }
    }

    /// Windows keeps it until the user clears it.
    fn withdraw(&mut self, _conv: &str) {}
}
