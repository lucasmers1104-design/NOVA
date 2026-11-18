import { listen } from "@tauri-apps/api/event";
import { useEffect, useState } from "react";
import { callNative, isDesktop } from "@/lib/native";
import { EMPTY_VIEW, type GuideMark, type GuideView, layoutMark } from "./layout";

const EVENT_VIEW = "guide://view";

function Mark({ mark, width, height }: { mark: GuideMark; width: number; height: number }) {
  const { bubble, arrow } = layoutMark(mark, width, height);
  const showBubble = mark.kind === "guide" || Boolean(mark.label);
  const path = `M ${arrow.from[0]} ${arrow.from[1]} Q ${arrow.control[0]} ${arrow.control[1]} ${arrow.to[0]} ${arrow.to[1]}`;
  return (
    <g data-kind={mark.kind}>
      <circle className="guide-glow" cx={mark.x} cy={mark.y} r={mark.radius} />
      <circle className={mark.kind === "click" ? "guide-ring guide-ring--click" : "guide-ring"} cx={mark.x} cy={mark.y} r={mark.radius} />
      {mark.kind === "click" && (
        <>
          <line className="guide-cross" x1={mark.x - 7} y1={mark.y} x2={mark.x + 7} y2={mark.y} />
          <line className="guide-cross" x1={mark.x} y1={mark.y - 7} x2={mark.x} y2={mark.y + 7} />
        </>
      )}
      {showBubble && <path className="guide-arrow" d={path} markerEnd="url(#guide-head)" />}
      {showBubble && (
        <foreignObject x={0} y={0} width={width} height={height} pointerEvents="none">
          <div
            className="guide-bubble"
            data-side={bubble.side}
            data-vertical={bubble.vertical}
            style={{ left: bubble.x, top: bubble.y }}
            role="note"
          >
            {mark.step && <span className="guide-step">{mark.step}</span>}
            <span>{mark.label ?? "Hier klicken"}</span>
          </div>
        </foreignObject>
      )}
    </g>
  );
}

/** The guide overlay (guide.html): markers where to click and the "NOVA steuert" banner. Never takes clicks. */
export function GuideApp() {
  const [view, setView] = useState<GuideView>(EMPTY_VIEW);
  const [size, setSize] = useState({ width: window.innerWidth, height: window.innerHeight });

  useEffect(() => {
    const onResize = () => setSize({ width: window.innerWidth, height: window.innerHeight });
    window.addEventListener("resize", onResize);
    // Browser preview only (vite dev, guide.html?demo): a sample to check the look.
    if (import.meta.env.DEV && !isDesktop() && new URLSearchParams(window.location.search).has("demo")) {
      setView({
        banner: "NOVA steuert Maus und Tastatur · Maus bewegen oder eine Taste drücken stoppt sofort",
        status: "NOVA fragt: Datei löschen — F9 = Ja, F10 = Nein",
        marks: [
          { x: 560, y: 420, radius: 44, label: "Hier klicken, um den Baum zu fällen.", step: "Schritt 1 von 3", kind: "guide" },
          { x: 880, y: 160, radius: 22, label: null, step: null, kind: "click" },
        ],
      });
    }
    if (!isDesktop()) return () => window.removeEventListener("resize", onResize);
    const unlisten = listen<GuideView>(EVENT_VIEW, ({ payload }) => setView(payload));
    void callNative<GuideView>("guide_ready").then(setView, () => undefined);
    return () => {
      window.removeEventListener("resize", onResize);
      void unlisten.then((stop) => stop());
    };
  }, []);

  return (
    <div className="guide-root" aria-live="polite">
      {view.status && (
        <div className="guide-status" role="status" aria-label="NOVA im Spiel">
          <span className="guide-status-dot" aria-hidden />
          {view.status}
        </div>
      )}
      {view.banner && (
        <div className="guide-banner" role="status">
          <span className="guide-banner-dot" aria-hidden />
          {view.banner}
        </div>
      )}
      <svg className="guide-svg" width={size.width} height={size.height} aria-hidden={view.marks.length === 0}>
        <defs>
          <marker id="guide-head" viewBox="0 0 10 10" refX="8" refY="5" markerWidth="7" markerHeight="7" orient="auto-start-reverse">
            <path d="M 0 0 L 10 5 L 0 10 z" className="guide-head" />
          </marker>
        </defs>
        {view.marks.map((mark, index) => (
          <Mark key={`${index}-${mark.x}-${mark.y}`} mark={mark} width={size.width} height={size.height} />
        ))}
      </svg>
    </div>
  );
}
