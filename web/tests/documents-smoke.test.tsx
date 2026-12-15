import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "../src/App";

/** RIP3 P1-2 文档中心冒烟：上传表单（base64 → POST /api/documents/import）、
 *  文档列表（workspace 过滤 + 权限前置行为面）、版本历史（SUPERSEDED 在列，
 *  历史可访问）。全部 /api/** 走 fetch stub（PG 情报核经 rp-doc 子进程，
 *  jsdom 侧无 PG）。 */

const FIRST_PAGE = "/api/documents?workspace=default&limit=50";
const SECOND_PAGE = `${FIRST_PAGE}&cursor=row%2B1%2F%3D%26`;

const LIST_STUB = {
  items: [
    {
      document_id: "doc-18e7f12ebc0d14cb0000",
      title: "P1-1 smoke 样本",
      document_type: "markdown",
      sha256: "4c472eba84a1745fc21ffd1589f22836995ffca39cb67c99aeccfff7787a964c",
      file_size: 1024,
      workspace_id: "default",
      visibility: "private",
      lifecycle_status: "ACTIVE",
      source_count: 2,
      revision_count: 2,
      created_at: "2026-11-14T14:55:59Z",
    },
    {
      document_id: "doc-empty-0002",
      title: "空壳文档（诚实空态对照）",
      document_type: "other",
      sha256: "b".repeat(64),
      file_size: 10,
      workspace_id: "default",
      visibility: "shared",
      lifecycle_status: "ACTIVE",
      source_count: 0,
      revision_count: 1,
      created_at: "2026-11-14T15:00:00Z",
    },
  ],
  workspace: "default",
};

const FIRST_LIST = { ...LIST_STUB, has_more: true, next_cursor: "row+1/=&" };
const LAST_LIST = {
  ...LIST_STUB,
  items: [{ ...LIST_STUB.items[0], document_id: "doc-last" }],
  has_more: false,
  next_cursor: null,
};

const DETAIL_STUB = {
  document_id: "doc-18e7f12ebc0d14cb0000",
  revisions: [
    {
      revision_id: "drev-18e7f12ed0f8fb7a0000",
      revision_number: 2,
      content_hash: "2aea082e6d8e3d25209cec87acf2f297c40b94ddc14d628e7758c3dd9e3106f6",
      parser_version: "native-1.0",
      revision_status: "CURRENT",
      created_at: "2026-11-14T14:56:30Z",
    },
    {
      revision_id: "drev-18e7f12ebc0d1c1d0001",
      revision_number: 1,
      content_hash: "4c472eba84a1745fc21ffd1589f22836995ffca39cb67c99aeccfff7787a964c",
      parser_version: null,
      revision_status: "SUPERSEDED",
      created_at: "2026-11-14T14:55:59Z",
    },
  ],
};

const IMPORT_STUB = {
  document_id: "doc-import-0003",
  revision_id: "drev-import-0003",
  source_id: "src-import-0003",
  content_object_created: false,
  content_hash: "c".repeat(64),
};

function stubFetch(handler: (path: string, init?: RequestInit) => unknown): void {
  vi.stubGlobal(
    "fetch",
    vi.fn(async (input: RequestInfo | URL, init?: RequestInit) =>
      Response.json(await handler(String(input), init)),
    ),
  );
}

function listRequests() {
  return vi
    .mocked(fetch)
    .mock.calls.map(([input]) => String(input))
    .filter((path) => path === "/api/documents" || path.startsWith("/api/documents?"));
}

describe("文档中心（RIP3 P1-2）", () => {
  const posted: { path: string; body: Record<string, unknown> }[] = [];

  beforeEach(() => {
    posted.length = 0;
    stubFetch((path, init) => {
      if (path.startsWith("/api/documents/doc-")) return DETAIL_STUB;
      if (
        (path === "/api/documents" || path.startsWith("/api/documents?")) &&
        (!init || !init.method || init.method === "GET")
      ) {
        return LIST_STUB;
      }
      if (path === "/api/documents/import" && init?.method === "POST") {
        posted.push({ path, body: JSON.parse(String(init.body)) });
        return IMPORT_STUB;
      }
      return {};
    });
  });

  afterEach(() => {
    cleanup();
    vi.unstubAllGlobals();
  });

  it("首页请求 50 条，旧服务省略分页字段时仍展示返回的全部文档", async () => {
    const items = Array.from({ length: 51 }, (_, index) => ({
      ...LIST_STUB.items[0],
      document_id: `doc-legacy-${index}`,
    }));
    stubFetch((path) => (path.startsWith("/api/documents?") ? { ...LIST_STUB, items } : {}));
    window.history.pushState({}, "", "/documents");
    render(<App />);
    await screen.findByTestId("doc-card-doc-legacy-50");
    expect(listRequests()).toEqual([FIRST_PAGE]);
    expect(screen.getAllByTestId("doc-id")).toHaveLength(51);
    expect(screen.queryByRole("button", { name: "下一页" })).toBeNull();
  });

  it("翻页透传游标，每次仅展示当前页并关闭历史，支持逐页返回", async () => {
    const thirdPage = `${FIRST_PAGE}&cursor=third`;
    stubFetch((path) => {
      if (path === FIRST_PAGE) return FIRST_LIST;
      if (path === SECOND_PAGE)
        return { ...FIRST_LIST, items: [LIST_STUB.items[1]], next_cursor: "third" };
      if (path === thirdPage) return LAST_LIST;
      if (path === `/api/documents/${DETAIL_STUB.document_id}`) return DETAIL_STUB;
      if (path === "/api/documents/doc-last") return { document_id: "doc-last", revisions: [] };
      return {};
    });
    window.history.pushState({}, "", "/documents");
    render(<App />);
    const previous = () => screen.getByRole<HTMLButtonElement>("button", { name: "上一页" });
    const next = () => screen.getByRole<HTMLButtonElement>("button", { name: "下一页" });
    fireEvent.click(await screen.findByTestId(`doc-card-${DETAIL_STUB.document_id}`));
    await screen.findByTestId("doc-revisions");
    expect(previous().disabled).toBe(true);
    expect(listRequests()).toEqual([FIRST_PAGE]);

    fireEvent.click(next());
    expect(screen.queryByTestId("doc-revisions")).toBeNull();
    expect((await screen.findByTestId("doc-id")).textContent).toBe("doc-empty-0002");
    fireEvent.click(next());
    fireEvent.click(await screen.findByTestId("doc-card-doc-last"));
    await screen.findByTestId("doc-revisions");
    expect(screen.getAllByTestId("doc-id")).toHaveLength(1);
    expect(next().disabled).toBe(true);

    fireEvent.click(previous());
    expect(screen.queryByTestId("doc-revisions")).toBeNull();
    expect((await screen.findByTestId("doc-id")).textContent).toBe("doc-empty-0002");
    fireEvent.click(previous());
    await screen.findByTestId(`doc-card-${DETAIL_STUB.document_id}`);
    expect(previous().disabled).toBe(true);
    expect(listRequests()).toEqual([FIRST_PAGE, SECOND_PAGE, thirdPage, SECOND_PAGE, FIRST_PAGE]);
  });

  it("翻页中切换工作区，从新首页读取并忽略迟到的旧页", async () => {
    const otherPage = "/api/documents?workspace=notes%26drafts&limit=50";
    let finish!: (value: typeof LAST_LIST) => void;
    const pending = new Promise<typeof LAST_LIST>((resolve) => {
      finish = resolve;
    });
    let signal: AbortSignal | null | undefined;
    stubFetch((path, init) => {
      if (path === FIRST_PAGE) return FIRST_LIST;
      if (path === SECOND_PAGE) {
        signal = init?.signal;
        return pending;
      }
      if (path === otherPage) return { workspace: "notes&drafts", items: [] };
      return {};
    });
    window.history.pushState({}, "", "/documents");
    render(<App />);
    fireEvent.click(await screen.findByRole("button", { name: "下一页" }));
    expect(screen.queryAllByTestId("doc-id")).toHaveLength(0);
    fireEvent.change(screen.getByTestId("doc-workspace"), { target: { value: "notes&drafts" } });
    await screen.findByText(/暂无文档/);
    expect(listRequests()).toEqual([FIRST_PAGE, SECOND_PAGE, otherPage]);
    expect(signal?.aborted).toBe(true);
    await act(async () => finish(LAST_LIST));
    expect(screen.queryByRole("button", { name: "上一页" })).toBeNull();
    expect(screen.queryByTestId("doc-card-doc-last")).toBeNull();
    expect(screen.getByText(/暂无文档/)).toBeTruthy();
  });

  it("先点 A 再点 B，迟到的 A 不覆盖 B 的版本历史", async () => {
    let finish!: (value: typeof DETAIL_STUB) => void;
    const pending = new Promise<typeof DETAIL_STUB>((resolve) => {
      finish = resolve;
    });
    let signal: AbortSignal | null | undefined;
    stubFetch((path, init) => {
      if (path === FIRST_PAGE) return LIST_STUB;
      if (path === `/api/documents/${DETAIL_STUB.document_id}`) {
        signal = init?.signal;
        return pending;
      }
      if (path === "/api/documents/doc-empty-0002")
        return { document_id: "doc-empty-0002", revisions: [] };
      return {};
    });
    window.history.pushState({}, "", "/documents");
    render(<App />);
    fireEvent.click(await screen.findByTestId(`doc-card-${DETAIL_STUB.document_id}`));
    fireEvent.click(screen.getByTestId("doc-card-doc-empty-0002"));
    expect((await screen.findByTestId("doc-revisions")).textContent).toContain("doc-empty-0002");
    await act(async () => finish(DETAIL_STUB));
    expect(screen.getByTestId("doc-revisions").textContent).toContain("doc-empty-0002");
    expect(signal?.aborted).toBe(true);
  });

  it("切到空工作区立即关闭历史，不重复请求原文档", async () => {
    const detailPath = `/api/documents/${DETAIL_STUB.document_id}`;
    stubFetch((path) => {
      if (path === FIRST_PAGE) return LIST_STUB;
      if (path === "/api/documents?workspace=empty&limit=50")
        return { items: [], workspace: "empty" };
      if (path === detailPath) return DETAIL_STUB;
      return {};
    });
    window.history.pushState({}, "", "/documents");
    render(<App />);
    fireEvent.click(await screen.findByTestId(`doc-card-${DETAIL_STUB.document_id}`));
    await screen.findByTestId("doc-revisions");
    fireEvent.change(screen.getByTestId("doc-workspace"), { target: { value: "empty" } });
    expect(screen.queryByTestId("doc-revisions")).toBeNull();
    await screen.findByText(/暂无文档/);
    expect(screen.queryByTestId("doc-revisions")).toBeNull();
    expect(vi.mocked(fetch).mock.calls.filter(([path]) => path === detailPath)).toHaveLength(1);
  });

  it("列表渲染：ID/标题/来源数/版本数 + 诚实空态不在场", async () => {
    window.history.pushState({}, "", "/documents");
    render(<App />);
    expect(await screen.findByTestId("doc-card-doc-18e7f12ebc0d14cb0000")).toBeTruthy();
    expect(screen.getByTestId("doc-card-doc-empty-0002")).toBeTruthy();
    expect(screen.getAllByTestId("doc-source-count").length).toBe(2);
    expect(screen.getByTestId("doc-upload-form")).toBeTruthy();
  });

  it("行点击取版本历史：SUPERSEDED 与 CURRENT 双行在列（历史可访问）", async () => {
    window.history.pushState({}, "", "/documents");
    render(<App />);
    await screen.findByTestId("doc-card-doc-18e7f12ebc0d14cb0000");
    fireEvent.click(screen.getByTestId("doc-card-doc-18e7f12ebc0d14cb0000"));
    const panel = await screen.findByTestId("doc-revisions");
    expect(panel.textContent).toContain("SUPERSEDED");
    expect(panel.textContent).toContain("CURRENT");
    expect(panel.textContent).toContain("native-1.0");
  });

  it("上传流：base64 → POST /api/documents/import → 复用标注如实显示", async () => {
    window.history.pushState({}, "", "/documents");
    render(<App />);
    await screen.findByTestId("doc-card-doc-18e7f12ebc0d14cb0000");
    const file = new File(["# 文档内容\n"], "sample.md", { type: "text/markdown" });
    const input = screen.getByTestId("doc-file") as HTMLInputElement;
    fireEvent.change(input, { target: { files: [file] } });
    fireEvent.change(screen.getByTestId("doc-title"), { target: { value: "REST 导入样本" } });
    fireEvent.click(screen.getByTestId("doc-upload-submit"));
    expect(await screen.findByTestId("doc-upload-result")).toBeTruthy();
    expect(screen.getByTestId("doc-upload-result").textContent).toContain("复用");
    expect(posted.length).toBe(1);
    expect(posted[0]?.body.title).toBe("REST 导入样本");
    expect(posted[0]?.body.filename).toBe("sample.md");
    expect(String(posted[0]?.body.content_base64).length).toBeGreaterThan(0);
    expect(listRequests()).toEqual([FIRST_PAGE, FIRST_PAGE]);
  });

  it("后续页导入成功只刷新首页，关闭历史并显示新增文档", async () => {
    let imported = false;
    stubFetch((path, init) => {
      if (path === FIRST_PAGE) {
        if (!imported) return FIRST_LIST;
        return {
          ...FIRST_LIST,
          items: [{ ...LIST_STUB.items[0], document_id: IMPORT_STUB.document_id }],
        };
      }
      if (path === SECOND_PAGE) return LAST_LIST;
      if (path === "/api/documents/doc-last") return { document_id: "doc-last", revisions: [] };
      if (path === "/api/documents/import" && init?.method === "POST") {
        imported = true;
        return IMPORT_STUB;
      }
      return {};
    });
    window.history.pushState({}, "", "/documents");
    render(<App />);
    fireEvent.click(await screen.findByRole("button", { name: "下一页" }));
    fireEvent.click(await screen.findByTestId("doc-card-doc-last"));
    await screen.findByTestId("doc-revisions");
    fireEvent.change(screen.getByTestId("doc-file"), {
      target: { files: [new File(["hello"], "notes.txt")] },
    });
    fireEvent.click(screen.getByTestId("doc-upload-submit"));
    await screen.findByTestId("doc-upload-result");
    expect(listRequests()).toEqual([FIRST_PAGE, SECOND_PAGE, FIRST_PAGE]);
    await screen.findByTestId(`doc-card-${IMPORT_STUB.document_id}`);
    expect(screen.queryByTestId("doc-revisions")).toBeNull();
    expect(screen.queryByTestId("doc-card-doc-last")).toBeNull();
  });

  it("切换工作区后旧上传完成，保留当前标题且不刷新新工作区", async () => {
    let finish!: (value: typeof IMPORT_STUB) => void;
    const pending = new Promise<typeof IMPORT_STUB>((resolve) => {
      finish = resolve;
    });
    stubFetch((path, init) => {
      if (path === FIRST_PAGE) return LIST_STUB;
      if (path === "/api/documents?workspace=other&limit=50")
        return { items: [], workspace: "other" };
      if (init?.method === "POST") {
        posted.push({ path, body: JSON.parse(String(init.body)) });
        return pending;
      }
      return {};
    });
    window.history.pushState({}, "", "/documents");
    render(<App />);
    const title = (await screen.findByTestId("doc-title")) as HTMLInputElement;
    fireEvent.change(title, { target: { value: "Original" } });
    fireEvent.change(screen.getByTestId("doc-file"), {
      target: { files: [new File(["hello"], "a.txt")] },
    });
    fireEvent.click(screen.getByTestId("doc-upload-submit"));
    await waitFor(() =>
      expect(posted).toEqual([
        {
          path: "/api/documents/import",
          body: expect.objectContaining({
            title: "Original",
            workspace: "default",
            filename: "a.txt",
            content_base64: "aGVsbG8=",
          }),
        },
      ]),
    );
    fireEvent.change(screen.getByTestId("doc-workspace"), { target: { value: "other" } });
    await screen.findByText(/暂无文档/);
    fireEvent.change(title, { target: { value: "Next" } });
    await act(async () => finish(IMPORT_STUB));
    expect(title.value).toBe("Next");
    expect(screen.queryByTestId("doc-upload-result")).toBeNull();
    expect(listRequests()).toEqual([FIRST_PAGE, "/api/documents?workspace=other&limit=50"]);
  });

  it("无文件提交被前端拦截（不发起 POST）", async () => {
    window.history.pushState({}, "", "/documents");
    render(<App />);
    await screen.findByTestId("doc-card-doc-18e7f12ebc0d14cb0000");
    fireEvent.change(screen.getByTestId("doc-title"), { target: { value: "无文件" } });
    fireEvent.click(screen.getByTestId("doc-upload-submit"));
    expect(await screen.findByTestId("doc-upload-error")).toBeTruthy();
    expect(screen.getByTestId("doc-upload-error").textContent).toContain("请选择文件");
    expect(posted.length).toBe(0);
  });
});
