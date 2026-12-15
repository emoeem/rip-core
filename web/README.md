# RIP Web Workbench（rip-web）

## 本地开发

使用 Node.js `>=22.12`。从仓库根目录进入 `web/`，按 [package-lock.json](package-lock.json) 安装项目依赖。

```bash
cd web
npm ci
npm run dev
```

[Vite](vite.config.ts) 将 `/api` 请求转发到 `http://127.0.0.1:7800`。后端使用其他端口时可运行 `RP_API_TARGET=http://127.0.0.1:7801 npm run dev`。前端通过 API 访问数据，不直连数据库。

## 构建与测试

在 `web/` 下执行。命令和依赖版本以 [package.json](package.json) 为准。

- `npm run typecheck` 只检查类型，执行 `tsc --noEmit`。
- `npm run build` 先检查类型再打包，执行 `tsc --noEmit && vite build`。
- `npm run test` 执行 `vitest run`，覆盖 [tests](tests/) 下的 `*.test.ts` 和 `*.test.tsx`。开发时可用 `npm run test:watch`。
- `npm run format:check` 执行 `prettier --check .`。`npm run format` 会写回文件。
- `npm run test:visual:gate` 执行 `npm run build && playwright test`，单独运行浏览器测试。

## 页面与依赖

[工作区导航](src/workspaces.ts) 定义入口与标签，[路由表](src/App.tsx) 还包含详情页。常用入口包括总览、项目、知识库、文档中心、技能库、工具中心、插件中心、Agent Studio、Workflow Studio、运行记录、运行时、设置和 Web Security。研究工作区包含任务、资产、知识上下文、检索评审、验证计划、证据、覆盖矩阵与报告台账。

界面使用 React、React Router、TypeScript、Tailwind CSS 和 daisyUI。其他依赖包括 TanStack Query、Table 和 Virtual、ECharts、`@xyflow/react`、CodeMirror 和 i18next。组件测试使用 Testing Library 与 jsdom。

## 浏览器视觉与可访问性

[Playwright 配置](playwright.config.ts) 优先使用 `PW_CHROMIUM` 指定的可执行文件，其次查找用户缓存，最后回退到 `/usr/sbin/chromium`。CI 用 `npx playwright install chromium` 准备浏览器，并安装 Noto CJK 和 Emoji 字体。测试服务使用端口 4177，运行前请确保端口空闲。

[浏览器用例](qa/visual/) 包括页面、壳层、组件、研究报告与工作流。页面和工作流用例覆盖深浅主题、桌面与移动视口，使用 axe 检查可访问性，并与 [qa/visual/baseline/](qa/visual/baseline/) 中的 PNG 对比。截图差异先核对浏览器、字体和界面变化。确认需要更新基线后，在统一环境运行 `npm run build && npx playwright test --update-snapshots` 并审阅差异。
