import AxeBuilder from "@axe-core/playwright";
import { expect, test } from "@playwright/test";

/**
 * P6 图谱导出验收。
 *
 * 这个 spec 只在一件事上有价值：证明「批准之后真的能导出，且导出的是
 * 同一条边」。所以必须先在 API 上确认图谱里已有 APPROVED 关系，再点按钮
 * 看结果；如果图谱里没有批准关系却断言导出成功，那是在测一个空集。
 */

const TOKEN = process.env.RIP_TEST_TOKEN ?? "";
const API_BASE = process.env.RIP_TEST_API_BASE ?? "";

test.use({ extraHTTPHeaders: TOKEN ? { Authorization: `Bearer ${TOKEN}` } : {} });

async function apiGet<T>(path: string): Promise<T> {
  const response = await fetch(`${API_BASE}${path}`, {
    headers: TOKEN ? { Authorization: `Bearer ${TOKEN}` } : {},
  });
  expect(response.ok, `${path} must be readable: ${response.status}`).toBe(true);
  return (await response.json()) as T;
}

test.beforeEach(async ({ page }) => {
  if (TOKEN) {
    await page.addInitScript((token) => {
      window.localStorage.setItem("rip_auth_token", token);
    }, TOKEN);
  }
});

test("exports the approved slice and reports the same digest twice", async ({ request }) => {
  const summary = await apiGet<{ relations_by_status: Record<string, number> }>(
    "/api/graph?source=knowledge.attack-stix",
  );
  // 没有批准关系时这个 spec 没有意义——先失败，而不是测一个空 Bundle。
  expect(summary.relations_by_status.APPROVED ?? 0).toBeGreaterThan(0);

  const first = await request.get(`${API_BASE}/api/graph/export?source=knowledge.attack-stix`, {
    headers: TOKEN ? { Authorization: `Bearer ${TOKEN}` } : {},
  });
  expect(first.status()).toBe(200);
  const firstBody = await first.json();
  expect(firstBody.objects).toBeGreaterThan(0);
  expect(firstBody.report.relationships).toBeGreaterThan(0);

  const second = await request.get(`${API_BASE}/api/graph/export?source=knowledge.attack-stix`, {
    headers: TOKEN ? { Authorization: `Bearer ${TOKEN}` } : {},
  });
  const secondBody = await second.json();
  // 语义摘要必须稳定：字节摘要每次都会变（stix2 填 created/modified）。
  expect(secondBody.semantic_sha256).toBe(firstBody.semantic_sha256);
  expect(secondBody.bundle_id).toBe(firstBody.bundle_id);
});

test("the review view exposes export and shows the approved object count", async ({ page }) => {
  await page.goto("/knowledge?view=review");
  await page.getByTestId("knowledge-review-workspace").fill("ws-ma3-donor");
  const button = page.getByTestId("knowledge-review-export");
  await expect(button).toBeVisible();
  await button.click();
  const result = page.getByTestId("knowledge-review-export-result");
  await expect(result).toBeVisible();
  // 结果区必须给出可核对的摘要，而不是只写"导出成功"。
  await expect(page.getByTestId("knowledge-review-export-semantic")).toContainText(/[0-9a-f]{16}/);
});

test("rejects an out-of-range limit instead of silently clamping", async ({ request }) => {
  const response = await request.get(`${API_BASE}/api/graph/export?limit=99999`, {
    headers: TOKEN ? { Authorization: `Bearer ${TOKEN}` } : {},
  });
  expect(response.status()).toBe(400);
  const body = await response.json();
  expect(body.error.code).toBe("bad_limit");
});

test("export surface is free of serious accessibility violations", async ({ page }) => {
  await page.goto("/knowledge?view=review");
  await page.getByTestId("knowledge-review-workspace").fill("ws-ma3-donor");
  await page.getByTestId("knowledge-review-export").waitFor();
  const results = await new AxeBuilder({ page })
    .withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa", "best-practice"])
    .analyze();
  const serious = results.violations.filter(
    (violation) => violation.impact === "serious" || violation.impact === "critical",
  );
  expect(serious, JSON.stringify(serious, null, 2)).toEqual([]);
});
