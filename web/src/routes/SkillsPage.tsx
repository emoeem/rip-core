import { useEffect, useRef, useState } from "react";
import { translateUi } from "../i18n";
import { useApi } from "../lib/hooks";
import { EmptyPanel, ErrorPanel, PageHeader, SkeletonPanel } from "../components/ui";
import { formatDateTime } from "../lib/format";
import { apiGet, ApiError, fetchSkillToolGraph } from "../lib/api";
import type { SkillToolGraph } from "../lib/api";

/** 技能库（RIP3 P6 矩阵补位）：
 *
 *  此前 125 条技能在 Web 上完全没有入口——知识库有卡片、工具有目录、运行有
 *  记录，技能只有磁盘上的 markdown 和一张 DB 表。本页把技能当作一等对象：
 *  列表给元数据（角色/治理态/描述），正文单独经 /api/skills/<id>/body 回读，
 *  这样 125 条正文（合计约 1 MB）不会在任何一次列表响应里被整体搬运。
 *
 *  正文回读是「确实有这份技能」与「只听说有这份技能」的分界，因此页面把
 *  sha256 与字节数一起显示，读者可以自己核对拿到的是哪一份。 */

interface SkillRow {
  skill_id: string;
  name: string;
  version: string | null;
  roles: string[];
  description: string | null;
  when_to_use: string | null;
  enabled: boolean;
  governance: string | null;
  lifecycle: string | null;
  source_system: string | null;
  updated_at: string | null;
}

interface SkillList {
  available: boolean;
  total: number;
  returned: number;
  items: SkillRow[];
  message?: string;
}

interface SkillBody {
  available: boolean;
  skill_id: string;
  name: string;
  body: string;
  size_bytes: number;
  content_sha256: string;
  source_ref: string | null;
}

const GOVERNANCE_TONE: Record<string, string> = {
  ACTIVE: "badge-success",
  QUARANTINED: "badge-warning",
  REJECTED: "badge-error",
  ARCHIVED: "badge-ghost",
};

function SkillTable({
  items,
  selected,
  onSelect,
}: {
  items: SkillRow[];
  selected: string | null;
  onSelect: (id: string) => void;
}) {
  return (
    <table className="table table-sm" data-testid="skills-table">
      <thead>
        <tr>
          <th>{translateUi("技能")}</th>
          <th>{translateUi("角色")}</th>
          <th>{translateUi("治理态")}</th>
          <th>{translateUi("启用")}</th>
          <th>{translateUi("更新时间")}</th>
        </tr>
      </thead>
      <tbody>
        {items.map((row) => (
          <tr
            key={row.skill_id}
            data-testid={`skill-row-${row.skill_id}`}
            className={`cursor-pointer hover:bg-base-200/60 ${
              selected === row.skill_id ? "bg-base-200/80" : ""
            }`}
            onClick={() => onSelect(row.skill_id)}
          >
            <td>
              <div className="font-mono text-xs">{row.skill_id}</div>
              <div className="max-w-96 truncate text-xs opacity-70" title={row.description ?? ""}>
                {row.description ?? translateUi("（无描述）")}
              </div>
            </td>
            <td>
              <div className="flex flex-wrap gap-1">
                {(row.roles ?? []).map((role) => (
                  <span key={role} className="badge badge-ghost badge-sm">
                    {role}
                  </span>
                ))}
              </div>
            </td>
            <td>
              <span
                className={`badge badge-sm ${
                  GOVERNANCE_TONE[row.governance ?? ""] ?? "badge-ghost"
                }`}
              >
                {row.governance ?? "-"}
              </span>
            </td>
            <td className="text-xs">{row.enabled ? translateUi("是") : translateUi("否")}</td>
            <td className="text-xs">{formatDateTime(row.updated_at)}</td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}

export function SkillsPage() {
  const [keyword, setKeyword] = useState("");
  const [role, setRole] = useState("");
  const [selected, setSelected] = useState<string | null>(null);
  const [body, setBody] = useState<SkillBody | null>(null);
  const [bodyError, setBodyError] = useState<string | null>(null);
  const [loadingBody, setLoadingBody] = useState(false);
  const [tools, setTools] = useState<SkillToolGraph | null>(null);
  const [toolsError, setToolsError] = useState<string | null>(null);
  const selectionRequest = useRef<AbortController | null>(null);

  useEffect(
    () => () => {
      selectionRequest.current?.abort();
    },
    [],
  );

  const params = new URLSearchParams({ limit: "100" });
  if (keyword.trim()) params.set("q", keyword.trim());
  if (role.trim()) params.set("role", role.trim());
  const listState = useApi<SkillList>(`/api/skills?${params.toString()}`);
  const { data, error, loading, retry } = listState;
  const items = data?.items ?? [];

  function openBody(skillId: string) {
    selectionRequest.current?.abort();
    const request = new AbortController();
    selectionRequest.current = request;
    setSelected(skillId);
    setBody(null);
    setBodyError(null);
    setLoadingBody(true);
    setTools(null);
    setToolsError(null);
    void loadBody();
    void loadTools();

    async function loadBody() {
      try {
        const result = await apiGet<SkillBody>(`/api/skills/${encodeURIComponent(skillId)}/body`, {
          signal: request.signal,
        });
        if (!request.signal.aborted) setBody(result);
      } catch (err) {
        if (!request.signal.aborted) {
          setBodyError(err instanceof ApiError ? err.message : String(err));
        }
      } finally {
        if (!request.signal.aborted) setLoadingBody(false);
      }
    }

    // Keep dependency view independent from the body request and its failures.
    async function loadTools() {
      try {
        const result = await fetchSkillToolGraph(
          { skill: skillId, limit: 200 },
          { signal: request.signal },
        );
        if (!request.signal.aborted) setTools(result);
      } catch (err) {
        if (!request.signal.aborted) {
          setToolsError(err instanceof ApiError ? err.message : String(err));
        }
      }
    }
  }

  return (
    <div className="flex flex-col gap-4" data-testid="skills-page">
      <PageHeader title={translateUi("技能库")} />

      <section className="panel">
        <div className="grid grid-cols-1 gap-3 md:grid-cols-3">
          <label className="form-control">
            <span className="label-text">{translateUi("关键词")}</span>
            <input
              className="input input-bordered input-sm"
              data-testid="skills-keyword"
              value={keyword}
              onChange={(event) => setKeyword(event.target.value)}
              placeholder={translateUi("技能名 / 描述 / 使用时机")}
            />
          </label>
          <label className="form-control">
            <span className="label-text">{translateUi("角色")}</span>
            <input
              className="input input-bordered input-sm"
              data-testid="skills-role"
              value={role}
              onChange={(event) => setRole(event.target.value)}
              placeholder="recon / vuln-scan / exploit / internal"
            />
          </label>
        </div>
      </section>

      {error ? <ErrorPanel error={error} onRetry={retry} /> : null}
      {loading && !data ? <SkeletonPanel lines={6} /> : null}

      {data && !data.available ? (
        <EmptyPanel
          text={translateUi("技能表不可读（对应迁移未应用或 aux 库未挂载）")}
          icon="database"
        />
      ) : null}

      {data && data.available ? (
        <section className="panel" data-testid="skills-list-panel">
          <h3 className="panel-title">
            {translateUi("技能目录")}（{data.total} / {data.returned}）
          </h3>
          {items.length === 0 ? (
            <EmptyPanel
              text={translateUi("没有匹配的技能，调整关键词或角色后重试")}
              icon="search"
            />
          ) : (
            <SkillTable items={items} selected={selected} onSelect={openBody} />
          )}
        </section>
      ) : null}

      {selected ? (
        <section className="panel" data-testid="skill-tools-panel">
          <h3 className="panel-title">{translateUi("技能依赖的工具")}</h3>
          {toolsError ? (
            <p className="text-sm text-error" data-testid="skill-tools-error">
              {toolsError}
            </p>
          ) : null}
          {tools && tools.count === 0 ? (
            <EmptyPanel
              text={translateUi(
                "该技能还没有候选工具依赖（映射候选由 scripts/security-intel/suggest_skill_tool_mappings.py 生成后经 rp-skill-map 导入）",
              )}
              icon="search"
            />
          ) : null}
          {tools && tools.count > 0 ? (
            <>
              <p className="mb-2 text-xs opacity-70" data-testid="skill-tools-summary">
                {translateUi("待审候选边")}：{tools.count}（
                {translateUi("审核前不代表该技能需要该工具")}）
              </p>
              <div className="flex flex-wrap gap-1" data-testid="skill-tools-list">
                {(tools.skills[0]?.tools ?? []).map((tool) => (
                  <span key={tool} className="badge badge-outline badge-sm font-mono">
                    {tool.replace(/^tool:/, "")}
                  </span>
                ))}
              </div>
            </>
          ) : null}
        </section>
      ) : null}

      {selected ? (
        <section className="panel" data-testid="skill-body-panel">
          <h3 className="panel-title">
            {translateUi("技能正文")}：{selected}
          </h3>
          {loadingBody ? <SkeletonPanel lines={8} /> : null}
          {bodyError ? (
            <p className="text-sm text-error" data-testid="skill-body-error">
              {bodyError}
            </p>
          ) : null}
          {body ? (
            <>
              <dl className="mb-3 grid grid-cols-2 gap-2 text-xs md:grid-cols-4">
                <div>
                  <dt className="opacity-60">{translateUi("字节数")}</dt>
                  <dd data-testid="skill-body-size">{body.size_bytes}</dd>
                </div>
                <div>
                  <dt className="opacity-60">sha256</dt>
                  <dd className="font-mono" data-testid="skill-body-sha">
                    {body.content_sha256.slice(0, 16)}…
                  </dd>
                </div>
                <div className="col-span-2">
                  <dt className="opacity-60">{translateUi("正文来源")}</dt>
                  <dd className="truncate font-mono" title={body.source_ref ?? ""}>
                    {body.source_ref ?? "-"}
                  </dd>
                </div>
              </dl>
              <pre
                className="max-h-96 overflow-auto rounded-surface border border-edge bg-base-200/40 p-3 text-xs whitespace-pre-wrap"
                data-testid="skill-body-text"
              >
                {body.body}
              </pre>
            </>
          ) : null}
        </section>
      ) : null}
    </div>
  );
}
