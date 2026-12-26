import iconCpu from "../assets/hud/icon-cpu.svg";
import iconDisk from "../assets/hud/icon-database.svg";
import iconRam from "../assets/hud/icon-ram.svg";
import iconNetwork from "../assets/hud/icon-wifi.svg";
import { formatBitRate, formatByteRate, formatBytes, percentOf } from "../format";
import type { Metrics } from "../types";
import type { MetricsState } from "../useMetrics";
import { Bar, Chart, Chassis, Gauge, Panel, SegmentBar, Temperature } from "./ui";

type Props = { data: MetricsState };

const CPU_HEIGHT = 172;
const MEMORY_HEIGHT = 176;
const NETWORK_HEIGHT = 218;
/** Phần khung ngoài 4 panel: lề trên, 3 khe và lề dưới. */
const CHASSIS_EXTRA = 52;

/** Mỗi ổ đĩa một hàng 50px; chưa có số liệu thì giữ chỗ cho 2 ổ để bảng không giật lúc mở. */
function diskPanelHeight(latest: Metrics | null): number {
  if (!latest) return 184;
  const rows = Math.max(1, latest.disks.length);
  return 53 + rows * 50 + (latest.diskIo ? 31 : 0);
}

function CpuPanel({ data: { latest, history } }: Props) {
  const perCore = latest?.cpu.perCore ?? [];
  const celsius = latest?.cpu.temperatureCelsius ?? null;
  return (
    <Panel title="CPU" icon={iconCpu} height={CPU_HEIGHT} value={celsius === null ? undefined : <Temperature celsius={celsius} warn={80} crit={90} />} latin>
      <div className="cpu">
        <Gauge percent={latest?.cpu.usagePercent ?? null} />
        <div className="cpu-divider" />
        <div className="cpu-history">
          <Chart
            width={267}
            height={66}
            columns={14}
            max={100}
            series={[{ values: history.map((m) => m.cpu.usagePercent), color: "var(--cyan)", area: true }]}
          />
          {/* Máy nhiều nhân: thu hẹp khe để các cột vẫn nhìn thấy được. */}
          <div className="cores" style={{ gap: perCore.length > 24 ? 1 : 3.48 }} title={`${perCore.length} nhân`}>
            {perCore.map((p, i) => (
              <div key={i} className="core" title={`Nhân ${i}: ${p.toFixed(0)}%`}>
                <div className="core-fill" style={{ height: `${Math.min(100, p)}%` }} />
              </div>
            ))}
          </div>
        </div>
      </div>
    </Panel>
  );
}

function MemoryPanel({ data: { latest, history } }: Props) {
  const p = latest ? percentOf(latest.memory.usedBytes, latest.memory.totalBytes) : 0;
  return (
    <Panel title="RAM" icon={iconRam} iconClass="icon-ram" height={MEMORY_HEIGHT} value={latest ? `${p.toFixed(0)}%` : "…"} latin>
      <Chart
        width={400}
        height={58}
        columns={14}
        max={100}
        series={[{ values: history.map((m) => percentOf(m.memory.usedBytes, m.memory.totalBytes)), color: "var(--purple)", area: true }]}
      />
      <SegmentBar percent={p} />
      <div className="split memory-total">
        <span>Đã dùng {latest ? formatBytes(latest.memory.usedBytes) : "…"}</span>
        <span>Tổng {latest ? formatBytes(latest.memory.totalBytes) : "…"}</span>
      </div>
    </Panel>
  );
}

function DiskPanel({ data: { latest } }: Props) {
  return (
    <Panel title="Ổ đĩa" icon={iconDisk} height={diskPanelHeight(latest)}>
      {latest?.disks.length === 0 && <div className="disk disk-empty">Không đọc được ổ đĩa</div>}
      {latest?.disks.map((d) => (
        <div key={d.mount} className="disk">
          <div className="disk-labels">
            <span className="disk-name">{d.mount}{d.name ? ` · ${d.name}` : ""}</span>
            <span className="disk-free">
              Trống {formatBytes(d.availableBytes, 0)} / {formatBytes(d.totalBytes, 0)}
              {d.temperatureCelsius !== null && <> · <Temperature celsius={d.temperatureCelsius} warn={70} crit={80} /></>}
            </span>
          </div>
          <Bar percent={percentOf(d.totalBytes - d.availableBytes, d.totalBytes)} />
        </div>
      ))}
      {latest?.diskIo && (
        <div className="split disk-io">
          <span>Đọc {formatByteRate(latest.diskIo.readBytesPerSec)}</span>
          <span>Ghi {formatByteRate(latest.diskIo.writeBytesPerSec)}</span>
        </div>
      )}
    </Panel>
  );
}

function NetworkPanel({ data: { latest, history } }: Props) {
  const rx = history.map((m) => m.network.rxBytesPerSec);
  const tx = history.map((m) => m.network.txBytesPerSec);
  // Dùng chung một thang đo cho hai đường để so sánh được tải xuống và tải lên; chừa 10% phía trên đỉnh.
  const top = Math.max(1, ...rx, ...tx) * 1.1;
  return (
    <Panel title="Mạng" icon={iconNetwork} height={NETWORK_HEIGHT}>
      <div className="net">
        <div>
          <div className="net-label down">↓ Tải xuống</div>
          <div className="net-value">{latest ? formatBitRate(latest.network.rxBytesPerSec) : "…"}</div>
        </div>
        <div className="net-divider" />
        <div>
          <div className="net-label up">↑ Tải lên</div>
          <div className="net-value">{latest ? formatBitRate(latest.network.txBytesPerSec) : "…"}</div>
        </div>
      </div>
      <Chart
        width={400}
        height={88}
        columns={14}
        max={top}
        series={[
          { values: rx, color: "var(--green)", area: true },
          { values: tx, color: "var(--amber)" },
        ]}
      />
    </Panel>
  );
}

export function Hud({ data }: Props) {
  const height = CHASSIS_EXTRA + CPU_HEIGHT + MEMORY_HEIGHT + diskPanelHeight(data.latest) + NETWORK_HEIGHT;
  return (
    <Chassis height={height}>
      <CpuPanel data={data} />
      <MemoryPanel data={data} />
      <DiskPanel data={data} />
      <NetworkPanel data={data} />
    </Chassis>
  );
}
