import type { MouseEvent, ReactNode } from "react";
import { isTauri } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";

// Kéo widget từ bất kỳ điểm nào trên thẻ (data-tauri-drag-region chỉ áp cho đúng phần tử gắn nó, không áp cho phần tử con).
function startDrag(e: MouseEvent) {
  if (e.button !== 0 || !isTauri()) return;
  getCurrentWindow().startDragging().catch((err) => console.error("startDragging", err));
}

export function Widget({ title, value, children }: { title: string; value?: ReactNode; children: ReactNode }) {
  return (
    <section className="widget" onMouseDown={startDrag}>
      <header className="widget-header">
        <span className="widget-title">{title}</span>
        {value !== undefined && <span className="widget-value">{value}</span>}
      </header>
      {children}
    </section>
  );
}

function level(percent: number): string {
  if (percent >= 90) return "crit";
  if (percent >= 70) return "warn";
  return "ok";
}

export function Bar({ percent, thin = false }: { percent: number; thin?: boolean }) {
  const p = Math.min(100, Math.max(0, percent));
  return (
    <div className={`bar${thin ? " bar-thin" : ""}`}>
      <div className={`bar-fill ${level(p)}`} style={{ width: `${p}%` }} />
    </div>
  );
}

/**
 * Biểu đồ đường nhỏ cho 60 giây gần nhất.
 * max cố định (vd 100 cho %) hoặc tự co giãn theo giá trị lớn nhất.
 */
export function Sparkline({ values, max, className = "" }: { values: number[]; max?: number; className?: string }) {
  const W = 100;
  const H = 30;
  const top = max ?? Math.max(1, ...values);
  const step = values.length > 1 ? W / (values.length - 1) : W;
  const points = values.map((v, i) => `${(i * step).toFixed(2)},${(H - (Math.max(0, v) / top) * H).toFixed(2)}`);

  return (
    <svg className={`sparkline ${className}`} viewBox={`0 0 ${W} ${H}`} preserveAspectRatio="none" aria-hidden>
      {points.length > 1 && (
        <>
          <polygon className="sparkline-area" points={`0,${H} ${points.join(" ")} ${W},${H}`} />
          <polyline className="sparkline-line" points={points.join(" ")} vectorEffect="non-scaling-stroke" />
        </>
      )}
    </svg>
  );
}
