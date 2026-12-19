//! Thanh số liệu gắn vào taskbar Windows 11 (3 thẻ CPU / RAM / NET).
//!
//! Windows 11 không có API cho app khác hiện nội dung rộng trên taskbar (desk band đã bị bỏ).
//! Cách làm không chính thức, giống TrafficMonitor: tạo một cửa sổ layered rồi SetParent vào
//! `Shell_TrayWnd`, vẽ bằng UpdateLayeredWindow (cần manifest khai báo Windows 10, xem build.rs).
//!
//! - Chạy trên MỘT luồng riêng có vòng lặp thông điệp riêng: cửa sổ con khác tiến trình dùng chung
//!   hàng đợi nhập liệu với Explorer, luồng chính của app bận (vd lúc tạo WebView2) sẽ không làm
//!   taskbar khựng theo.
//! - Explorer khởi động lại → thanh bị hủy theo taskbar cũ. Cửa sổ "watcher" (cấp cao nhất, ẩn) nhận
//!   thông báo "TaskbarCreated" và gắn lại; thêm một bộ hẹn giờ kiểm tra định kỳ cho chắc.
//! - Gắn xong mà thanh không thật sự nằm trên cùng (bị giao diện taskbar che) → gọi `on_failure`
//!   để app chuyển sang 3 nút taskbar.

use crate::band_render::Layout;
use std::cell::Cell;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Mutex, OnceLock};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::*;

const CLASS: PCWSTR = w!("SystemMonitorTaskbarBand");
const WM_BAND_CLICKED: u32 = WM_APP + 10;
const WM_BAND_PAINT: u32 = WM_APP + 11;
const WM_BAND_STOP: u32 = WM_APP + 12;
const TIMER_HEALTH: usize = 1;
const HEALTH_MS: u32 = 3000;
/// Số lần kiểm tra liên tiếp mà thanh bị taskbar che thì coi là gắn thất bại.
const MAX_HIDDEN_FRAMES: u32 = 3;
/// Số lần vẽ lỗi liên tiếp thì coi là thất bại (một lần lỗi thoáng qua thì bỏ qua).
const MAX_PAINT_ERRORS: u32 = 3;

type Handler<T> = Box<dyn Fn(T) + Send + Sync>;
static ON_CLICK: OnceLock<Handler<usize>> = OnceLock::new();
static ON_FAILURE: OnceLock<Handler<String>> = OnceLock::new();

/// Người dùng có muốn thanh chạy không (start → true, stop → false).
static WANTED: AtomicBool = AtomicBool::new(false);
/// Cửa sổ watcher của phiên thanh đang chạy (0 = không chạy) — vừa là địa chỉ gửi lệnh từ luồng
/// khác, vừa là "mã phiên": luồng nào có watcher khác giá trị này là phiên cũ đang dừng.
static WATCHER: AtomicIsize = AtomicIsize::new(0);
/// Kích thước thanh hiện tại kèm watcher của phiên đã ghi nó, để luồng lấy số liệu vẽ đúng cỡ.
static LAYOUT: Mutex<Option<(isize, Layout)>> = Mutex::new(None);
/// Khung hình mới nhất chờ vẽ.
static FRAME: Mutex<Option<(Layout, Vec<u8>)>> = Mutex::new(None);

thread_local! {
    static BAND: Cell<isize> = const { Cell::new(0) };
    static TASKBAR: Cell<isize> = const { Cell::new(0) };
    static CURRENT: Cell<Option<Layout>> = const { Cell::new(None) };
    static VERIFIED: Cell<bool> = const { Cell::new(false) };
    static HIDDEN_FRAMES: Cell<u32> = const { Cell::new(0) };
    static PAINT_ERRORS: Cell<u32> = const { Cell::new(0) };
    /// Toạ độ (x, y) trong taskbar lúc gắn gần nhất — đổi (vd đổi kiểu căn taskbar) thì gắn lại.
    static LAST_POS: Cell<(i32, i32)> = const { Cell::new((0, 0)) };
    static TASKBAR_CREATED: Cell<u32> = const { Cell::new(0) };
    /// Watcher của chính luồng này; khác `WATCHER` nghĩa là luồng này đang dừng (đã có luồng mới).
    static OWN_WATCHER: Cell<isize> = const { Cell::new(0) };
}

/// Ghi kích thước dùng chung, chỉ khi luồng này còn là luồng thanh đang chạy.
fn publish_layout(layout: Option<Layout>) {
    let own = OWN_WATCHER.get();
    // Kiểm tra phiên bên trong khoá: phiên cũ không thể ghi đè kích thước của phiên mới.
    let mut slot = LAYOUT.lock().unwrap_or_else(|e| e.into_inner());
    if own != 0 && WATCHER.load(Ordering::SeqCst) == own {
        *slot = layout.map(|l| (own, l));
    }
}

fn hwnd(v: isize) -> HWND {
    HWND(v as *mut c_void)
}

pub fn on_click(handler: impl Fn(usize) + Send + Sync + 'static) {
    let _ = ON_CLICK.set(Box::new(handler));
}

pub fn on_failure(handler: impl Fn(String) + Send + Sync + 'static) {
    let _ = ON_FAILURE.set(Box::new(handler));
}

/// Kích thước để vẽ khung tiếp theo; None khi thanh chưa gắn được.
pub fn layout() -> Option<Layout> {
    let current = WATCHER.load(Ordering::SeqCst);
    match *LAYOUT.lock().unwrap_or_else(|e| e.into_inner()) {
        Some((owner, l)) if owner == current && current != 0 => Some(l),
        _ => None, // chưa gắn, hoặc kích thước của phiên cũ
    }
}

/// Bật thanh (gọi từ luồng nào cũng được). Đang chạy thì không làm gì.
pub fn start() {
    WANTED.store(true, Ordering::SeqCst);
    if WATCHER.load(Ordering::SeqCst) != 0 {
        return;
    }
    let spawned = std::thread::Builder::new().name("taskbar-band".into()).spawn(|| unsafe { run() });
    if let Err(e) = spawned {
        fail(format!("không tạo được luồng thanh taskbar: {e}"));
    }
}

/// Tắt thanh và kết thúc luồng của nó.
pub fn stop() {
    WANTED.store(false, Ordering::SeqCst);
    let w = WATCHER.swap(0, Ordering::SeqCst);
    if w != 0 {
        unsafe {
            let _ = PostMessageW(Some(hwnd(w)), WM_BAND_STOP, WPARAM(0), LPARAM(0));
        }
    }
}

/// Gửi khung hình mới (ảnh của `band_render::render` với đúng `layout`).
pub fn update(layout: Layout, pixels: Vec<u8>) {
    let w = WATCHER.load(Ordering::SeqCst);
    if w == 0 {
        return;
    }
    *FRAME.lock().unwrap_or_else(|e| e.into_inner()) = Some((layout, pixels));
    unsafe {
        let _ = PostMessageW(Some(hwnd(w)), WM_BAND_PAINT, WPARAM(0), LPARAM(0));
    }
}

/// Phiên hiện tại thất bại → dừng nó và báo app dùng nút taskbar.
/// Gọi từ một phiên CŨ (đã bị tắt hoặc thay) thì chỉ dừng chính phiên đó, không đụng phiên mới.
fn fail(reason: String) {
    let own = OWN_WATCHER.get();
    let is_current = if own != 0 {
        unsafe {
            let _ = PostMessageW(Some(hwnd(own)), WM_BAND_STOP, WPARAM(0), LPARAM(0));
        }
        WATCHER.compare_exchange(own, 0, Ordering::SeqCst, Ordering::SeqCst).is_ok()
    } else {
        // Lỗi trước khi phiên có watcher (tạo luồng / cửa sổ theo dõi): chỉ báo nếu vẫn đang muốn bật.
        WANTED.load(Ordering::SeqCst) && WATCHER.load(Ordering::SeqCst) == 0
    };
    if !is_current {
        return;
    }
    eprintln!("Thanh taskbar: {reason} → chuyển sang nút taskbar");
    if let Some(handler) = ON_FAILURE.get() {
        handler(reason);
    }
}

unsafe fn run() {
    unsafe {
        let Ok(module) = GetModuleHandleW(None) else { return fail("GetModuleHandleW lỗi".into()) };
        let hinst: HINSTANCE = module.into();
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: hinst,
            lpszClassName: CLASS,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            ..Default::default()
        };
        RegisterClassW(&wc); // lỗi "đã đăng ký" (lần bật thứ hai) không sao
        TASKBAR_CREATED.set(RegisterWindowMessageW(w!("TaskbarCreated")));
        let watcher = match CreateWindowExW(WS_EX_TOOLWINDOW, CLASS, w!(""), WS_POPUP, 0, 0, 0, 0, None, None, Some(hinst), None) {
            Ok(h) => h,
            Err(e) => return fail(format!("không tạo được cửa sổ theo dõi: {e}")),
        };
        if WATCHER.compare_exchange(0, watcher.0 as isize, Ordering::SeqCst, Ordering::SeqCst).is_err() {
            // Một luồng khác vừa bật trước: để luồng đó làm.
            let _ = DestroyWindow(watcher);
            return;
        }
        OWN_WATCHER.set(watcher.0 as isize);
        if !WANTED.load(Ordering::SeqCst) {
            // stop() chạy trước khi phiên này kịp nhận watcher: thoát luôn, không gắn thanh.
            let _ = WATCHER.compare_exchange(watcher.0 as isize, 0, Ordering::SeqCst, Ordering::SeqCst);
            let _ = DestroyWindow(watcher);
            return;
        }
        SetTimer(Some(watcher), TIMER_HEALTH, HEALTH_MS, None);
        attach(hinst);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

fn taskbar() -> Option<HWND> {
    unsafe { FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()).ok() }
}

/// Taskbar có đang căn trái không (Settings → Taskbar behaviors → Alignment = Left).
/// Không có giá trị trong registry = mặc định của Windows 11 = căn giữa.
fn taskbar_left_aligned() -> bool {
    let mut value: u32 = 1;
    let mut size = size_of::<u32>() as u32;
    let err = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced"),
            w!("TaskbarAl"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut value as *mut u32 as *mut c_void),
            Some(&mut size),
        )
    };
    err == ERROR_SUCCESS && value == 0
}

/// Vị trí và kích thước thanh mong muốn trong taskbar `tb`: (layout, x, y) theo toạ độ của taskbar.
/// Taskbar căn giữa → mép trái (chỗ trống). Căn trái → mép trái là nút Start, nên đặt sát bên
/// trái khay hệ thống.
unsafe fn placement(tb: HWND) -> (Layout, i32, i32) {
    unsafe {
        let dpi = GetDpiForWindow(tb).max(96);
        let mut r = RECT::default();
        let _ = GetWindowRect(tb, &mut r);
        let tb_h = r.bottom - r.top;
        let layout = Layout::for_taskbar(dpi, tb_h);
        let margin = (8 * dpi as i32) / 96;
        let mut x = margin;
        if taskbar_left_aligned()
            && let Ok(tray) = FindWindowExW(Some(tb), None, w!("TrayNotifyWnd"), PCWSTR::null())
        {
            let mut t = RECT::default();
            if GetWindowRect(tray, &mut t).is_ok() {
                x = (t.left - r.left - layout.width() - margin).max(margin);
            }
        }
        (layout, x, (tb_h - layout.height()) / 2)
    }
}

/// Tạo (nếu cần) và gắn thanh vào taskbar hiện tại. Chỉ chạy trên luồng thanh.
unsafe fn attach(hinst: HINSTANCE) {
    unsafe {
        let Some(tb) = taskbar() else { return }; // taskbar chưa có: bộ hẹn giờ sẽ thử lại
        let (layout, x, y) = placement(tb);
        LAST_POS.set((x, y));
        let mut band = hwnd(BAND.get());
        if BAND.get() == 0 || !IsWindow(Some(band)).as_bool() {
            let ex = WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
            band = match CreateWindowExW(ex, CLASS, w!("System Monitor"), WS_POPUP, 0, 0, layout.width(), layout.height(), None, None, Some(hinst), None) {
                Ok(h) => h,
                Err(e) => return fail(format!("không tạo được cửa sổ thanh: {e}")),
            };
            BAND.set(band.0 as isize);
            let _ = SetWindowLongPtrW(band, GWL_STYLE, (WS_CHILD | WS_CLIPSIBLINGS).0 as isize);
        }
        if let Err(e) = SetParent(band, Some(tb)) {
            return fail(format!("không gắn được vào taskbar: {e}"));
        }
        let _ = SetWindowPos(band, Some(HWND_TOP), x, y, layout.width(), layout.height(), SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_FRAMECHANGED);
        TASKBAR.set(tb.0 as isize);
        CURRENT.set(Some(layout));
        VERIFIED.set(false);
        HIDDEN_FRAMES.set(0);
        publish_layout(Some(layout));
    }
}

/// Kiểm tra định kỳ: taskbar đổi (Explorer khởi động lại), thanh mất, DPI hoặc chiều cao đổi → gắn lại.
unsafe fn health(hinst: HINSTANCE) {
    unsafe {
        let Some(tb) = taskbar() else { return };
        let band = hwnd(BAND.get());
        let lost = BAND.get() == 0 || !IsWindow(Some(band)).as_bool() || GetParent(band).ok() != Some(tb);
        let (layout, x, y) = placement(tb);
        if lost || CURRENT.get() != Some(layout) || LAST_POS.get() != (x, y) {
            attach(hinst);
        } else {
            // Giao diện taskbar có thể được tạo/đưa lên sau khi gắn: đưa thanh lên trên lại và kiểm tra lại.
            let _ = SetWindowPos(band, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            VERIFIED.set(false);
        }
    }
}

unsafe fn paint() {
    let Some((layout, pixels)) = FRAME.lock().unwrap_or_else(|e| e.into_inner()).take() else { return };
    if CURRENT.get() != Some(layout) || BAND.get() == 0 || pixels.len() != (layout.width() * layout.height() * 4) as usize {
        return; // khung vẽ theo kích thước cũ; khung sau sẽ đúng
    }
    let band = hwnd(BAND.get());
    unsafe {
        let screen = GetDC(None);
        let mem = CreateCompatibleDC(Some(screen));
        let mut bmi = BITMAPINFO::default();
        bmi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = layout.width();
        bmi.bmiHeader.biHeight = -layout.height();
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        let mut bits: *mut c_void = std::ptr::null_mut();
        let mut result = Err(windows::core::Error::from(E_FAIL));
        if let Ok(bmp) = CreateDIBSection(Some(mem), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) {
            if !bits.is_null() {
                std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits as *mut u8, pixels.len());
                let old = SelectObject(mem, bmp.into());
                let size = SIZE { cx: layout.width(), cy: layout.height() };
                let src = POINT::default();
                let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
                result = UpdateLayeredWindow(band, Some(screen), None, Some(&size), Some(mem), Some(&src), COLORREF(0), Some(&blend), ULW_ALPHA);
                SelectObject(mem, old);
            }
            let _ = DeleteObject(bmp.into());
        }
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
        if let Err(e) = result {
            PAINT_ERRORS.set(PAINT_ERRORS.get() + 1);
            if PAINT_ERRORS.get() >= MAX_PAINT_ERRORS {
                fail(format!("không vẽ được thanh: {e}"));
            }
            return;
        }
        PAINT_ERRORS.set(0);
        verify(band, &layout);
    }
}

/// Sau lần vẽ đầu: thanh phải là cửa sổ trên cùng tại thẻ đầu tiên. Nếu điểm đó đang thuộc chính
/// taskbar (nghĩa là giao diện taskbar đè lên thanh) quá vài khung liền → thất bại.
/// Nếu điểm đó thuộc một app khác (vd app toàn màn hình) thì chưa kết luận được, chờ khung sau.
unsafe fn verify(band: HWND, layout: &Layout) {
    if VERIFIED.get() {
        return;
    }
    unsafe {
        let mut r = RECT::default();
        let _ = GetWindowRect(band, &mut r);
        let top = WindowFromPoint(POINT { x: r.left + layout.card_w / 2, y: r.top + layout.height() / 2 });
        if top == band {
            VERIFIED.set(true);
            HIDDEN_FRAMES.set(0);
        } else if GetAncestor(top, GA_ROOT) == hwnd(TASKBAR.get()) {
            // Bị che: đưa lên lại ngay, lần vẽ sau kiểm tra lại. Chỉ thất bại khi đưa lên rồi
            // mà vẫn bị che nhiều lần liền.
            HIDDEN_FRAMES.set(HIDDEN_FRAMES.get() + 1);
            if HIDDEN_FRAMES.get() >= MAX_HIDDEN_FRAMES {
                fail("giao diện taskbar đang che thanh".into());
            } else {
                let _ = SetWindowPos(band, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            }
        } else {
            HIDDEN_FRAMES.set(0); // app khác đang phủ lên: chưa kết luận, đếm lại từ đầu
        }
    }
}

unsafe extern "system" fn wndproc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        let hinst: HINSTANCE = GetModuleHandleW(None).map(Into::into).unwrap_or_default();
        if msg != 0 && msg == TASKBAR_CREATED.get() {
            attach(hinst);
            return LRESULT(0);
        }
        match msg {
            WM_TIMER if wp.0 == TIMER_HEALTH => {
                health(hinst);
                LRESULT(0)
            }
            WM_BAND_PAINT => {
                paint();
                LRESULT(0)
            }
            WM_BAND_STOP => {
                let band = BAND.replace(0);
                if band != 0 {
                    let _ = DestroyWindow(hwnd(band));
                }
                let _ = KillTimer(Some(h), TIMER_HEALTH);
                let _ = DestroyWindow(h);
                PostQuitMessage(0);
                LRESULT(0)
            }
            WM_LBUTTONUP if h.0 as isize == BAND.get() => {
                let x = (lp.0 & 0xFFFF) as i16 as i32;
                if let Some(card) = CURRENT.get().and_then(|l| l.card_at(x)) {
                    // Xử lý ở vòng lặp ngoài cùng, không lồng vào thông điệp chuột.
                    let _ = PostMessageW(Some(h), WM_BAND_CLICKED, WPARAM(card), LPARAM(0));
                }
                LRESULT(0)
            }
            WM_BAND_CLICKED => {
                if let Some(handler) = ON_CLICK.get() {
                    handler(wp.0);
                }
                LRESULT(0)
            }
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            WM_NCDESTROY => {
                // Explorer tắt → thanh (cửa sổ con của taskbar) bị hủy theo; bộ hẹn giờ / TaskbarCreated sẽ gắn lại.
                if h.0 as isize == BAND.get() {
                    BAND.set(0);
                    CURRENT.set(None);
                    publish_layout(None);
                }
                let _ = WATCHER.compare_exchange(h.0 as isize, 0, Ordering::SeqCst, Ordering::SeqCst);
                DefWindowProcW(h, msg, wp, lp)
            }
            _ => DefWindowProcW(h, msg, wp, lp),
        }
    }
}
