import { translateUi } from "../i18n";
import { useRef, useState, type FormEvent } from "react";
import { useMutation } from "@tanstack/react-query";
import { useApi } from "../lib/hooks";
import { EmptyPanel, ErrorPanel, PageHeader, SkeletonPanel } from "../components/ui";
import { formatDateTime } from "../lib/format";
import {
  documentsPath,
  importDocument,
  type DocumentDetail,
  type DocumentList,
  type DocumentSummary,
  type DocumentRevisionRow,
} from "../lib/api";

/** 文档中心（RIP3 P1-2/P1-5，R2 §12 Knowledge Center Documents 页）：
 *  1. 上传表单（base64 → POST /api/documents/import，rp-doc 子进程：
 *     magic bytes + CAS + 单事务落对象/来源/文档/版本）；
 *  2. 文档列表（workspace 过滤；权限前置谓词在 PG SQL 内）；
 *  3. 版本历史（点击行取 /api/documents/<id>，SUPERSEDED 历史可访问）。
 *  内容不重复存储：同内容跨通道导入时 content_object_created=false 并如实标注。 */

const VISIBILITY_LABEL: Record<string, string> = {
  private: "私有",
  shared: "共享",
  public: "公开",
};

function DocumentRow({ doc, onOpen }: { doc: DocumentSummary; onOpen: (id: string) => void }) {
  return (
    <tr
      data-testid={`doc-card-${doc.document_id}`}
      className="hover:bg-base-200/60 cursor-pointer"
      onClick={() => onOpen(doc.document_id)}
    >
      <td className="font-mono text-xs" data-testid="doc-id">
        {doc.document_id}
      </td>
      <td className="max-w-48 truncate" title={doc.title}>
        {doc.title}
      </td>
      <td>
        <span className="badge badge-ghost badge-sm">{doc.document_type}</span>
      </td>
      <td className="text-xs">{(doc.file_size / 1024).toFixed(1)} KiB</td>
      <td>
        <span className="badge badge-sm badge-ghost">
          {VISIBILITY_LABEL[doc.visibility] ?? doc.visibility}
        </span>
      </td>
      <td className="text-xs" data-testid="doc-source-count">
        {doc.source_count}
      </td>
      <td className="text-xs">{doc.revision_count}</td>
      <td className="text-xs">{formatDateTime(doc.created_at)}</td>
    </tr>
  );
}

function RevisionsPanel({ detail }: { detail: DocumentDetail }) {
  return (
    <section
      className="rounded-surface border border-edge bg-base-100 p-5"
      data-testid="doc-revisions"
    >
      <h3 className="mb-3 text-sm font-semibold">
        {translateUi("版本历史：")} {detail.document_id}
      </h3>
      <table className="table table-sm">
        <thead>
          <tr>
            <th>{translateUi("版本")}</th>
            <th>{translateUi("状态")}</th>
            <th>content_hash</th>
            <th>{translateUi("解析器")}</th>
            <th>{translateUi("创建时间")}</th>
          </tr>
        </thead>
        <tbody>
          {detail.revisions.map((r: DocumentRevisionRow) => (
            <tr key={r.revision_id}>
              <td className="font-mono text-xs">{r.revision_number}</td>
              <td>
                <span
                  className={`badge badge-sm ${r.revision_status === "CURRENT" ? "badge-success" : "badge-ghost"}`}
                >
                  {r.revision_status}
                </span>
              </td>
              <td className="font-mono text-[10px] max-w-40 truncate" title={r.content_hash}>
                {r.content_hash.slice(0, 16)}…
              </td>
              <td className="text-xs">{r.parser_version ?? translateUi("未解析")}</td>
              <td className="text-xs">{formatDateTime(r.created_at)}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </section>
  );
}

export function DocumentsPage() {
  const [workspace, setWorkspace] = useState("default");
  const [cursors, setCursors] = useState<string[]>([]);
  const listPath = workspace.trim() ? documentsPath(workspace, cursors.at(-1)) : null;
  const listState = useApi<DocumentList>(listPath, {
    keepPreviousData: false,
  });

  // 上传表单状态
  const [title, setTitle] = useState("");
  const [visibility, setVisibility] = useState("private");
  const [sourceUrl, setSourceUrl] = useState("");
  const [file, setFile] = useState<File | null>(null);
  const fileInput = useRef<HTMLInputElement>(null);

  // 版本历史面板
  const [openDoc, setOpenDoc] = useState<string | null>(null);
  const detail = useApi<DocumentDetail>(
    openDoc ? `/api/documents/${encodeURIComponent(openDoc)}` : null,
    { scope: workspace, keepPreviousData: false },
  );

  const upload = useMutation({
    mutationFn: async () => {
      if (!file) throw new Error(translateUi("请选择文件"));
      const buffer = await file.arrayBuffer();
      // 分块编码避免大文件 call stack 爆栈（String.fromCharCode 摊平限制）。
      const bytes = new Uint8Array(buffer);
      let binary = "";
      const chunk = 0x8000;
      for (let i = 0; i < bytes.length; i += chunk) {
        binary += String.fromCharCode(...bytes.subarray(i, i + chunk));
      }
      const contentBase64 = btoa(binary);
      const outcome = await importDocument({
        title,
        filename: file.name,
        content_base64: contentBase64,
        workspace,
        visibility,
        source_type: "upload",
        source_url: sourceUrl,
      });
      // 后续页回到首页时 useApi 会按新路径取数，无需重取即将离开的页。
      if (cursors.length === 0) await listState.invalidate();
      return `${outcome.document_id} 已入库（对象${outcome.content_object_created ? "新建" : "复用，内容不重复存储"}；sha256 ${outcome.content_hash.slice(0, 16)}…）`;
    },
  });
  function onSubmit(event: FormEvent) {
    event.preventDefault();
    if (upload.isPending || !workspace.trim()) return;
    upload.mutate(undefined, {
      onSuccess: () => {
        changePage([]);
        setTitle("");
        setSourceUrl("");
        setFile(null);
        if (fileInput.current) fileInput.current.value = "";
      },
    });
  }

  function openRevisions(id: string) {
    if (id === openDoc) detail.retry();
    else setOpenDoc(id);
  }

  function changePage(nextCursors: string[]) {
    setOpenDoc(null);
    setCursors(nextCursors);
  }

  const { data, error, loading } = listState;
  const items: DocumentSummary[] = data?.items ?? [];
  const nextCursor = data?.has_more ? data.next_cursor : null;

  return (
    <div className="flex flex-col gap-4">
      <PageHeader title={translateUi("文档中心")} />

      <form className="panel" data-testid="doc-upload-form" onSubmit={onSubmit}>
        <h3 className="panel-title">{translateUi("导入文档")}</h3>
        <div className="grid grid-cols-1 gap-3 md:grid-cols-3">
          <label className="form-control">
            <span className="label-text">{translateUi("文件")}</span>
            <input
              type="file"
              ref={fileInput}
              disabled={upload.isPending}
              className="file-input file-input-bordered file-input-sm w-full"
              data-testid="doc-file"
              onChange={(e) => setFile(e.target.files?.[0] ?? null)}
            />
          </label>
          <label className="form-control">
            <span className="label-text">{translateUi("标题")}</span>
            <input
              className="input input-bordered input-sm"
              data-testid="doc-title"
              disabled={upload.isPending}
              value={title}
              onChange={(e) => setTitle(e.target.value)}
              placeholder={translateUi("文档标题")}
            />
          </label>
          <label className="form-control">
            <span className="label-text">{translateUi("可见性")}</span>
            <select
              className="select select-bordered select-sm"
              data-testid="doc-visibility"
              value={visibility}
              onChange={(e) => setVisibility(e.target.value)}
            >
              <option value="private">{translateUi("私有")}</option>
              <option value="shared">{translateUi("共享")}</option>
              <option value="public">{translateUi("公开")}</option>
            </select>
          </label>
          <label className="form-control">
            <span className="label-text">{translateUi("工作区")}</span>
            <input
              className="input input-bordered input-sm"
              data-testid="doc-workspace"
              value={workspace}
              onChange={(e) => {
                changePage([]);
                upload.reset();
                setWorkspace(e.target.value);
              }}
              placeholder="default"
            />
          </label>
          <label className="form-control md:col-span-2">
            <span className="label-text">{translateUi("来源 URL（可空）")}</span>
            <input
              className="input input-bordered input-sm"
              data-testid="doc-source-url"
              disabled={upload.isPending}
              value={sourceUrl}
              onChange={(e) => setSourceUrl(e.target.value)}
              placeholder="https://…"
            />
          </label>
          <div className="flex items-end">
            <button
              type="submit"
              className="btn btn-primary btn-sm"
              data-testid="doc-upload-submit"
              disabled={upload.isPending || !workspace.trim()}
            >
              {upload.isPending ? translateUi("导入中…") : translateUi("导入")}
            </button>
          </div>
        </div>
        {upload.data && (
          <p className="mt-2 text-xs text-success" data-testid="doc-upload-result">
            {upload.data}
          </p>
        )}
        {upload.error && (
          <p className="mt-2 text-xs text-error" data-testid="doc-upload-error">
            {upload.error.message}
          </p>
        )}
      </form>

      {(cursors.length > 0 || nextCursor) && (
        <nav className="flex items-center justify-end gap-3" aria-label={translateUi("分页")}>
          <button
            type="button"
            className="btn btn-sm"
            disabled={upload.isPending || cursors.length === 0}
            onClick={() => changePage(cursors.slice(0, -1))}
          >
            {translateUi("上一页")}
          </button>
          <span aria-current="page" aria-live="polite" className="text-sm tabular-nums">
            {cursors.length + 1}
          </span>
          <button
            type="button"
            className="btn btn-sm"
            disabled={upload.isPending || loading || !!error || !nextCursor}
            onClick={() => nextCursor && changePage([...cursors, nextCursor])}
          >
            {translateUi("下一页")}
          </button>
        </nav>
      )}
      {error && <ErrorPanel error={error} onRetry={listState.retry} />}
      {loading && <SkeletonPanel lines={4} />}
      {!loading && !error && items.length === 0 && (
        <EmptyPanel text={translateUi("暂无文档（上传后经 rp-doc 落 PostgreSQL 情报核）")} />
      )}
      {!loading && !error && items.length > 0 && (
        <section className="rounded-surface border border-edge bg-base-100 p-5 overflow-x-auto">
          <h3 className="mb-3 text-sm font-semibold">
            {translateUi("文档列表（workspace: ")} {workspace}）
          </h3>
          <table className="table table-sm">
            <thead>
              <tr>
                <th>ID</th>
                <th>{translateUi("标题")}</th>
                <th>{translateUi("类型")}</th>
                <th>{translateUi("大小")}</th>
                <th>{translateUi("可见性")}</th>
                <th>{translateUi("来源数")}</th>
                <th>{translateUi("版本数")}</th>
                <th>{translateUi("入库时间")}</th>
              </tr>
            </thead>
            <tbody>
              {items.map((doc) => (
                <DocumentRow key={doc.document_id} doc={doc} onOpen={openRevisions} />
              ))}
            </tbody>
          </table>
        </section>
      )}

      {openDoc && detail.error && <ErrorPanel error={detail.error} onRetry={detail.retry} />}
      {openDoc && !detail.error && detail.data?.document_id === openDoc && (
        <RevisionsPanel detail={detail.data} />
      )}
    </div>
  );
}
