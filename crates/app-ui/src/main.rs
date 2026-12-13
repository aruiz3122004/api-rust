mod state;
mod theme;
mod tray;
mod ui;
mod updater;

use core_db::Database;
use gpui::{
    px, size, App, AppContext, Application, Bounds, TitlebarOptions, WindowBounds, WindowOptions,
};
use state::{AppState, AsyncResult};
use std::sync::Arc;
use tracing::{error, info};
use tray::{init_background_services, SystemEvent};
use ui::ApiClientView;

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    info!("Starting API Rust native client (GPUI + Tokio + SQLite WAL)");

    let rt = Arc::new(tokio::runtime::Runtime::new()?);
    let db = match Database::open_default() {
        Ok(db) => db,
        Err(e) => {
            error!("Failed to open default DB ({}), falling back to in-memory", e);
            Database::open_in_memory()?
        }
    };

    let app_state = AppState::new(db, rt.clone());
    let tx_results = app_state.tx_results.clone();

    // Optional background check against GitHub Releases (no telemetry)
    if let Ok(repo) = std::env::var("API_RUST_UPDATE_REPO") {
        rt.spawn(async move {
            if let Some(info) = updater::check_github_release(&repo).await {
                let _ = tx_results.send(AsyncResult::UpdateAvailable(info.latest_version));
            }
        });
    }

    let initial_state = std::cell::RefCell::new(Some(app_state));

    Application::new().run(move |cx: &mut App| {
        // Initialize system tray icon & global hotkey (Alt + Space) on the main thread,
        // once the native event loop exists (required on macOS).
        let (bg_handles, rx_sys) = init_background_services();
        // Keep tray / hotkey handles alive for the whole app lifetime.
        std::mem::forget(bg_handles);

        // Start sleek in Quick Query Mode (solo buscador)
        let bounds = Bounds::centered(None, size(px(880.0), px(54.0)), cx);
        let window_handle = cx
            .open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: Some(TitlebarOptions {
                        title: Some("API Rust".into()),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                |_window, cx| {
                    let st = initial_state
                        .borrow_mut()
                        .take()
                        .expect("initial state already consumed");
                    cx.new(|cx| ApiClientView::new(st, cx))
                },
            )
            .expect("failed to open GPUI window");

        #[cfg(target_os = "windows")]
        apply_windows_window_icon();

        // Listen for tray-icon / global-hotkey events on the GPUI foreground executor
        cx.spawn(async move |cx| loop {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(60))
                .await;
            while let Ok(ev) = rx_sys.try_recv() {
                match ev {
                    SystemEvent::ToggleWindow => {
                        let _ = window_handle.update(cx, |_view, window, _cx| {
                            window.activate_window();
                        });
                    }
                    SystemEvent::QuitApp => {
                        let _ = cx.update(|cx| cx.quit());
                        return;
                    }
                }
            }
        })
        .detach();
    });

    Ok(())
}

/// Bind the embedded Win32 `.ico` (resource ID 1 from `build.rs`) to both the window titlebar
/// (`ICON_SMALL`) and the Windows taskbar / Alt+Tab switcher (`ICON_BIG`).
#[cfg(target_os = "windows")]
fn apply_windows_window_icon() {
    use windows_sys::core::BOOL;
    use windows_sys::Win32::Foundation::{HWND, LPARAM};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Threading::GetCurrentProcessId;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowThreadProcessId, LoadImageW, SendMessageW, ICON_BIG, ICON_SMALL,
        IMAGE_ICON, LR_DEFAULTSIZE, LR_SHARED, WM_SETICON,
    };

    unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let target_pid = lparam as u32;
        let mut window_pid: u32 = 0;
        unsafe {
            GetWindowThreadProcessId(hwnd, &mut window_pid);
            if window_pid == target_pid {
                let hinst = GetModuleHandleW(std::ptr::null());
                let icon_id = 1usize as *const u16;
                let big = LoadImageW(
                    hinst,
                    icon_id,
                    IMAGE_ICON,
                    32,
                    32,
                    LR_DEFAULTSIZE | LR_SHARED,
                );
                let small = LoadImageW(hinst, icon_id, IMAGE_ICON, 16, 16, LR_SHARED);
                if !big.is_null() {
                    SendMessageW(hwnd, WM_SETICON, ICON_BIG as usize, big as isize);
                }
                if !small.is_null() {
                    SendMessageW(hwnd, WM_SETICON, ICON_SMALL as usize, small as isize);
                }
            }
        }
        1
    }

    unsafe {
        let pid = GetCurrentProcessId();
        EnumWindows(Some(enum_cb), pid as LPARAM);
    }
}
