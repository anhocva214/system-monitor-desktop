import { useId, type MouseEvent, type ReactNode } from "react";
import { isTauri } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import gaugeBezel from "../assets/hud/gauge-bezel.svg";
import gaugeInner from "../assets/hud/gauge-inner.svg";
import gaugeOuter from "../assets/hud/gauge-outer.svg";
import gaugeTicks from "../assets/hud/gauge-ticks.svg";
import gaugeTrack from "../assets/hud/gauge-track.svg";
import { formatCelsius } from "../format";

// Kích thước (px) theo thiết kế Figma "03 · Obsidian HUD / System Monitor".
const CHASSIS_WIDTH = 454;
const PANEL_WIDTH = 438;

const clampPercent = (p: number) => Math.min(100, Math.max(0, p));

// Kéo bảng từ bất kỳ điểm nào trên khung (data-tauri-drag-region chỉ áp cho đúng phần tử gắn nó, không áp cho phần tử con).
function startDrag(e: MouseEvent) {
  if (e.button !== 0 || !isTauri()) return;
  getCurrentWindow().startDragging().catch((err) => console.error("startDragging", err));
}

/** Khung ngoài viền đồng. Chiều cao thay đổi theo số ổ đĩa nên vẽ bằng SVG thay vì dùng ảnh cố định. */
export function Chassis({ height, children }: { height: number; children: ReactNode }) {
  const id = useId();
  const w = CHASSIS_WIDTH;
  const h = height;
  return (
    <div className="chassis" style={{ width: w, height: h }} onMouseDown={startDrag}>
      <svg className="shell" width={w} height={h} fill="none" aria-hidden>
        <defs>
          <linearGradient id={`${id}fill`} x1="0" y1="0" x2="0" y2="1">
            <stop stopColor="#131c22" />
            <stop offset="1" stopColor="#070c0f" />
          </linearGradient>
          <linearGradient id={`${id}rim`} x1="0" y1="0" x2="1" y2="0">
            <stop stopColor="#f8d2b6" />
            <stop offset="0.3" stopColor="#bb9f8a" />
            <stop offset="0.6" stopColor="#5b626b" />
            <stop offset="1" stopColor="#be8b6c" />
          </linearGradient>
          <linearGradient id={`${id}glint`} gradientUnits="userSpaceOnUse" x1="20" y1="0" x2="220" y2="0">
            <stop stopColor="#fce1c8" stopOpacity="0" />
            <stop offset="0.48" stopColor="#ffe0c5" />
            <stop offset="1" stopColor="#b17a58" stopOpacity="0" />
          </linearGradient>
        </defs>
        <rect x="0.7" y="0.7" width={w - 1.4} height={h - 1.4} rx="20.3" fill={`url(#${id}fill)`} stroke={`url(#${id}rim)`} strokeWidth="1.4" />
        <path d="M20 1.2H220" stroke={`url(#${id}glint)`} strokeWidth="2" strokeLinecap="round" />
        <path d="M320 1.2H434" stroke="#eab899" strokeOpacity="0.8" strokeWidth="1.2" />
        <path d={`M25 ${h - 2}H143M304 ${h - 2}H426`} stroke="#f8d2b6" strokeOpacity="0.8" strokeWidth="1.4" />
        <path d={`M14 21V${h - 20}M440 21V${h - 20}`} stroke="#45616b" strokeOpacity="0.35" strokeWidth="0.75" />
      </svg>
      <div className="panels">{children}</div>
    </div>
  );
}

/** Một phần của bảng: vỏ vát góc, icon, tên và giá trị ở góc phải (nếu có). */
export function Panel({ title, icon, iconClass, height, value, latin = false, children }: {
  title: string;
  icon: string;
  iconClass?: string;
  height: number;
  value?: ReactNode;
  /** Tên không dấu (CPU, RAM) dùng font Oxanium; font này không có chữ tiếng Việt. */
  latin?: boolean;
  children: ReactNode;
}) {
  const id = useId();
  const w = PANEL_WIDTH;
  const h = height;
  return (
    <section className="panel" style={{ width: w, height: h }}>
      <svg className="shell" width={w} height={h} fill="none" strokeLinecap="round" strokeLinejoin="round" aria-hidden>
        <defs>
          <linearGradient id={`${id}fill`} x1="0" y1="0" x2="0" y2="1">
            <stop stopColor="#17242b" />
            <stop offset="0.5" stopColor="#0a1318" />
            <stop offset="1" stopColor="#0e1a20" />
          </linearGradient>
          <linearGradient id={`${id}rim`} x1="0" y1="0" x2="1" y2="1">
            <stop stopColor="#d7aa8b" />
            <stop offset="0.35" stopColor="#5e6d73" />
            <stop offset="0.76" stopColor="#6c808a" />
            <stop offset="1" stopColor="#ae856f" />
          </linearGradient>
        </defs>
        <path
          d={`M15 0H151L160 7H426L438 19V${h - 14}L424 ${h}H14L0 ${h - 14}V14L15 0Z`}
          fill={`url(#${id}fill)`}
          stroke={`url(#${id}rim)`}
          strokeWidth="1.1"
        />
        <path d="M16 1H151L160 8H425" stroke="#f5c9ac" strokeOpacity="0.85" strokeWidth="0.7" />
        <path d={`M8 30V${h - 17}L18 ${h - 7}H408`} stroke="#2c4d5a" strokeOpacity="0.65" strokeWidth="0.7" />
        <path d={`M383 ${h - 1}H423`} stroke="#f2bd9c" strokeOpacity="0.8" />
      </svg>
      <header className="panel-header">
        <img className={iconClass} src={icon} alt="" draggable={false} />
        <h2 className={latin ? "latin" : undefined}>{title}</h2>
        {value !== undefined && <span className="panel-value">{value}</span>}
      </header>
      {children}
    </section>
  );
}

/** Đồng hồ tròn 0–100%. */
export function Gauge({ percent }: { percent: number | null }) {
  const p = clampPercent(percent ?? 0);
  const text = percent === null ? "…" : `${p.toFixed(0)}%`;
  return (
    <div className="gauge">
      <img src={gaugeOuter} alt="" draggable={false} />
      <img src={gaugeBezel} alt="" draggable={false} />
      <img src={gaugeTrack} alt="" draggable={false} />
      <img src={gaugeTicks} alt="" draggable={false} />
      {/* Dưới 0,5% không vẽ: đầu nét bo tròn sẽ hiện thành một chấm dù tải bằng 0. */}
      {p >= 0.5 && (
        <svg width="108" height="108" fill="none" aria-hidden>
          <circle className="gauge-arc" cx="54" cy="54" r="45" pathLength="100" strokeDasharray={`${p} 100`} transform="rotate(-90 54 54)" />
        </svg>
      )}
      <img src={gaugeInner} alt="" draggable={false} />
      <span className={text.length > 3 ? "gauge-value long" : "gauge-value"}>{text}</span>
    </div>
  );
}

function level(percent: number): string {
  if (percent >= 90) return "crit";
  if (percent >= 70) return "warn";
  return "ok";
}

export function Bar({ percent }: { percent: number }) {
  const p = clampPercent(percent);
  return (
    <div className="bar">
      <div className={`bar-fill ${level(p)}`} style={{ width: `${p}%` }} />
    </div>
  );
}

/** Nhiệt độ; đổi màu từ ngưỡng `warn` và `crit` (°C). */
export function Temperature({ celsius, warn, crit }: { celsius: number; warn: number; crit: number }) {
  const state = celsius >= crit ? "crit" : celsius >= warn ? "warn" : "ok";
  return <span className={`temperature ${state}`}>{formatCelsius(celsius)}</span>;
}

const SEGMENTS = 40;

/** Thanh phần trăm chia vạch. */
export function SegmentBar({ percent }: { percent: number }) {
  const p = clampPercent(percent);
  const active = Math.round((p / 100) * SEGMENTS);
  return (
    <div className={`segments ${level(p)}`}>
      {Array.from({ length: SEGMENTS }, (_, i) => (
        <div key={i} className={i < active ? "segment on" : "segment"} />
      ))}
    </div>
  );
}

export interface Series {
  values: number[];
  color: string;
  /** Tô nền mờ dưới đường. */
  area?: boolean;
}

/** Đường cong mềm qua các điểm, tiếp tuyến ngang tại mỗi điểm như trong thiết kế. */
function smoothPath(points: [number, number][]): string {
  return points
    .map(([x, y], i) => {
      if (i === 0) return `M${x} ${y}`;
      const [px, py] = points[i - 1];
      const mid = ((px + x) / 2).toFixed(2);
      return `C${mid} ${py} ${mid} ${y} ${x} ${y}`;
    })
    .join("");
}

/** Biểu đồ đường cho 60 giây gần nhất; mọi đường dùng chung thang 0–max. */
export function Chart({ width, height, columns, max, series }: {
  width: number;
  height: number;
  /** Số cột lưới. */
  columns: number;
  max: number;
  series: Series[];
}) {
  const id = useId();
  const x0 = 1.5;
  const bottom = height - 1.5;
  const cols = Array.from({ length: columns + 1 }, (_, i) => `M${((i * width) / columns).toFixed(2)} 1V${height - 1}`);
  const rows = Array.from({ length: 6 }, (_, i) => `M1 ${((i * height) / 5).toFixed(2)}H${width - 1}`);

  return (
    <svg className="chart" width={width} height={height} fill="none" strokeLinecap="round" strokeLinejoin="round" aria-hidden>
      <rect className="chart-field" x="0.4" y="0.4" width={width - 0.8} height={height - 0.8} rx="3.6" />
      <path className="chart-grid" d={cols.join("") + rows.join("")} />
      {series.map(({ values, color, area }, i) => {
        if (values.length < 2) return null;
        const step = (width - 2 * x0) / (values.length - 1);
        const line = smoothPath(
          values.map((v, k) => {
            const ratio = Math.min(1, Math.max(0, v) / max);
            return [Number((x0 + k * step).toFixed(2)), Number((height - 2 - ratio * (height - 4)).toFixed(2))];
          }),
        );
        return (
          <g key={i} style={{ color }}>
            {area && (
              <>
                <linearGradient id={`${id}${i}`} x1="0" y1="0" x2="0" y2="1">
                  <stop stopColor="currentColor" stopOpacity="0.33" />
                  <stop offset="1" stopColor="currentColor" stopOpacity="0.03" />
                </linearGradient>
                <path d={`${line}V${bottom}H${x0}Z`} fill={`url(#${id}${i})`} />
              </>
            )}
            <path className="chart-line" d={line} />
          </g>
        );
      })}
    </svg>
  );
}
