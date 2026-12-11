import { expect, test } from "@playwright/test";
import AxeBuilder from "@axe-core/playwright";

const apiBase = process.env.RIP_TEST_API_BASE || "http://127.0.0.1:17800";
const token = process.env.RIP_TEST_TOKEN || "";
const auth = { Authorization: `Bearer ${token}` };

const coreReadRoutes = [
  "/api/overview",
  "/api/stats",
  "/api/resources",
  "/api/reviews",
  "/api/tasks",
  "/api/knowledge",
  "/api/tools",
  "/api/mcp-catalog",
  "/api/runs",
  "/api/runtime",
  "/api/agents",
  "/api/agent-runs",
  "/api/workflows",
  "/api/workflow-runs",
  "/api/plugins",
  "/api/projects",
  "/api/research/assets",
  "/api/research/plans",
  "/api/retrieval-evaluation",
  "/api/qrel-review",
  "/api/metrics",
];

test.describe("RIP 3.0 live API acceptance", () => {
  test("rejects missing credentials and serves authenticated read surfaces", async ({
    request,
  }) => {
    const denied = await request.get(`${apiBase}/api/overview`);
    expect(denied.status()).toBe(401);

    const failures: string[] = [];
    for (const route of coreReadRoutes) {
      const response = await request.get(`${apiBase}${route}`, { headers: auth });
      if (response.status() !== 200) {
        failures.push(
          `${route}: HTTP ${response.status()} ${(await response.text()).slice(0, 240)}`,
        );
        continue;
      }
      const contentType = response.headers()["content-type"] || "";
      if (!contentType.includes("application/json"))
        failures.push(`${route}: non-JSON content-type ${contentType}`);
      try {
        await response.json();
      } catch {
        failures.push(`${route}: invalid JSON response`);
      }
    }
    expect(failures, failures.join("\n")).toEqual([]);
  });

  test("creates a ToolRun through the authenticated T0-only API and reads it back", async ({
    request,
  }) => {
    const denied = await request.post(`${apiBase}/api/tool-runs`, {
      data: {
        tool_id: "rip.kb.keyword_search",
        input: { keyword: "nmap", per_group_limit: 2 },
      },
    });
    expect(denied.status()).toBe(401);

    const response = await request.post(`${apiBase}/api/tool-runs`, {
      headers: auth,
      data: {
        tool_id: "rip.kb.keyword_search",
        input: { keyword: "nmap", per_group_limit: 2 },
        workspace_id: "p6-toolrun-api",
      },
    });
    expect(response.status()).toBe(201);
    const created = await response.json();
    expect(created.ok).toBe(true);
    expect(created.run_id).toMatch(/^rn-/);
    expect(created.tool_id).toBe("rip.kb.keyword_search");
    expect(created.status).toBe("SUCCEEDED");
    expect(created.evidence_id).toMatch(/^ev-/);
    expect(created.execution_policy).toMatchObject({
      permission_level: "T0",
      network: "none",
      secrets: "none",
    });

    const detailResponse = await request.get(
      `${apiBase}/api/runs?run_id=${encodeURIComponent(created.run_id)}`,
      { headers: auth },
    );
    expect(detailResponse.status()).toBe(200);
    const detail = await detailResponse.json();
    expect(detail.run.run_id).toBe(created.run_id);
    expect(detail.run.status).toBe("SUCCEEDED");
    expect(detail.run.tool_id).toBe("rip.kb.keyword_search");
    // caller 归属是这条断链的核心证据：API 层解析出的调用方必须和数据库行
    // 里落下的 caller_id 一致。这里不能写死某个 seed 的 caller 名——测试夹具
    // 一换名就假失败，而真正要守的是"两者相等且非空"。
    expect(created.requested_by, "API must resolve a caller from the bearer token").toBeTruthy();
    expect(detail.run.caller_id).toBe(created.requested_by);
    expect(
      detail.evidence.some(
        (evidence: { evidence_id: string }) => evidence.evidence_id === created.evidence_id,
      ),
    ).toBe(true);
    expect(detail.correlation.evidence_ids).toContain(created.evidence_id);
    expect(created.requested_by).toMatch(/\S/);

    const evidenceDetailResponse = await request.get(
      `${apiBase}/api/research/evidence/${encodeURIComponent(created.evidence_id)}`,
      { headers: auth },
    );
    expect(evidenceDetailResponse.status()).toBe(200);
    const evidenceDetail = await evidenceDetailResponse.json();
    expect(evidenceDetail.available).toBe(true);
    expect(evidenceDetail.evidence.evidence_id).toBe(created.evidence_id);
    expect(evidenceDetail.evidence.source_pk).toBe(created.run_id);
    expect(evidenceDetail.run_id).toBe(created.run_id);
    expect(evidenceDetail.evidence.content_hash).toMatch(/^[a-f0-9]{64}$/);

    const invalid = await request.post(`${apiBase}/api/tool-runs`, {
      headers: auth,
      data: {
        tool_id: "rip.kb.keyword_search",
        input: { keyword: "nmap" },
        unexpected: true,
      },
    });
    expect(invalid.status()).toBe(400);
    expect((await invalid.json()).error.code).toBe("bad_tool_run_fields");
  });

  test("creates a draft research verification plan and reads it back", async ({ request }) => {
    const createdResponse = await request.post(`${apiBase}/api/research/plans`, {
      headers: auth,
      data: {
        title: "RIP3 P6 isolated plan-create acceptance",
        task_ref: "p6-e2e-plan-create",
        workspace_id: "default",
        target_summary: "isolated local acceptance; no execution dispatched",
      },
    });
    expect(createdResponse.status()).toBe(201);
    const created = await createdResponse.json();
    expect(created.plan_id).toMatch(/^vp-/);
    expect(created.status).toBe("draft");
    expect(created.title).toBe("RIP3 P6 isolated plan-create acceptance");

    const detailResponse = await request.get(
      `${apiBase}/api/research/plans/${encodeURIComponent(created.plan_id)}`,
      {
        headers: auth,
      },
    );
    expect(detailResponse.status()).toBe(200);
    const detail = await detailResponse.json();
    expect(detail.plan.plan_id).toBe(created.plan_id);
    expect(
      detail.events.some((event: { event_type?: string }) => event.event_type === "plan_created"),
    ).toBe(true);

    const invalid = await request.post(`${apiBase}/api/research/plans`, {
      headers: auth,
      data: { title: "" },
    });
    expect(invalid.status()).toBe(400);
    expect((await invalid.json()).error.code).toBe("bad_plan_title");
  });

  test("creates a research task through RTIS and reads the authoritative task back", async ({
    request,
  }) => {
    const denied = await request.post(`${apiBase}/api/tasks`, {
      data: { objective: "must be authenticated" },
    });
    expect(denied.status()).toBe(401);

    const stamp = `${Date.now()}`;
    const createdResponse = await request.post(`${apiBase}/api/tasks`, {
      headers: auth,
      data: {
        objective: `Isolated RTIS task creation ${stamp}`,
        target: "localhost-only acceptance",
        task_type: "recon",
        authorized_assets: ["localhost"],
        excluded_assets: ["out-of-scope.local"],
      },
    });
    expect(createdResponse.status()).toBe(201);
    const created = await createdResponse.json();
    expect(created.source).toBe("rtis");
    expect(created.item.task_id).toMatch(/^rtis-/);
    expect(created.item.state).toBe("CREATED");

    const detailResponse = await request.get(
      `${apiBase}/api/tasks?task_id=${encodeURIComponent(created.item.task_id)}`,
      { headers: auth },
    );
    expect(detailResponse.status()).toBe(200);
    const detail = await detailResponse.json();
    expect(detail.source).toBe("rtis");
    expect(detail.item.task_id).toBe(created.item.task_id);
    expect(detail.item.objective).toBe(`Isolated RTIS task creation ${stamp}`);

    const listResponse = await request.get(`${apiBase}/api/tasks?limit=200`, { headers: auth });
    expect(listResponse.status()).toBe(200);
    const list = await listResponse.json();
    expect(
      list.items.some((item: { task_id: string }) => item.task_id === created.item.task_id),
    ).toBe(true);

    const invalid = await request.post(`${apiBase}/api/tasks`, {
      headers: auth,
      data: {
        objective: "invalid scope",
        authorized_assets: ["same.local"],
        excluded_assets: ["same.local"],
      },
    });
    expect(invalid.status()).toBe(400);
    expect((await invalid.json()).error.code).toBe("task_scope_conflict");
  });

  test("executes a read-only knowledge ToolRun through a workflow and exposes it", async ({
    request,
  }) => {
    const workflowId = `wf-p6-api-tool-${Date.now()}`;
    const saved = await request.post(`${apiBase}/api/workflows`, {
      headers: auth,
      data: {
        definition: {
          schema: "workflow/definition-v1",
          workflow_id: workflowId,
          version: 1,
          name: "RIP3 P6 read-only ToolRun",
          graph: {
            nodes: [
              { id: "start", type: "start" },
              {
                id: "search",
                type: "tool",
                params: {
                  tool_id: "rip.kb.keyword_search",
                  input: { keyword: "nmap", per_group_limit: 2 },
                },
              },
              { id: "done", type: "end" },
            ],
            edges: [
              { from: "start", to: "search" },
              { from: "search", to: "done" },
            ],
          },
        },
      },
    });
    expect(saved.status()).toBe(200);

    const accepted = await request.post(`${apiBase}/api/workflow-runs`, {
      headers: auth,
      data: { workflow_id: workflowId, input: { acceptance_case: "read-only-toolrun" } },
    });
    expect(accepted.status()).toBe(200);
    const { run_id: runId } = await accepted.json();
    const detailUrl = `${apiBase}/api/workflow-runs?id=${encodeURIComponent(runId)}`;
    await expect
      .poll(
        async () => {
          const response = await request.get(detailUrl, { headers: auth });
          if (response.status() !== 200) return "missing";
          return (await response.json()).run?.state;
        },
        { timeout: 30_000 },
      )
      .toBe("succeeded");

    const detail = await (await request.get(detailUrl, { headers: auth })).json();
    const toolNode = detail.nodes.find((node: { node_id: string }) => node.node_id === "search");
    expect(toolNode.state).toBe("succeeded");
    expect(toolNode.tool_run_id).toMatch(/^rn-/);

    const toolRunResponse = await request.get(
      `${apiBase}/api/runs?run_id=${encodeURIComponent(toolNode.tool_run_id)}`,
      { headers: auth },
    );
    expect(toolRunResponse.status()).toBe(200);
    const toolRun = (await toolRunResponse.json()).run;
    expect(toolRun.tool_id).toBe("rip.kb.keyword_search");
    expect(toolRun.status).toBe("SUCCEEDED");
    expect(toolRun.trace_id).toBe(runId);

    const listResponse = await request.get(
      `${apiBase}/api/runs?tool_id=rip.kb.keyword_search&limit=20`,
      { headers: auth },
    );
    expect(listResponse.status()).toBe(200);
    const runList = await listResponse.json();
    expect(
      runList.items.some((item: { run_id: string }) => item.run_id === toolNode.tool_run_id),
    ).toBe(true);
  });

  test("runs a human-gated workflow through pause, approval resume, trace and completion", async ({
    request,
  }) => {
    const workflowId = "wf-p6-e2e-human-approval";
    const put = await request.post(`${apiBase}/api/workflows`, {
      headers: auth,
      data: {
        definition: {
          schema: "workflow/definition-v1",
          workflow_id: workflowId,
          version: 1,
          name: "RIP3 P6 human approval E2E",
          graph: {
            nodes: [
              { id: "start", type: "start" },
              {
                id: "review",
                type: "human",
                params: { prompt: "Approve isolated E2E continuation?", key: "approval" },
              },
              { id: "done", type: "end" },
            ],
            edges: [
              { from: "start", to: "review" },
              { from: "review", to: "done" },
            ],
          },
        },
      },
    });
    expect(put.status()).toBe(200);
    expect((await put.json()).result).toBe("put");

    const accepted = await request.post(`${apiBase}/api/workflow-runs`, {
      headers: auth,
      data: { workflow_id: workflowId, input: { acceptance_case: "human-gate" } },
    });
    expect(accepted.status()).toBe(200);
    const runRequest = await accepted.json();
    expect(runRequest.result).toBe("accepted");
    expect(runRequest.run_id).toMatch(/^wfr-/);

    const detailUrl = `${apiBase}/api/workflow-runs?id=${encodeURIComponent(runRequest.run_id)}`;
    await expect
      .poll(
        async () => {
          const response = await request.get(detailUrl, { headers: auth });
          if (response.status() !== 200) return "missing";
          const detail = await response.json();
          return detail.run?.state === "paused" && detail.control?.awaiting_approval
            ? "awaiting_approval"
            : detail.run?.state;
        },
        { timeout: 20_000 },
      )
      .toBe("awaiting_approval");

    const resume = await request.post(
      `${apiBase}/api/workflow-runs/${encodeURIComponent(runRequest.run_id)}/resume`,
      {
        headers: auth,
        data: { inject: { approval: { ok: true, reviewer: "p6-e2e" } } },
      },
    );
    expect(resume.status()).toBe(200);
    expect((await resume.json()).result).toBe("accepted");

    await expect
      .poll(
        async () => {
          const response = await request.get(detailUrl, { headers: auth });
          if (response.status() !== 200) return "missing";
          const detail = await response.json();
          return detail.run?.state;
        },
        { timeout: 20_000 },
      )
      .toBe("succeeded");

    const completed = await (await request.get(detailUrl, { headers: auth })).json();
    expect(completed.control.awaiting_approval).toBe(false);
    expect(completed.control.approval).toMatchObject({
      approval: { ok: true, reviewer: "p6-e2e" },
    });
    expect(
      completed.nodes.some(
        (node: { node_id: string; state: string }) =>
          node.node_id === "done" && node.state === "succeeded",
      ),
    ).toBe(true);
    expect(completed.run.trace_id).toBeTruthy();

    const trace = await request.get(
      `${apiBase}/api/traces?id=${encodeURIComponent(completed.run.trace_id)}`,
      { headers: auth },
    );
    expect(trace.status()).toBe(200);
    expect((await trace.json()).available).toBe(true);
  });

  test("enforces required identifiers and query scopes", async ({ request }) => {
    const cases = [
      ["/api/traces", 400],
      ["/api/research/evidence", 400],
      ["/api/research/coverage", 400],
    ] as const;
    for (const [route, expectedStatus] of cases) {
      const response = await request.get(`${apiBase}${route}`, { headers: auth });
      expect(response.status(), route).toBe(expectedStatus);
      expect(response.headers()["content-type"] || "").toContain("application/json");
    }
  });

  test("keeps evaluator characterization distinct from human ground truth", async ({ request }) => {
    const evaluation = await request.get(`${apiBase}/api/retrieval-evaluation`, { headers: auth });
    expect(evaluation.status()).toBe(200);
    const report = await evaluation.json();
    expect(report.available).toBe(true);
    expect(report.evaluation_mode).toBe("ai-assisted-characterization");
    expect(report.human_ground_truth_claim).toBe(false);
    expect(report.queries_labeled).toBe(42);
    expect(report.labeled_row_count).toBe(301);
    expect(report.source_snapshot_sha256).toMatch(/^[a-f0-9]{64}$/);

    const reviewIndex = await request.get(`${apiBase}/api/qrel-review`, { headers: auth });
    expect(reviewIndex.status()).toBe(200);
    const review = await reviewIndex.json();
    expect(review.available).toBe(true);
    expect(review.human_review_enabled).toBe(false);
    expect(review.source_configured).toBe(false);

    // The server must refuse to create a review batch without an explicitly configured,
    // ungraded source snapshot. This is expected in the isolated read-only E2E profile.
    const reviewerWrite = await request.post(`${apiBase}/api/qrel-review/batches`, {
      headers: auth,
      data: { batch_id: "p5-qrel-e2e-must-be-denied" },
    });
    expect(reviewerWrite.status()).toBe(503);
    expect((await reviewerWrite.json()).error.code).toBe("qrel_task_snapshot_not_configured");
  });
});

test.describe("RIP 3.0 live browser acceptance", () => {
  test("audits representative workspaces for serious accessibility violations", async ({
    page,
  }) => {
    const routes = ["/", "/research/qrel-review", "/research/tasks", "/knowledge", "/tools"];
    const violations: string[] = [];

    await page.addInitScript((authToken) => {
      localStorage.setItem("rip_auth_token", authToken);
    }, token);

    for (const route of routes) {
      await page.goto(route);
      await expect(
        page.locator("main h1, main h2").first(),
        `heading missing at ${route}`,
      ).toBeVisible();
      const report = await new AxeBuilder({ page })
        .withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa", "best-practice"])
        .analyze();
      for (const violation of report.violations) {
        if (violation.impact === "critical" || violation.impact === "serious") {
          violations.push(`${route}: ${violation.id} (${violation.impact}) — ${violation.help}`);
        }
      }
    }

    expect(violations, violations.join("\\n")).toEqual([]);
  });
  test.beforeEach(async ({ page }) => {
    await page.addInitScript((authToken) => {
      localStorage.setItem("rip_auth_token", authToken);
    }, token);
  });

  test("creates a draft plan from the Research Plans workspace", async ({ page }) => {
    // 标题带运行序号：计划是**追加**写入的，固定标题在第二次跑就会命中两条
    // 同名行，strict mode 直接把断言打死（不是功能坏了，是测试不幂等）。
    const stamp = `${Date.now()}`.slice(-8);
    const title = `RIP3 P6 browser plan-create ${stamp}`;
    await page.goto("/research/plans");
    const form = page.getByRole("form", { name: "创建验证计划" });
    await expect(form).toBeVisible();
    await form.getByRole("textbox").nth(0).fill(title);
    await form.getByRole("textbox").nth(1).fill(`p6-browser-plan-create-${stamp}`);
    await form.getByRole("textbox").nth(2).fill("isolated browser test only");
    await form.getByRole("button", { name: "创建计划" }).click();
    await expect(page.getByText(title)).toBeVisible();
    await expect(page.getByText("draft").first()).toBeVisible();
  });

  test("creates an RTIS task from the Research Tasks workspace without dispatching tools", async ({
    page,
  }) => {
    const stamp = `${Date.now()}`;
    const objective = `Isolated browser RTIS task ${stamp}`;
    await page.goto("/research/tasks");
    const form = page.getByRole("form", { name: "创建研究任务" });
    await expect(form).toBeVisible();
    await form.getByLabel("研究目标 *").fill(objective);
    await form.getByLabel("目标 / 范围").fill("localhost-only browser acceptance");
    await form.getByLabel("授权资产声明").fill("localhost");
    await form.getByRole("button", { name: "创建任务" }).click();
    await expect(page).toHaveURL(/\/research\/tasks\/rtis-/);
    await expect(page.getByText(objective)).toBeVisible();
    await expect(page.getByText("CREATED", { exact: true }).first()).toBeVisible();
  });

  test("runs a T0 local ToolRun from Tool Detail and opens its Run record", async ({ page }) => {
    await page.goto("/tools/rip.kb.keyword_search");
    await expect(page.getByTestId("tool-run-panel")).toBeVisible();
    await expect(page.getByTestId("tool-run-submit")).toBeEnabled();
    await page
      .getByTestId("tool-run-input")
      .fill(JSON.stringify({ keyword: "nmap", per_group_limit: 2 }, null, 2));
    await page.getByTestId("tool-run-submit").click();
    const result = page.getByTestId("tool-run-result");
    await expect(result).toBeVisible({ timeout: 30_000 });
    await expect(result.getByText("SUCCEEDED", { exact: true })).toBeVisible();
    await expect(result.getByText(/rn-/)).toBeVisible();
    await expect(result.getByRole("link", { name: /^ev-/ })).toBeVisible();
    const runHref = await result.getByRole("link", { name: "查看 Run 详情" }).getAttribute("href");
    await result.getByRole("link", { name: /^ev-/ }).click();
    await expect(page).toHaveURL(/\/research\/evidence\/ev-/);
    await expect(page.getByTestId("tool-evidence-detail")).toBeVisible();
    await expect(page.getByTestId("evidence-content-hash")).toContainText(/[a-f0-9]{64}/);
    expect(runHref).toMatch(/^\/runs\/rn-/);

    await page.goto(runHref!);
    await expect(page).toHaveURL(/\/runs\/rn-/);
    await expect(page.getByText("rip.kb.keyword_search").first()).toBeVisible();
    await expect(page.getByText("SUCCEEDED", { exact: true }).first()).toBeVisible();
  });

  test("runs and resumes a human-gated workflow from Workflow Studio", async ({ page }) => {
    const workflowId = `wf-p6-browser-human-${Date.now()}`;
    const definition = {
      schema: "workflow/definition-v1",
      workflow_id: workflowId,
      version: 1,
      name: "RIP3 P6 browser human gate",
      graph: {
        nodes: [
          { id: "start", type: "start" },
          {
            id: "review",
            type: "human",
            params: { prompt: "Approve isolated browser E2E continuation?", key: "approval" },
          },
          { id: "done", type: "end" },
        ],
        edges: [
          { from: "start", to: "review" },
          { from: "review", to: "done" },
        ],
      },
    };
    const saved = await page.request.post(`${apiBase}/api/workflows`, {
      headers: auth,
      data: { definition },
    });
    expect(saved.status()).toBe(200);

    await page.goto("/workflows");
    await page.getByTestId("workflow-id-select").fill(workflowId);
    await page.getByTestId("run-input-json").fill('{"acceptance_case":"browser-human-gate"}');
    await page.getByTestId("run-start-btn").click();
    await expect(page.getByTestId("awaiting-approval-badge")).toBeVisible({ timeout: 20_000 });
    await expect(page.getByTestId("approval-request-view")).toBeVisible();
    await page
      .getByTestId("resume-inject-input")
      .fill('{"approval":{"ok":true,"reviewer":"p6-browser-e2e"}}');
    await page.getByTestId("run-resume-btn").click();
    await expect(page.getByText("succeeded", { exact: true }).first()).toBeVisible({
      timeout: 20_000,
    });
    await expect(page.locator('a[href^="/traces?id="]')).toBeVisible();
  });

  test("runs a read-only ToolRun from Workflow Studio and opens its Run detail", async ({
    page,
  }) => {
    const workflowId = `wf-p6-browser-tool-${Date.now()}`;
    const saved = await page.request.post(`${apiBase}/api/workflows`, {
      headers: auth,
      data: {
        definition: {
          schema: "workflow/definition-v1",
          workflow_id: workflowId,
          version: 1,
          name: "RIP3 P6 browser read-only ToolRun",
          graph: {
            nodes: [
              { id: "start", type: "start" },
              {
                id: "search",
                type: "tool",
                params: {
                  tool_id: "rip.kb.keyword_search",
                  input: { keyword: "nmap", per_group_limit: 2 },
                },
              },
              { id: "done", type: "end" },
            ],
            edges: [
              { from: "start", to: "search" },
              { from: "search", to: "done" },
            ],
          },
        },
      },
    });
    expect(saved.status()).toBe(200);

    await page.goto("/workflows");
    await page.getByTestId("workflow-id-select").fill(workflowId);
    await page
      .getByTestId("run-input-json")
      .fill('{"acceptance_case":"browser-read-only-toolrun"}');
    await page.getByTestId("run-start-btn").click();

    const toolNode = page.getByTestId("workflow-node-row").filter({ hasText: "search" });
    await expect(toolNode.getByText("succeeded", { exact: true })).toBeVisible({ timeout: 30_000 });
    const toolRunLink = toolNode.getByRole("link", { name: /tool_run rn-/ });
    await expect(toolRunLink).toBeVisible();
    await toolRunLink.click();
    await expect(page).toHaveURL(/\/runs\/rn-/);
    await expect(page.getByText("rip.kb.keyword_search")).toBeVisible();
    await expect(page.getByText("SUCCEEDED", { exact: true }).first()).toBeVisible();
  });

  test("renders evaluator evidence and protects human-review controls", async ({ page }) => {
    const apiFailures: string[] = [];
    const pageErrors: string[] = [];
    page.on("response", (response) => {
      if (response.url().includes("/api/") && response.status() >= 500) {
        apiFailures.push(`${response.status()} ${response.url()}`);
      }
    });
    page.on("pageerror", (error) => pageErrors.push(error.message));

    await page.goto("/research/qrel-review");
    await expect(page.getByTestId("qrel-review-page")).toBeVisible();
    await expect(page.getByTestId("automated-retrieval-evaluation")).toBeVisible();
    await expect(page.getByText("非人工真值").first()).toBeVisible();
    await expect(page.getByText("42 / 301").first()).toBeVisible();
    await expect(page.getByRole("heading", { name: "检索相关性人工评审" })).toBeVisible();

    const screenshot = process.env.RIP_TEST_SCREENSHOT;
    if (screenshot) await page.screenshot({ path: screenshot, fullPage: true });

    expect(apiFailures, apiFailures.join("\n")).toEqual([]);
    expect(pageErrors, pageErrors.join("\n")).toEqual([]);
  });

  test("opens all core workspaces without route crashes or server errors", async ({ page }) => {
    const routes = [
      "/",
      "/projects",
      "/knowledge",
      "/tools",
      "/runs",
      "/runtime",
      "/plugins",
      "/research",
      "/agents",
      "/workflows",
      "/settings",
    ];
    const failures: string[] = [];
    const pageErrors: string[] = [];
    page.on("response", (response) => {
      if (response.url().includes("/api/") && response.status() >= 500) {
        failures.push(`${response.status()} ${response.url()}`);
      }
    });
    page.on("pageerror", (error) => pageErrors.push(error.message));

    for (const route of routes) {
      await page.goto(route);
      await expect(
        page.locator("main h1, main h2").first(),
        `heading missing at ${route}`,
      ).toBeVisible();
      await expect(page.getByText("页面出错了")).toHaveCount(0);
    }
    expect(failures, failures.join("\n")).toEqual([]);
    expect(pageErrors, pageErrors.join("\n")).toEqual([]);
  });
});
