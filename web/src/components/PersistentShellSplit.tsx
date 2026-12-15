import { useId, useState, type ReactNode } from "react";
import {
  ResizablePanel,
  ResizablePanelGroup,
  ResizablePanelSeparator,
} from "./ResizablePanelGroup";

function readSize(key: string, fallback: number): number {
  try {
    const value = Number(localStorage.getItem(key));
    return Number.isFinite(value) && value >= 20 && value <= 80 ? value : fallback;
  } catch {
    return fallback;
  }
}

export function PersistentShellSplit({
  first,
  second,
  orientation,
  storageKey,
  firstSize = 72,
  firstMin = 35,
  secondMin = 20,
  separatorLabel,
  className,
}: {
  first: ReactNode;
  second: ReactNode;
  orientation: "horizontal" | "vertical";
  storageKey: string;
  firstSize?: number;
  firstMin?: number;
  secondMin?: number;
  separatorLabel: string;
  className?: string;
}) {
  const id = useId().replace(/[^a-zA-Z0-9_-]/g, "");
  const firstId = `shell-${id}-primary`;
  const secondId = `shell-${id}-secondary`;
  const [size, setSize] = useState(() => readSize(storageKey, firstSize));
  // Keep the primary panel mounted even when the auxiliary panel is absent.
  const split = second != null;
  const saveSize = (next: number) => {
    const bounded = Math.max(20, Math.min(80, next));
    setSize(bounded);
    try {
      localStorage.setItem(storageKey, String(bounded));
    } catch {
      /* optional persistence */
    }
  };
  if (typeof ResizeObserver === "undefined") {
    const firstStyle =
      orientation === "horizontal" ? { width: size + "%" } : { height: size + "%" };
    const secondStyle =
      orientation === "horizontal" ? { width: 100 - size + "%" } : { height: 100 - size + "%" };
    return (
      <div
        className={`persistent-shell-split persistent-shell-fallback ${orientation} ${className ?? ""}`}
      >
        <div className="persistent-shell-pane" style={split ? firstStyle : undefined}>
          {first}
        </div>
        {split ? (
          <>
            <button
              type="button"
              role="separator"
              aria-orientation={orientation}
              aria-label={separatorLabel}
              aria-valuemin={20}
              aria-valuemax={80}
              aria-valuenow={size}
              tabIndex={0}
              className="persistent-shell-separator"
              onKeyDown={(event) => {
                if (event.key === "ArrowLeft" || event.key === "ArrowUp") {
                  event.preventDefault();
                  saveSize(size - 2);
                }
                if (event.key === "ArrowRight" || event.key === "ArrowDown") {
                  event.preventDefault();
                  saveSize(size + 2);
                }
              }}
            />
            <div className="persistent-shell-pane" style={secondStyle}>
              {second}
            </div>
          </>
        ) : null}
      </div>
    );
  }

  return (
    <ResizablePanelGroup
      className={`persistent-shell-split ${className ?? ""}`}
      orientation={orientation}
      defaultLayout={split ? { [firstId]: size, [secondId]: 100 - size } : { [firstId]: 100 }}
      onLayoutChanged={(layout) => {
        if (!split || !(secondId in layout)) return;
        const next = layout[firstId];
        if (typeof next !== "number" || !Number.isFinite(next)) return;
        saveSize(next);
      }}
      resizeTargetMinimumSize={{ coarse: 28, fine: 10 }}
    >
      <ResizablePanel
        id={firstId}
        defaultSize={split ? `${size}%` : "100%"}
        minSize={`${firstMin}%`}
        maxSize={split ? "80%" : "100%"}
      >
        <div className="persistent-shell-pane">{first}</div>
      </ResizablePanel>
      {split ? (
        <>
          <ResizablePanelSeparator
            aria-label={separatorLabel}
            className="persistent-shell-separator"
          />
          <ResizablePanel
            id={secondId}
            defaultSize={`${100 - size}%`}
            minSize={`${secondMin}%`}
            maxSize="80%"
          >
            <div className="persistent-shell-pane">{second}</div>
          </ResizablePanel>
        </>
      ) : null}
    </ResizablePanelGroup>
  );
}
