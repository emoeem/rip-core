import { expect, test } from "@playwright/test";
import AxeBuilder from "@axe-core/playwright";

/** 知识闭环审核面的浏览器验收（P6）。
 *
 *  这一面此前在浏览器里完全不存在：报告摄入产生的 kfc-* 候选、知识卡审核
 *  队列、ATT&CK 图谱聚合三条状态只有 CLI 能看。本 spec 只断言真实存在的
 *  数据与真实拒绝，不对空态做假阳性断言：
 *  - 图谱聚合用生产口径的计数（entity_total / relations_by_status）验真；
 *  - 反馈候选与知识卡用真实工作区（ws-a-… / ws-ma3-donor）取数；
 *  - 决策面板必须要求署名与理由，且**不得**出现「一键全部通过」；
 *  - axe 扫本视图，serious/critical 必须为 0。
 */

const apiBase = process.env.RIP_TEST_API_BASE || "http://127.0.0.1:17800";
const token = process.env.RIP_TEST_TOKEN || "";
const auth = { Authorization: `Bearer ${token}` };

const FEEDBACK_WORKSPACE = "ws-a-236917-1795969201588070932";
const CARD_WORKSPACE = "ws-ma3-donor";

test.describe("Knowledge review workspace", () => {
  test.beforeEach(async ({ page }) => {
    await page.addInitScript((authToken) => {
      localStorage.setItem("rip_auth_token", authToken);
    }, token);
  });

  test("opens the review tab from Knowledge and shows real graph aggregates", async ({ page }) => {
    await page.goto("/knowledge?view=review");
    const view = page.getByTestId("knowledge-review-view");
    await expect(view).toBeVisible();
    // 未填工作区前不发请求，图谱区是显式空态而不是「看起来有数据」。
    await expect(view.getByText("填工作区后加载图谱聚合。")).toBeVisible();
    await expect(view.getByText(/先填工作区/)).toBeVisible();

    await page.getByTestId("knowledge-review-workspace").fill(CARD_WORKSPACE);
    // 图谱聚合来自 rp-graph-review stats 子进程，真实库口径必然有实体。
    await expect(view.getByText("实体总数")).toBeVisible();
    const relations = page.getByTestId("knowledge-review-relations");
    await expect(relations).toBeVisible({ timeout: 30_000 });
    await expect(relations).toContainText("CANDIDATE");
  });

  test("lists real feedback candidates and knowledge cards for their workspaces", async ({
    page,
  }) => {
    // 先确认 API 侧真有数据，避免把「空列表」误当成 UI 正确。
    const feedback = await (
      await page.request.get(
        `${apiBase}/api/feedback-candidates?workspace_id=${FEEDBACK_WORKSPACE}&status=PENDING_REVIEW`,
        { headers: auth },
      )
    ).json();
    expect(feedback.count).toBeGreaterThan(0);
    const cards = await (
      await page.request.get(
        `${apiBase}/api/knowledge-cards?workspace_id=${CARD_WORKSPACE}&status=CANDIDATE`,
        { headers: auth },
      )
    ).json();
    expect(cards.count).toBeGreaterThan(0);

    await page.goto("/knowledge?view=review");
    await page.getByTestId("knowledge-review-workspace").fill(FEEDBACK_WORKSPACE);
    const list = page.getByTestId("knowledge-review-feedback-list");
    await expect(list).toBeVisible({ timeout: 30_000 });
    await expect(list).toContainText("kfc-");
    await expect(list).toContainText("PENDING_REVIEW");

    // 换工作区后卡片队列也要跟着换（不是全局缓存）。
    await page.getByTestId("knowledge-review-workspace").fill(CARD_WORKSPACE);
    const cardList = page.getByTestId("knowledge-review-card-list");
    await expect(cardList).toBeVisible({ timeout: 30_000 });
    await expect(cardList).toContainText("kc-");
    await expect(cardList).toContainText("CANDIDATE");
  });

  test("decision panel demands a reviewer and a reason, and offers no bulk approve", async ({
    page,
  }) => {
    await page.goto("/knowledge?view=review");
    await page.getByTestId("knowledge-review-workspace").fill(CARD_WORKSPACE);
    const cardList = page.getByTestId("knowledge-review-card-list");
    await expect(cardList).toBeVisible({ timeout: 30_000 });

    await expect(page.getByTestId("knowledge-review-decision")).toHaveCount(0);
    await cardList.getByRole("button", { name: "选中" }).first().click();
    const panel = page.getByTestId("knowledge-review-decision");
    await expect(panel).toBeVisible();
    await expect(panel.getByRole("button", { name: "批准" })).toBeVisible();
    await expect(panel.getByRole("button", { name: "隔离" })).toBeVisible();
    await expect(panel.getByRole("button", { name: "拒绝" })).toBeVisible();

    // 空署名/空理由必须被前端拦下，且不发请求。
    await panel.getByRole("button", { name: "批准" }).click();
    await expect(page.getByTestId("knowledge-review-error")).toContainText("署名与理由均为必填");

    // 不存在批量批准入口：筛选切换按钮只有状态名，没有「全部」类动词。
    const switcher = page.getByTestId("knowledge-review-card-switch");
    const labels = await switcher.getByRole("button").allInnerTexts();
    expect(labels.sort()).toEqual(["APPROVED", "CANDIDATE", "QUARANTINED", "REJECTED"]);
  });

  test("is free of serious accessibility violations", async ({ page }) => {
    await page.goto("/knowledge?view=review");
    await page.getByTestId("knowledge-review-workspace").fill(CARD_WORKSPACE);
    await expect(page.getByTestId("knowledge-review-card-list")).toBeVisible({ timeout: 30_000 });
    const report = await new AxeBuilder({ page })
      .withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa", "best-practice"])
      .analyze();
    const blocking = report.violations.filter(
      (violation) => violation.impact === "critical" || violation.impact === "serious",
    );
    expect(
      blocking.map((violation) => `${violation.id} (${violation.impact}) — ${violation.help}`),
      blocking.map((v) => `${v.id}: ${v.nodes.length} nodes`).join("\n"),
    ).toEqual([]);
  });
});
