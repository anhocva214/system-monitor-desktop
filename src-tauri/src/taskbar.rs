//! Nút số liệu trên taskbar Windows.
//!
//! Mỗi chỉ số là một cửa sổ KHÔNG có WebView (Tauri `unstable` WindowBuilder), đặt ngoài màn hình và
//! luôn ở trạng thái thu nhỏ. Mỗi cửa sổ có AppUserModelID riêng để Windows 11 không gộp 3 nút làm một.
//! Hình trên nút là icon lớn (ICON_BIG) của cửa sổ, vẽ lại mỗi giây; tiêu đề cửa sổ hiện khi rê chuột.
//! Bấm nút → taskbar gửi lệnh "khôi phục" → `button_proc` chặn lệnh đó và báo app bật/tắt widget.

use std::collections::HashMap;
use std::ffi::c_void;
use std::mem::ManuallyDrop;
use std::sync::{Mutex, OnceLock};
use tauri::{AppHandle, Manager};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{E_INVALIDARG, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
use windows::Win32::System::Com::StructuredStorage::{PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0};
use windows::Win32::System::Variant::VT_LPWSTR;
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SHStrDupW, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::*;

pub const CPU: &str = "tb-cpu";
pub const MEMORY: &str = "tb-memory";
pub const NETWORK: &str = "tb-network";

const BUTTONS: [(&str, &str); 3] = [
    (CPU, "SystemMonitor.Taskbar.Cpu"),
    (MEMORY, "SystemMonitor.Taskbar.Memory"),
    (NETWORK, "SystemMonitor.Taskbar.Network"),
];

pub const LABELS: [&str; 3] = [CPU, MEMORY, NETWORK];

pub fn is_button(label: &str) -> bool {
    LABELS.contains(&label)
}

/// Icon nút taskbar Windows 11: 24 px ở 100%.
pub fn icon_size(scale: f64) -> u32 {
    ((24.0 * scale).round() as u32).clamp(24, 96)
}

/// HICON lớn mà app đã gán cho từng nút; giữ để giải phóng khi thay icon mới.
/// Chỉ giải phóng icon do chính module này tạo, không đụng icon do tao quản lý.
static BIG_ICONS: Mutex<Option<HashMap<&'static str, isize>>> = Mutex::new(None);

/// PROPVARIANT kiểu VT_LPWSTR (tương đương InitPropVariantFromString).
/// `PROPVARIANT` của crate windows có Drop gọi PropVariantClear (CoTaskMemFree chuỗi), nên chuỗi
/// PHẢI cấp bằng bộ cấp phát COM (SHStrDupW); trỏ vào bộ đệm Rust sẽ làm hỏng heap khi drop.
fn lpwstr_propvariant(text: &str) -> windows::core::Result<PROPVARIANT> {
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let owned = unsafe { SHStrDupW(PCWSTR(wide.as_ptr()))? };
    Ok(PROPVARIANT {
        Anonymous: PROPVARIANT_0 {
            Anonymous: ManuallyDrop::new(PROPVARIANT_0_0 {
                vt: VT_LPWSTR,
                wReserved1: 0,
                wReserved2: 0,
                wReserved3: 0,
                Anonymous: PROPVARIANT_0_0_0 { pwszVal: owned },
            }),
        },
    })
}

unsafe fn set_app_user_model_id(hwnd: HWND, id: &str) -> windows::core::Result<()> {
    unsafe {
        let store: IPropertyStore = SHGetPropertyStoreForWindow(hwnd)?;
        let value = lpwstr_propvariant(id)?; // SetValue sao chép; `value` tự giải phóng khi drop.
        store.SetValue(&PKEY_AppUserModel_ID, &value)?;
        store.Commit()
    }
}

/// RGBA → HICON 32-bit có kênh alpha.
unsafe fn make_hicon(rgba: &[u8], size: u32) -> windows::core::Result<HICON> {
    if rgba.len() != (size * size * 4) as usize {
        return Err(E_INVALIDARG.into()); // tránh ghi tràn bộ đệm DIB bên dưới
    }
    unsafe {
        let s = size as i32;
        let mut bmi = BITMAPINFO::default();
        bmi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = s;
        bmi.bmiHeader.biHeight = -s;
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB.0;
        let mut bits: *mut c_void = std::ptr::null_mut();
        let color = CreateDIBSection(None, &bmi, DIB_RGB_COLORS, &mut bits, None, 0)?;
        if !bits.is_null() {
            let dst = std::slice::from_raw_parts_mut(bits as *mut u8, rgba.len());
            let (dst, _) = dst.as_chunks_mut::<4>();
            let (src, _) = rgba.as_chunks::<4>();
            for (d, s) in dst.iter_mut().zip(src) {
                *d = [s[2], s[1], s[0], s[3]]; // RGBA → BGRA
            }
        }
        // Có kênh alpha thì Windows bỏ qua mặt nạ; vẫn phải truyền một bitmap 1-bit hợp lệ.
        let mask = CreateBitmap(s, s, 1, 1, None);
        let info = ICONINFO { fIcon: true.into(), xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: color };
        let icon = CreateIconIndirect(&info);
        let _ = DeleteObject(mask.into());
        let _ = DeleteObject(color.into());
        icon
    }
}

/// Tạo 3 nút nếu chưa có. Gọi được từ mọi luồng; phần Win32/COM chạy trên luồng chính.
/// `wanted` được hỏi lại trước mỗi nút: người dùng có thể tắt nút trong lúc đang tạo.
pub fn create(app: &AppHandle, wanted: impl Fn() -> bool) {
    for (index, (label, app_id)) in BUTTONS.into_iter().enumerate() {
        if !wanted() {
            break;
        }
        if app.get_window(label).is_some() {
            continue;
        }
        let built = tauri::window::WindowBuilder::new(app, label)
            .title("System Monitor")
            .inner_size(1.0, 1.0)
            .position(-10000.0, -10000.0)
            .decorations(false)
            .resizable(false)
            .shadow(false)
            .skip_taskbar(false)
            .focused(false)
            .visible(false)
            .build();
        let window = match built {
            Ok(w) => w,
            Err(e) => {
                eprintln!("Không tạo được nút taskbar {label}: {e}");
                continue;
            }
        };
        if !wanted() {
            // Người dùng tắt nút trong lúc cửa sổ đang được tạo (destroy() chưa thấy cửa sổ này).
            let _ = window.destroy();
            break;
        }
        let _ = app.run_on_main_thread(move || {
            let Ok(hwnd) = window.hwnd() else { return };
            unsafe {
                if let Err(e) = set_app_user_model_id(hwnd, app_id) {
                    eprintln!("Không gán được AppUserModelID cho {label}: {e}");
                }
                if !SetWindowSubclass(hwnd, Some(button_proc), index, 0).as_bool() {
                    eprintln!("Không gắn được bộ xử lý bấm cho {label}");
                }
                // Hiện dạng thu nhỏ, không lấy focus của cửa sổ người dùng đang làm việc.
                let _ = ShowWindow(hwnd, SW_SHOWMINNOACTIVE);
            }
        });
    }
}

/// Hủy 3 nút. Thuộc tính AUMID và icon lớn được dọn trong `button_proc` khi cửa sổ thật sự bị hủy.
pub fn destroy(app: &AppHandle) {
    for label in LABELS {
        if let Some(w) = app.get_window(label) {
            let _ = w.destroy();
        }
    }
}

/// Đặt hình và tiêu đề cho một nút. Gọi từ luồng lấy số liệu; việc Win32 chạy trên luồng chính.
pub fn update(app: &AppHandle, label: &'static str, rgba: Vec<u8>, size: u32, title: String) {
    let Some(window) = app.get_window(label) else { return };
    let _ = app.run_on_main_thread(move || {
        let Ok(hwnd) = window.hwnd() else { return };
        let _ = window.set_title(&title);
        unsafe {
            let Ok(icon) = make_hicon(&rgba, size) else { return };
            SendMessageW(hwnd, WM_SETICON, Some(WPARAM(ICON_BIG as usize)), Some(LPARAM(icon.0 as isize)));
            let mut guard = BIG_ICONS.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(old) = guard.get_or_insert_with(HashMap::new).insert(label, icon.0 as isize) {
                let _ = DestroyIcon(HICON(old as *mut c_void));
            }
        }
    });
}

type ClickHandler = Box<dyn Fn(&'static str) + Send + Sync>;
static ON_CLICK: OnceLock<ClickHandler> = OnceLock::new();

/// Đăng ký hàm được gọi trên luồng chính khi người dùng bấm một nút.
pub fn on_click(handler: impl Fn(&'static str) + Send + Sync + 'static) {
    let _ = ON_CLICK.set(Box::new(handler));
}

/// Tin tự gửi cho chính nút để xử lý lần bấm ở vòng lặp sự kiện ngoài cùng.
const WM_BUTTON_CLICKED: u32 = WM_APP + 1;

/// Bấm nút của cửa sổ đang thu nhỏ → taskbar gửi WM_SYSCOMMAND SC_RESTORE (Alt+Tab cũng vậy).
/// Nuốt lệnh đó để cửa sổ luôn thu nhỏ (không lóe lên desktop), rồi trả quyền foreground cho
/// taskbar: nếu nút còn là cửa sổ hoạt động, lần bấm sau taskbar sẽ không gửi SC_RESTORE nữa.
/// Lần bấm được POST lại thay vì xử lý ngay: SC_RESTORE có thể được explorer SEND tới lúc luồng
/// chính đang giữ khóa cài đặt (vd. giữa trình xử lý menu), xử lý ngay sẽ khóa lồng và treo app.
unsafe extern "system" fn button_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    index: usize,
    _: usize,
) -> LRESULT {
    unsafe {
        match msg {
            WM_SYSCOMMAND if matches!(wparam.0 as u32 & 0xFFF0, SC_RESTORE | SC_MAXIMIZE) => {
                let _ = PostMessageW(Some(hwnd), WM_BUTTON_CLICKED, WPARAM(0), LPARAM(0));
                if let Ok(tray) = FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) {
                    let _ = SetForegroundWindow(tray);
                }
                return LRESULT(0);
            }
            WM_BUTTON_CLICKED => {
                if let (Some(handler), Some((label, _))) = (ON_CLICK.get(), BUTTONS.get(index)) {
                    handler(label);
                }
                return LRESULT(0);
            }
            WM_DESTROY => {
                // Thuộc tính của cửa sổ phải xóa (đặt VT_EMPTY) trước khi cửa sổ bị hủy,
                // nếu không tài nguyên của nó không được trả lại (tài liệu SHGetPropertyStoreForWindow).
                if let Ok(store) = SHGetPropertyStoreForWindow::<IPropertyStore>(hwnd) {
                    let _ = store.SetValue(&PKEY_AppUserModel_ID, &PROPVARIANT::default());
                    let _ = store.Commit();
                }
            }
            WM_NCDESTROY => {
                let _ = RemoveWindowSubclass(hwnd, Some(button_proc), index);
                // Cửa sổ không còn dùng icon lớn nữa: giải phóng ở đây để thứ tự luôn đúng.
                if let Some((label, _)) = BUTTONS.get(index) {
                    let old = BIG_ICONS.lock().unwrap_or_else(|e| e.into_inner()).as_mut().and_then(|m| m.remove(label));
                    if let Some(old) = old {
                        let _ = DestroyIcon(HICON(old as *mut c_void));
                    }
                }
            }
            _ => {}
        }
        DefSubclassProc(hwnd, msg, wparam, lparam)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_size_follows_dpi() {
        assert_eq!(icon_size(1.0), 24);
        assert_eq!(icon_size(1.25), 30);
        assert_eq!(icon_size(1.5), 36);
    }

    #[test]
    fn lpwstr_propvariant_owns_com_string() {
        // Hồi quy: bản cũ trỏ PROPVARIANT vào Vec của Rust → Drop gọi CoTaskMemFree → hỏng heap.
        for _ in 0..1000 {
            let value = lpwstr_propvariant("SystemMonitor.Taskbar.Cpu").expect("SHStrDupW");
            assert_eq!(value.vt(), VT_LPWSTR);
            let text = unsafe { value.Anonymous.Anonymous.Anonymous.pwszVal.to_string() }.unwrap();
            assert_eq!(text, "SystemMonitor.Taskbar.Cpu");
            let copy = value.clone(); // PropVariantCopy + 2 lần PropVariantClear khi drop
            assert_eq!(copy, value);
        }
    }

    #[test]
    fn rejects_rgba_buffer_of_wrong_size() {
        let rgba = vec![0u8; 30 * 30 * 4 + 4];
        assert!(unsafe { make_hicon(&rgba, 30) }.is_err());
        assert!(unsafe { make_hicon(&rgba[..16], 30) }.is_err());
    }

    #[test]
    fn makes_a_valid_hicon() {
        let size = 30;
        let rgba = vec![200u8; (size * size * 4) as usize];
        unsafe {
            let icon = make_hicon(&rgba, size).expect("CreateIconIndirect");
            assert!(!icon.is_invalid());
            DestroyIcon(icon).expect("DestroyIcon");
        }
    }
}
