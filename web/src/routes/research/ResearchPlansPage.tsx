import { translateUi } from "../../i18n";
/** 验证计划列表与控制面（P5-6，Phase 5 §4.5.B/§5.9）：/api/research/plans
 *  真实列表（rp-verify plan-list 子进程读面）+ 计划状态过滤 + 五态结果计数
 *  展示 + 暂停/恢复/取消控制（POST /api/research/plans/<id>/<action> 经
 *  rp-verify 子进程，服务端零直连 SQL 写）。
 *
 *  状态语义（020 词表 / PlanStatus domain）：executing 计划在项间检查位响应
 *  暂停/取消（跨进程经 SQLite 状态行传播）；paused 计划经恢复回到 ready 后
 *  由 rp-verify execute-plan 续跑（幂等只派发未判定项）。本页只渲染可用的
 *  控制按钮，不渲染编造的操作。
 *
 *  P6 补位：ready 计划可直接派发执行（POST /api/research/plans/<id>/execute）。
 *  nuclei 模板必须由调用方给出正文——模板是检测逻辑，平台不生成、也不替
 *  调用方挑服务端路径；接口立即返回「已受理」，结论要靠轮询五态拿到。 */

import { useMemo, useState, type FormEvent } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { useApi } from "../../lib/hooks";
import { apiSend, ApiError } from "../../lib/api";
import { EmptyPanel, ErrorPanel, PageHeader, SkeletonPanel } from "../../components/ui";
import { FilterSearch, FilterSelect } from "../../components/data";
import { formatDateTime } from "../../lib/format";
import {
  PLAN_STATUSES,
  PLAN_STATUS_TONES,
  RESULT_STATUSES,
  RESULT_STATUS_TONES,
  type PlanExecuteAccepted,
  type ResearchPlanList,
  type ResearchPlanRow,
} from "./shared";

type ControlAction = "pause" | "resume" | "cancel" | "execute" | "report";

/** 状态 → 可用控制动作（§5.9：暂停/恢复/取消；终态不可迁出，不渲染按钮）。
 *  只有 ready 能派发：execute-plan 在 CLI 侧也拒绝其他状态，界面不制造
 *  一个按下去必然 409 的按钮。 */
function controlActions(plan: ResearchPlanRow): ControlAction[] {
  switch (plan.status) {
    case "ready":
      return ["execute"];
    case "executing":
      return ["pause", "cancel"];
    case "paused":
      return ["resume", "cancel"];
    case "completed":
      return plan.task_ref ? ["report"] : [];
    default:
      return [];
  }
}

const ACTION_LABELS: Record<ControlAction, string> = {
  execute: "执行",
  pause: "暂停",
  resume: "恢复",
  cancel: "取消",
  report: "生成报告",
};

const NETWORK_MODES = ["none", "egress"] as const;

export function ResearchPlansPage() {
  const [statusFilter, setStatusFilter] = useState("all");
  const [textFilter, setTextFilter] = useState("");
  const [busyPlan, setBusyPlan] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [newTitle, setNewTitle] = useState("");
  const [newTaskRef, setNewTaskRef] = useState("");
  const [newTarget, setNewTarget] = useState("");
  const [creating, setCreating] = useState(false);
  const [createError, setCreateError] = useState<string | null>(null);
  const [executeTemplates, setExecuteTemplates] = useState<Record<string, string>>({});
  const [executeNetworks, setExecuteNetworks] = useState<Record<string, string>>({});
  const [dispatchNote, setDispatchNote] = useState<string | null>(null);
  const queryClient = useQueryClient();
  // 活跃计划（executing/paused）轮询 5s：控制动作落在别的进程（CLI 子进程
  // 项间检查位），列表状态需要自动跟随后端收敛。
  const list = useApi<ResearchPlanList>("/api/research/plans?limit=100");

  const plans = list.data?.items ?? [];
  const filtered = useMemo(() => {
    const needle = textFilter.trim().toLowerCase();
    return plans.filter((plan) => {
      if (statusFilter !== "all" && plan.status !== statusFilter) return false;
      if (!needle) return true;
      return [plan.title ?? "", plan.plan_id, plan.task_ref ?? ""]
        .join("\n")
        .toLowerCase()
        .includes(needle);
    });
  }, [plans, statusFilter, textFilter]);

  async function createPlan(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    setCreating(true);
    setCreateError(null);
    try {
      await apiSend<ResearchPlanRow>("POST", "/api/research/plans", {
        title: newTitle.trim(),
        task_ref: newTaskRef.trim() || undefined,
        workspace_id: "default",
        target_summary: newTarget.trim() || undefined,
      });
      setNewTitle("");
      setNewTaskRef("");
      setNewTarget("");
      await queryClient.invalidateQueries({ queryKey: ["api", "/api/research/plans?limit=100"] });
    } catch (sendError) {
      setCreateError(sendError instanceof ApiError ? sendError.message : translateUi("未知错误"));
    } finally {
      setCreating(false);
    }
  }

  async function runControl(plan: ResearchPlanRow, action: ControlAction) {
    setBusyPlan(plan.plan_id);
    setActionError(null);
    try {
      if (action === "execute") {
        // 模板正文必填：检测逻辑由调用方提供，平台不生成、也不接受服务端
        // 路径（那等于把「读服务器任意文件」包装成模板）。
        const template = executeTemplates[plan.plan_id] ?? "";
        if (!template.trim()) {
          setActionError(translateUi("执行前请先粘贴 nuclei 模板正文（检测逻辑不由平台生成）。"));
          return;
        }
        const accepted = await apiSend<PlanExecuteAccepted>(
          "POST",
          `/api/research/plans/${encodeURIComponent(plan.plan_id)}/execute`,
          { template, network: executeNetworks[plan.plan_id] ?? "none" },
        );
        setDispatchNote(
          `${translateUi("已受理")}（pid ${accepted.pid}，network ${accepted.network}）：` +
            translateUi("结论在计划项的五态里，需轮询；模板摘要") +
            ` ${accepted.template_sha256.slice(0, 16)}…`,
        );
      } else if (action === "report") {
        const generated = await apiSend<{
          report_id: string;
          evaluation_status: string;
        }>("POST", `/api/research/plans/${encodeURIComponent(plan.plan_id)}/report`);
        setDispatchNote(
          `${translateUi("报告已生成")} ${generated.report_id} · ` +
            `${translateUi("评估状态")} ${generated.evaluation_status} · ` +
            translateUi("缺少独立 ground truth 时不会标为 PASS。"),
        );
      } else {
        await apiSend<{ plan_id: string; status: string }>(
          "POST",
          `/api/research/plans/${encodeURIComponent(plan.plan_id)}/${action}`,
        );
      }
      await queryClient.invalidateQueries({ queryKey: ["api", "/api/research/plans?limit=100"] });
    } catch (sendError) {
      if (sendError instanceof ApiError) {
        setActionError(
          `${translateUi(ACTION_LABELS[action])}${translateUi("失败")}（${plan.plan_id}）：${sendError.message}`,
        );
      } else {
        setActionError(
          `${translateUi(ACTION_LABELS[action])}${translateUi("失败")}（${plan.plan_id}）：${translateUi("未知错误")}`,
        );
      }
    } finally {
      setBusyPlan(null);
    }
  }

  if (list.loading) {
    return (
      <div>
        <PageHeader title={translateUi("验证计划")} />
        <SkeletonPanel lines={6} />
      </div>
    );
  }
  if (list.error !== null) {
    return (
      <div>
        <PageHeader title={translateUi("验证计划")} />
        <ErrorPanel error={list.error} onRetry={list.retry} />
      </div>
    );
  }

  return (
    <div className="space-y-4">
      <PageHeader title={`${translateUi("验证计划")}（${plans.length}）`} />
      <form
        onSubmit={(event) => void createPlan(event)}
        className="rounded-surface border border-edge bg-base-100 p-4"
        aria-label={translateUi("创建验证计划")}
      >
        <div className="grid gap-3 md:grid-cols-3">
          <label className="form-control gap-1">
            <span className="text-xs text-muted">{translateUi("计划标题")} *</span>
            <input
              className="input input-sm input-bordered w-full"
              value={newTitle}
              onChange={(event) => setNewTitle(event.target.value)}
              maxLength={200}
              required
            />
          </label>
          <label className="form-control gap-1">
            <span className="text-xs text-muted">{translateUi("任务引用（可选）")}</span>
            <input
              className="input input-sm input-bordered w-full font-mono"
              value={newTaskRef}
              onChange={(event) => setNewTaskRef(event.target.value)}
              maxLength={128}
              pattern="[A-Za-z0-9._:-]*"
            />
          </label>
          <label className="form-control gap-1">
            <span className="text-xs text-muted">{translateUi("目标摘要（可选）")}</span>
            <input
              className="input input-sm input-bordered w-full"
              value={newTarget}
              onChange={(event) => setNewTarget(event.target.value)}
              maxLength={512}
            />
          </label>
        </div>
        <div className="mt-3 flex flex-wrap items-center justify-between gap-3">
          <p className="text-[11px] text-muted">
            {translateUi("新计划以 draft 状态创建；执行前仍需配置计划项、目标授权与预算。")}
          </p>
          <button
            className="btn btn-primary btn-sm"
            type="submit"
            disabled={creating || !newTitle.trim()}
          >
            {creating ? translateUi("创建中…") : translateUi("创建计划")}
          </button>
        </div>
        {createError ? (
          <p role="alert" className="mt-2 text-xs text-error">
            {createError}
          </p>
        ) : null}
      </form>
      <div className="flex flex-wrap items-center gap-3">
        <FilterSearch
          label={translateUi("搜索")}
          value={textFilter}
          onChange={setTextFilter}
          placeholder={translateUi("按标题/ID/任务引用过滤")}
        />
        <FilterSelect
          label={translateUi("状态")}
          value={statusFilter}
          onChange={setStatusFilter}
          options={[
            { value: "all", label: translateUi("全部状态") },
            ...PLAN_STATUSES.map((s) => ({ value: s, label: s })),
          ]}
        />
        {actionError ? (
          <p role="alert" className="text-xs text-error">
            {actionError}
          </p>
        ) : null}
      </div>
      {filtered.length === 0 ? (
        <EmptyPanel text={translateUi("没有匹配的验证计划；可在上方创建草稿计划。")} />
      ) : (
        <div className="space-y-3">
          {filtered.map((plan) => {
            const actions = controlActions(plan);
            const counts = plan.result_counts ?? {};
            return (
              <div
                key={plan.plan_id}
                className="rounded-surface border border-edge bg-base-100 p-4"
              >
                <div className="flex flex-wrap items-start justify-between gap-3">
                  <div className="min-w-0">
                    <div className="flex flex-wrap items-center gap-2">
                      <span
                        className={`badge badge-sm ${PLAN_STATUS_TONES[plan.status] ?? "badge-ghost"}`}
                      >
                        {plan.status}
                      </span>
                      <p className="truncate text-sm font-medium">{plan.title ?? "(无标题)"}</p>
                    </div>
                    <p className="mt-1 font-mono text-[11px] text-muted">
                      {plan.plan_id}
                      {plan.task_ref ? ` · ${plan.task_ref}` : ""}
                    </p>
                  </div>
                  <div className="flex items-center gap-2">
                    {actions.map((action) => (
                      <button
                        key={action}
                        type="button"
                        className={`btn btn-xs ${action === "cancel" ? "btn-outline btn-error" : "btn-outline"}`}
                        disabled={busyPlan === plan.plan_id}
                        onClick={() => void runControl(plan, action)}
                      >
                        {translateUi(ACTION_LABELS[action])}
                      </button>
                    ))}
                  </div>
                </div>
                {actions.includes("execute") ? (
                  <div className="mt-3 space-y-2">
                    <label className="form-control gap-1">
                      <span className="text-xs text-muted">
                        {translateUi("nuclei 模板正文（必填，检测逻辑不由平台生成）")} *
                      </span>
                      <textarea
                        className="textarea textarea-bordered w-full font-mono text-[11px]"
                        rows={4}
                        data-testid={`plan-template-${plan.plan_id}`}
                        value={executeTemplates[plan.plan_id] ?? ""}
                        onChange={(event) =>
                          setExecuteTemplates((prev) => ({
                            ...prev,
                            [plan.plan_id]: event.target.value,
                          }))
                        }
                        placeholder={
                          "id: control\ninfo:\n  name: ...\n  author: ...\n  description: ..."
                        }
                      />
                    </label>
                    <label className="form-control w-40 gap-1">
                      <span className="text-xs text-muted">{translateUi("网络")}</span>
                      <select
                        className="select select-sm select-bordered"
                        data-testid={`plan-network-${plan.plan_id}`}
                        value={executeNetworks[plan.plan_id] ?? "none"}
                        onChange={(event) =>
                          setExecuteNetworks((prev) => ({
                            ...prev,
                            [plan.plan_id]: event.target.value,
                          }))
                        }
                      >
                        {NETWORK_MODES.map((mode) => (
                          <option key={mode} value={mode}>
                            {mode}
                          </option>
                        ))}
                      </select>
                    </label>
                  </div>
                ) : null}
                <div className="mt-3 flex flex-wrap items-center gap-4 text-xs text-muted">
                  <span>
                    {translateUi("计划项")} {plan.item_count}
                  </span>
                  <span className="flex flex-wrap items-center gap-1">
                    {RESULT_STATUSES.map((status) => {
                      const count = counts[status];
                      return count ? (
                        <span
                          key={status}
                          className={`badge badge-sm badge-outline ${RESULT_STATUS_TONES[status] ?? ""}`}
                        >
                          {status} {count}
                        </span>
                      ) : null;
                    })}
                    {Object.values(counts).reduce((sum, n) => sum + n, 0) === 0 ? (
                      <span>{translateUi("五态未判定")}</span>
                    ) : null}
                  </span>
                  <span>
                    {translateUi("更新")} {formatDateTime(plan.updated_at)}
                  </span>
                </div>
              </div>
            );
          })}
        </div>
      )}
      {dispatchNote ? (
        <p role="status" data-testid="plan-dispatch-note" className="text-xs text-success">
          {dispatchNote}
        </p>
      ) : null}
      <p className="text-[11px] text-muted">
        {translateUi(
          "派发与执行细节：rp-verify execute-plan 逐项 Provider 执行 + 五态归一化回写；取消/暂停在执行进程的项间检查位真实生效，已完成计划项的结论与 Evidence 不受影响。",
        )}
      </p>
    </div>
  );
}
