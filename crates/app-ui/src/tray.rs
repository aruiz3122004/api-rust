use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager};
use std::time::Duration;
use tracing::{info, warn};
use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemEvent {
    ToggleWindow,
    QuitApp,
}

/// Keeps the tray icon and global hotkey manager alive for the lifetime of the app.
pub struct BackgroundHandles {
    _tray: Option<TrayIcon>,
    _hotkey_manager: Option<GlobalHotKeyManager>,
}

/// Initialize the persistent system tray icon and global hotkey (`Alt + Space`).
/// Returns handles that must remain alive and a receiver for OS events.
pub fn init_background_services() -> (BackgroundHandles, flume::Receiver<SystemEvent>) {
    let (tx, rx) = flume::unbounded();

    // 1. System Tray Icon
    let menu = Menu::new();
    let toggle_item = MenuItem::new("Mostrar / Ocultar (Alt+Space)", true, None);
    let quit_item = MenuItem::new("Salir", true, None);
    let toggle_id = toggle_item.id().clone();
    let quit_id = quit_item.id().clone();
    let _ = menu.append(&toggle_item);
    let _ = menu.append(&quit_item);

    let tray = build_default_icon().and_then(|icon| {
        TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip("API Rust — Cliente API Nativo (Alt+Space)")
            .with_icon(icon)
            .build()
            .ok()
    });

    if tray.is_some() {
        info!("System tray icon initialized");
    } else {
        warn!("Could not initialize system tray icon on this environment");
    }

    // 2. Global Hotkey (Alt + Space)
    let mut hotkey_id = None;
    let hotkey_manager = match GlobalHotKeyManager::new() {
        Ok(manager) => {
            let hk = HotKey::new(Some(Modifiers::ALT), Code::Space);
            hotkey_id = Some(hk.id());
            if let Err(e) = manager.register(hk) {
                warn!("Could not register global hotkey Alt+Space: {}", e);
            } else {
                info!("Global hotkey Alt+Space registered");
            }
            Some(manager)
        }
        Err(e) => {
            warn!("Could not create GlobalHotKeyManager: {}", e);
            None
        }
    };

    // 3. Lightweight listener thread bridging tray & hotkey events to GPUI
    std::thread::spawn(move || loop {
        while let Ok(event) = MenuEvent::receiver().try_recv() {
            if event.id == toggle_id {
                let _ = tx.send(SystemEvent::ToggleWindow);
            } else if event.id == quit_id {
                let _ = tx.send(SystemEvent::QuitApp);
                return;
            }
        }
        while let Ok(event) = GlobalHotKeyEvent::receiver().try_recv() {
            if Some(event.id) == hotkey_id {
                let _ = tx.send(SystemEvent::ToggleWindow);
            }
        }
        std::thread::sleep(Duration::from_millis(40));
    });

    (
        BackgroundHandles {
            _tray: tray,
            _hotkey_manager: hotkey_manager,
        },
        rx,
    )
}

/// Embedded application icon (`Icon.webp` from workspace root).
const APP_ICON_WEBP: &[u8] = include_bytes!("../../../Icon.webp");

/// Load the embedded `Icon.webp` into a 32x32 RGBA tray icon.
fn build_default_icon() -> Option<Icon> {
    if let Ok(img) = image::load_from_memory(APP_ICON_WEBP) {
        let resized = img
            .resize_exact(32, 32, image::imageops::FilterType::Lanczos3)
            .to_rgba8();
        let (w, h) = resized.dimensions();
        if let Ok(icon) = Icon::from_rgba(resized.into_raw(), w, h) {
            return Some(icon);
        }
    }
    None
}
