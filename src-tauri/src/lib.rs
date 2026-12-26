#[cfg(windows)]
mod band_render;
#[cfg(windows)]
mod gdi_text;
mod metrics;
mod settings;
#[cfg(windows)]
mod taskbar;
#[cfg(windows)]
mod taskbar_band;
mod temperature;
mod tray_icon;

use settings::Settings;
use std::sync::Mutex;
#[cfg(windows)]
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tauri::image::Image;
use tauri::menu::{CheckMenuItem, IsMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Emitter, LogicalSize, Manager, RunEvent, WebviewWindowBuilder, WindowEvent, Wry};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt};
use tauri_plugin_window_state::StateFlags;

/// Khoảng cách giữa hai lần lấy số liệu. Phải lớn hơn sysinfo::MINIMUM_CPU_UPDATE_INTERVAL (200 ms).
const SAMPLE_INTERVAL: Duration = Duration::from_secs(1);

/// Icon ứng dụng: chỉ hiện khi mọi icon số liệu ở khay đều tắt, để luôn còn chỗ mở menu.
const TRAY_MAIN: &str = "main";
const TRAY_CPU: &str = "tray-cpu";
const TRAY_MEMORY: &str = "tray-memory";
const TRAY_NETWORK: &str = "tray-network";

type SharedSettings = Mutex<Settings>;

/// Thanh taskbar gắn không được trong phiên này → dùng 3 nút thay (không ghi vào cài đặt).
#[cfg(windows)]
static BUTTONS_FALLBACK: AtomicBool = AtomicBool::new(false);

/// Có hiện 3 nút taskbar không: người dùng chọn nút, hoặc thanh gắn thất bại.
#[cfg(windows)]
fn buttons_wanted(s: &Settings) -> bool {
    s.taskbar_buttons || (s.taskbar_band && BUTTONS_FALLBACK.load(Ordering::SeqCst))
}

/// Lịch sử ngắn (0–1) cho đường sóng trên thanh taskbar.
#[derive(Default)]
#[cfg_attr(not(windows), allow(dead_code))]
struct History {
    cpu: Vec<f32>,
    net: Vec<f32>,
}

impl History {
    const LEN: usize = 30;

    fn push(&mut self, r: &[Readout; 3]) {
        for (v, x) in [(&mut self.cpu, r[0].fill), (&mut self.net, r[2].fill)] {
            v.push(x);
            if v.len() > Self::LEN {
                v.remove(0);
            }
        }
    }
}

/// Mục menu cần cập nhật từ chỗ khác ngoài trình xử lý menu (vd bấm nút taskbar).
struct MenuItems {
    show_widgets: CheckMenuItem<Wry>,
}

/// Kích thước icon (px) theo DPI màn hình chính, tính một lần lúc khởi động.
#[derive(Clone, Copy)]
struct IconSizes {
    tray: u32,
    #[cfg_attr(not(windows), allow(dead_code))]
    taskbar: u32,
}

fn current_settings(app: &AppHandle) -> Settings {
    *app.state::<SharedSettings>().lock().unwrap_or_else(|e| e.into_inner())
}

fn icon_sizes(app: &tauri::App) -> IconSizes {
    let scale = app.primary_monitor().ok().flatten().map(|m| m.scale_factor()).unwrap_or(1.0);
    IconSizes {
        tray: ((16.0 * scale).round() as u32).clamp(16, 64),
        #[cfg(windows)]
        taskbar: taskbar::icon_size(scale),
        #[cfg(not(windows))]
        taskbar: 0,
    }
}

/// Tạo các cửa sổ widget khai báo trong tauri.conf.json ("create": false).
/// Trên Windows không được gọi trong trình xử lý sự kiện (WebView2 deadlock) → gọi từ luồng riêng.
fn create_widgets(app: &AppHandle) {
    for cfg in &app.config().app.windows {
        // Đọc lại mỗi vòng: người dùng có thể đổi menu trong lúc các cửa sổ đang được tạo.
        let s = current_settings(app);
        if !s.show_widgets {
            break;
        }
        if app.get_webview_window(&cfg.label).is_some() {
            continue;
        }
        let built = WebviewWindowBuilder::from_config(app, cfg).and_then(|b| b.always_on_top(s.always_on_top).build());
        // Plugin window-state vừa khôi phục cả kích thước đã lưu; chỉ dùng vị trí của nó. Bản cũ lưu 0×0, mà
        // cửa sổ 0×0 thì WebView không vẽ nên giao diện không tự sửa được → luôn bắt đầu từ kích thước cấu hình.
        let sized = built.and_then(|w| w.set_size(LogicalSize::new(cfg.width, cfg.height)));
        if let Err(e) = sized {
            eprintln!("Không tạo được widget {}: {e}", cfg.label);
        }
    }
}

/// Hủy hẳn cửa sổ widget (không chỉ ẩn) để WebView2 giải phóng bộ nhớ. Không đụng nút taskbar
/// (nút taskbar là cửa sổ không có WebView, không nằm trong webview_windows()).
fn destroy_widgets(app: &AppHandle) {
    for w in app.webview_windows().into_values() {
        let _ = w.destroy();
    }
}

/// Bật/tắt widget desktop. Gọi khi đang giữ khóa cài đặt; luồng tạo widget sẽ chờ khóa được nhả.
fn set_show_widgets(app: &AppHandle, s: &mut Settings, on: bool) {
    s.show_widgets = on;
    if on {
        let app = app.clone();
        std::thread::spawn(move || create_widgets(&app));
    } else {
        destroy_widgets(app);
    }
}

fn apply_tray_visibility(app: &AppHandle, s: &Settings) {
    for (id, on) in [(TRAY_CPU, s.tray_cpu), (TRAY_MEMORY, s.tray_memory), (TRAY_NETWORK, s.tray_network)] {
        if let Some(t) = app.tray_by_id(id) {
            let _ = t.set_visible(on);
        }
    }
    if let Some(t) = app.tray_by_id(TRAY_MAIN) {
        let _ = t.set_visible(!s.any_metric_tray());
    }
}

/// Số liệu của một chỉ số, dùng chung cho icon khay và nút taskbar.
struct Readout {
    text: String,
    color: [u8; 3],
    fill: f32,
    title: String,
}

impl Readout {
    fn render(&self, size: u32) -> Vec<u8> {
        tray_icon::render(&tray_icon::Tile { text: &self.text, color: self.color, fill: self.fill }, size)
    }
}

/// [CPU, RAM, mạng]
fn readouts(m: &metrics::Metrics) -> [Readout; 3] {
    use tray_icon::*;
    let cpu = m.cpu.usage_percent;
    let (used, total) = (m.memory.used_bytes, m.memory.total_bytes);
    let mem = if total > 0 { used as f32 / total as f32 * 100.0 } else { 0.0 };
    let n = &m.network;
    [
        Readout {
            text: percent_text(cpu),
            color: level_color(cpu, BLUE),
            fill: cpu / 100.0,
            title: format!("CPU {cpu:.0}% · {} nhân", m.cpu.per_core.len()),
        },
        Readout {
            text: percent_text(mem),
            color: level_color(mem, PURPLE),
            fill: mem / 100.0,
            title: format!("RAM {mem:.0}% · {} / {}", format_gb(used), format_gb(total)),
        },
        Readout {
            text: rate_text(n.rx_bytes_per_sec),
            color: GREEN,
            fill: rate_fill(n.rx_bytes_per_sec),
            title: format!("Mạng ↓ {} · ↑ {}", format_bit_rate(n.rx_bytes_per_sec), format_bit_rate(n.tx_bytes_per_sec)),
        },
    ]
}

/// Vẽ lại icon khay, thanh taskbar và nút taskbar đang bật.
#[cfg_attr(not(windows), allow(unused_variables))]
fn update_indicators(app: &AppHandle, r: &[Readout; 3], history: &History, sizes: IconSizes) {
    let s = current_settings(app);
    for (id, on, readout) in [(TRAY_CPU, s.tray_cpu, &r[0]), (TRAY_MEMORY, s.tray_memory, &r[1]), (TRAY_NETWORK, s.tray_network, &r[2])] {
        if !on {
            continue;
        }
        if let Some(t) = app.tray_by_id(id) {
            let _ = t.set_icon(Some(Image::new_owned(readout.render(sizes.tray), sizes.tray, sizes.tray)));
            let _ = t.set_tooltip(Some(&readout.title));
        }
    }
    #[cfg(windows)]
    if s.taskbar_band
        && let Some(layout) = taskbar_band::layout()
    {
        use band_render::*;
        let cards = [
            Card { label: "CPU", value: &r[0].text, accent: level_accent(r[0].fill * 100.0, SKY), graph: Graph::Wave(&history.cpu) },
            Card { label: "RAM", value: &r[1].text, accent: level_accent(r[1].fill * 100.0, AMBER), graph: Graph::Blocks(r[1].fill) },
            Card { label: "NET", value: &r[2].text, accent: TEAL, graph: Graph::Arrows(&history.net) },
        ];
        taskbar_band::update(layout, render(&layout, &cards));
    }
    #[cfg(windows)]
    if buttons_wanted(&s) {
        for (label, readout) in taskbar::LABELS.into_iter().zip(r) {
            taskbar::update(app, label, readout.render(sizes.taskbar), sizes.taskbar, readout.title.clone());
        }
    }
}

/// Một luồng duy nhất lấy số liệu: phát sự kiện "metrics" cho widget, vẽ lại icon khay và nút taskbar.
fn start_sampler(app: AppHandle, sizes: IconSizes) {
    std::thread::Builder::new()
        .name("metrics-sampler".into())
        .spawn(move || {
            let mut sampler = match metrics::Sampler::new() {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("Không khởi tạo được bộ đọc số liệu: {e:?}");
                    return;
                }
            };
            let mut history = History::default();
            loop {
                std::thread::sleep(SAMPLE_INTERVAL);
                let m = sampler.sample();
                if let Err(e) = app.emit("metrics", &m) {
                    eprintln!("Không gửi được số liệu: {e}");
                }
                let r = readouts(&m);
                history.push(&r);
                update_indicators(&app, &r, &history, sizes);
            }
        })
        .expect("không tạo được luồng lấy số liệu");
}

/// Menu dùng chung cho mọi icon khay. Trình xử lý menu đăng ký MỘT lần cho cả app:
/// handler gắn vào từng icon khay nhận mọi sự kiện menu, gắn 4 lần sẽ chạy 4 lần.
fn build_tray(app: &tauri::App, s: Settings, sizes: IconSizes) -> tauri::Result<()> {
    let no_accel = None::<&str>;
    let show_widgets = CheckMenuItem::with_id(app, "show_widgets", "Hiện widget trên desktop", true, s.show_widgets, no_accel)?;
    let on_top = CheckMenuItem::with_id(app, "on_top", "Widget luôn nằm trên cùng", true, s.always_on_top, no_accel)?;
    #[cfg(windows)]
    let taskbar_band = CheckMenuItem::with_id(app, "taskbar_band", "Thanh số liệu trên taskbar", true, s.taskbar_band, no_accel)?;
    #[cfg(windows)]
    let taskbar_buttons = CheckMenuItem::with_id(app, "taskbar_buttons", "Nút số liệu trên taskbar", true, s.taskbar_buttons, no_accel)?;
    let tray_cpu = CheckMenuItem::with_id(app, "tray_cpu", "Icon CPU ở khay", true, s.tray_cpu, no_accel)?;
    let tray_memory = CheckMenuItem::with_id(app, "tray_memory", "Icon RAM ở khay", true, s.tray_memory, no_accel)?;
    let tray_network = CheckMenuItem::with_id(app, "tray_network", "Icon mạng ở khay", true, s.tray_network, no_accel)?;
    let autostart_on = app.autolaunch().is_enabled().unwrap_or(false);
    let autostart = CheckMenuItem::with_id(app, "autostart", "Khởi động cùng máy", true, autostart_on, no_accel)?;
    let quit = MenuItem::with_id(app, "quit", "Thoát", true, no_accel)?;
    let (sep1, sep2, sep3) = (
        PredefinedMenuItem::separator(app)?,
        PredefinedMenuItem::separator(app)?,
        PredefinedMenuItem::separator(app)?,
    );
    let mut items: Vec<&dyn IsMenuItem<Wry>> = vec![&show_widgets, &on_top, &sep1];
    #[cfg(windows)]
    items.extend([&taskbar_band as &dyn IsMenuItem<Wry>, &taskbar_buttons]);
    items.extend([&tray_cpu as &dyn IsMenuItem<Wry>, &tray_memory, &tray_network, &sep2, &autostart, &sep3, &quit]);
    let menu = Menu::with_items(app, &items)?;

    let app_icon = app
        .default_window_icon()
        .cloned()
        .ok_or_else(|| tauri::Error::AssetNotFound("icon mặc định".into()))?;
    TrayIconBuilder::with_id(TRAY_MAIN).icon(app_icon).tooltip("System Monitor").menu(&menu).build(app)?;
    for (id, color) in [(TRAY_CPU, tray_icon::BLUE), (TRAY_MEMORY, tray_icon::PURPLE), (TRAY_NETWORK, tray_icon::GREEN)] {
        let tile = tray_icon::Tile { text: "", color, fill: 0.0 };
        let placeholder = Image::new_owned(tray_icon::render(&tile, sizes.tray), sizes.tray, sizes.tray);
        TrayIconBuilder::with_id(id).icon(placeholder).tooltip("System Monitor").menu(&menu).build(app)?;
    }
    apply_tray_visibility(app.handle(), &s);
    app.manage(MenuItems { show_widgets: show_widgets.clone() });

    app.on_menu_event(move |app, event| {
        let checked = |item: &CheckMenuItem<_>| item.is_checked().unwrap_or(false);
        let state = app.state::<SharedSettings>();
        let mut s = state.lock().unwrap_or_else(|e| e.into_inner());
        // Mục có dấu tích tự đổi trạng thái trước khi gửi sự kiện; ở đây chỉ đọc và áp dụng.
        match event.id.as_ref() {
            "show_widgets" => set_show_widgets(app, &mut s, checked(&show_widgets)),
            "on_top" => {
                s.always_on_top = checked(&on_top);
                for w in app.webview_windows().values() {
                    let _ = w.set_always_on_top(s.always_on_top);
                }
            }
            // Thanh và nút loại trừ nhau: bật cái này thì tắt cái kia.
            #[cfg(windows)]
            "taskbar_band" => {
                s.taskbar_band = checked(&taskbar_band);
                BUTTONS_FALLBACK.store(false, Ordering::SeqCst);
                if s.taskbar_band {
                    s.taskbar_buttons = false;
                    let _ = taskbar_buttons.set_checked(false);
                    taskbar::destroy(app);
                    taskbar_band::start();
                } else {
                    taskbar_band::stop();
                    taskbar::destroy(app); // nút dự phòng (nếu đang hiện)
                }
            }
            #[cfg(windows)]
            "taskbar_buttons" => {
                s.taskbar_buttons = checked(&taskbar_buttons);
                if s.taskbar_buttons {
                    s.taskbar_band = false;
                    let _ = taskbar_band.set_checked(false);
                    taskbar_band::stop();
                    // Tạo cửa sổ ngoài trình xử lý sự kiện cho chắc (xem create_widgets).
                    let app = app.clone();
                    std::thread::spawn(move || create_taskbar_buttons(&app));
                } else {
                    taskbar::destroy(app);
                }
            }
            "tray_cpu" => s.tray_cpu = checked(&tray_cpu),
            "tray_memory" => s.tray_memory = checked(&tray_memory),
            "tray_network" => s.tray_network = checked(&tray_network),
            "autostart" => {
                let want = checked(&autostart);
                let result = if want { app.autolaunch().enable() } else { app.autolaunch().disable() };
                if let Err(e) = result {
                    eprintln!("Không đổi được chế độ khởi động cùng máy: {e}");
                    let _ = autostart.set_checked(!want);
                }
                return;
            }
            "quit" => {
                app.exit(0);
                return;
            }
            _ => return,
        }
        apply_tray_visibility(app, &s);
        settings::save(app, &s);
    });
    Ok(())
}

/// Tạo nút taskbar; dừng giữa chừng nếu người dùng đã tắt mục này trong lúc đang tạo.
#[cfg(windows)]
fn create_taskbar_buttons(app: &AppHandle) {
    taskbar::create(app, || buttons_wanted(&current_settings(app)));
}

/// Bấm nút số liệu trên taskbar: bật/tắt widget trên desktop.
#[cfg(windows)]
fn on_taskbar_button_clicked(app: &AppHandle) {
    let state = app.state::<SharedSettings>();
    let mut s = state.lock().unwrap_or_else(|e| e.into_inner());
    let on = !s.show_widgets;
    set_show_widgets(app, &mut s, on);
    if let Some(items) = app.try_state::<MenuItems>() {
        let _ = items.show_widgets.set_checked(on);
    }
    settings::save(app, &s);
}

fn on_window_event(window: &tauri::Window, event: &WindowEvent) {
    #[cfg(windows)]
    if taskbar::is_button(window.label()) {
        // Mục "Close window" ở menu chuột phải của nút: không cho nút biến mất.
        if let WindowEvent::CloseRequested { api, .. } = event {
            api.prevent_close();
        }
        return;
    }
    // Alt+F4 trên widget chỉ ẩn nó đi (tắt rồi bật lại "Hiện widget trên desktop" để hiện lại);
    // thoát app chỉ qua mục "Thoát" để không mất widget ngoài ý muốn.
    if let WindowEvent::CloseRequested { api, .. } = event {
        api.prevent_close();
        let _ = window.hide();
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let window_state = tauri_plugin_window_state::Builder::new().with_state_flags(StateFlags::POSITION | StateFlags::SIZE);
    // Nút taskbar luôn nằm ngoài màn hình: không lưu / khôi phục vị trí của chúng.
    #[cfg(windows)]
    let window_state = window_state.with_denylist(&taskbar::LABELS);

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_autostart::init(MacosLauncher::LaunchAgent, None))
        // Nhớ vị trí. Lưu kèm kích thước vì plugin cần nó để biết cửa sổ còn nằm trên màn hình nào: thiếu thì
        // bảng đặt sát mép trái/trên (góc cửa sổ nằm ngoài màn hình) bị coi là lạc và mất vị trí.
        // Kích thước thật vẫn do giao diện tự đặt theo nội dung.
        .plugin(window_state.build())
        .on_window_event(on_window_event)
        .setup(|app| {
            let s = settings::load(app.handle());
            app.manage::<SharedSettings>(Mutex::new(s));
            let sizes = icon_sizes(app);
            build_tray(app, s, sizes)?;
            create_widgets(app.handle());
            #[cfg(windows)]
            {
                let handle = app.handle().clone();
                taskbar::on_click(move |_| on_taskbar_button_clicked(&handle));
                // Hai hàm dưới chạy trên luồng của thanh: chuyển việc sang luồng khác, không làm ngay.
                let handle = app.handle().clone();
                taskbar_band::on_click(move |_| {
                    let app = handle.clone();
                    let _ = handle.run_on_main_thread(move || on_taskbar_button_clicked(&app));
                });
                let handle = app.handle().clone();
                taskbar_band::on_failure(move |_| {
                    // Có thể được gọi khi trình xử lý menu đang giữ khoá cài đặt (start() lỗi) →
                    // khoá trên luồng mới. Đổi cờ dự phòng dưới khoá để không lẫn với thao tác menu.
                    let app = handle.clone();
                    let spawned = std::thread::Builder::new().spawn(move || {
                        {
                            let state = app.state::<SharedSettings>();
                            let s = state.lock().unwrap_or_else(|e| e.into_inner());
                            if !s.taskbar_band {
                                return; // người dùng đã tắt thanh trong lúc đó
                            }
                            BUTTONS_FALLBACK.store(true, Ordering::SeqCst);
                        }
                        create_taskbar_buttons(&app);
                    });
                    if let Err(e) = spawned {
                        eprintln!("Không chuyển được sang nút taskbar: {e}");
                    }
                });
                if s.taskbar_band {
                    taskbar_band::start();
                } else if s.taskbar_buttons {
                    create_taskbar_buttons(app.handle());
                }
            }
            start_sampler(app.handle().clone(), sizes);
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building tauri application");

    app.run(|_app, event| {
        // Chế độ chỉ taskbar không có cửa sổ widget: không để Tauri tự thoát khi cửa sổ cuối bị hủy.
        // Thoát chủ động bằng app.exit() có mã thoát (code = Some) nên vẫn đi qua.
        if let RunEvent::ExitRequested { code: None, api, .. } = event {
            api.prevent_exit();
        }
    });
}
