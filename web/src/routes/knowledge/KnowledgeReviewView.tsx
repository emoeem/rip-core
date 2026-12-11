import { translateUi } from "../../i18n";
/** 知识闭环审核面（P6）：把报告中来、图谱中来、卡片来的三条审核队列放进
 *  同一个视图。三块数据分别来自：
 *  - /api/graph：ATT&CK 图谱聚合（实体/关系/来源状态）；
 *  - /api/feedback-candidates：报告摄入产生的 kfc-* 候选（PENDING_REVIEW）；
 *  - /api/knowledge-cards：知识卡审核队列（CANDIDATE/APPROVED/...）。
 *
 *  设计纪律（与后端一致，不是 UI 装饰）：
 *  1. 每次决策必须署名 reviewer 并给 reason —— 审核台账按人可追，匿名决策后端
 *     直接 400；这里不给「一键全部通过」，因为批量批准等于投影时自动批准。
 *  2. 后端拒绝原样显示。批准一张未算质量分的卡会返回
 *     「approve blocked: quality score not computed yet」，这是工作流要求，
 *     不是错误提示的噪声，所以 errors 区必须显原文。
 *  3. 候选被 promote 只铸出 CANDIDATE 态知识卡，不发布；文案不得暗示已入库。
 *  三态统一：loading=SkeletonPanel、error=ErrorPanel（可重试）、空=EmptyPanel。
 */

import { useState } from "react";
import {
  type FeedbackCandidateList,
  type FeedbackCandidateRow,
  type GraphExport,
  type GraphSummary,
  type KnowledgeCardList,
  type KnowledgeCardRow,
  decideFeedbackCandidate,
  decideKnowledgeCard,
  exportApprovedGraph,
} from "../../lib/api";
import { useApi } from "../../lib/hooks";
import { EmptyPanel, ErrorPanel, SkeletonPanel } from "../../components/ui";
import { formatDateTime } from "../../lib/format";

const FEEDBACK_STATUSES = ["PENDING_REVIEW", "PROMOTED", "REJECTED"] as const;
const CARD_STATUSES = ["CANDIDATE", "APPROVED", "QUARANTINED", "REJECTED"] as const;

interface ReviewTarget {
  kind: "feedback" | "card";
  id: string;
}

export function KnowledgeReviewView() {
  const [workspace, setWorkspace] = useState("");
  const [feedbackStatus, setFeedbackStatus] = useState<string>("PENDING_REVIEW");
  const [cardStatus, setCardStatus] = useState<string>("CANDIDATE");
  const [target, setTarget] = useState<ReviewTarget | null>(null);
  const [reviewer, setReviewer] = useState("");
  const [reason, setReason] = useState("");
  const [busy, setBusy] = useState(false);
  const [decisionError, setDecisionError] = useState<string | null>(null);
  const [decisionNote, setDecisionNote] = useState<string | null>(null);
  const [exportBusy, setExportBusy] = useState(false);
  const [exportError, setExportError] = useState<string | null>(null);
  const [exportResult, setExportResult] = useState<GraphExport | null>(null);

  // 空工作区不发请求：否则后端会按 default 拉全库，页面看起来像「有数据」。
  const ready = workspace.trim().length > 0;
  const graph = useApi<GraphSummary>(ready ? "/api/graph" : null);
  const feedback = useApi<FeedbackCandidateList>(
    ready
      ? `/api/feedback-candidates?workspace_id=${encodeURIComponent(workspace)}&status=${feedbackStatus}`
      : null,
  );
  const cards = useApi<KnowledgeCardList>(
    ready
      ? `/api/knowledge-cards?workspace_id=${encodeURIComponent(workspace)}&status=${cardStatus}`
      : null,
  );

  const relations = Object.entries(graph.data?.relations_by_status ?? {}).sort(
    (a, b) => b[1] - a[1],
  );
  const entityTotal = graph.data?.entity_total;
  const sourcePending = graph.data?.sources_by_status?.UNREVIEWED;

  /** 导出只取已批准关系；没有批准就没有 Bundle，这是状态而非错误。 */
  async function runExport() {
    setExportBusy(true);
    setExportError(null);
    setExportResult(null);
    try {
      setExportResult(await exportApprovedGraph());
    } catch (error) {
      setExportError(error instanceof Error ? error.message : translateUi("导出失败"));
    } finally {
      setExportBusy(false);
    }
  }

  async function submitDecision(decision: string) {
    if (target === null) return;
    if (!reviewer.trim() || !reason.trim()) {
      setDecisionError(translateUi("署名与理由均为必填：审核台账按人可追。"));
      return;
    }
    setBusy(true);
    setDecisionError(null);
    setDecisionNote(null);
    try {
      const body = { reviewer: reviewer.trim(), reason: reason.trim(), workspace_id: workspace };
      const result =
        target.kind === "feedback"
          ? await decideFeedbackCandidate(target.id, decision as "promote" | "reject", body)
          : await decideKnowledgeCard(
              target.id,
              decision as "approve" | "reject" | "quarantine" | "deprecate",
              body,
            );
      const status = String(result.review_status ?? decision);
      setDecisionNote(
        target.kind === "feedback" && decision === "promote"
          ? translateUi("已铸出候选知识卡（CANDIDATE 态，未发布）")
          : `${translateUi("决策已记录")}：${status}`,
      );
      setTarget(null);
      setReason("");
      feedback.retry();
      cards.retry();
      graph.retry();
    } catch (error) {
      // 后端拒绝原样上屏：质量分未算、硬风险标记等情况需要看到引擎原话。
      setDecisionError(error instanceof Error ? error.message : translateUi("审核操作失败"));
    } finally {
      setBusy(false);
    }
  }

  return (
    <section aria-label={translateUi("知识闭环审核")} data-testid="knowledge-review-view">
      <div className="mb-4 flex flex-wrap items-end gap-2">
        <label className="flex flex-col gap-1 text-xs text-muted">
          {translateUi("工作区")}
          <input
            className="input input-sm w-72 rounded-control border border-edge bg-base-100 font-mono"
            aria-label={translateUi("工作区")}
            data-testid="knowledge-review-workspace"
            placeholder="ws-…"
            value={workspace}
            onChange={(event) => setWorkspace(event.target.value)}
          />
        </label>
        {!ready ? (
          <p className="pb-2 text-xs text-muted">
            {translateUi("先填工作区：审核队列按工作区隔离，空值会拉全库。")}
          </p>
        ) : null}
      </div>

      {/* 图谱聚合：来源侧是否放行决定了关系能不能批准，放在最前面。 */}
      <section className="mb-4 rounded-surface border border-edge bg-base-100 p-4">
        <h2 className="mb-3 text-sm font-semibold">{translateUi("图谱聚合")}</h2>
        {graph.loading && graph.data === null ? (
          <SkeletonPanel lines={2} />
        ) : graph.error !== null ? (
          <ErrorPanel error={graph.error} onRetry={graph.retry} />
        ) : graph.data === null ? (
          <EmptyPanel text={translateUi("填工作区后加载图谱聚合。")} />
        ) : (
          <>
            <div className="mb-3 grid grid-cols-2 gap-2 md:grid-cols-4">
              {[
                [translateUi("实体总数"), entityTotal],
                [translateUi("图谱实体"), graph.data.graph_entities],
                [translateUi("证据实体"), graph.data.evidence_entities],
                [translateUi("来源待审"), sourcePending],
              ].map(([label, value]) => (
                <div key={String(label)} className="rounded-surface border border-edge p-3">
                  <p className="text-xs text-muted">{label}</p>
                  <p className="mt-1 text-lg font-semibold tabular-nums">{value ?? "—"}</p>
                </div>
              ))}
            </div>
            <ul className="flex flex-wrap gap-2 text-xs" data-testid="knowledge-review-relations">
              {relations.length === 0 ? (
                <li className="text-muted">{translateUi("图谱中没有关系。")}</li>
              ) : (
                relations.map(([status, count]) => (
                  <li
                    key={status}
                    className="rounded-control border border-edge px-2 py-1 font-mono"
                  >
                    {status} <span className="tabular-nums">{count}</span>
                  </li>
                ))
              )}
            </ul>
            {relations.length > 0 && (graph.data.relations_by_status.APPROVED ?? 0) === 0 ? (
              <p className="mt-2 text-xs text-muted">
                {translateUi(
                  "尚无已批准关系：关系批准需要一条已批准的当前证据来源，两阶段顺序不可绕。",
                )}
              </p>
            ) : null}
            <div className="mt-3 border-t border-edge pt-3">
              <div className="flex flex-wrap items-center gap-2">
                <button
                  type="button"
                  className="btn btn-xs btn-outline"
                  data-testid="knowledge-review-export"
                  disabled={exportBusy}
                  onClick={() => {
                    void runExport();
                  }}
                >
                  {exportBusy ? translateUi("导出中…") : translateUi("导出已批准图谱为 STIX 2.1")}
                </button>
                <span className="text-xs text-muted">
                  {translateUi("只导出已批准关系；结果经 stix2 校验后才算数。")}
                </span>
              </div>
              {exportError ? (
                <p className="mt-2 text-xs text-error" data-testid="knowledge-review-export-error">
                  {exportError}
                </p>
              ) : null}
              {exportResult ? (
                <div className="mt-2 text-xs" data-testid="knowledge-review-export-result">
                  {exportResult.objects === 0 ? (
                    <p className="text-muted">
                      {exportResult.note ?? translateUi("没有已批准关系，未产出 Bundle。")}
                    </p>
                  ) : (
                    <dl className="grid grid-cols-2 gap-x-4 gap-y-1 md:grid-cols-4">
                      <div>
                        <dt className="text-muted">{translateUi("对象数")}</dt>
                        <dd className="tabular-nums">{exportResult.object_count}</dd>
                      </div>
                      <div>
                        <dt className="text-muted">{translateUi("实体")}</dt>
                        <dd className="tabular-nums">{exportResult.report.entities}</dd>
                      </div>
                      <div>
                        <dt className="text-muted">{translateUi("关系")}</dt>
                        <dd className="tabular-nums">{exportResult.report.relationships}</dd>
                      </div>
                      <div>
                        <dt className="text-muted">{translateUi("内容摘要")}</dt>
                        <dd
                          className="font-mono"
                          data-testid="knowledge-review-export-semantic"
                          title={exportResult.semantic_sha256 ?? ""}
                        >
                          {exportResult.semantic_sha256?.slice(0, 16) ?? "—"}
                        </dd>
                      </div>
                    </dl>
                  )}
                </div>
              ) : null}
            </div>
          </>
        )}
      </section>

      {/* 报告摄入 → 候选。 */}
      <section className="mb-4 rounded-surface border border-edge bg-base-100 p-4">
        <div className="mb-3 flex flex-wrap items-center justify-between gap-2">
          <h2 className="text-sm font-semibold">{translateUi("报告反馈候选")}</h2>
          <div className="flex items-center gap-1" data-testid="knowledge-review-feedback-switch">
            {FEEDBACK_STATUSES.map((status) => (
              <button
                key={status}
                type="button"
                className={`btn btn-xs ${feedbackStatus === status ? "btn-primary" : "btn-ghost"}`}
                onClick={() => setFeedbackStatus(status)}
              >
                {status}
              </button>
            ))}
          </div>
        </div>
        {feedback.loading && feedback.data === null ? (
          <SkeletonPanel lines={3} />
        ) : feedback.error !== null ? (
          <ErrorPanel error={feedback.error} onRetry={feedback.retry} />
        ) : feedback.data === null || feedback.data.count === 0 ? (
          <EmptyPanel text={translateUi("此工作区没有该状态的反馈候选。")} />
        ) : (
          <ul className="divide-y divide-edge" data-testid="knowledge-review-feedback-list">
            {feedback.data.items.map((row: FeedbackCandidateRow) => (
              <li key={row.candidate_id} className="flex flex-wrap items-center gap-3 py-2">
                <button
                  type="button"
                  className={`btn btn-xs ${target?.id === row.candidate_id ? "btn-primary" : "btn-ghost"}`}
                  onClick={() =>
                    setTarget(
                      target?.id === row.candidate_id
                        ? null
                        : { kind: "feedback", id: row.candidate_id },
                    )
                  }
                >
                  {translateUi("选中")}
                </button>
                <span className="font-mono text-xs">{row.candidate_id}</span>
                <span className="text-xs text-muted">{row.review_status}</span>
                {row.knowledge_id ? (
                  <span className="font-mono text-xs text-muted">→ {row.knowledge_id}</span>
                ) : null}
                <span className="ml-auto text-xs text-muted">{formatDateTime(row.created_at)}</span>
              </li>
            ))}
          </ul>
        )}
      </section>

      {/* 知识卡审核。 */}
      <section className="mb-4 rounded-surface border border-edge bg-base-100 p-4">
        <div className="mb-3 flex flex-wrap items-center justify-between gap-2">
          <h2 className="text-sm font-semibold">{translateUi("知识卡队列")}</h2>
          <div className="flex items-center gap-1" data-testid="knowledge-review-card-switch">
            {CARD_STATUSES.map((status) => (
              <button
                key={status}
                type="button"
                className={`btn btn-xs ${cardStatus === status ? "btn-primary" : "btn-ghost"}`}
                onClick={() => setCardStatus(status)}
              >
                {status}
              </button>
            ))}
          </div>
        </div>
        {cards.loading && cards.data === null ? (
          <SkeletonPanel lines={3} />
        ) : cards.error !== null ? (
          <ErrorPanel error={cards.error} onRetry={cards.retry} />
        ) : cards.data === null || cards.data.count === 0 ? (
          <EmptyPanel text={translateUi("此工作区没有该状态的知识卡。")} />
        ) : (
          <ul className="divide-y divide-edge" data-testid="knowledge-review-card-list">
            {cards.data.items.map((row: KnowledgeCardRow) => (
              <li key={row.knowledge_id} className="flex flex-wrap items-center gap-3 py-2">
                <button
                  type="button"
                  className={`btn btn-xs ${target?.id === row.knowledge_id ? "btn-primary" : "btn-ghost"}`}
                  onClick={() =>
                    setTarget(
                      target?.id === row.knowledge_id
                        ? null
                        : { kind: "card", id: row.knowledge_id },
                    )
                  }
                >
                  {translateUi("选中")}
                </button>
                <span className="font-mono text-xs">{row.knowledge_id}</span>
                <span className="truncate text-xs">{row.title}</span>
                {/* 状态必须逐行显示：列表是按状态过滤的，但一条卡的当前态是
                    审核判断的对象，不能让读者靠筛选按钮去猜。 */}
                <span className="text-xs text-muted">{row.review_status}</span>
                <span className="text-xs text-muted tabular-nums">
                  {row.quality_score === null || row.quality_score === undefined
                    ? translateUi("未算质量分")
                    : row.quality_score.toFixed(2)}
                </span>
                {row.quality_flags && row.quality_flags.length > 0 ? (
                  <span className="text-xs text-warning">{row.quality_flags.join(", ")}</span>
                ) : null}
              </li>
            ))}
          </ul>
        )}
      </section>

      {/* 决策面板：只在选中一条后出现，署名与理由必填。 */}
      {target === null ? (
        <p className="text-xs text-muted">
          {translateUi("选中一条候选或知识卡后填写署名与理由再提交决策。")}
        </p>
      ) : (
        <section
          className="rounded-surface border border-edge bg-base-100 p-4"
          data-testid="knowledge-review-decision"
        >
          <h2 className="mb-2 text-sm font-semibold">
            {translateUi("决策")}：<span className="font-mono text-xs">{target.id}</span>
          </h2>
          <div className="mb-2 flex flex-wrap gap-2">
            <input
              className="input input-sm w-48 rounded-control border border-edge bg-base-100 font-mono"
              aria-label={translateUi("审核人署名")}
              placeholder={translateUi("审核人署名")}
              value={reviewer}
              onChange={(event) => setReviewer(event.target.value)}
            />
            <input
              className="input input-sm flex-1 rounded-control border border-edge bg-base-100"
              aria-label={translateUi("审核理由")}
              placeholder={translateUi("审核理由（必填，进审核台账）")}
              value={reason}
              onChange={(event) => setReason(event.target.value)}
            />
          </div>
          <div className="flex flex-wrap gap-2">
            {target.kind === "feedback" ? (
              <>
                <button
                  type="button"
                  className="btn btn-xs btn-primary"
                  disabled={busy}
                  onClick={() => void submitDecision("promote")}
                >
                  {translateUi("铸为知识卡")}
                </button>
                <button
                  type="button"
                  className="btn btn-xs"
                  disabled={busy}
                  onClick={() => void submitDecision("reject")}
                >
                  {translateUi("拒绝")}
                </button>
              </>
            ) : (
              <>
                <button
                  type="button"
                  className="btn btn-xs btn-primary"
                  disabled={busy}
                  onClick={() => void submitDecision("approve")}
                >
                  {translateUi("批准")}
                </button>
                <button
                  type="button"
                  className="btn btn-xs"
                  disabled={busy}
                  onClick={() => void submitDecision("quarantine")}
                >
                  {translateUi("隔离")}
                </button>
                <button
                  type="button"
                  className="btn btn-xs"
                  disabled={busy}
                  onClick={() => void submitDecision("reject")}
                >
                  {translateUi("拒绝")}
                </button>
              </>
            )}
          </div>
          {decisionError !== null ? (
            <p className="mt-2 text-xs text-error" data-testid="knowledge-review-error">
              {decisionError}
            </p>
          ) : null}
          {decisionNote !== null ? (
            <p className="mt-2 text-xs text-success" data-testid="knowledge-review-note">
              {decisionNote}
            </p>
          ) : null}
        </section>
      )}
    </section>
  );
}
