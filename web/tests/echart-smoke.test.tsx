import { cleanup, render, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { EChart } from "../src/components/EChart";

// jsdom 不做布局，测试显式改变容器尺寸，再派发浏览器尺寸通知。
class TestResizeObserver implements ResizeObserver {
  static targets = new Map<Element, TestResizeObserver>();
  readonly notify: ResizeObserverCallback;
  constructor(notify: ResizeObserverCallback) {
    this.notify = notify;
  }
  observe(target: Element) {
    TestResizeObserver.targets.set(target, this);
  }
  unobserve(target: Element) {
    TestResizeObserver.targets.delete(target);
  }
  disconnect() {
    for (const [target, observer] of TestResizeObserver.targets) {
      if (observer === this) this.unobserve(target);
    }
  }
}

describe("components/EChart 按需注册冒烟（P5-2）", () => {
  beforeEach(() => {
    vi.stubGlobal("ResizeObserver", TestResizeObserver);
    vi.spyOn(console, "error");
    // SVG 文本测量走 zrender 自带的无 Canvas 回退。
    vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
  });

  afterEach(() => {
    try {
      cleanup();
      expect(console.error).not.toHaveBeenCalled();
    } finally {
      TestResizeObserver.targets.clear();
      vi.restoreAllMocks();
      vi.unstubAllGlobals();
    }
  });

  it.each(["ResizeObserver", "window"])("通过 %s 跟随尺寸并在卸载时释放实例", async (source) => {
    if (source === "window") vi.stubGlobal("ResizeObserver", undefined);
    const { container, unmount } = render(
      <EChart
        option={{
          xAxis: { type: "category", data: ["甲", "乙"] },
          yAxis: {},
          series: [{ type: "bar", data: [1, 2] }],
        }}
        style={{ width: 400, height: 300 }}
      />,
    );
    const host = container.firstElementChild as HTMLElement;
    Object.defineProperties(host, {
      clientWidth: { get: () => parseInt(host.style.width, 10) },
      clientHeight: { get: () => parseInt(host.style.height, 10) },
    });
    await waitFor(() => expect(host.dataset.echartStage).toBe("ready"), { timeout: 5000 });
    const { getInstanceByDom } = await import("echarts/core");
    const chart = getInstanceByDom(host);
    expect(chart?.getDom()).toBe(host);
    const svg = host.querySelector("svg");
    expect(svg?.querySelector("path, rect, polygon")).toBeTruthy();
    expect(svg?.getAttribute("width")).toBe("400");
    host.style.width = "640px";
    host.style.height = "360px";
    if (source === "window") {
      window.dispatchEvent(new Event("resize"));
    } else {
      const observer = TestResizeObserver.targets.get(host);
      if (!observer) throw new Error("图表容器未注册尺寸监听");
      observer.notify([], observer);
    }
    expect(svg?.getAttribute("width")).toBe("640");
    expect(svg?.getAttribute("height")).toBe("360");
    unmount();
    expect(TestResizeObserver.targets.has(host)).toBe(false);
    expect(chart?.isDisposed()).toBe(true);
    expect(getInstanceByDom(host)).toBeUndefined();
  });

  it("监听注册中途失败时立即断开监听并释放图表", async () => {
    const failure = new Error("synthetic observe failure");
    vi.mocked(console.error).mockImplementationOnce(() => undefined);
    vi.stubGlobal(
      "ResizeObserver",
      class extends TestResizeObserver {
        override observe(target: Element) {
          super.observe(target);
          throw failure;
        }
      },
    );
    const { container } = render(<EChart option={{}} opts={{ width: 400, height: 300 }} />);
    const host = container.firstElementChild as HTMLElement;
    await waitFor(() => expect(host.dataset.echartStage).toBe("failed"), { timeout: 5000 });
    expect(console.error).toHaveBeenCalledExactlyOnceWith("[EChart] init failed:", failure);
    vi.mocked(console.error).mockClear();
    const { getInstanceByDom } = await import("echarts/core");
    expect(TestResizeObserver.targets.has(host)).toBe(false);
    expect(getInstanceByDom(host)).toBeUndefined();
  });

  it("reduced motion 下 option 被强制关闭动画", async () => {
    vi.stubGlobal("matchMedia", (query: string) => ({
      matches: query === "(prefers-reduced-motion: reduce)",
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
    }));
    const { container } = render(
      <EChart
        option={{ animation: true, series: [{ type: "pie", data: [{ value: 1, name: "甲" }] }] }}
        opts={{ renderer: "svg", width: 300, height: 300 }}
      />,
    );
    const host = container.firstElementChild as HTMLElement;
    await waitFor(() => expect(host.dataset.echartStage).toBe("ready"), { timeout: 5000 });
    expect(host.querySelector("svg")).toBeTruthy();
    const { getInstanceByDom } = await import("echarts/core");
    expect(getInstanceByDom(host)?.getOption().animation).toBe(false);
  });
});
