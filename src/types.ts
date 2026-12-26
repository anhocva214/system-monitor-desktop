// Gói số liệu phần lõi Rust gửi lên mỗi giây qua sự kiện "metrics".
// Phía Rust phải serialize đúng các tên trường này (serde rename_all = "camelCase").

export interface DiskInfo {
  name: string;
  mount: string;
  totalBytes: number;
  availableBytes: number;
  /** °C; null khi ổ không báo nhiệt độ. */
  temperatureCelsius: number | null;
}

export interface Metrics {
  /** Thời điểm lấy mẫu, mili giây kể từ epoch. */
  timestamp: number;
  cpu: {
    /** 0–100, trung bình mọi nhân. */
    usagePercent: number;
    /** 0–100 cho từng nhân logic. */
    perCore: number[];
    /** °C; null khi LibreHardwareMonitor không chạy hoặc chưa bật Remote Web Server. */
    temperatureCelsius: number | null;
  };
  memory: {
    usedBytes: number;
    totalBytes: number;
  };
  disks: DiskInfo[];
  /** null khi hệ điều hành / thư viện không cung cấp được. */
  diskIo: {
    readBytesPerSec: number;
    writeBytesPerSec: number;
  } | null;
  /** Tổng mọi card mạng. */
  network: {
    rxBytesPerSec: number;
    txBytesPerSec: number;
  };
}
