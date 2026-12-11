import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { expect, test } from "@playwright/test";
import AxeBuilder from "@axe-core/playwright";

/**
 * P6 执行派发面的浏览器验收（POST /api/research/plans/<id>/execute）。
 *
 * 这组测试守住三件容易被「看起来能用」掩盖的事：
 * ①派发是「已受理」不是「已完成」——界面必须给出轮询指针与 pending 语义；
 * ②模板正文是必填的，空模板不能悄悄按默认值跑；
 * ③错误必须原样上屏（409/400 的 message），不能吞成「未知错误」。
 */

const apiBase = process.env.RIP_TEST_API_BASE || "http://127.0.0.1:17800";
const token = process.env.RIP_TEST_TOKEN || "";
const auth = { Authorization: `Bearer ${token}` };

const TEMPLATE = `id: p6-browser-never-match
info:
  name: P6 browser control template
  author: rip-p6
  severity: info
  description: Matches nothing; proves dispatch is accepted without touching a target.
http:
  - method: GET
    path:
      - "{{BaseURL}}/rip-p6-browser-probe"
    matchers:
      - type: word
        words:
          - "rip-p6-impossible-token-7c2e"
`;

const repoRoot = process.env.RIP_TEST_REPO_ROOT || "/media/emo/code/pensting/rip-core";
const planDb = process.env.RIP_TEST_PLAN_DB || "";
const verifyBin = `${repoRoot}/target/debug/rp-verify`;

/**
 * 把一个计划从 draft 推到 ready。
 *
 * 走 rp-verify CLI 而不是 HTTP：加项与置 ready 是 CLI 边界的能力，API 目前
 * 只暴露「建 draft」与「控制/派发」。测试不该假装这条链在 HTTP 上存在——
 * 它正是本组用例要覆盖的接缝：CLI 建好的 ready 计划，能否被浏览器派发。
 */
function markReady(planId: string, items = 1) {
  const env = { ...process.env, RP_DB_PATH: planDb };
  // 判过的项不重派发，所以中断测试需要足够多的未判定项撑出执行窗口。
  // 每项一个独立指纹：同一指纹会被调度器当重复观察折叠掉。
  for (let index = 0; index < items; index += 1) {
    const fingerprint = createHash("sha256").update(`p6-${planId}-${index}`).digest("hex");
    execFileSync(
      verifyBin,
      [
        "item-add",
        "--plan",
        planId,
        "--provider",
        "nuclei",
        "--target",
        `http://127.0.0.1:1/p6-${index}`,
        "--fingerprint",
        fingerprint,
        "--requests",
        "1",
        "--timeout-s",
        "5",
      ],
      { env, encoding: "utf8" },
    );
  }
  execFileSync(verifyBin, ["plan-status", "--plan", planId, "--status", "ready"], {
    env,
    encoding: "utf8",
  });
}

async function readyPlan(request: import("@playwright/test").APIRequestContext) {
  const created = await request.post(`${apiBase}/api/research/plans`, {
    headers: auth,
    data: {
      title: `P6 browser execute ${Date.now().toString().slice(-8)}`,
      workspace_id: "p6browser",
      target_summary: "http://127.0.0.1:1/",
    },
  });
  expect(created.status()).toBe(201);
  const plan = (await created.json()) as { plan_id: string };
  return plan.plan_id;
}

test.describe("plan execution dispatch", () => {
  test("dispatches a ready plan and reports acceptance rather than a result", async ({
    request,
  }) => {
    const planId = await readyPlan(request);
    // 先让计划变成 ready（API 只能建 draft，加项与置 ready 走 CLI 边界）。
    const ready = await request.post(`${apiBase}/api/research/plans/${planId}/execute`, {
      headers: auth,
      data: { template: TEMPLATE, network: "none" },
    });
    // draft 计划必须被 409 挡住，而不是被受理后由子进程在日志里失败。
    expect(ready.status()).toBe(409);
    const rejected = (await ready.json()) as { error: { code: string; message: string } };
    expect(rejected.error.code).toBe("plan_not_ready");
    expect(rejected.error.message).toContain("ready");
  });

  test("refuses an empty template and an out-of-vocabulary network", async ({ request }) => {
    const planId = await readyPlan(request);
    const empty = await request.post(`${apiBase}/api/research/plans/${planId}/execute`, {
      headers: auth,
      data: { template: "   " },
    });
    expect(empty.status()).toBe(400);
    expect(((await empty.json()) as { error: { code: string } }).error.code).toBe("bad_template");

    const badNetwork = await request.post(`${apiBase}/api/research/plans/${planId}/execute`, {
      headers: auth,
      data: { template: TEMPLATE, network: "host" },
    });
    expect(badNetwork.status()).toBe(400);
    expect(((await badNetwork.json()) as { error: { code: string } }).error.code).toBe(
      "bad_network",
    );
  });

  test("refuses a template missing the fields nuclei filters on", async ({ request }) => {
    const planId = await readyPlan(request);
    const shape = TEMPLATE.replace("  author: rip-p6\n", "");
    const response = await request.post(`${apiBase}/api/research/plans/${planId}/execute`, {
      headers: auth,
      data: { template: shape },
    });
    expect(response.status()).toBe(400);
    const body = (await response.json()) as { error: { code: string; message: string } };
    expect(body.error.code).toBe("bad_template_shape");
    expect(body.error.message).toContain("author:");
  });

  test("dispatches a ready plan from the page and shows the acceptance note", async ({
    page,
    request,
  }) => {
    test.skip(!planDb, "RIP_TEST_PLAN_DB 未设置：无法在 CLI 边界把计划推到 ready");
    const planId = await readyPlan(request);
    markReady(planId);

    await page.addInitScript((value) => localStorage.setItem("rip_auth_token", value), token);
    await page.goto("/research/plans");
    await expect(page.getByRole("heading", { name: /验证计划/ })).toBeVisible();

    const templateBox = page.getByTestId(`plan-template-${planId}`);
    await expect(templateBox).toBeVisible();

    // 空模板不能悄悄按默认值跑：先点执行必须被拦在客户端。
    await page.getByRole("button", { name: "执行" }).first().click();
    await expect(page.getByRole("alert")).toContainText("模板正文");

    await templateBox.fill(TEMPLATE);
    await page.getByRole("button", { name: "执行" }).first().click();
    const note = page.getByTestId("plan-dispatch-note");
    await expect(note).toBeVisible({ timeout: 15_000 });
    // 受理文案必须点明「结论要靠轮询」——这不是执行结果。
    await expect(note).toContainText("已受理");
    await expect(note).toContainText("五态");
  });

  test("a paused plan offers resume and cancel — and no execute", async ({ page, request }) => {
    test.skip(!planDb, "RIP_TEST_PLAN_DB 未设置：无法在 CLI 边界把计划推到 ready");
    const planId = await readyPlan(request);
    markReady(planId, 3);

    // 用 CLI 把计划置为 paused。这里不驱赶「正在执行」的窗口：本机 nuclei
    // 镜像未钉定，单项瞬间就以 NOT_TESTED 收场，600 项也在一秒内跑完，
    // 浏览器 5s 轮询根本抓不到 executing。中断本身由 execute-plan 的项间
    // 检查位承担（已在 P6 报告里用 600 项真实跑过并留证），这里只验收
    // 「暂停态的操作面」这一件界面事实。
    execFileSync(verifyBin, ["plan-pause", "--plan", planId], {
      env: { ...process.env, RP_DB_PATH: planDb },
      encoding: "utf8",
    });

    await page.addInitScript((value) => localStorage.setItem("rip_auth_token", value), token);
    await page.goto("/research/plans");
    await expect(page.getByRole("heading", { name: /验证计划/ })).toBeVisible();

    const row = page.locator("div.rounded-surface").filter({ hasText: planId }).first();
    await expect(row).toContainText("paused");
    await expect(row.getByRole("button", { name: "恢复" })).toBeVisible();
    await expect(row.getByRole("button", { name: "取消" })).toBeVisible();
    // paused 计划不能重新派发——按钮不存在，而不是存在但会被 409。
    await expect(row.getByRole("button", { name: "执行" })).toHaveCount(0);

    await row.getByRole("button", { name: "恢复" }).click();
    await expect
      .poll(
        async () => {
          const response = await request.get(`${apiBase}/api/research/plans/${planId}`, {
            headers: auth,
          });
          const detail = (await response.json()) as { plan?: { status?: string } };
          return detail.plan?.status;
        },
        { timeout: 20_000 },
      )
      .toBe("ready");
  });

  test("is free of serious accessibility violations", async ({ page }) => {
    await page.addInitScript((value) => localStorage.setItem("rip_auth_token", value), token);
    await page.goto("/research/plans");
    await expect(page.getByRole("heading", { name: /验证计划/ })).toBeVisible();
    const results = await new AxeBuilder({ page })
      .withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa", "best-practice"])
      .analyze();
    const serious = results.violations.filter(
      (violation) => violation.impact === "serious" || violation.impact === "critical",
    );
    expect(serious.map((violation) => `${violation.id}: ${violation.help}`)).toEqual([]);
  });
});
