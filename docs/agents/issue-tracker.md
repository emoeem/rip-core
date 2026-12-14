# Issue tracker: GitHub

本仓库的 issue 与 spec 都放在 GitHub Issues 里。所有操作走 `gh` CLI。

- 仓库：`emoeem/rip-core`（`git remote -v` 已指向它，在克隆目录内 `gh` 会自动推断）
- 只往用户自己的仓库建票；绝不往 `mattpocock/skills` 建票。在 fork 里 `gh` 可能默认指向上游父仓库，所以每次会话的第一次 `gh issue create` 之前先 `gh repo view --json nameWithOwner` 确认目标。

## 约定

- **建票**：`gh issue create --title "..." --body "..."`。多行正文用 heredoc。
- **读票**：`gh issue view <number> --json number,title,body,labels,comments`。
- **列票**：`gh issue list --state open --json number,title,body,labels,comments --jq '[.[] | {number, title, body, labels: [.labels[].name], comments: [.comments[].body]}]'`，按需加 `--label`、`--state` 过滤。
- **把一张票挂成父票的子票**：`gh issue create --parent <parent> ...`，或事后 `gh issue edit <parent> --add-sub-issue <child>`（`gh` 2.94+）。老版本 `gh`：`gh api --method POST repos/<owner>/<repo>/issues/<parent>/sub_issues -F sub_issue_id=<child-db-id>`（用 database id，见下面 **阻塞**）。不支持 sub-issue 时，在子票正文顶部写 `Part of #<parent>`。
- **阻塞**：用 GitHub 原生 issue dependencies，这是规范且界面上可见的表达。加边用 `gh issue create --blocked-by <n>,<n> ...` 或 `gh issue edit <child> --add-blocked-by <blocker>`（`gh` 2.94+）。老版本 `gh`：`gh api --method POST repos/<owner>/<repo>/issues/<child>/dependencies/blocked_by -F issue_id=<blocker-db-id>`，其中 `<blocker-db-id>` 是阻塞方的数字 **database id**（`gh api repos/<owner>/<repo>/issues/<n> --jq .id`），不是 `#number`，也不是 `node_id`。依赖功能不可用时退化为在子票正文顶部写 `Blocked by: #<n>, #<n>`。所有阻塞票都关闭时，这张票才算解除阻塞。
- **数未关闭的阻塞方**：`gh api repos/<owner>/<repo>/issues/<n> --jq .issue_dependencies_summary.blocked_by`（只算未关闭的；0 表示可以开工）。`gh issue view <n> --json blockedBy` 会把已关闭的也列出来，所以要过滤：`--jq '[.blockedBy.nodes[] | select(.state == "OPEN")] | length'`。
- **评论**：`gh issue comment <number> --body "..."`。
- **打标签 / 摘标签**：`gh issue edit <number> --add-label "..."` / `--remove-label "..."`。
- **关闭**：先 `gh issue comment <number> --body "..."` 说明原因，再 `gh issue close <number>`。对已关闭的票用 `gh issue close --comment` 会丢掉评论且仍返回 0。

## Pull requests as a request surface

**PRs as a request surface: no.** _（外部 PR 也当需求处理时改成 `yes`；`/triage` 读这个开关。）_

设为 `yes` 时，PR 与 issue 走同一套标签与状态，命令换成 `gh pr` 等价物：

- **读 PR**：`gh pr view <number>`；再看评论用 `gh pr view <number> --comments`（非 TTY 下 `--comments` 只打评论、不打正文）；diff 用 `gh pr diff <number>`。
- **列出待 triage 的外部 PR**：`gh api --paginate 'repos/{owner}/{repo}/pulls?state=open' --jq '.[] | select(.author_association | IN("OWNER","MEMBER","COLLABORATOR") | not) | {number, title, author: .user.login, author_association, labels: [.labels[].name]}'`。
- **评论 / 打标签 / 关闭**：`gh pr comment`、`gh pr edit --add-label`/`--remove-label`、`gh pr close`。

GitHub 的 issue 与 PR 共用一个编号空间，所以裸 `#42` 可能是任一种：先 `gh pr view 42`，再退回 `gh issue view 42`。

## 技能说「发布到 issue tracker」时

建一张 GitHub issue。

## 技能说「取出对应票」时

按上面 **读票** 读。

## Wayfinding 操作（`/wayfinder` 用）

**地图（map）**是一张 issue，**票（ticket）**是它的子 issue。

- **建地图**：一张打 `wayfinder:map` 标签的 issue，正文承载 Notes / Decisions-so-far / Fog 三段。`gh issue create --label wayfinder:map`。
- **建票**：建成地图的 GitHub sub-issue（见 **把一张票挂成父票的子票**）。不支持 sub-issue 时，把票加进地图正文的任务列表，并在票正文顶部写 `Part of #<map>`。标签 `wayfinder:<type>`（`research` / `prototype` / `grilling` / `task`）。认领后把票 assign 给推进的开发。
- **阻塞**：见上面 **阻塞**。
- **找 frontier**：列出地图下未关闭的子票（`gh issue list --state open`，按 sub-issue / 任务列表收窄），丢掉有未关闭阻塞方的（见 **数未关闭的阻塞方**，或 `Blocked by` 行里未关闭的票）以及已有 assignee 的；地图顺序里第一个即可开工。
- **认领**：`gh issue edit <n> --add-assignee @me`，这是本会话的第一次写操作。
- **解决**：`gh issue comment <n> --body "<答案>"`，然后 `gh issue close <n>`，最后把一条上下文指针（结论摘要 + 链接）追加到地图的 Decisions-so-far。
