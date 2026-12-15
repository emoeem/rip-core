import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { App } from "../src/App";

beforeEach(() => {
  vi.stubGlobal(
    "fetch",
    vi.fn(async (input: RequestInfo | URL) => {
      const items = String(input).startsWith("/api/tasks?")
        ? [
            { task_id: "one", title: "Alpha One" },
            { task_id: "two", title: "Alpha Two" },
          ]
        : [];
      return Response.json({ items, total: items.length, available: true });
    }),
  );
  window.history.replaceState({}, "", "/projects");
});

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

it("keeps the project draft while opening and closing Activity and the wide Inspector", async () => {
  vi.stubGlobal("matchMedia", (media: string) => ({ matches: media === "(min-width: 1280px)" }));
  render(<App />);
  await screen.findByText("项目目录");
  fireEvent.click(screen.getAllByRole("button", { name: "新建项目" })[0]!);
  const input = screen.getByPlaceholderText(/例如：Linux/);
  fireEvent.change(input, { target: { value: "Alpha Team" } });

  for (const [name, count] of [
    ["展开 Activity 面板", 1],
    ["Inspector", 2],
    ["收起 Activity 面板", 1],
    ["Inspector", 0],
  ] as const) {
    fireEvent.click(screen.getByRole("button", { name }));
    expect(screen.queryByDisplayValue("Alpha Team")).toBe(input);
    expect(screen.queryAllByRole("separator")).toHaveLength(count);
  }
  expect(screen.queryByRole("separator")).toBeNull();
});

async function openSearch() {
  render(<App />);
  await screen.findByText("项目目录");
  fireEvent.keyDown(window, { key: "k", ctrlKey: true });
  const input = screen.getByRole("textbox", { name: "搜索关键词" });
  fireEvent.change(input, { target: { value: "Alpha" } });
  await screen.findByRole("button", { name: "Alpha One" });
  return input;
}

it("lets Enter activate Close search without opening the highlighted result", async () => {
  await openSearch();
  const close = screen.getByRole("button", { name: "关闭搜索" });
  close.focus();
  // jsdom does not synthesize the native button click after an uncancelled Enter.
  if (fireEvent.keyDown(close, { key: "Enter" })) fireEvent.click(close);
  expect(screen.queryByRole("dialog", { name: "全局搜索" })).toBeNull();
  expect(window.location.pathname + window.location.search).toBe("/projects");
});

it("leaves composing keys to the IME, then opens the selected result from the input", async () => {
  const input = await openSearch();
  for (const key of ["Enter", "Escape", "ArrowDown"]) {
    expect(fireEvent.keyDown(input, { key, isComposing: true })).toBe(true);
    expect(screen.getByRole("dialog", { name: "全局搜索" })).toBeTruthy();
  }
  fireEvent.keyDown(input, { key: "ArrowDown" });
  fireEvent.keyDown(input, { key: "Enter" });
  expect(window.location.search).toBe("?task_id=two");
  expect(screen.queryByRole("dialog", { name: "全局搜索" })).toBeNull();
});
