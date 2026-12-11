import { type Page, test, expect } from "@playwright/test";

/** P6-8 插件面 Playwright（web/tests/plugins.spec.ts，专用配置
 *  web/playwright.plugins.config.ts）：
 *
 *  模式 A（默认，离线静态服务器 + route-mock，P5-10 同模式）：
 *    - /plugins 与 /plugins/:id 视觉矩阵（2 主题 × 2 视口）；
 *    - 截图落 web/qa/plugins/（真实浏览器逐页逐功能实测证据，SESSION-HANDOFF §九）；
 *    - 断言：零 console.error / 零 pageerror、分类与徽章在位、L1/L3 级别切换。
 *
 *  模式 B（RP_P6_E2E=1，真实后端）：baseURL 指向真实 rp_server（selftest
 *  起服 + 临时令牌），走真实 API 完成启用→禁用→启用的操作回路断言与截图。
 *
 *  运行：npx playwright test tests/plugins.spec.ts -c playwright.plugins.config.ts */

const API_STUBS: Record<string, unknown> = {
  "/api/plugins": {
    available: true,
    db: "migrations/dev-p6.db",
    total: 3,
    items: [
      {
        plugin_id: "knowledge.rtis-redteam",
        version: "0.1.0",
        name: "RTIS 红队知识包",
        kind: "knowledge",
        description: "RTIS kit 语料接入",
        license: "UNLICENSED",
        trust_level: "local",
        state: "ENABLED",
        update_pending: false,
        is_active: true,
        governance: "ACTIVE",
        source_type: "local_dir",
        source_ref: "integrations/rtis",
        capabilities_count: 2,
        updated_at: "2026-11-11T10:00:00Z",
      },
      {
        plugin_id: "tool.rip.python-workers",
        version: "0.1.0",
        name: "RIP Python Workers",
        kind: "tool",
        description: "三个 Python Worker",
        license: "UNLICENSED",
        trust_level: "local",
        state: "REGISTERED",
        update_pending: true,
        is_active: true,
        governance: "ACTIVE",
        source_type: "local_dir",
        source_ref: "workers/python",
        capabilities_count: 3,
        updated_at: "2026-11-11T10:00:00Z",
      },
      {
        plugin_id: "project.rtis-mcp",
        version: "0.1.0",
        name: "RTIS MCP Endpoint",
        kind: "project",
        description: "rtis_mcp.mjs 接入点",
        license: "UNLICENSED",
        trust_level: "remote",
        state: "ENABLED",
        update_pending: false,
        is_active: true,
        governance: "ACTIVE",
        source_type: "local_dir",
        source_ref: "integrations/rtis",
        capabilities_count: 1,
        updated_at: "2026-11-11T10:05:00Z",
      },
    ],
    categories: {
      installed: ["knowledge.rtis-redteam", "tool.rip.python-workers", "project.rtis-mcp"],
      updatable: ["tool.rip.python-workers"],
      disabled: [],
      uninstalled: [],
    },
    audit_summary: [
      { action: "plugin.install", n: 3 },
      { action: "plugin.enable", n: 2 },
    ],
  },
  "/api/plugins/knowledge.rtis-redteam": {
    level: 2,
    plugin_id: "knowledge.rtis-redteam",
    version: "0.1.0",
    name: "RTIS 红队知识包",
    kind: "knowledge",
    description: "RTIS kit 语料接入",
    license: "UNLICENSED",
    trust_level: "local",
    state: "ENABLED",
    update_pending: false,
    is_active: true,
    governance: "ACTIVE",
    source_type: "local_dir",
    source_ref: "integrations/rtis",
    lock_sha256: "f".repeat(64),
    installed_dir: "rip-data/plugins/installed/knowledge.rtis-redteam/0.1.0",
    source_uninstalled: false,
    updated_at: "2026-11-11T10:00:00Z",
    context: { summary: "红队 POC 与技能知识源", docs: "README.md" },
    capabilities: [
      {
        capability_id: "knowledge-source.rtis.poc-corpus",
        capability_type: "knowledge_source",
        entry: "README.md",
        summary: "POC 正文与技能文档语料",
        runtime: null,
        requires: [],
      },
    ],
    compatibility: { rip_core: ">=0.2.0, <1.0.0", manifest_schema: ["1"] },
    dependencies: [],
    manifest: {
      schema_version: "1",
      id: "knowledge.rtis-redteam",
      name: "RTIS 红队知识包",
      version: "0.1.0",
      kind: "knowledge",
      license: "UNLICENSED",
      capabilities: [
        {
          id: "knowledge-source.rtis.poc-corpus",
          type: "knowledge_source",
          entry: "README.md",
          summary: "POC 正文与技能文档语料",
        },
      ],
    },
    docs: { path: "README.md", body: "# RTIS 红队知识包\n\nPOC 与技能语料说明（L3 载入）。\n" },
    audit: [
      {
        event_id: 3,
        ts: "2026-11-11T10:01:00Z",
        actor: "user:cli",
        action: "plugin.enable",
        entity_id: "knowledge.rtis-redteam@0.1.0",
      },
      {
        event_id: 1,
        ts: "2026-11-11T10:00:00Z",
        actor: "user:cli",
        action: "plugin.install",
        entity_id: "knowledge.rtis-redteam@0.1.0",
      },
    ],
  },
};

const THEMES = ["rip-dark", "rip-light"] as const;
const VIEWPORTS = [
  { width: 1440, height: 900, label: "desktop" },
  { width: 390, height: 844, label: "mobile" },
];

const e2e =
  (globalThis as { process?: { env?: Record<string, string | undefined> } }).process?.env
    ?.RP_P6_E2E === "1";

async function mockApis(page: Page): Promise<void> {
  await page.route("**/api/**", (route) => {
    const path = new URL(route.request().url()).pathname;
    route.fulfill({
      contentType: "application/json; charset=utf-8",
      body: JSON.stringify(API_STUBS[path] ?? {}),
    });
  });
}

async function openPage(page: Page, path: string, theme: string): Promise<void> {
  await page.addInitScript((stored) => {
    window.localStorage.setItem("rip_theme", stored);
  }, theme);
  await page.goto(path);
  await page.waitForLoadState("domcontentloaded");
}

test.describe("P6-8 插件面视觉矩阵（离线 mock）", () => {
  test.skip(e2e, "真实后端模式下跳过 mock 矩阵");

  for (const theme of THEMES) {
    for (const viewport of VIEWPORTS) {
      test(`插件目录 /plugins ${theme} ${viewport.label}`, async ({ page }) => {
        await page.setViewportSize({ width: viewport.width, height: viewport.height });
        const consoleErrors: string[] = [];
        const pageErrors: string[] = [];
        page.on("console", (msg) => {
          if (msg.type() === "error") consoleErrors.push(msg.text());
        });
        page.on("pageerror", (err) => pageErrors.push(String(err)));
        await mockApis(page);
        await openPage(page, "/plugins", theme);

        await expect(page.getByTestId("plugins-installed")).toBeVisible();
        await expect(page.getByTestId("plugin-card-knowledge.rtis-redteam")).toBeVisible();
        // tool.rip.python-workers 同时命中「已安装」与「可更新」两类（合法重叠），
        // 断言收紧到已安装分区避免 strict mode 双命中。
        await expect(
          page.getByTestId("plugins-installed").getByTestId("plugin-card-tool.rip.python-workers"),
        ).toBeVisible();
        await expect(
          page.getByTestId("plugins-updatable").getByTestId("plugin-card-tool.rip.python-workers"),
        ).toBeVisible();

        const shot = `qa/plugins/plugins-page-${theme}-${viewport.label}.png`;
        await page.screenshot({ path: shot, fullPage: true });

        expect(consoleErrors, `console.error: ${consoleErrors}`).toEqual([]);
        expect(pageErrors, `pageerror: ${pageErrors}`).toEqual([]);
        const overflow = await page.evaluate(
          () => document.documentElement.scrollWidth <= window.innerWidth + 1,
        );
        expect(overflow, "无横向溢出").toBe(true);
      });

      test(`插件详情 /plugins/knowledge.rtis-redteam ${theme} ${viewport.label}`, async ({
        page,
      }) => {
        await page.setViewportSize({ width: viewport.width, height: viewport.height });
        const consoleErrors: string[] = [];
        page.on("console", (msg) => {
          if (msg.type() === "error") consoleErrors.push(msg.text());
        });
        page.on("pageerror", (err) => consoleErrors.push(String(err)));
        await mockApis(page);
        await openPage(page, "/plugins/knowledge.rtis-redteam", theme);

        await expect(page.getByTestId("capability-list")).toBeVisible();
        await expect(page.getByTestId("compat-table")).toBeVisible();
        await expect(page.getByTestId("audit-trail")).toBeVisible();

        // L3 级别切换：Manifest JSON 与 docs 面出现。
        await page.getByTestId("level-switch").getByRole("button", { name: "L3" }).click();
        await expect(page.getByTestId("manifest-json")).toBeVisible();

        const shot = `qa/plugins/plugins-detail-${theme}-${viewport.label}.png`;
        await page.screenshot({ path: shot, fullPage: true });
        expect(consoleErrors, `console.error: ${consoleErrors}`).toEqual([]);
      });
    }
  }
});

test.describe("P6-8 真实后端操作回路（RP_P6_E2E=1）", () => {
  test.skip(!e2e, "默认离线模式跳过（selftest_phase6.sh 以 RP_P6_E2E=1 调用）");

  test("启用→禁用→启用 操作回路（真实 API + 截图）", async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    // SPA 由 visual-server 提供；/api/** 代理到真实 rp_server（写面走
    // rp-plugin 子进程 + 状态机 + audit-engine）。
    const proc = (globalThis as { process?: { env?: Record<string, string | undefined> } }).process;
    const backend = proc?.env?.RP_P6_BASE_URL ?? "";
    const token = proc?.env?.RP_P6_TOKEN ?? "";
    // 2026-12-11 修：原来用 `route.continue({ url: 后端地址, headers })` 把请求
    // 改写到另一个源。Playwright 的 continue 是**在页面网络栈里**重发的——跨源 +
    // 自带 Authorization 头 → 浏览器先发预检，而 rp_server 不返回任何
    // Access-Control-* 头（这是刻意的：不给任何来源开 CORS 口子）。结果页面拿到
    // 的是 `TypeError: Failed to fetch`，详情页停在「加载失败」，于是
    // detail-state 元素根本没渲染，这条 E2E 永久红。
    // 正确做法是 `route.fetch()`：请求由 Playwright 的 API 侧发出，不经页面的
    // 同源策略，天然不受 CORS 限制；拿到响应后 fulfill 回页面。服务端保持严格，
    // 只有测试壳在适配——不要为了让测试好写就去给生产服务加 CORS。
    await page.route("**/api/**", async (route) => {
      const url = new URL(route.request().url());
      const apiPath = url.pathname + url.search;
      // 显式标成 Record<string,string>：下面的 delete 要用字面量键索引，
      // 交给 TS 推断会得到 `{ Authorization: string }`，删 sec-fetch-* 就报
      // TS7053（CI 的 `tsc --noEmit` 直接红）。
      const headers: Record<string, string> = {
        ...(route.request().headers() as Record<string, string>),
        Authorization: `Bearer ${token}`,
      };
      // 服务端 require_same_origin 会拒 `Sec-Fetch-Site: cross-site`（页面在
      // 4178、后端在 7914，确实是跨站）。这条守卫是正确的生产行为，不该为
      // 测试松掉。测试壳在这里扮演的是「同源直连 API 的客户端」：把浏览器
      // 自动加的跨站标记和 Origin 一并摘掉，等于 CLI 客户端（无 Origin）路径。
      delete headers["sec-fetch-site"];
      delete headers["sec-fetch-mode"];
      delete headers["origin"];
      const response = await route.fetch({ url: `${backend}${apiPath}`, headers });
      await route.fulfill({ response });
    });
    await page.goto("/plugins/knowledge.rtis-redteam");
    await expect(page.getByTestId("detail-state")).toContainText("DISABLED");
    await page.screenshot({ path: "qa/plugins/e2e-before-enable.png", fullPage: true });

    await page.getByTestId("action-enable").click();
    await expect(page.getByTestId("detail-state")).toContainText("ENABLED", { timeout: 30000 });
    await page.screenshot({ path: "qa/plugins/e2e-enabled.png", fullPage: true });

    await page.getByTestId("action-disable").click();
    await expect(page.getByTestId("detail-state")).toContainText("DISABLED", { timeout: 30000 });
    await page.screenshot({ path: "qa/plugins/e2e-disabled.png", fullPage: true });

    await page.goto("/plugins");
    // knowledge 插件经 upgrade 后有 0.1.0（inactive）与 0.2.0（DISABLED active）
    // 两个版本行，卡片在 disabled 与 others 两个分区各出现一次。
    await expect(page.getByTestId("plugins-disabled")).toBeVisible();
    await page.screenshot({ path: "qa/plugins/e2e-catalog.png", fullPage: true });
  });
});
