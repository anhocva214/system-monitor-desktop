import { useLayoutEffect, useRef } from "react";
import { isTauri } from "@tauri-apps/api/core";
import { getCurrentWindow, LogicalSize } from "@tauri-apps/api/window";
import { WIDGETS, type WidgetId } from "./components/widgets";
import { useMetrics } from "./useMetrics";
import "./App.css";

function isWidgetId(id: string | null): id is WidgetId {
  return id !== null && Object.prototype.hasOwnProperty.call(WIDGETS, id);
}

// Trong app: mỗi cửa sổ có label trùng id widget (xem tauri.conf.json).
// Trên trình duyệt (làm giao diện): dùng ?widget=<id>; không có → hiện cả 4.
function selectedWidget(): WidgetId | null {
  const id = isTauri() ? getCurrentWindow().label : new URLSearchParams(window.location.search).get("widget");
  return isWidgetId(id) ? id : null;
}

/** Co giãn chiều cao cửa sổ theo nội dung widget (vd thêm ổ USB thì widget ổ đĩa cao lên). */
function useFitWindowHeight(ref: React.RefObject<HTMLElement | null>) {
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el || !isTauri()) return;
    const win = getCurrentWindow();
    let lastHeight = 0;
    const observer = new ResizeObserver(() => {
      const height = Math.ceil(el.getBoundingClientRect().height);
      if (height > 0 && height !== lastHeight) {
        lastHeight = height;
        win.setSize(new LogicalSize(window.innerWidth, height)).catch((e) => console.error("setSize", e));
      }
    });
    observer.observe(el);
    return () => observer.disconnect();
  }, [ref]);
}

function SingleWidget({ id }: { id: WidgetId }) {
  const data = useMetrics();
  const ref = useRef<HTMLElement>(null);
  useFitWindowHeight(ref);
  const W = WIDGETS[id];
  return (
    <main className="single" ref={ref}>
      <W data={data} />
    </main>
  );
}

function Preview() {
  const data = useMetrics();
  return (
    <main className="preview">
      {Object.entries(WIDGETS).map(([id, W]) => (
        <W key={id} data={data} />
      ))}
    </main>
  );
}

function App() {
  const only = selectedWidget();
  return only ? <SingleWidget id={only} /> : <Preview />;
}

export default App;
