const BYTE_UNITS = ["B", "KB", "MB", "GB", "TB"];
const BIT_UNITS = ["bps", "Kbps", "Mbps", "Gbps"];

function scale(value: number, base: number, units: string[], digits: number): string {
  let v = Math.max(0, value);
  let i = 0;
  while (v >= base && i < units.length - 1) {
    v /= base;
    i++;
  }
  return `${v.toFixed(i === 0 ? 0 : digits)} ${units[i]}`;
}

/** Dung lượng theo hệ 1024 (giống Explorer / Finder hiển thị). */
export function formatBytes(bytes: number, digits = 1): string {
  return scale(bytes, 1024, BYTE_UNITS, digits);
}

/** Tốc độ đọc/ghi ổ đĩa. */
export function formatByteRate(bytesPerSec: number): string {
  return `${formatBytes(bytesPerSec)}/s`;
}

/** Tốc độ mạng theo bit/giây hệ 1000 (cùng đơn vị nhà mạng và Task Manager dùng). */
export function formatBitRate(bytesPerSec: number): string {
  return scale(bytesPerSec * 8, 1000, BIT_UNITS, 1);
}

export function formatCelsius(celsius: number): string {
  return `${celsius.toFixed(0)}°C`;
}

export function percentOf(used: number, total: number): number {
  return total > 0 ? Math.min(100, Math.max(0, (used / total) * 100)) : 0;
}
