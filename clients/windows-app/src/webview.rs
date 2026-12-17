//! WebView2 embedded UI host serving only static embedded assets from
//! `https://app.freefall.local/` with strict CSP (`connect-src 'none'`).

pub const VIRTUAL_ORIGIN: &str = "https://app.freefall.local/";
pub const CSP_HEADER: &str = "Content-Security-Policy: default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:; font-src 'self'; connect-src 'none'; frame-src 'none'; base-uri 'none'; form-action 'none'";

pub fn embedded_asset(path: &str) -> Option<(&'static str, &'static [u8])> {
    let clean = path.trim_start_matches('/').split('?').next().unwrap_or("");
    match clean {
        "tokens.css" => Some(("text/css; charset=utf-8", include_bytes!("../ui/tokens.css"))),
        "app.css" => Some(("text/css; charset=utf-8", include_bytes!("../ui/app.css"))),
        "common.js" => Some((
            "application/javascript; charset=utf-8",
            include_bytes!("../ui/common.js"),
        )),
        "popover.html" => Some(("text/html; charset=utf-8", include_bytes!("../ui/popover.html"))),
        "popover.js" => Some((
            "application/javascript; charset=utf-8",
            include_bytes!("../ui/popover.js"),
        )),
        "settings.html" => Some(("text/html; charset=utf-8", include_bytes!("../ui/settings.html"))),
        "settings.js" => Some((
            "application/javascript; charset=utf-8",
            include_bytes!("../ui/settings.js"),
        )),
        "onboarding.html" => Some(("text/html; charset=utf-8", include_bytes!("../ui/onboarding.html"))),
        "onboarding.js" => Some((
            "application/javascript; charset=utf-8",
            include_bytes!("../ui/onboarding.js"),
        )),
        "history.html" => Some(("text/html; charset=utf-8", include_bytes!("../ui/history.html"))),
        "history.js" => Some((
            "application/javascript; charset=utf-8",
            include_bytes!("../ui/history.js"),
        )),
        "share.html" => Some(("text/html; charset=utf-8", include_bytes!("../ui/share.html"))),
        "share.js" => Some((
            "application/javascript; charset=utf-8",
            include_bytes!("../ui/share.js"),
        )),
        "orbit-logo.png" => Some(("image/png", include_bytes!("../assets/orbit-logo.png"))),
        _ => None,
    }
}

#[cfg(windows)]
mod imp {
    use super::*;
    use std::path::Path;
    use std::sync::mpsc;

    use webview2_com::Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_COLOR, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL, CreateCoreWebView2EnvironmentWithOptions,
        GetAvailableCoreWebView2BrowserVersionString, ICoreWebView2, ICoreWebView2Controller, ICoreWebView2Controller2,
        ICoreWebView2Environment, ICoreWebView2Settings3,
    };
    use webview2_com::{
        CoTaskMemPWSTR, CreateCoreWebView2ControllerCompletedHandler, CreateCoreWebView2EnvironmentCompletedHandler,
        NavigationStartingEventHandler, NewWindowRequestedEventHandler, WebMessageReceivedEventHandler,
        WebResourceRequestedEventHandler, wait_with_pump,
    };
    use windows::Win32::Foundation::{HGLOBAL, HWND, RECT};
    use windows::Win32::System::Com::StructuredStorage::CreateStreamOnHGlobal;
    use windows::Win32::UI::WindowsAndMessaging::GetClientRect;
    use windows::core::{Interface, PCWSTR, PWSTR};

    use crate::secrets;

    pub fn runtime_version() -> Option<String> {
        let mut ver = PWSTR::null();
        // SAFETY: COM-allocated PWSTR freed by CoTaskMemPWSTR drop.
        unsafe { GetAvailableCoreWebView2BrowserVersionString(PCWSTR::null(), &mut ver) }.ok()?;
        let s = CoTaskMemPWSTR::from(ver).to_string();
        (!s.is_empty()).then_some(s)
    }

    pub struct WebViewHost {
        pub controller: ICoreWebView2Controller,
        pub webview: ICoreWebView2,
        env: ICoreWebView2Environment,
        pub page: String,
    }

    impl WebViewHost {
        pub fn create(
            parent: HWND,
            page: &str,
            transparent: bool,
            on_message: impl Fn(String) + 'static,
        ) -> Result<Self, String> {
            let user_data = secrets::local_app_dir().join("webview2");
            let _ = secrets::ensure_private_dir(&user_data);
            let env = create_environment(&user_data)?;
            let controller = create_controller(&env, parent)?;
            let webview = unsafe { controller.CoreWebView2() }.map_err(|e| format!("CoreWebView2: {e}"))?;

            // Configure background color & size.
            let mut rc = RECT::default();
            // SAFETY: valid parent HWND.
            unsafe {
                let _ = GetClientRect(parent, &mut rc);
                let _ = controller.SetBounds(rc);
                let _ = controller.SetIsVisible(true);
                if let Ok(c2) = controller.cast::<ICoreWebView2Controller2>() {
                    let bg = COREWEBVIEW2_COLOR {
                        A: if transparent { 0 } else { 255 },
                        R: 255,
                        G: 255,
                        B: 255,
                    };
                    let _ = c2.SetDefaultBackgroundColor(bg);
                }
            }

            // Lockdown settings.
            unsafe {
                if let Ok(settings) = webview.Settings() {
                    let _ = settings.SetAreDefaultScriptDialogsEnabled(false);
                    let _ = settings.SetIsStatusBarEnabled(false);
                    let _ = settings.SetIsZoomControlEnabled(false);
                    if !cfg!(debug_assertions) {
                        let _ = settings.SetAreDefaultContextMenusEnabled(false);
                        let _ = settings.SetAreDevToolsEnabled(false);
                    }
                    if let Ok(s3) = settings.cast::<ICoreWebView2Settings3>() {
                        let _ = s3.SetAreBrowserAcceleratorKeysEnabled(false);
                    }
                }
            }

            // Serve static embedded files only on https://app.freefall.local/*.
            let filter: Vec<u16> = format!("{VIRTUAL_ORIGIN}*")
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            unsafe {
                webview
                    .AddWebResourceRequestedFilter(PCWSTR(filter.as_ptr()), COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL)
                    .map_err(|e| format!("AddWebResourceRequestedFilter: {e}"))?;

                let env_for_res = env.clone();
                let mut _tok_res = 0i64;
                webview
                    .add_WebResourceRequested(
                        &WebResourceRequestedEventHandler::create(Box::new(move |_wv, args| {
                            let Some(args) = args else {
                                return Ok(());
                            };
                            let req = args.Request()?;
                            let mut uri_raw = PWSTR::null();
                            req.Uri(&mut uri_raw)?;
                            let uri = CoTaskMemPWSTR::from(uri_raw).to_string();
                            let path = uri.strip_prefix(VIRTUAL_ORIGIN).unwrap_or("");
                            let (mime, bytes) = match embedded_asset(path) {
                                Some(hit) => hit,
                                None => {
                                    let resp = env_for_res.CreateWebResourceResponse(
                                        None,
                                        404,
                                        PCWSTR(wide_z("Not Found").as_ptr()),
                                        PCWSTR(wide_z(CSP_HEADER).as_ptr()),
                                    )?;
                                    args.SetResponse(Some(&resp))?;
                                    return Ok(());
                                }
                            };
                            let stream = bytes_to_stream(bytes)?;
                            let headers = format!("Content-Type: {mime}\r\nCache-Control: no-store\r\n{CSP_HEADER}");
                            let resp = env_for_res.CreateWebResourceResponse(
                                &stream,
                                200,
                                PCWSTR(wide_z("OK").as_ptr()),
                                PCWSTR(wide_z(&headers).as_ptr()),
                            )?;
                            args.SetResponse(Some(&resp))?;
                            Ok(())
                        })),
                        &mut _tok_res,
                    )
                    .map_err(|e| format!("add_WebResourceRequested: {e}"))?;

                // Cancel any navigation outside https://app.freefall.local/.
                let mut _tok_nav = 0i64;
                webview
                    .add_NavigationStarting(
                        &NavigationStartingEventHandler::create(Box::new(move |_wv, args| {
                            if let Some(args) = args {
                                let mut uri_raw = PWSTR::null();
                                if args.Uri(&mut uri_raw).is_ok() {
                                    let uri = CoTaskMemPWSTR::from(uri_raw).to_string();
                                    if !uri.starts_with(VIRTUAL_ORIGIN) {
                                        let _ = args.SetCancel(true);
                                    }
                                }
                            }
                            Ok(())
                        })),
                        &mut _tok_nav,
                    )
                    .map_err(|e| format!("add_NavigationStarting: {e}"))?;

                // Block popup / new window requests completely.
                let mut _tok_new = 0i64;
                webview
                    .add_NewWindowRequested(
                        &NewWindowRequestedEventHandler::create(Box::new(move |_wv, args| {
                            if let Some(args) = args {
                                let _ = args.SetHandled(true);
                            }
                            Ok(())
                        })),
                        &mut _tok_new,
                    )
                    .map_err(|e| format!("add_NewWindowRequested: {e}"))?;

                // Forward validated page postMessage payloads to the Rust host handler.
                let mut _tok_msg = 0i64;
                webview
                    .add_WebMessageReceived(
                        &WebMessageReceivedEventHandler::create(Box::new(move |_wv, args| {
                            if let Some(args) = args {
                                let mut raw = PWSTR::null();
                                if args.WebMessageAsJson(&mut raw).is_ok() {
                                    let s = CoTaskMemPWSTR::from(raw).to_string();
                                    on_message(s);
                                }
                            }
                            Ok(())
                        })),
                        &mut _tok_msg,
                    )
                    .map_err(|e| format!("add_WebMessageReceived: {e}"))?;

                let target_url = wide_z(&format!("{VIRTUAL_ORIGIN}{page}"));
                webview
                    .Navigate(PCWSTR(target_url.as_ptr()))
                    .map_err(|e| format!("Navigate: {e}"))?;
            }

            Ok(Self {
                controller,
                webview,
                env,
                page: page.to_string(),
            })
        }

        pub fn resize_to_parent(&self, parent: HWND) {
            let mut rc = RECT::default();
            // SAFETY: valid HWND + controller.
            unsafe {
                let _ = GetClientRect(parent, &mut rc);
                let _ = self.controller.SetBounds(rc);
            }
        }

        pub fn post_json(&self, json: &str) {
            let w = wide_z(json);
            // SAFETY: WebView2 instance is owned by the UI STA thread.
            unsafe {
                let _ = self.webview.PostWebMessageAsJson(PCWSTR(w.as_ptr()));
            }
        }

        pub fn set_visible(&self, visible: bool) {
            unsafe {
                let _ = self.controller.SetIsVisible(visible);
            }
        }
    }

    impl Drop for WebViewHost {
        fn drop(&mut self) {
            let _ = &self.env;
            unsafe {
                let _ = self.controller.Close();
            }
        }
    }

    fn create_environment(user_data: &Path) -> Result<ICoreWebView2Environment, String> {
        let (tx, rx) = mpsc::channel();
        let dir_w = wide_z(&user_data.to_string_lossy());
        let handler = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |res, env| {
            let _ = tx.send(res.and_then(|()| env.ok_or_else(windows::core::Error::empty)));
            Ok(())
        }));
        unsafe {
            CreateCoreWebView2EnvironmentWithOptions(PCWSTR::null(), PCWSTR(dir_w.as_ptr()), None, &handler)
                .map_err(|e| format!("CreateCoreWebView2EnvironmentWithOptions: {e}"))?;
        }
        wait_with_pump(rx)
            .map_err(|e| format!("WebView2 wait: {e}"))?
            .map_err(|e| format!("WebView2 runtime unavailable: {e}"))
    }

    fn create_controller(env: &ICoreWebView2Environment, parent: HWND) -> Result<ICoreWebView2Controller, String> {
        let (tx, rx) = mpsc::channel();
        let handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |res, ctrl| {
            let _ = tx.send(res.and_then(|()| ctrl.ok_or_else(windows::core::Error::empty)));
            Ok(())
        }));
        unsafe {
            env.CreateCoreWebView2Controller(parent, &handler)
                .map_err(|e| format!("CreateCoreWebView2Controller: {e}"))?;
        }
        wait_with_pump(rx)
            .map_err(|e| format!("WebView2 controller wait: {e}"))?
            .map_err(|e| format!("WebView2 controller init: {e}"))
    }

    fn bytes_to_stream(bytes: &[u8]) -> windows::core::Result<windows::Win32::System::Com::IStream> {
        unsafe {
            let stream = CreateStreamOnHGlobal(HGLOBAL::default(), true)?;
            let mut written = 0u32;
            let hr = stream.Write(bytes.as_ptr() as *const _, bytes.len() as u32, Some(&mut written));
            if hr.is_err() {
                return Err(windows::core::Error::from(hr));
            }
            let _ = stream.Seek(0, windows::Win32::System::Com::STREAM_SEEK_SET, None);
            Ok(stream)
        }
    }

    fn wide_z(s: &str) -> Vec<u16> {
        let mut v: Vec<u16> = s.encode_utf16().collect();
        v.push(0);
        v
    }
}

#[cfg(windows)]
pub use imp::*;

#[cfg(test)]
mod tests {
    use super::*;
    use freefall_ui_core::theme::tokens_css;

    #[test]
    fn embedded_tokens_css_matches_theme_generator() {
        let (_, disk_bytes) = embedded_asset("tokens.css").expect("tokens.css embedded");
        let disk = std::str::from_utf8(disk_bytes).unwrap();
        let expected = format!(
            "/* Generated from freefall-ui-core::theme::tokens_css() */\n{}",
            tokens_css()
        );
        assert_eq!(disk.replace("\r\n", "\n"), expected.replace("\r\n", "\n"));
    }

    #[test]
    fn csp_blocks_network_connections_and_unknown_assets_return_none() {
        assert!(CSP_HEADER.contains("connect-src 'none'"));
        assert!(CSP_HEADER.contains("style-src 'self'"));
        assert!(!CSP_HEADER.contains("unsafe-inline"));
        assert!(embedded_asset("popover.html").is_some());
        assert!(embedded_asset("orbit-logo.png").is_some());
        assert!(embedded_asset("../../../etc/passwd").is_none());
    }

    #[test]
    fn embedded_html_and_js_have_no_inline_styles() {
        for name in [
            "popover.html",
            "settings.html",
            "onboarding.html",
            "history.html",
            "share.html",
            "common.js",
            "popover.js",
            "settings.js",
            "onboarding.js",
            "history.js",
            "share.js",
        ] {
            let (_, bytes) = embedded_asset(name).unwrap_or_else(|| panic!("missing asset {name}"));
            let text = std::str::from_utf8(bytes).expect("utf-8 asset");
            assert!(
                !text.contains("<style"),
                "inline <style> tag forbidden by strict CSP in {name}"
            );
            assert!(
                !text.contains("style="),
                "inline style= attribute forbidden by strict CSP in {name}"
            );
            assert!(
                !text.contains("style:") && !text.contains(".style."),
                "inline DOM style property assignment forbidden by strict CSP in {name}"
            );
        }
    }
}
