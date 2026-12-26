//! Lấy số liệu hệ thống. Định dạng gửi lên giao diện phải khớp `src/types.ts`.

use crate::temperature::Temperatures;
use serde::Serialize;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use sysinfo::{DiskUsage, Disks, Networks, System};

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Metrics {
    pub timestamp: u64,
    pub cpu: CpuMetrics,
    pub memory: MemoryMetrics,
    pub disks: Vec<DiskInfo>,
    pub disk_io: Option<DiskIo>,
    pub network: NetworkMetrics,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct CpuMetrics {
    pub usage_percent: f32,
    pub per_core: Vec<f32>,
    pub temperature_celsius: Option<f32>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct MemoryMetrics {
    pub used_bytes: u64,
    pub total_bytes: u64,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct DiskInfo {
    pub name: String,
    pub mount: String,
    pub total_bytes: u64,
    pub available_bytes: u64,
    pub temperature_celsius: Option<f32>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct DiskIo {
    pub read_bytes_per_sec: f64,
    pub write_bytes_per_sec: f64,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct NetworkMetrics {
    pub rx_bytes_per_sec: f64,
    pub tx_bytes_per_sec: f64,
}

/// Giữ trạng thái giữa hai lần lấy mẫu: CPU, đọc/ghi ổ đĩa và mạng đều tính theo chênh lệch.
pub struct Sampler {
    sys: System,
    disks: Disks,
    networks: Networks,
    /// Ổ đã có ở lần lấy mẫu trước; ổ mới cắm vào chưa được tính đọc/ghi ở mẫu đầu tiên của nó.
    known_mounts: HashSet<PathBuf>,
    temperatures: Temperatures,
    last: Instant,
}

/// Byte trong một khoảng thời gian → byte/giây.
fn per_second(bytes: u64, secs: f64) -> f64 {
    if secs > 0.0 { bytes as f64 / secs } else { 0.0 }
}

fn mounts(disks: &Disks) -> HashSet<PathBuf> {
    disks.iter().map(|d| d.mount_point().to_path_buf()).collect()
}

/// Tổng byte đọc/ghi kể từ lần làm mới trước.
/// None khi không ổ nào có bộ đếm (hệ điều hành không cung cấp) → giao diện ẩn dòng đọc/ghi.
fn sum_disk_io<'a>(
    disks: impl Iterator<Item = (&'a Path, DiskUsage)>,
    known_mounts: &HashSet<PathBuf>,
) -> Option<(u64, u64)> {
    let mut supported = false;
    let (mut read, mut written) = (0u64, 0u64);
    for (mount, u) in disks {
        supported |= u.total_read_bytes > 0 || u.total_written_bytes > 0;
        // Ổ vừa xuất hiện có bộ đếm cũ = 0, chênh lệch đầu tiên là tổng từ lúc gắn ổ → bỏ qua.
        if known_mounts.contains(mount) {
            read += u.read_bytes;
            written += u.written_bytes;
        }
    }
    supported.then_some((read, written))
}

impl Sampler {
    pub fn new() -> Result<Self, sysinfo::Error> {
        let mut sys = System::new()?;
        sys.refresh_cpu_usage();
        let mut disks = Disks::new_with_refreshed_list()?;
        // Lần làm mới đầu tiên lấy chênh lệch so với 0 (= tổng từ lúc bật máy).
        // Làm mới thêm một lần để mẫu đầu tiên gửi lên không bị nhảy vọt giả.
        disks.refresh(true);
        let networks = Networks::new_with_refreshed_list()?;
        let known_mounts = mounts(&disks);
        Ok(Self { sys, disks, networks, known_mounts, temperatures: Temperatures::start(), last: Instant::now() })
    }

    /// Gọi cách nhau ít nhất `sysinfo::MINIMUM_CPU_UPDATE_INTERVAL` để % CPU có nghĩa.
    pub fn sample(&mut self) -> Metrics {
        let now = Instant::now();
        let secs = now.duration_since(self.last).as_secs_f64();
        self.last = now;

        self.sys.refresh_cpu_usage();
        self.sys.refresh_memory();
        self.disks.refresh(true);
        self.networks.refresh(true);

        let disk_io = sum_disk_io(
            self.disks.iter().map(|d| (d.mount_point(), d.usage())),
            &self.known_mounts,
        );
        self.known_mounts = mounts(&self.disks);
        let (cpu_temperature, disk_temperatures) = self.temperatures.latest(self.known_mounts.iter().cloned().collect());

        // Bỏ card không có địa chỉ MAC (loopback, VPN tunnel) để không đếm trùng lưu lượng.
        let (rx, tx) = self
            .networks
            .iter()
            .filter(|(_, n)| !n.mac_address().is_unspecified())
            .fold((0u64, 0u64), |(r, t), (_, n)| (r + n.received(), t + n.transmitted()));

        Metrics {
            timestamp: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0),
            cpu: CpuMetrics {
                usage_percent: self.sys.global_cpu_usage(),
                per_core: self.sys.cpus().iter().map(|c| c.usage()).collect(),
                temperature_celsius: cpu_temperature,
            },
            memory: MemoryMetrics {
                used_bytes: self.sys.used_memory(),
                total_bytes: self.sys.total_memory(),
            },
            disks: self
                .disks
                .iter()
                .map(|d| DiskInfo {
                    name: d.name().to_string_lossy().into_owned(),
                    mount: d.mount_point().to_string_lossy().into_owned(),
                    total_bytes: d.total_space(),
                    available_bytes: d.available_space(),
                    temperature_celsius: disk_temperatures.get(d.mount_point()).copied(),
                })
                .collect(),
            disk_io: disk_io.map(|(read, written)| DiskIo {
                read_bytes_per_sec: per_second(read, secs),
                write_bytes_per_sec: per_second(written, secs),
            }),
            network: NetworkMetrics {
                rx_bytes_per_sec: per_second(rx, secs),
                tx_bytes_per_sec: per_second(tx, secs),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn per_second_divides_by_elapsed_time() {
        assert_eq!(per_second(1000, 2.0), 500.0);
        assert_eq!(per_second(0, 1.0), 0.0);
        assert_eq!(per_second(1000, 0.0), 0.0);
    }

    fn usage(read: u64, written: u64, total: u64) -> DiskUsage {
        DiskUsage { read_bytes: read, written_bytes: written, total_read_bytes: total, total_written_bytes: total }
    }

    #[test]
    fn disk_io_skips_newly_attached_disk() {
        let known: HashSet<PathBuf> = [PathBuf::from("C:\\")].into();
        let disks = [
            (Path::new("C:\\"), usage(100, 10, 1_000)),
            // USB vừa cắm: chênh lệch đầu tiên = toàn bộ bộ đếm, không được cộng vào.
            (Path::new("E:\\"), usage(9_000_000, 9_000_000, 9_000_000)),
        ];
        assert_eq!(sum_disk_io(disks.into_iter(), &known), Some((100, 10)));
    }

    #[test]
    fn disk_io_is_none_when_os_reports_no_counters() {
        let known: HashSet<PathBuf> = [PathBuf::from("C:\\")].into();
        let disks = [(Path::new("C:\\"), usage(0, 0, 0))];
        assert_eq!(sum_disk_io(disks.into_iter(), &known), None);
        assert_eq!(sum_disk_io(std::iter::empty(), &known), None);
    }

    #[test]
    fn serializes_with_frontend_field_names() {
        let m = Metrics {
            timestamp: 1,
            cpu: CpuMetrics { usage_percent: 1.0, per_core: vec![1.0], temperature_celsius: Some(1.0) },
            memory: MemoryMetrics { used_bytes: 1, total_bytes: 2 },
            disks: vec![DiskInfo { name: "a".into(), mount: "C:\\".into(), total_bytes: 2, available_bytes: 1, temperature_celsius: None }],
            disk_io: Some(DiskIo { read_bytes_per_sec: 1.0, write_bytes_per_sec: 1.0 }),
            network: NetworkMetrics { rx_bytes_per_sec: 1.0, tx_bytes_per_sec: 1.0 },
        };
        let json = serde_json::to_string(&m).unwrap();
        for key in [
            "\"timestamp\"", "\"usagePercent\"", "\"perCore\"", "\"usedBytes\"", "\"totalBytes\"",
            "\"availableBytes\"", "\"mount\"", "\"diskIo\"", "\"readBytesPerSec\"", "\"writeBytesPerSec\"",
            "\"rxBytesPerSec\"", "\"txBytesPerSec\"", "\"temperatureCelsius\":1.0", "\"temperatureCelsius\":null",
        ] {
            assert!(json.contains(key), "thiếu {key} trong {json}");
        }
    }

    /// Chạy trên máy thật: số liệu phải nằm trong khoảng hợp lý.
    #[test]
    fn real_sample_is_sane() {
        let mut s = Sampler::new().expect("khởi tạo sysinfo");
        std::thread::sleep(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL * 2);
        let m = s.sample();
        println!("{m:#?}");
        assert!((0.0..=100.0).contains(&m.cpu.usage_percent));
        assert!(!m.cpu.per_core.is_empty());
        assert!(m.memory.total_bytes > 0 && m.memory.used_bytes <= m.memory.total_bytes);
        assert!(!m.disks.is_empty());
        assert!(m.disks.iter().all(|d| d.available_bytes <= d.total_bytes));
        #[cfg(windows)]
        assert!(m.disk_io.is_some(), "Windows phải đọc được bộ đếm đọc/ghi ổ đĩa");
    }
}
