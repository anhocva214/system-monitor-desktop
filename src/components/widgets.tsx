import { formatBitRate, formatByteRate, formatBytes, percentOf } from "../format";
import type { MetricsState } from "../useMetrics";
import { Bar, Sparkline, Widget } from "./ui";

type Props = { data: MetricsState };

export function CpuWidget({ data: { latest, history } }: Props) {
  if (!latest) return <Widget title="CPU">…</Widget>;
  const { usagePercent, perCore } = latest.cpu;
  return (
    <Widget title="CPU" value={`${usagePercent.toFixed(0)}%`}>
      <Sparkline values={history.map((m) => m.cpu.usagePercent)} max={100} className="cpu" />
      <div className="cores" title={`${perCore.length} nhân`}>
        {perCore.map((p, i) => (
          <div key={i} className="core" title={`Nhân ${i}: ${p.toFixed(0)}%`}>
            <div className="core-fill" style={{ height: `${Math.min(100, p)}%` }} />
          </div>
        ))}
      </div>
    </Widget>
  );
}

export function MemoryWidget({ data: { latest, history } }: Props) {
  if (!latest) return <Widget title="RAM">…</Widget>;
  const { usedBytes, totalBytes } = latest.memory;
  const p = percentOf(usedBytes, totalBytes);
  return (
    <Widget title="RAM" value={`${p.toFixed(0)}%`}>
      <Sparkline values={history.map((m) => percentOf(m.memory.usedBytes, m.memory.totalBytes))} max={100} className="mem" />
      <Bar percent={p} />
      <div className="row muted">
        <span>Đã dùng {formatBytes(usedBytes)}</span>
        <span>Tổng {formatBytes(totalBytes)}</span>
      </div>
    </Widget>
  );
}

export function DiskWidget({ data: { latest } }: Props) {
  if (!latest) return <Widget title="Ổ đĩa">…</Widget>;
  return (
    <Widget title="Ổ đĩa">
      {latest.disks.length === 0 && <div className="muted">Không đọc được ổ đĩa</div>}
      {latest.disks.map((d) => {
        const used = d.totalBytes - d.availableBytes;
        return (
          <div key={d.mount} className="disk">
            <div className="row">
              <span className="disk-name">{d.mount}{d.name ? ` · ${d.name}` : ""}</span>
              <span className="muted">trống {formatBytes(d.availableBytes, 0)} / {formatBytes(d.totalBytes, 0)}</span>
            </div>
            <Bar percent={percentOf(used, d.totalBytes)} thin />
          </div>
        );
      })}
      {latest.diskIo && (
        <div className="row muted io">
          <span>Đọc {formatByteRate(latest.diskIo.readBytesPerSec)}</span>
          <span>Ghi {formatByteRate(latest.diskIo.writeBytesPerSec)}</span>
        </div>
      )}
    </Widget>
  );
}

export function NetworkWidget({ data: { latest, history } }: Props) {
  if (!latest) return <Widget title="Mạng">…</Widget>;
  const rx = history.map((m) => m.network.rxBytesPerSec);
  const tx = history.map((m) => m.network.txBytesPerSec);
  // Dùng chung một thang đo cho hai đường để so sánh được tải xuống và tải lên.
  const top = Math.max(1, ...rx, ...tx);
  return (
    <Widget title="Mạng">
      <div className="net">
        <div>
          <div className="net-label down">↓ Tải xuống</div>
          <div className="net-value">{formatBitRate(latest.network.rxBytesPerSec)}</div>
        </div>
        <div>
          <div className="net-label up">↑ Tải lên</div>
          <div className="net-value">{formatBitRate(latest.network.txBytesPerSec)}</div>
        </div>
      </div>
      <div className="net-chart">
        <Sparkline values={rx} max={top} className="down" />
        <Sparkline values={tx} max={top} className="up" />
      </div>
    </Widget>
  );
}

export const WIDGETS = {
  cpu: CpuWidget,
  memory: MemoryWidget,
  disk: DiskWidget,
  network: NetworkWidget,
} as const;

export type WidgetId = keyof typeof WIDGETS;
