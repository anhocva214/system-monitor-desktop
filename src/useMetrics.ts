import { useEffect, useState } from "react";
import { isTauri } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { createMockSource } from "./mock";
import type { Metrics } from "./types";

/** Số mẫu giữ lại cho biểu đồ: 60 mẫu × 1 giây = 1 phút. */
export const HISTORY_SIZE = 60;

export interface MetricsState {
  latest: Metrics | null;
  history: Metrics[];
}

export function useMetrics(): MetricsState {
  const [state, setState] = useState<MetricsState>({ latest: null, history: [] });

  useEffect(() => {
    const push = (m: Metrics) =>
      setState((s) => ({ latest: m, history: [...s.history, m].slice(-HISTORY_SIZE) }));

    if (isTauri()) {
      let unlisten: UnlistenFn | undefined;
      let disposed = false;
      listen<Metrics>("metrics", (e) => push(e.payload)).then((fn) => {
        if (disposed) fn();
        else unlisten = fn;
      });
      return () => {
        disposed = true;
        unlisten?.();
      };
    }

    const next = createMockSource();
    push(next());
    const id = window.setInterval(() => push(next()), 1000);
    return () => window.clearInterval(id);
  }, []);

  return state;
}
