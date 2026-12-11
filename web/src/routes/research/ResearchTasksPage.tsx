import { translateUi } from "../../i18n";
/** Research Tasks list and RTIS-backed creation form. The imported SQLite task
 *  table remains a read-only projection; creation delegates to the RTIS CLI. */

import { useMemo, useState, type FormEvent } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { useNavigate } from "react-router";
import { apiSend, ApiError } from "../../lib/api";
import { useApi } from "../../lib/hooks";
import { EmptyPanel, ErrorPanel, PageHeader, SkeletonPanel } from "../../components/ui";
import { CountChips, DataTable, FilterSearch, FilterSelect } from "../../components/data";
import { FilterBuilder, type FilterRule } from "../../components/data/FilterBuilder";
import {
  RESEARCH_TASK_STATES,
  getTaskColumns,
  TASK_STATE_TONES,
  type ResearchTaskList,
  type ResearchTaskRow,
} from "./shared";

export function ResearchTasksPage() {
  const navigate = useNavigate();
  const queryClient = useQueryClient();
  const [stateFilter, setStateFilter] = useState("all");
  const [typeFilter, setTypeFilter] = useState("all");
  const [textFilter, setTextFilter] = useState("");
  const [advancedFilters, setAdvancedFilters] = useState<FilterRule[]>([]);
  const [objective, setObjective] = useState("");
  const [target, setTarget] = useState("");
  const [taskType, setTaskType] = useState("recon");
  const [authorizedAssets, setAuthorizedAssets] = useState("");
  const [excludedAssets, setExcludedAssets] = useState("");
  const [creating, setCreating] = useState(false);
  const [createError, setCreateError] = useState<string | null>(null);
  const list = useApi<ResearchTaskList>("/api/tasks?limit=200");

  const items = list.data?.items ?? [];
  const byState = Object.entries(list.data?.by_state ?? {});
  const byType = Object.entries(list.data?.by_type ?? {});

  const filtered = useMemo(() => {
    const needle = textFilter.trim().toLowerCase();
    return items.filter((task) => {
      if (stateFilter !== "all" && task.state !== stateFilter) return false;
      if (typeFilter !== "all" && task.task_type !== typeFilter) return false;
      for (const rule of advancedFilters) {
        const raw = task[rule.field as keyof ResearchTaskRow];
        const value = raw === null || raw === undefined ? "" : String(raw);
        const expected = rule.value;
        if (!["isEmpty", "isNotEmpty"].includes(rule.operator) && expected.trim() === "") continue;
        const left = value.toLowerCase();
        const right = expected.toLowerCase();
        if (rule.operator === "isEmpty" && value !== "") return false;
        if (rule.operator === "isNotEmpty" && value === "") return false;
        if (rule.operator === "contains" && !left.includes(right)) return false;
        if (rule.operator === "equals" && left !== right) return false;
        if (rule.operator === "notEquals" && left === right) return false;
        if (rule.operator === "startsWith" && !left.startsWith(right)) return false;
        if (rule.operator === "gt" && !(Number(value) > Number(expected))) return false;
        if (rule.operator === "gte" && !(Number(value) >= Number(expected))) return false;
        if (rule.operator === "lt" && !(Number(value) < Number(expected))) return false;
        if (rule.operator === "lte" && !(Number(value) <= Number(expected))) return false;
        if (
          rule.operator === "in" &&
          !expected
            .split(",")
            .map((part) => part.trim().toLowerCase())
            .includes(left)
        )
          return false;
      }
      if (!needle) return true;
      const haystack = [task.title ?? "", task.objective ?? "", task.target ?? "", task.task_id]
        .join("\n")
        .toLowerCase();
      return haystack.includes(needle);
    });
  }, [items, stateFilter, typeFilter, textFilter, advancedFilters]);

  async function createTask(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    setCreating(true);
    setCreateError(null);
    const splitAssets = (value: string) =>
      value
        .split(/[,\n]/)
        .map((item) => item.trim())
        .filter(Boolean);
    try {
      const created = await apiSend<{ item: ResearchTaskRow }>("POST", "/api/tasks", {
        objective: objective.trim(),
        target: target.trim(),
        task_type: taskType,
        authorized_assets: splitAssets(authorizedAssets),
        excluded_assets: splitAssets(excludedAssets),
      });
      await queryClient.invalidateQueries({ queryKey: ["api", "/api/tasks?limit=200"] });
      if (created.item?.task_id) {
        void navigate(`/research/tasks/${encodeURIComponent(created.item.task_id)}`);
      }
    } catch (sendError) {
      setCreateError(sendError instanceof ApiError ? sendError.message : translateUi("未知错误"));
    } finally {
      setCreating(false);
    }
  }

  if (list.loading) {
    return (
      <div>
        <PageHeader title={translateUi("研究任务")} />
        <SkeletonPanel lines={6} />
      </div>
    );
  }
  if (list.error !== null) {
    return (
      <div>
        <PageHeader title={translateUi("研究任务")} />
        <ErrorPanel error={list.error} onRetry={list.retry} />
      </div>
    );
  }

  return (
    <div>
      <PageHeader
        title={translateUi("研究任务")}
        actions={
          <span className="badge badge-ghost">{translateUi("任务真源：RTIS；导入镜像只读")}</span>
        }
      />

      <form
        onSubmit={(event) => void createTask(event)}
        className="mb-4 rounded-surface border border-edge bg-base-100 p-4"
        aria-label={translateUi("创建研究任务")}
      >
        <div className="grid gap-3 md:grid-cols-2">
          <label className="form-control gap-1 md:col-span-2">
            <span className="text-xs text-muted">{translateUi("研究目标")} *</span>
            <textarea
              className="textarea textarea-bordered w-full"
              value={objective}
              onChange={(event) => setObjective(event.target.value)}
              maxLength={2000}
              rows={3}
              required
            />
          </label>
          <label className="form-control gap-1">
            <span className="text-xs text-muted">{translateUi("目标 / 范围")}</span>
            <input
              className="input input-sm input-bordered w-full"
              value={target}
              onChange={(event) => setTarget(event.target.value)}
              maxLength={2048}
            />
          </label>
          <label className="form-control gap-1">
            <span className="text-xs text-muted">{translateUi("任务类型")}</span>
            <select
              className="select select-sm select-bordered"
              value={taskType}
              onChange={(event) => setTaskType(event.target.value)}
            >
              {["recon", "vuln", "exploit", "internal", "full"].map((type) => (
                <option key={type} value={type}>
                  {type}
                </option>
              ))}
            </select>
          </label>
          <label className="form-control gap-1">
            <span className="text-xs text-muted">{translateUi("授权资产声明")}</span>
            <textarea
              className="textarea textarea-bordered w-full font-mono text-xs"
              value={authorizedAssets}
              onChange={(event) => setAuthorizedAssets(event.target.value)}
              placeholder="example.test"
              rows={2}
            />
          </label>
          <label className="form-control gap-1">
            <span className="text-xs text-muted">{translateUi("排除资产")}</span>
            <textarea
              className="textarea textarea-bordered w-full font-mono text-xs"
              value={excludedAssets}
              onChange={(event) => setExcludedAssets(event.target.value)}
              placeholder="out-of-scope.example"
              rows={2}
            />
          </label>
        </div>
        <div className="mt-3 flex flex-wrap items-center justify-between gap-3">
          <p className="max-w-3xl text-[11px] text-muted">
            {translateUi(
              "资产范围会写入 RTIS 任务记录；声明不代表授权审核通过，创建任务不会启动扫描或工具执行。",
            )}
          </p>
          <button
            className="btn btn-primary btn-sm"
            type="submit"
            disabled={creating || !objective.trim()}
          >
            {creating ? translateUi("创建中…") : translateUi("创建任务")}
          </button>
        </div>
        {createError ? (
          <p role="alert" className="mt-2 text-xs text-error">
            {createError}
          </p>
        ) : null}
      </form>
      {items.length === 0 ? (
        <EmptyPanel text={list.data?.message ?? translateUi("暂无研究任务。")} />
      ) : (
        <>
          <p className="mb-2 text-xs text-muted">
            {translateUi("共")} {list.data?.total ?? 0} {translateUi("个任务（载入")} {items.length}
            ，{translateUi("过滤后")} {filtered.length}）
          </p>
          <div className="mb-3 flex flex-wrap gap-3">
            <CountChips
              entries={byState}
              tones={TASK_STATE_TONES}
              label={translateUi("状态计数")}
            />
            <CountChips entries={byType} label={translateUi("类型计数")} outline />
          </div>
          <div className="mb-3 flex flex-wrap items-center gap-3">
            <FilterSelect
              label={translateUi("状态")}
              value={stateFilter}
              onChange={setStateFilter}
              options={[
                { value: "all", label: translateUi("全部状态") },
                ...RESEARCH_TASK_STATES.map((state) => ({ value: state, label: state })),
                ...byState
                  .map(([state]) => ({ value: state, label: state }))
                  .filter(
                    (option) => !(RESEARCH_TASK_STATES as readonly string[]).includes(option.value),
                  ),
              ]}
            />
            <FilterSelect
              label={translateUi("类型")}
              value={typeFilter}
              onChange={setTypeFilter}
              options={[
                { value: "all", label: translateUi("全部类型") },
                ...byType.map(([type]) => ({ value: type, label: type })),
              ]}
            />
            <FilterSearch
              label={translateUi("搜索")}
              value={textFilter}
              placeholder={translateUi("标题 / 目标 / 任务 ID")}
              onChange={setTextFilter}
            />
          </div>
          <div className="mb-3 rounded-surface border border-edge bg-base-100 p-3">
            <FilterBuilder
              fields={[
                {
                  id: "state",
                  label: translateUi("状态"),
                  type: "select",
                  options: byState.map(([value]) => ({ value, label: value })),
                },
                {
                  id: "task_type",
                  label: translateUi("类型"),
                  type: "select",
                  options: byType.map(([value]) => ({ value, label: value })),
                },
                { id: "title", label: translateUi("标题"), type: "text" },
                { id: "target", label: translateUi("目标"), type: "text" },
                { id: "objective", label: translateUi("研究目标"), type: "text" },
              ]}
              rules={advancedFilters}
              onChange={setAdvancedFilters}
              label={translateUi("高级筛选")}
              addLabel={translateUi("添加条件")}
              clearLabel={translateUi("清空条件")}
              applyLabel={translateUi("条件即时应用")}
            />
            <p className="mt-2 text-xs text-muted">
              {translateUi("高级筛选仅作用于当前已加载的任务，不会改写服务端查询条件。")}
            </p>
          </div>
          <DataTable<ResearchTaskRow>
            layoutKey="research-tasks"
            caption={translateUi("研究任务列表")}
            columns={getTaskColumns()}
            rows={filtered}
            rowKey={(row) => row.task_id}
            emptyText={translateUi("没有匹配过滤条件的任务。")}
            onRowActivate={(row) => {
              void navigate(`/research/tasks/${encodeURIComponent(row.task_id)}`);
            }}
          />
        </>
      )}
    </div>
  );
}
