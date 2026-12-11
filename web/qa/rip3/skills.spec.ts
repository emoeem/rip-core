import { expect, test, type Page } from "@playwright/test";
import AxeBuilder from "@axe-core/playwright";

const apiBase = process.env.RIP_TEST_API_BASE ?? "http://127.0.0.1:17800";
const token = process.env.RIP_TEST_TOKEN ?? "";

const auth = {
  Authorization: `Bearer ${token}`,
  "Content-Type": "application/json",
};

async function signedIn(page: Page) {
  await page.addInitScript((value) => {
    window.localStorage.setItem("rip_auth_token", value as string);
  }, token);
}

test.describe("skill catalog", () => {
  test("lists the real skill catalogue from the API", async ({ page, request }) => {
    const probe = await request.get(`${apiBase}/api/skills?limit=5`, { headers: auth });
    expect(probe.status()).toBe(200);
    const probeBody = await probe.json();
    expect(probeBody.available).toBe(true);
    // 125 条技能来自 ETL 导入；空目录说明 seed 没到位，此时不该假装通过。
    expect(probeBody.total).toBeGreaterThan(100);
    const first: { skill_id: string; roles: string[] } = probeBody.items[0];
    expect(Array.isArray(first.roles)).toBe(true);

    await signedIn(page);
    await page.goto("/skills");
    await expect(page.getByTestId("skills-page")).toBeVisible();
    await expect(page.getByTestId("skills-list-panel")).toContainText("125");
    await expect(page.getByTestId(`skill-row-${first.skill_id}`)).toBeVisible();
  });

  test("filters by role with comma boundaries and reloads the list", async ({ page, request }) => {
    await signedIn(page);
    await page.goto("/skills");
    await expect(page.getByTestId("skills-list-panel")).toContainText("125");

    const recon = await request.get(`${apiBase}/api/skills?role=recon&limit=100`, {
      headers: auth,
    });
    expect(recon.status()).toBe(200);
    const reconBody = await recon.json();
    expect(reconBody.total).toBeGreaterThan(0);
    expect(reconBody.total).toBeLessThan(125);

    await page.getByTestId("skills-role").fill("recon");
    await expect(page.getByTestId("skills-list-panel")).toContainText(`（${reconBody.total} / `);
  });

  test("reads a skill body and shows its hash and size", async ({ page, request }) => {
    await signedIn(page);
    await page.goto("/skills");
    await expect(page.getByTestId("skills-list-panel")).toBeVisible();

    // 列表按 updated_at 倒序且只取前 100 条（共 125），目标技能不一定在首页
    // ——先用关键词把它筛出来，否则断言在数据漂移后必然落空。
    await page.getByTestId("skills-keyword").fill("active-scan");
    await page.getByTestId("skill-row-active-scan").click();
    await expect(page.getByTestId("skill-body-panel")).toBeVisible();
    await expect(page.getByTestId("skill-body-text")).toContainText("active-scan");

    const body = await request.get(`${apiBase}/api/skills/active-scan/body`, { headers: auth });
    expect(body.status()).toBe(200);
    const payload = await body.json();
    await expect(page.getByTestId("skill-body-size")).toHaveText(String(payload.size_bytes));
    await expect(page.getByTestId("skill-body-sha")).toContainText(
      payload.content_sha256.slice(0, 16),
    );
  });

  test("a malformed skill body reference is reported, not rendered as content", async ({
    page,
    request,
  }) => {
    // 直接打 API：路径穿越型的 id 必须在进入文件系统前被拒。
    const response = await request.get(`${apiBase}/api/skills/..%2F..%2Fetc%2Fpasswd/body`, {
      headers: auth,
    });
    expect([400, 404]).toContain(response.status());
    const payload = await response.json();
    expect(JSON.stringify(payload)).not.toContain("root:");
  });

  test("is free of serious accessibility violations", async ({ page }) => {
    await signedIn(page);
    await page.goto("/skills");
    await expect(page.getByTestId("skills-list-panel")).toBeVisible();
    const results = await new AxeBuilder({ page })
      .withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa", "best-practice"])
      .analyze();
    const serious = results.violations.filter(
      (v) => v.impact === "serious" || v.impact === "critical",
    );
    expect(serious.map((v) => `${v.id}: ${v.help}`)).toEqual([]);
  });
});

test.describe("skill tool dependencies", () => {
  test("shows the candidate tool dependency edges for a skill", async ({ page, request }) => {
    // 依赖视图的存在理由：146 条 USES_TOOL 候选边在库里躺着，却没有任何界面
    // 能回答"这条技能要用哪些工具"。先断言 API 真有边，再验界面能显示——空集
    // 上的"渲染成功"不构成证据。
    const probe = await request.get(`${apiBase}/api/skills/graph?skill=active-scan&limit=200`, {
      headers: auth,
    });
    expect(probe.status()).toBe(200);
    const graph = await probe.json();
    expect(graph.count).toBeGreaterThan(0);
    expect(graph.items[0].relation_type).toBe("USES_TOOL");
    expect(graph.items[0].review_status).toBe("CANDIDATE");

    await signedIn(page);
    await page.goto("/skills");
    await page.getByTestId("skills-keyword").fill("active-scan");
    await page.getByTestId("skill-row-active-scan").click();
    await expect(page.getByTestId("skill-tools-panel")).toBeVisible();
    await expect(page.getByTestId("skill-tools-summary")).toContainText(String(graph.count));
    await expect(page.getByTestId("skill-tools-list")).toContainText("nmap");
  });

  test("the dependency panel always states a conclusion, never an empty div", async ({ page }) => {
    await signedIn(page);
    await page.goto("/skills");
    await page.getByTestId("skills-keyword").fill("active-scan");
    await page.getByTestId("skill-row-active-scan").click();
    // 依赖面板必须给出「有候选」或「没有候选」二选一的可读结论；一个空 div
    // 会让读者以为加载失败，而加载失败与"确实没有依赖"是两件事。
    const panel = page.getByTestId("skill-tools-panel");
    await expect(panel).toBeVisible();
    const list = panel.getByTestId("skill-tools-list");
    const empty = panel.getByText(/还没有候选工具依赖/);
    await expect(list.or(empty).first()).toBeVisible();
  });
});
