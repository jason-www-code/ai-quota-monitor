//! 系統匣（Windows）與選單列（Mac）的圖示。

use crate::popover;
use quota_core::icon::{draw, Bar, Palette};
use quota_core::view::PanelView;
use tauri::image::Image;
use tauri::menu::{MenuBuilder, MenuItemBuilder};
use tauri::tray::TrayIconBuilder;
use tauri::AppHandle;

pub const ID: &str = "main";

pub fn create(app: &AppHandle) -> tauri::Result<()> {
    let open = MenuItemBuilder::with_id("open", "開啟").build(app)?;
    let quit = MenuItemBuilder::with_id("quit", "結束").build(app)?;
    let menu = MenuBuilder::new(app).items(&[&open, &quit]).build()?;
    TrayIconBuilder::with_id(ID)
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open" => popover::show(app, None),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| popover::on_tray_event(tray.app_handle(), event))
        .build(app)?;
    Ok(())
}

/// 圖示目前該有的樣子。和上一次相同就不必更新。
#[derive(PartialEq)]
pub struct Look {
    pub view: PanelView,
    palette: Palette,
    size: u32,
}

impl Look {
    pub fn new(app: &AppHandle, view: PanelView) -> Look {
        Look {
            view,
            palette: palette(),
            size: icon_size(app),
        }
    }

    pub fn apply(&self, app: &AppHandle) -> tauri::Result<()> {
        let Some(tray) = app.tray_by_id(ID) else {
            return Ok(());
        };
        let (five, week) = (
            Bar::from(&self.view.five_hour),
            Bar::from(&self.view.seven_day),
        );
        let pixels = draw(five, week, self.size, self.palette);
        let image = Image::new_owned(pixels, self.size, self.size);
        if cfg!(target_os = "macos") {
            tray.set_icon_templated(Some(image))?;
            tray.set_title(Some(&self.view.menu_title))?;
        } else {
            tray.set_icon(Some(image))?;
        }
        tray.set_tooltip(Some(&self.view.tooltip))
    }
}

#[cfg(target_os = "macos")]
fn palette() -> Palette {
    Palette::Template
}

/// 工作列的深淺色和「應用程式模式」是分開的設定，要看 `SystemUsesLightTheme`。
#[cfg(windows)]
fn palette() -> Palette {
    use winreg::{enums::HKEY_CURRENT_USER, RegKey};
    let light = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize")
        .and_then(|key| key.get_value::<u32, _>("SystemUsesLightTheme"));
    match light {
        Ok(0) => Palette::DarkTaskbar,
        _ => Palette::LightTaskbar,
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
fn palette() -> Palette {
    Palette::DarkTaskbar
}

/// Windows 的系統匣圖示是 16 點，依螢幕縮放比例畫成剛好的像素才不會模糊。
fn icon_size(app: &AppHandle) -> u32 {
    if cfg!(target_os = "macos") {
        return 44;
    }
    let scale = app
        .primary_monitor()
        .ok()
        .flatten()
        .map_or(1.0, |m| m.scale_factor());
    (16.0 * scale).round() as u32
}
