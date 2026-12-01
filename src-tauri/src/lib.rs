use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{Manager, WindowEvent};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const TRAY_BLUR_SUPPRESSION: Duration = Duration::from_millis(350);
const BLUR_HIDE_DELAY: Duration = Duration::from_millis(250);
const BLUR_HIDE_DELAY_ACTIVE: Duration = Duration::from_millis(800);

struct SpotlightState {
  last_blur_hide: Mutex<Option<Instant>>,
  last_focused: Mutex<Option<Instant>>,
}

#[cfg(target_os = "windows")]
trait WinWindow {
  fn hwnd(&self) -> Result<isize, ()>;
  fn inner_size(&self) -> Result<(u32, u32), ()>;
}

#[cfg(target_os = "windows")]
impl WinWindow for tauri::window::Window {
  fn hwnd(&self) -> Result<isize, ()> {
    tauri::window::Window::hwnd(self)
      .map(|h| h.0 as isize)
      .map_err(|_| ())
  }
  fn inner_size(&self) -> Result<(u32, u32), ()> {
    tauri::window::Window::inner_size(self)
      .map(|s| (s.width, s.height))
      .map_err(|_| ())
  }
}

#[cfg(target_os = "windows")]
impl WinWindow for tauri::webview::WebviewWindow {
  fn hwnd(&self) -> Result<isize, ()> {
    tauri::webview::WebviewWindow::hwnd(self)
      .map(|h| h.0 as isize)
      .map_err(|_| ())
  }
  fn inner_size(&self) -> Result<(u32, u32), ()> {
    tauri::webview::WebviewWindow::inner_size(self)
      .map(|s| (s.width, s.height))
      .map_err(|_| ())
  }
}

#[cfg(target_os = "windows")]
fn round_window_corners<W: WinWindow>(window: &W) {
  use std::os::raw::c_void;
  use windows::Win32::Foundation::HWND;
  use windows::Win32::Graphics::Gdi::{
    CreateRoundRectRgn, DeleteObject, SetWindowRgn,
  };

  let Ok(hwnd_raw) = window.hwnd() else {
    return;
  };
  let hwnd = HWND(hwnd_raw as *mut c_void);
  let Ok((w, h)) = window.inner_size() else {
    return;
  };
  let w = w as i32;
  let h = h as i32;
  let radius = 20;

  unsafe {
    let region = CreateRoundRectRgn(0, 0, w + 1, h + 1, radius, radius);
    if region.is_invalid() {
      return;
    }
    // SAFETY: region is a valid handle; passing the rdw flag lets the system own it.
    let _ = SetWindowRgn(hwnd, region, true);
    let _ = DeleteObject(region);
  }
}

#[cfg(target_os = "windows")]
fn strip_window_frame(app: &tauri::App) {
  use std::os::raw::c_void;
  use windows::Win32::Foundation::{HWND, RECT};
  use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowLongPtrW, GetWindowRect, SetWindowLongPtrW, SetWindowPos,
    GWL_EXSTYLE, GWL_STYLE, SWP_FRAMECHANGED, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
    WS_CAPTION, WS_EX_TOOLWINDOW, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_SYSMENU, WS_THICKFRAME,
  };

  let Some(window) = app.get_webview_window("main") else {
    return;
  };
  let Ok(hwnd_raw) = window.hwnd() else {
    return;
  };
  let hwnd = HWND(hwnd_raw.0 as *mut c_void);

  unsafe {
    let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
    let remove =
      (WS_CAPTION | WS_THICKFRAME | WS_MINIMIZEBOX | WS_MAXIMIZEBOX | WS_SYSMENU).0 as isize;
    let popup = 0x8000_0000isize;
    SetWindowLongPtrW(hwnd, GWL_STYLE, (style & !remove) | popup);

    let exstyle = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
    SetWindowLongPtrW(hwnd, GWL_EXSTYLE, exstyle | WS_EX_TOOLWINDOW.0 as isize);

    let mut rect = RECT::default();
    let _ = GetWindowRect(hwnd, &mut rect);
    let _ = SetWindowPos(
      hwnd,
      None,
      0,
      0,
      rect.right - rect.left,
      rect.bottom - rect.top,
      SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED,
    );
  }
}

fn toggle_spotlight(app: &tauri::AppHandle) {
  let Some(window) = app.get_webview_window("main") else {
    return;
  };

  if window.is_visible().unwrap_or(false) {
    let _ = window.hide();
    return;
  }

  let _ = window.center();
  let _ = window.show();
  let _ = window.set_focus();
}

// Win+Space is reserved by Windows for switching input languages, so
// RegisterHotKey can never claim it. A low-level keyboard hook lets us
// intercept the combination before the shell sees it, giving us the same
// Cmd+Space behavior as macOS.
#[cfg(target_os = "windows")]
mod spotlight_hotkey {
  use super::toggle_spotlight;
  use std::sync::atomic::{AtomicBool, Ordering};
  use std::sync::OnceLock;
  use tauri::AppHandle;
  use windows::Win32::Foundation::{HINSTANCE, LPARAM, LRESULT, WPARAM};
  use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP,
    VK_CONTROL, VK_LWIN, VK_RWIN, VK_SPACE,
  };
  use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, SetWindowsHookExW, HC_ACTION, KBDLLHOOKSTRUCT, WH_KEYBOARD_LL, WM_KEYDOWN,
    WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
  };

  static APP_HANDLE: OnceLock<AppHandle> = OnceLock::new();
  static SPACE_DOWN: AtomicBool = AtomicBool::new(false);

  pub fn install(app: &tauri::App) {
    let _ = APP_HANDLE.set(app.handle().clone());
    // The hook lives for the rest of the process; we never unhook.
    unsafe {
      match SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_hook), HINSTANCE::default(), 0) {
        Ok(hook) => eprintln!("HOOK installed: {hook:?}"),
        Err(err) => eprintln!("HOOK install failed: {err}"),
      }
    }
  }

  unsafe extern "system" fn keyboard_hook(
    code: i32,
    wparam: WPARAM,
    lparam: LPARAM,
  ) -> LRESULT {
    if code == HC_ACTION as i32 {
      let event = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };

      if event.vkCode == VK_SPACE.0 as u32 {
        let message = wparam.0 as u32;
        let is_down = message == WM_KEYDOWN || message == WM_SYSKEYDOWN;
        let is_up = message == WM_KEYUP || message == WM_SYSKEYUP;

        if is_down && win_key_down() {
          eprintln!("HOOK Win+Space fired");
          SPACE_DOWN.store(true, Ordering::SeqCst);
          // Releasing Win after only Space would open the Start menu. A
          // harmless Ctrl tap masks it, the same trick AutoHotkey uses.
          send_mask_key();
          if let Some(app) = APP_HANDLE.get() {
            let app = app.clone();
            std::thread::spawn(move || toggle_spotlight(&app));
          }
          return LRESULT(1);
        }

        if is_up && SPACE_DOWN.swap(false, Ordering::SeqCst) {
          return LRESULT(1);
        }
      }
    }

    unsafe { CallNextHookEx(None, code, wparam, lparam) }
  }

  fn win_key_down() -> bool {
    unsafe {
      (GetAsyncKeyState(VK_LWIN.0 as i32) as u16 & 0x8000) != 0
        || (GetAsyncKeyState(VK_RWIN.0 as i32) as u16 & 0x8000) != 0
    }
  }

  fn send_mask_key() {
    let inputs = [
      INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
          ki: KEYBDINPUT {
            wVk: VK_CONTROL,
            ..Default::default()
          },
        },
      },
      INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
          ki: KEYBDINPUT {
            wVk: VK_CONTROL,
            dwFlags: KEYEVENTF_KEYUP,
            ..Default::default()
          },
        },
      },
    ];
    unsafe {
      SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
  }
}

fn hide_spotlight_from_blur(window: &tauri::Window) {
  let window = window.clone();

  std::thread::spawn(move || {
    // If the window had focus very recently (user is actively interacting,
    // e.g. typing through a panel collapse/expand), give it a longer grace
    // period to regain focus instead of hiding immediately.
    let recently_focused = {
      let state = window.state::<SpotlightState>();
      state
        .last_focused
        .lock()
        .ok()
        .and_then(|last_focused| *last_focused)
        .is_some_and(|focused_at| focused_at.elapsed() < Duration::from_secs(2))
    };
    let grace = if recently_focused {
      BLUR_HIDE_DELAY_ACTIVE
    } else {
      BLUR_HIDE_DELAY
    };

    std::thread::sleep(grace);

    // If focus came back (or never left) during the grace period, keep the window open.
    if window.is_focused().unwrap_or(false) || !window.is_visible().unwrap_or(false) {
      return;
    }

    let state = window.state::<SpotlightState>();
    if let Ok(mut last_blur_hide) = state.last_blur_hide.lock() {
      *last_blur_hide = Some(Instant::now());
    }
    drop(state);
    let _ = window.hide();
  });
}

fn toggle_spotlight_from_tray(app: &tauri::AppHandle) {
  let Some(window) = app.get_webview_window("main") else {
    return;
  };

  if window.is_visible().unwrap_or(false) {
    let _ = window.hide();
    return;
  }

  let state = app.state::<SpotlightState>();
  let was_just_hidden_by_blur = state
    .last_blur_hide
    .lock()
    .ok()
    .and_then(|last_blur_hide| *last_blur_hide)
    .is_some_and(|hidden_at| hidden_at.elapsed() < TRAY_BLUR_SUPPRESSION);

  if was_just_hidden_by_blur {
    return;
  }

  let _ = window.center();
  let _ = window.show();
  let _ = window.set_focus();
}

fn create_tray(app: &tauri::App) -> tauri::Result<()> {
  let toggle = MenuItem::with_id(app, "toggle", "Show/Hide Spotlight", true, None::<&str>)?;
  let settings = MenuItem::with_id(app, "settings", "Settings", true, None::<&str>)?;
  let quit = MenuItem::with_id(app, "quit", "Quit WinSpotlight", true, None::<&str>)?;
  let menu = Menu::with_items(app, &[&toggle, &settings, &quit])?;
  let Some(icon) = app.default_window_icon().cloned() else {
    return Ok(());
  };

  TrayIconBuilder::new()
    .icon(icon)
    .tooltip("WinSpotlight")
    .menu(&menu)
    .show_menu_on_left_click(false)
    .on_menu_event(|app, event| match event.id().as_ref() {
      "toggle" => toggle_spotlight_from_tray(app),
      "settings" => open_settings_window(app),
      "quit" => app.exit(0),
      _ => {}
    })
    .on_tray_icon_event(|tray, event| {
      if let TrayIconEvent::Click {
        button: MouseButton::Left,
        button_state: MouseButtonState::Up,
        ..
      } = event
      {
        toggle_spotlight_from_tray(tray.app_handle());
      }
    })
    .build(app)?;

  Ok(())
}

fn open_settings_window(app: &tauri::AppHandle) {
  let Some(window) = app.get_webview_window("settings") else {
    return;
  };

  let _ = window.show();
  let _ = window.unminimize();
  let _ = window.set_focus();
}

#[tauri::command]
fn open_explorer() -> Result<(), String> {
  std::process::Command::new("explorer.exe")
    .spawn()
    .map(|_| ())
    .map_err(|e| e.to_string())
}

#[tauri::command]
fn open_clipboard() -> Result<(), String> {
  use enigo::{Direction, Enigo, Key, Keyboard, Settings};

  let mut enigo = Enigo::new(&Settings::default()).map_err(|e| e.to_string())?;
  enigo
    .key(Key::Meta, Direction::Press)
    .map_err(|e| e.to_string())?;
  enigo
    .key(Key::Unicode('v'), Direction::Click)
    .map_err(|e| e.to_string())?;
  enigo
    .key(Key::Meta, Direction::Release)
    .map_err(|e| e.to_string())?;
  Ok(())
}

#[derive(serde::Serialize, Clone)]
pub struct AppEntry {
  pub name: String,
  pub icon_path: Option<String>,
  pub exe_path: Option<String>,
}

#[tauri::command]
fn list_apps() -> Vec<AppEntry> {
  use std::collections::HashSet;
  use std::fs;
  use std::path::PathBuf;

  const MAX_APPS: usize = 300;
  let mut apps: Vec<AppEntry> = Vec::new();
  let mut seen: HashSet<String> = HashSet::new();

  let is_image = |path: &str| {
    let lower = path.to_lowercase();
    [".ico", ".png", ".jpg", ".jpeg", ".bmp", ".gif"]
      .iter()
      .any(|ext| lower.ends_with(ext))
  };

  let mut push = |name: String, icon: Option<String>, exe: Option<String>| {
    let key = name.to_lowercase();
    if apps.len() >= MAX_APPS || seen.contains(&key) || name.trim().is_empty() {
      return;
    }
    seen.insert(key);
    apps.push(AppEntry {
      name,
      icon_path: icon,
      exe_path: exe,
    });
  };

  {
    let mut scan_start_menu = || {
      let mut dirs = Vec::new();
      if let Some(program_data) = std::env::var_os("ProgramData") {
        dirs.push(
          PathBuf::from(program_data).join("Microsoft\\Windows\\Start Menu\\Programs"),
        );
      }
      if let Some(app_data) = std::env::var_os("APPDATA") {
        dirs.push(PathBuf::from(app_data).join("Microsoft\\Windows\\Start Menu\\Programs"));
      }

      for dir in dirs {
        let Ok(entries) = fs::read_dir(dir) else {
          continue;
        };
        for entry in entries.flatten() {
          let path = entry.path();
          let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
            continue;
          };
          if ext.eq_ignore_ascii_case("lnk") {
            let name = path
              .file_stem()
              .and_then(|s| s.to_str())
              .unwrap_or_default()
              .to_string();
            let exe = resolve_lnk_target(&path);
            if let Some(exe) = exe {
              push(name, None, Some(exe));
            } else {
              push(name, None, None);
            }
          } else if ext.eq_ignore_ascii_case("url") {
            let content = fs::read_to_string(&path).unwrap_or_default();
            let icon = content
              .lines()
              .find_map(|line| line.strip_prefix("IconFile="))
              .filter(|p| is_image(p))
              .map(|p| p.to_string());
            let name = path
              .file_stem()
              .and_then(|s| s.to_str())
              .unwrap_or_default()
              .to_string();
            push(name, icon, None);
          }
        }
      }
    };
    scan_start_menu();
  }

  {
    let mut scan_registry = || {
      use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ};
      use winreg::RegKey;

      let roots = [
        (HKEY_LOCAL_MACHINE, "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall"),
        (HKEY_LOCAL_MACHINE, "SOFTWARE\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall"),
        (HKEY_CURRENT_USER, "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall"),
      ];

      for (root, path) in roots {
        let Ok(key) = RegKey::predef(root).open_subkey_with_flags(path, KEY_READ) else {
          continue;
        };
        for sub in key.enum_keys().flatten() {
          let Ok(app_key) = key.open_subkey_with_flags(&sub, KEY_READ) else {
            continue;
          };
          let name: Option<String> = app_key.get_value("DisplayName").ok();
          let Some(name) = name else {
            continue;
          };
          let icon: Option<String> = app_key.get_value("DisplayIcon").ok();
          let (icon_path, exe_path) = match icon {
            Some(icon) => {
              let clean = icon
                .split(',')
                .next()
                .unwrap_or("")
                .trim()
                .trim_matches('"')
                .to_string();
              if clean.is_empty() {
                (None, None)
              } else if is_image(&clean) {
                (Some(clean), None)
              } else {
                (None, Some(clean))
              }
            }
            None => (None, None),
          };
          push(name, icon_path, exe_path);
        }
      }
    };
    scan_registry();
  }

  apps
}

#[cfg(target_os = "windows")]
fn resolve_lnk_target(lnk_path: &std::path::Path) -> Option<String> {
  use std::os::windows::ffi::OsStrExt;
  use windows::core::{Interface, PCWSTR};
  use windows::Win32::System::Com::{CoCreateInstance, IPersistFile, STGM_READ};
  use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};

  let wide: Vec<u16> = lnk_path
    .as_os_str()
    .encode_wide()
    .chain(std::iter::once(0))
    .collect();

  unsafe {
    let link: IShellLinkW =
      CoCreateInstance(&ShellLink, None, windows::Win32::System::Com::CLSCTX_INPROC_SERVER)
        .ok()?;
    let persist: IPersistFile = link.cast().ok()?;
    persist.Load(PCWSTR(wide.as_ptr()), STGM_READ).ok()?;

    let mut buffer = [0u16; 2048];
    link.GetPath(&mut buffer, std::ptr::null_mut(), 0).ok()?;

    let target = String::from_utf16_lossy(&buffer)
      .trim_end_matches('\0')
      .trim()
      .to_string();
    if target.is_empty() {
      return None;
    }
    Some(target)
  }
}

#[cfg(target_os = "windows")]
fn extract_exe_icon(exe_path: &str, out_path: &std::path::Path) -> Option<()> {
  use std::os::raw::c_void;
  use windows::Win32::Foundation::HWND;
  use windows::Win32::Graphics::Gdi::{
    GetDIBits, GetObjectW, BITMAP, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, GetDC,
    HDC,
  };
  use windows::Win32::UI::WindowsAndMessaging::{
    GetIconInfo, HICON, ICONINFO, PrivateExtractIconsW,
  };

  let mut filename = [0u16; 260];
  for (i, c) in exe_path.encode_utf16().take(259).enumerate() {
    filename[i] = c;
  }

  let mut icons: [HICON; 4] = [HICON(std::ptr::null_mut()); 4];
  let mut ids: [u32; 4] = [0; 4];
  unsafe {
    let count = PrivateExtractIconsW(
      &filename,
      0,
      32,
      32,
      Some(&mut icons),
      Some(ids.as_mut_ptr()),
      0,
    );
    if count == 0 {
      return None;
    }
  }
  let icon = icons[0];
  if icon.is_invalid() {
    return None;
  }

  let mut info = ICONINFO::default();
  unsafe {
    GetIconInfo(icon, &mut info).ok()?;
  }

  let mut bmp = BITMAP::default();
  unsafe {
    GetObjectW(
      info.hbmColor,
      size_of::<BITMAP>() as i32,
      Some(&mut bmp as *mut _ as *mut c_void),
    );
    if bmp.bmWidth == 0 || bmp.bmHeight == 0 {
      return None;
    }
  }

  let width = bmp.bmWidth;
  let height = bmp.bmHeight;
  if width <= 0 || height <= 0 || width > 512 || height > 512 {
    return None;
  }

  let mut bmi = BITMAPINFO {
    bmiHeader: BITMAPINFOHEADER {
      biSize: size_of::<BITMAPINFOHEADER>() as u32,
      // Negative height = top-down DIB, so rows come in top-to-bottom order.
      biWidth: width,
      biHeight: -height,
      biPlanes: 1,
      biBitCount: 32,
      biCompression: BI_RGB.0 as u32,
      ..Default::default()
    },
    ..Default::default()
  };

  let mut pixels: Vec<u8> = vec![0u8; (width * height * 4) as usize];
  let ok = unsafe {
    let hdc: HDC = GetDC(HWND(std::ptr::null_mut()));
    let rows = GetDIBits(
      hdc,
      info.hbmColor,
      0,
      height as u32,
      Some(pixels.as_mut_ptr() as *mut c_void),
      &mut bmi,
      DIB_RGB_COLORS,
    );
    let _ = hdc;
    rows == height
  };
  if !ok {
    return None;
  }

  // DIB is BGRA; image crate wants RGBA.
  let mut rgba = Vec::with_capacity(pixels.len());
  for px in pixels.chunks_exact(4) {
    rgba.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
  }

  let img = image::RgbaImage::from_raw(width as u32, height as u32, rgba)?;

  std::fs::create_dir_all(out_path.parent()?).ok()?;
  img.save(out_path).ok()?;
  Some(())
}

#[tauri::command]
fn app_icon(exe_path: String) -> Option<String> {
  let dir = std::env::temp_dir().join("winspotlight-icons");
  let mut hasher = std::collections::hash_map::DefaultHasher::new();
  use std::hash::Hasher;
  hasher.write(exe_path.as_bytes());
  let hash = hasher.finish();
  let out_path = dir.join(format!("{hash}.png"));

  if !out_path.exists() {
    #[cfg(target_os = "windows")]
    {
      extract_exe_icon(&exe_path, &out_path)?;
    }
    #[cfg(not(target_os = "windows"))]
    {
      return None;
    }
  }

  Some(out_path.to_string_lossy().into_owned())
}

#[tauri::command]
fn file_icon(path: String) -> Option<String> {
  let lower = path.to_lowercase();
  if lower.ends_with(".lnk") {
    let target = resolve_lnk_target(std::path::Path::new(&path))?;
    return app_icon(target);
  }
  if lower.ends_with(".exe") {
    return app_icon(path);
  }
  None
}

#[tauri::command]
fn open_store() -> Result<(), String> {
  std::process::Command::new("cmd")
    .args(["/C", "start", "", "ms-windows-store://"])
    .spawn()
    .map(|_| ())
    .map_err(|e| e.to_string())
}

#[derive(serde::Serialize)]
struct FileEntry {
  name: String,
  path: String,
  is_dir: bool,
}

#[tauri::command]
fn search_files(query: String) -> Vec<FileEntry> {
  use std::fs;
  use std::path::PathBuf;

  let normalized = query.trim().to_lowercase();
  if normalized.is_empty() {
    return Vec::new();
  }

  const MAX_RESULTS: usize = 20;
  let mut results: Vec<FileEntry> = Vec::new();
  let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();

  fn walk(
    dir: &std::path::Path,
    depth: u32,
    normalized: &str,
    results: &mut Vec<FileEntry>,
    seen: &mut std::collections::HashSet<String>,
  ) {
    if depth > 3 || results.len() >= MAX_RESULTS {
      return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
      return;
    };
    for entry in entries.flatten() {
      if results.len() >= MAX_RESULTS {
        return;
      }
      let path = entry.path();
      let Ok(metadata) = entry.metadata() else {
        continue;
      };
      let is_dir = metadata.is_dir();
      let name = entry.file_name().to_string_lossy().into_owned();
      let lower_name = name.to_lowercase();
      let matches = if normalized.starts_with('.') {
        lower_name.ends_with(&normalized)
      } else {
        lower_name.contains(&normalized)
      };
      if matches && seen.insert(path.to_string_lossy().into_owned())
      {
        results.push(FileEntry {
          name,
          path: path.to_string_lossy().into_owned(),
          is_dir,
        });
      }
      if is_dir {
        walk(&path, depth + 1, normalized, results, seen);
      }
    }
  }

  let profile = std::env::var_os("USERPROFILE").map(PathBuf::from);

  for drive in 'A'..='Z' {
    let drive_root = format!("{drive}:\\");
    if !PathBuf::from(&drive_root).exists() {
      continue;
    }
    let base = PathBuf::from(drive_root);

    if let Some(ref profile_path) = profile {
      if profile_path.starts_with(&base) {
        for sub in ["Desktop", "Documents", "Downloads", "Pictures", "Music", "Videos"] {
          walk(&profile_path.join(sub), 0, &normalized, &mut results, &mut seen);
          if results.len() >= MAX_RESULTS {
            break;
          }
        }
        if results.len() >= MAX_RESULTS {
          break;
        }
        continue;
      }
    }

    walk(&base, 1, &normalized, &mut results, &mut seen);
    if results.len() >= MAX_RESULTS {
      break;
    }
  }

  results
}

#[tauri::command]
fn open_path(path: String) -> Result<(), String> {
  std::process::Command::new("explorer.exe")
    .arg(&path)
    .spawn()
    .map(|_| ())
    .map_err(|e| e.to_string())
}

#[tauri::command]
fn open_ms_settings(page: String) -> Result<(), String> {
  let uri = format!("ms-settings:{page}");
  std::process::Command::new("cmd")
    .args(["/C", "start", "", &uri])
    .spawn()
    .map(|_| ())
    .map_err(|e| e.to_string())
}

#[tauri::command]
fn open_url(url: String) -> Result<(), String> {
  std::process::Command::new("cmd")
    .args(["/C", "start", "", &url])
    .spawn()
    .map(|_| ())
    .map_err(|e| e.to_string())
}

#[tauri::command]
fn system_action(action: String) -> Result<(), String> {
  match action.as_str() {
    "shutdown" => {
      std::process::Command::new("shutdown")
        .args(["/s", "/t", "0"])
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
    }
    "restart" => {
      std::process::Command::new("shutdown")
        .args(["/r", "/t", "0"])
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
    }
    "sleep" => {
      std::process::Command::new("rundll32.exe")
        .args(["powrprof.dll,SetSuspendState", "0,1,0"])
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
    }
    "lock" => {
      std::process::Command::new("rundll32.exe")
        .args(["user32.dll,LockWorkStation"])
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
    }
    "empty_recycle_bin" => {
      std::process::Command::new("cmd")
        .args(["/C", "rd", "/s", "/q", "%systemdrive%\\$Recycle.bin"])
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
    }
    _ => Err(format!("unknown action: {action}")),
  }
}

#[tauri::command]
fn volume(action: String) -> Result<(), String> {
  use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VIRTUAL_KEY,
  };

  let vk: u16 = match action.as_str() {
    "up" => 0xAF,
    "down" => 0xAE,
    "mute" => 0xAD,
    _ => return Err(format!("unknown volume action: {action}")),
  };

  unsafe {
    let press = INPUT {
      r#type: INPUT_KEYBOARD,
      Anonymous: INPUT_0 {
        ki: KEYBDINPUT {
          wVk: VIRTUAL_KEY(vk),
          wScan: 0,
          time: 0,
          dwFlags: Default::default(),
          dwExtraInfo: 0,
        },
      },
    };
    let release = INPUT {
      r#type: INPUT_KEYBOARD,
      Anonymous: INPUT_0 {
        ki: KEYBDINPUT {
          wVk: VIRTUAL_KEY(vk),
          wScan: 0,
          time: 0,
          dwFlags: KEYEVENTF_KEYUP,
          dwExtraInfo: 0,
        },
      },
    };
    SendInput(&[press, release], std::mem::size_of::<INPUT>() as i32);
  }
  Ok(())
}

struct ClipboardState {
  items: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
}

#[cfg(target_os = "windows")]
fn read_clipboard_text() -> Option<String> {
  use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
  use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};

  unsafe {
    if OpenClipboard(None).is_err() {
      return None;
    }
    let result = (|| {
      let Ok(handle) = GetClipboardData(13) else {
        return None;
      };
      let hglobal = windows::Win32::Foundation::HGLOBAL(handle.0);
      let ptr = GlobalLock(hglobal);
      if ptr.is_null() {
        return None;
      }
      let size = GlobalSize(hglobal);
      let count = size / 2;
      if count == 0 {
        let _ = GlobalUnlock(hglobal);
        return None;
      }
      let slice = std::slice::from_raw_parts(ptr as *const u16, count);
      let text = String::from_utf16_lossy(&slice[..count.saturating_sub(1)]);
      let _ = GlobalUnlock(hglobal);
      Some(text)
    })();
    let _ = CloseClipboard();
    result
  }
}

#[cfg(target_os = "windows")]
fn spawn_clipboard_watcher(state: ClipboardState) {
  use windows::Win32::System::DataExchange::GetClipboardSequenceNumber;

  std::thread::spawn(move || {
    let mut last_seq: u32 = 0;
    loop {
      std::thread::sleep(Duration::from_millis(800));
      let seq = unsafe { GetClipboardSequenceNumber() };
      if seq == last_seq {
        continue;
      }
      last_seq = seq;
      if let Some(text) = read_clipboard_text() {
        let text = text.trim().to_string();
        if text.is_empty() {
          continue;
        }
        let mut items = state.items.lock().unwrap();
        if items.first().map(|first| first != &text).unwrap_or(true) {
          items.insert(0, text);
          items.truncate(20);
        }
      }
    }
  });
}

#[tauri::command]
fn clipboard_history(state: tauri::State<'_, ClipboardState>) -> Vec<String> {
  state.items.lock().unwrap().clone()
}

#[tauri::command]
fn copy_text(text: String) -> Result<(), String> {
  #[cfg(target_os = "windows")]
  {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::System::DataExchange::{
      CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};

    let wide: Vec<u16> = std::ffi::OsStr::new(&text)
      .encode_wide()
      .chain(std::iter::once(0))
      .collect();
    let bytes = wide.len() * 2;

    unsafe {
      let handle = GlobalAlloc(GMEM_MOVEABLE, bytes).map_err(|e| e.to_string())?;
      let hglobal = windows::Win32::Foundation::HGLOBAL(handle.0);
      let ptr = GlobalLock(hglobal);
      if ptr.is_null() {
        return Err("GlobalLock failed".into());
      }
      std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr as *mut u16, wide.len());
      let _ = GlobalUnlock(hglobal);

      OpenClipboard(None).map_err(|e| e.to_string())?;
      let _ = EmptyClipboard();
      let _ = SetClipboardData(13, windows::Win32::Foundation::HANDLE(handle.0));
      let _ = CloseClipboard();
    }
    Ok(())
  }
  #[cfg(not(target_os = "windows"))]
  {
    let _ = text;
    Ok(())
  }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
  tauri::Builder::default()
    .invoke_handler(tauri::generate_handler![
      open_explorer,
      open_clipboard,
      open_store,
      list_apps,
      app_icon,
      file_icon,
      search_files,
      open_path,
      open_ms_settings,
      open_url,
      system_action,
      volume,
      clipboard_history,
      copy_text
    ])
    .manage(SpotlightState {
      last_blur_hide: Mutex::new(None),
      last_focused: Mutex::new(None),
    })
    .manage(ClipboardState {
      items: std::sync::Arc::new(Mutex::new(Vec::new())),
    })
    .on_window_event(|window, event| {
      if window.label() == "main" {
        match event {
          WindowEvent::Focused(true) => {
            let now = Instant::now();
            if let Ok(mut last_focused) =
              window.state::<SpotlightState>().last_focused.lock()
            {
              *last_focused = Some(now);
            }
          }
          WindowEvent::Focused(false) => hide_spotlight_from_blur(window),
          #[cfg(target_os = "windows")]
          WindowEvent::Resized(_) => round_window_corners(window),
          _ => {}
        }
      }
    })
    .setup(|app| {
      #[cfg(target_os = "windows")]
      {
        let state = ClipboardState {
          items: app.state::<ClipboardState>().items.clone(),
        };
        spawn_clipboard_watcher(state);
      }

      if cfg!(debug_assertions) {
        app.handle().plugin(
          tauri_plugin_log::Builder::default()
            .level(log::LevelFilter::Info)
            .build(),
        )?;
      }
      #[cfg(target_os = "windows")]
      {
        strip_window_frame(app);
        if let Some(window) = app.get_webview_window("main") {
          round_window_corners(&window);
        }
      }
      create_tray(app)?;
      #[cfg(target_os = "windows")]
      spotlight_hotkey::install(app);
      Ok(())
    })
    .run(tauri::generate_context!())
    .expect("error while running tauri application");
}
