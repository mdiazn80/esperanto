//! Light / dark variants of the application icon.
//!
//! The icon inside the bundle is static (Finder, Launchpad). While the app
//! runs we can swap the Dock icon, which lets the user pick the variant that
//! matches their appearance.

const LIGHT: &[u8] = include_bytes!("../../icon/icon.png");
const DARK: &[u8] = include_bytes!("../../icon/icon-dark.png");

#[cfg(target_os = "macos")]
pub fn set(app: &tauri::AppHandle, dark: bool) -> tauri::Result<()> {
    app.run_on_main_thread(move || {
        use objc2::{AllocAnyThread, MainThreadMarker};
        use objc2_app_kit::{NSApplication, NSImage};
        use objc2_foundation::NSData;

        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let data = NSData::with_bytes(if dark { DARK } else { LIGHT });
        if let Some(image) = NSImage::initWithData(NSImage::alloc(), &data) {
            let app = NSApplication::sharedApplication(mtm);
            unsafe { app.setApplicationIconImage(Some(&image)) };
        }
    })
}

#[cfg(not(target_os = "macos"))]
pub fn set(_app: &tauri::AppHandle, _dark: bool) -> tauri::Result<()> {
    Ok(())
}
