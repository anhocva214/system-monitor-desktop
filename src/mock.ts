import type { Metrics } from "./types";

// Nguồn dữ liệu giả, CHỈ dùng khi mở giao diện ngoài Tauri (npm run dev trên trình duyệt)
// để làm giao diện mà không cần phần lõi Rust.

const GB = 1024 ** 3;

function walk(prev: number, step: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, prev + (Math.random() - 0.5) * step));
}

export function createMockSource(): () => Metrics {
  let cores = Array.from({ length: 8 }, () => 20 + Math.random() * 30);
  let used = 9 * GB;
  let rx = 2_000_000;
  let tx = 300_000;
  let cpuTemp = 55;

  return () => {
    cores = cores.map((c) => walk(c, 25, 1, 100));
    used = walk(used, 0.4 * GB, 4 * GB, 15.5 * GB);
    rx = walk(rx, 3_000_000, 0, 12_000_000);
    tx = walk(tx, 600_000, 0, 3_000_000);
    cpuTemp = walk(cpuTemp, 8, 35, 98);
    return {
      timestamp: Date.now(),
      cpu: {
        usagePercent: cores.reduce((a, b) => a + b, 0) / cores.length,
        perCore: cores,
        temperatureCelsius: cpuTemp,
      },
      memory: { usedBytes: used, totalBytes: 16 * GB },
      disks: [
        { name: "Windows", mount: "C:\\", totalBytes: 476 * GB, availableBytes: 120 * GB, temperatureCelsius: 43 },
        { name: "Data", mount: "D:\\", totalBytes: 931 * GB, availableBytes: 610 * GB, temperatureCelsius: null },
      ],
      diskIo: { readBytesPerSec: Math.random() * 40_000_000, writeBytesPerSec: Math.random() * 10_000_000 },
      network: { rxBytesPerSec: rx, txBytesPerSec: tx },
    };
  };
}
