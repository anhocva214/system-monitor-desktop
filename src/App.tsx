import { useLayoutEffect, useRef } from "react";
import { isTauri } from "@tauri-apps/api/core";
import { getCurrentWindow, LogicalSize } from "@tauri-apps/api/window";
import { Hud } from "./components/widgets";
import { useMetrics } from "./useMetrics";
import "./App.css";

/** Co giãn cửa sổ theo nội dung (vd thêm ổ USB thì bảng cao lên). */
function useFitWindow(ref: React.RefObject<HTMLElement | null>) {
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el || !isTauri()) return;
    const win = getCurrentWindow();
    let last = "";
    const observer = new ResizeObserver(() => {
      const rect = el.getBoundingClientRect();
      const [width, height] = [Math.ceil(rect.width), Math.ceil(rect.height)];
      if (height > 0 && `${width}x${height}` !== last) {
        last = `${width}x${height}`;
        win.setSize(new LogicalSize(width, height)).catch((e) => console.error("setSize", e));
      }
    });
    observer.observe(el);
    return () => observer.disconnect();
  }, [ref]);
}

function App() {
  const data = useMetrics();
  const ref = useRef<HTMLElement>(null);
  useFitWindow(ref);
  // Trên desktop phần ngoài khung trong suốt; mở bằng trình duyệt thì lót nền tối như bản thiết kế.
  return (
    <main className={isTauri() ? "desktop" : "desktop preview"} ref={ref}>
      <div className="hud">
        <Hud data={data} />
      </div>
    </main>
  );
}

export default App;
