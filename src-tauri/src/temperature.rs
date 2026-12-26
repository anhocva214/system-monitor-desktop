//! Nhiệt độ CPU và ổ đĩa, đọc trên luồng riêng: ổ đang ngủ hoặc cổng không phản hồi không làm chậm bảng số liệu.
//!
//! - Ổ đĩa: hỏi thẳng Windows, không cần quyền admin.
//! - CPU: Windows không có API cho quyền thường ("thermal zone" của ACPI thường là số cố định), nên đọc từ
//!   trang dữ liệu của LibreHardwareMonitor nếu người dùng đang chạy nó. Không chạy thì không có số (None).

use serde_json::Value;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Cổng mặc định của LibreHardwareMonitor (Options → Remote Web Server).
const LHM_PORT: u16 = 8085;
const CPU_INTERVAL: Duration = Duration::from_secs(2);
const DISK_INTERVAL: Duration = Duration::from_secs(5);
/// Số cũ hơn mức này coi như không có, để bảng không đứng yên ở một nhiệt độ đã lỗi thời.
const MAX_AGE: Duration = Duration::from_secs(15);
const CONNECT_TIMEOUT: Duration = Duration::from_millis(300);
/// Hạn tổng cho cả phản hồi, không phải cho từng lần đọc.
const READ_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_RESPONSE: usize = 4 * 1024 * 1024;

#[derive(Default)]
struct State {
    /// Các ổ cần đọc, do bộ lấy mẫu cập nhật.
    mounts: Vec<PathBuf>,
    cpu: Option<(f32, Instant)>,
    disks: HashMap<PathBuf, (f32, Instant)>,
}

fn fresh(reading: Option<&(f32, Instant)>, now: Instant) -> Option<f32> {
    reading.filter(|(_, at)| now.saturating_duration_since(*at) <= MAX_AGE).map(|(t, _)| *t)
}

/// Loại số vô lý. Cảm biến không có số thường báo 0 (hoặc -32768 với ổ đĩa).
fn plausible(celsius: f32) -> Option<f32> {
    (celsius > 0.0 && celsius < 150.0).then_some(celsius)
}

/// Kết quả mới nhất của luồng đọc nhiệt độ. Luồng tự dừng khi `Temperatures` bị hủy.
pub struct Temperatures(Arc<Mutex<State>>);

impl Temperatures {
    pub fn start() -> Self {
        let state = Arc::new(Mutex::new(State::default()));
        let weak = Arc::downgrade(&state);
        let spawned = std::thread::Builder::new().name("temperature".into()).spawn(move || {
            let lhm = SocketAddr::from((Ipv4Addr::LOCALHOST, LHM_PORT));
            let mut last_disks: Option<Instant> = None;
            loop {
                let cpu = fetch_lhm(lhm).as_ref().and_then(cpu_temperature);
                let Some(state) = weak.upgrade() else { return };
                let mounts = {
                    let mut s = state.lock().unwrap_or_else(|e| e.into_inner());
                    s.cpu = cpu.map(|t| (t, Instant::now()));
                    s.mounts.clone()
                };
                if !mounts.is_empty() && last_disks.is_none_or(|t| t.elapsed() >= DISK_INTERVAL) {
                    last_disks = Some(Instant::now());
                    // Đọc xong mới khóa: ổ phản hồi chậm không được giữ khóa của bộ lấy mẫu.
                    let disks = mounts
                        .into_iter()
                        .filter_map(|m| disk_temperature(&m).map(|t| (m, (t, Instant::now()))))
                        .collect();
                    state.lock().unwrap_or_else(|e| e.into_inner()).disks = disks;
                }
                drop(state);
                std::thread::sleep(CPU_INTERVAL);
            }
        });
        if let Err(e) = spawned {
            eprintln!("Không tạo được luồng đọc nhiệt độ: {e}");
        }
        Self(state)
    }

    /// Báo các ổ đang có và lấy nhiệt độ gần nhất: (CPU, theo từng ổ).
    pub fn latest(&self, mounts: Vec<PathBuf>) -> (Option<f32>, HashMap<PathBuf, f32>) {
        let now = Instant::now();
        let mut s = self.0.lock().unwrap_or_else(|e| e.into_inner());
        s.mounts = mounts;
        let disks = s.disks.iter().filter_map(|(m, r)| fresh(Some(r), now).map(|t| (m.clone(), t))).collect();
        (fresh(s.cpu.as_ref(), now), disks)
    }
}

/// Tải data.json. None khi LibreHardwareMonitor không chạy, đòi mật khẩu, hoặc cổng thuộc chương trình khác.
fn fetch_lhm(addr: SocketAddr) -> Option<Value> {
    let mut stream = TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT).ok()?;
    stream.set_write_timeout(Some(READ_TIMEOUT)).ok()?;
    // Không gửi Accept-Encoding: máy chủ trả JSON không nén, kèm Content-Length.
    let request = format!("GET /data.json HTTP/1.1\r\nHost: localhost:{}\r\nConnection: close\r\n\r\n", addr.port());
    stream.write_all(request.as_bytes()).ok()?;
    let deadline = Instant::now() + READ_TIMEOUT;
    let mut response = Vec::new();
    let mut chunk = [0u8; 16 * 1024];
    while response.len() < MAX_RESPONSE {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return None;
        }
        stream.set_read_timeout(Some(left)).ok()?;
        match stream.read(&mut chunk).ok()? {
            0 => return parse_response(&response),
            n => response.extend_from_slice(&chunk[..n]),
        }
    }
    None
}

fn parse_response(response: &[u8]) -> Option<Value> {
    let split = response.windows(4).position(|w| w == b"\r\n\r\n")?;
    let status = response[..split].split(|b| *b == b'\r').next()?;
    if !status.starts_with(b"HTTP/1.") || !status.get(8..).is_some_and(|s| s.starts_with(b" 200")) {
        return None;
    }
    serde_json::from_slice(&response[split + 4..]).ok()
}

/// Cảm biến đại diện cho cả CPU (Intel, rồi AMD). Tên lấy từ mã nguồn LibreHardwareMonitor 0.9.6.
/// Không dùng "Core Max": khi driver ngừng đọc được, nó giữ số cũ thay vì để trống.
const CPU_SENSORS: [&str; 4] = ["CPU Package", "Core (Tctl/Tdie)", "Core (Tdie)", "Core (Tctl)"];

fn cpu_temperature(root: &Value) -> Option<f32> {
    let cpu = find_cpu(root)?;
    let mut sensors = Vec::new();
    collect_temperatures(cpu, &mut sensors);
    CPU_SENSORS
        .iter()
        .find_map(|name| sensors.iter().find(|(text, _)| text == name).and_then(|(_, t)| plausible(*t)))
}

fn children(node: &Value) -> impl Iterator<Item = &Value> {
    node["Children"].as_array().into_iter().flatten()
}

fn find_cpu(node: &Value) -> Option<&Value> {
    let id = node["HardwareId"].as_str().unwrap_or("");
    if id.starts_with("/intelcpu/") || id.starts_with("/amdcpu/") {
        return Some(node);
    }
    children(node).find_map(find_cpu)
}

fn collect_temperatures<'a>(node: &'a Value, out: &mut Vec<(&'a str, f32)>) {
    // RawValue luôn là °C; Value đổi theo đơn vị người dùng chọn (có thể là °F).
    if node["Type"] == "Temperature"
        && let (Some(name), Some(t)) = (node["Text"].as_str(), node["RawValue"].as_str().and_then(parse_celsius))
    {
        out.push((name, t));
    }
    for child in children(node) {
        collect_temperatures(child, out);
    }
}

/// "45.0 °C" hoặc "45,0 °C" (dấu thập phân theo ngôn ngữ của Windows). Cảm biến chưa có số: " °C".
fn parse_celsius(text: &str) -> Option<f32> {
    text.strip_suffix("°C")?.trim().replace(',', ".").parse().ok()
}

/// Nhiệt độ ổ vật lý chứa phân vùng này. None khi ổ hoặc driver không cung cấp.
#[cfg(windows)]
fn disk_temperature(mount: &Path) -> Option<f32> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::Storage::FileSystem::{CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING};
    use windows::Win32::System::IO::DeviceIoControl;
    use windows::Win32::System::Ioctl::*;
    use windows::core::HSTRING;

    let device = HSTRING::from(volume_device(mount)?);
    let query = STORAGE_PROPERTY_QUERY {
        PropertyId: StorageDeviceTemperatureProperty,
        QueryType: PropertyStandardQuery,
        ..Default::default()
    };
    // Ổ nhiều cảm biến trả nhiều phần tử nối tiếp; u64 để bộ đệm đủ căn chỉnh cho cấu trúc.
    let mut buffer = [0u64; 128];
    let mut returned = 0u32;
    // Quyền truy cập 0: chỉ hỏi thông tin thiết bị nên không cần admin.
    let result = unsafe {
        let handle = CreateFileW(&device, 0, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None).ok()?;
        let result = DeviceIoControl(
            handle,
            IOCTL_STORAGE_QUERY_PROPERTY,
            Some((&raw const query).cast()),
            size_of::<STORAGE_PROPERTY_QUERY>() as u32,
            Some(buffer.as_mut_ptr().cast()),
            size_of_val(&buffer) as u32,
            Some(&mut returned),
            None,
        );
        let _ = CloseHandle(handle);
        result
    };
    result.ok()?;
    if (returned as usize) < size_of::<STORAGE_TEMPERATURE_DATA_DESCRIPTOR>() {
        return None;
    }
    // An toàn: bộ đệm đủ lớn, đủ căn chỉnh và Windows đã ghi trọn cấu trúc (kiểm tra ngay trên).
    let data = unsafe { &*buffer.as_ptr().cast::<STORAGE_TEMPERATURE_DATA_DESCRIPTOR>() };
    if data.InfoCount == 0 {
        return None;
    }
    // Phần tử đầu là nhiệt độ chung của ổ; các phần tử sau là từng cảm biến riêng.
    plausible(f32::from(data.TemperatureInfo[0].Temperature))
}

#[cfg(not(windows))]
fn disk_temperature(_mount: &Path) -> Option<f32> {
    None
}

/// "C:\" → "\\.\C:". Phân vùng gắn vào thư mục (không có ký tự ổ) thì bỏ qua.
#[cfg_attr(not(windows), allow(dead_code))]
fn volume_device(mount: &Path) -> Option<String> {
    let mount = mount.to_str()?;
    let letter = mount.strip_suffix(":\\")?;
    (letter.len() == 1 && letter.as_bytes()[0].is_ascii_alphabetic()).then(|| format!("\\\\.\\{letter}:"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::net::TcpListener;

    fn sensor(text: &str, kind: &str, raw: &str) -> Value {
        json!({ "Text": text, "Type": kind, "Value": "113.0 °F", "RawValue": raw, "Children": [] })
    }

    /// Cùng cấu trúc với GenerateJsonForNode của LibreHardwareMonitor 0.9.6.
    fn tree(hardware_id: &str, sensors: Vec<Value>) -> Value {
        json!({ "Text": "Sensor", "Children": [{ "Text": "PC", "Children": [
            { "Text": "SSD", "HardwareId": "/nvme/0", "Children": [sensor("CPU Package", "Temperature", "99.0 °C")] },
            { "Text": "CPU", "HardwareId": hardware_id, "Children": [
                { "Text": "Temperatures", "Children": sensors },
                { "Text": "Powers", "Children": [sensor("CPU Package", "Power", "20.0 W")] },
            ] },
        ] }] })
    }

    #[test]
    fn reads_package_temperature_of_the_cpu_only() {
        let sensors = vec![
            sensor("Core Max", "Temperature", "70.0 °C"),
            sensor("P-Core #1 Distance to TjMax", "Temperature", "55.0 °C"),
            sensor("CPU Package", "Temperature", "45.5 °C"),
        ];
        assert_eq!(cpu_temperature(&tree("/intelcpu/0", sensors)), Some(45.5));
        let amd = vec![sensor("Core (Tctl/Tdie)", "Temperature", "61,3 °C")];
        assert_eq!(cpu_temperature(&tree("/amdcpu/0", amd)), Some(61.3));
    }

    #[test]
    fn missing_or_zero_cpu_reading_is_none() {
        for raw in [" °C", "0.0 °C", "NaN °C", "abc", ""] {
            let t = tree("/intelcpu/0", vec![sensor("CPU Package", "Temperature", raw)]);
            assert_eq!(cpu_temperature(&t), None, "RawValue = {raw:?}");
        }
        assert_eq!(cpu_temperature(&tree("/gpu-intel/0", vec![sensor("CPU Package", "Temperature", "45.0 °C")])), None);
        assert_eq!(cpu_temperature(&json!([1, "x"])), None);
    }

    /// Driver ngừng đọc được: LibreHardwareMonitor xóa số của "CPU Package" nhưng "Core Max" giữ số cũ mãi mãi.
    #[test]
    fn frozen_core_max_is_not_used_when_package_has_no_value() {
        let sensors = vec![sensor("Core Max", "Temperature", "70.0 °C"), sensor("CPU Package", "Temperature", " °C")];
        assert_eq!(cpu_temperature(&tree("/intelcpu/0", sensors)), None);
    }

    /// Chương trình lạ ở cổng này nhỏ giọt dữ liệu không được giữ luồng đọc nhiệt độ mãi.
    #[test]
    fn slow_server_is_cut_off_at_the_deadline() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let end = Instant::now() + READ_TIMEOUT * 3;
            while Instant::now() < end && s.write_all(b"x").is_ok() {
                std::thread::sleep(Duration::from_millis(50));
            }
        });
        let start = Instant::now();
        assert_eq!(fetch_lhm(addr), None);
        assert!(start.elapsed() < READ_TIMEOUT * 2, "mất {:?}", start.elapsed());
    }

    /// Máy chủ một lần trả lời, trên cổng tự do của máy.
    fn serve_once(response: String) -> SocketAddr {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            while !request.ends_with(b"\r\n\r\n") {
                let mut byte = [0];
                s.read_exact(&mut byte).unwrap();
                request.push(byte[0]);
            }
            assert!(request.starts_with(b"GET /data.json HTTP/1.1\r\n"));
            s.write_all(response.as_bytes()).unwrap();
        });
        addr
    }

    #[test]
    fn fetches_json_over_http() {
        let body = tree("/intelcpu/0", vec![sensor("CPU Package", "Temperature", "45.0 °C")]).to_string();
        let addr = serve_once(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}", body.len()));
        assert_eq!(fetch_lhm(addr).as_ref().and_then(cpu_temperature), Some(45.0));
    }

    #[test]
    fn rejects_error_status_and_foreign_servers() {
        for r in ["HTTP/1.1 401 Unauthorized\r\n\r\n{}", "HTTP/1.1 200 OK\r\n\r\n<html>", "HTTP/1.", "HTTP/1.\r\n\r\n{}", "SSH-2.0-x\r\n\r\n{}", "\r\n\r\n{}", ""] {
            assert_eq!(parse_response(r.as_bytes()), None, "{r:?}");
        }
        assert_eq!(fetch_lhm(serve_once("HTTP/1.1 401 Unauthorized\r\n\r\n".into())), None);
    }

    #[test]
    fn old_and_implausible_readings_are_dropped() {
        let at = Instant::now();
        assert_eq!(fresh(Some(&(40.0, at)), at + MAX_AGE), Some(40.0));
        assert_eq!(fresh(Some(&(40.0, at)), at + MAX_AGE + Duration::from_millis(1)), None);
        assert_eq!(fresh(None, at), None);
        for t in [0.0, -32768.0, 150.0, f32::NAN] {
            assert_eq!(plausible(t), None, "{t}");
        }
        assert_eq!(plausible(43.0), Some(43.0));
    }

    #[test]
    fn only_drive_letters_become_devices() {
        assert_eq!(volume_device(Path::new("C:\\")).as_deref(), Some("\\\\.\\C:"));
        for m in ["C:\\mnt\\data\\", "/", "", ":\\", "é:\\"] {
            assert_eq!(volume_device(Path::new(m)), None, "{m:?}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn unknown_volume_has_no_temperature() {
        assert_eq!(disk_temperature(Path::new("C:\\khong-co\\")), None);
    }
}
