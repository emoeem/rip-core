//! 不可信文档正文 → 报告附件的收口层（B5）。
//!
//! 存在原因：渲染器只校验 IR 的**结构**（severity 在词表、id 前缀、hash 形状），
//! 对 `appendix` / `executive_summary` 这类自由文本段不做任何内容约束。而
//! document-router 抽出来的正文恰恰是最不可信的那一类字符串——它来自攻击者
//! 可能控制过的 PDF/Office/图片/媒体。这条链路此前没有收口层，等于让不可信
//! 文本直通渲染器。
//!
//! 本模块只做四件事，每一件都必须能判红：
//! 1. **截断**：正文超过调用方给的字节上限即截断，并在末尾追加显式的
//!    `[TRUNCATED: 原始 N 字节，保留 M 字节]` 标记（不静默丢）；
//! 2. **控制字符剥离**：`\u{0}`–`\u{8}`、`\u{B}`、`\u{C}`、`\u{E}`–`\u{1F}`、`\u{7F}`
//!    一律替换成 U+FFFD（保留 `\t \n \r`）；
//! 3. **Fence 包裹**：输出放进 markdown 代码围栏，围栏长度按正文里最长的反引号
//!    串 +1 计算（防「正文自带 ``` 把围栏提前闭合」然后注入 markdown）；
//! 4. **来源指纹**：把 `source.sha256` / `name` / `channel` / `runs` 写成可核对的
//!    元数据行，让报告读者能回到原始 ToolRun。
//!
//! 边界说明（`max_bytes == 0`）：本模块把 0 解释为「不设上限」，只做控制字符
//! 剥离与 fence 包裹。理由：调用方若根本不想落正文，正确做法是不调用本函数；
//! 把 0 解释成「截成空串」会让「没给上限」和「要求清空」在调用点上无法区分，
//! 而报错则会逼每个调用方写 `if max>0` 的重复分支。语义显式写在这里，比隐式
//! 猜测更安全。
//!
//! 截断严格按 `char` 边界回退（`is_char_boundary`），不会切出半个 UTF-8。

use crate::ir::ReportIr;

/// 收口后的正文段与它的元信息。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SanitizedText {
    /// 已围栏包裹、已剥离控制字符、已按上限截断的 markdown 片段。
    pub markdown: String,
    /// 原始字节数（截断前）。
    pub original_bytes: usize,
    /// 是否发生了截断。
    pub truncated: bool,
    /// 被替换掉的控制字符个数（0 = 正文本来就干净）。
    pub control_chars_replaced: usize,
}

/// 需要替换的控制字符（保留 `\t \n \r`）。
fn is_replaced_control(c: char) -> bool {
    matches!(c,
        '\u{0}'..='\u{8}' | '\u{B}' | '\u{C}' | '\u{E}'..='\u{1F}' | '\u{7F}')
}

/// 正文里最长连续反引号串的长度。
fn longest_backtick_run(s: &str) -> usize {
    let mut longest = 0usize;
    let mut current = 0usize;
    for c in s.chars() {
        if c == '`' {
            current += 1;
            longest = longest.max(current);
        } else {
            current = 0;
        }
    }
    longest
}

/// 把一段不可信正文收口成可安全嵌进报告的 markdown。
///
/// `max_bytes` 是**原始正文**的字节上限（不是输出上限）；0 表示不设上限
/// （见模块文档的边界说明）。
pub fn sanitize(raw: &str, max_bytes: usize) -> SanitizedText {
    let original_bytes = raw.len();

    // 1. 截断：超过上限时按 char 边界回退到最近的合法边界。
    let (slice, truncated) = if max_bytes > 0 && original_bytes > max_bytes {
        let mut cut = max_bytes;
        while cut > 0 && !raw.is_char_boundary(cut) {
            cut -= 1;
        }
        (&raw[..cut], true)
    } else {
        (raw, false)
    };

    // 2. 控制字符剥离（\t \n \r 保留），计数替换次数。
    let mut body = String::with_capacity(slice.len());
    let mut control_chars_replaced = 0usize;
    for c in slice.chars() {
        if is_replaced_control(c) {
            body.push('\u{FFFD}');
            control_chars_replaced += 1;
        } else {
            body.push(c);
        }
    }

    // 3. Fence 包裹：围栏长度 = 正文最长反引号串 + 1（至少 3）。
    //    正文里的任何反引号串都短于围栏，因此无法提前闭合围栏。
    let fence_chars = (longest_backtick_run(&body) + 1).max(3);
    let fence: String = std::iter::repeat_n('`', fence_chars).collect();

    let mut markdown = String::with_capacity(body.len() + fence_chars * 2 + 64);
    markdown.push_str(&fence);
    markdown.push('\n');
    markdown.push_str(&body);
    if !body.ends_with('\n') {
        markdown.push('\n');
    }
    markdown.push_str(&fence);
    markdown.push('\n');

    // 截断标记落在围栏外：它是收口层自己的话，不是文档正文的一部分。
    if truncated {
        markdown.push_str(&format!(
            "[TRUNCATED: 原始 {} 字节，保留 {} 字节]\n",
            original_bytes,
            slice.len()
        ));
    }

    SanitizedText {
        markdown,
        original_bytes,
        truncated,
        control_chars_replaced,
    }
}

/// 元数据字段的单行化：不可信文件名同样可能带换行/反引号，不能直接拼进
/// markdown 元数据行。去掉控制字符、把反引号换成单引号、按字符截到 128。
fn one_line(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '`' => out.push('\''),
            '\t' => out.push(' '),
            '\n' | '\r' => out.push(' '),
            c if is_replaced_control(c) => out.push('\u{FFFD}'),
            c => out.push(c),
        }
        if out.chars().count() >= 128 {
            break;
        }
    }
    out
}

/// 从统一输出里取出收口所需的字段（形状不对返回 `Err(String)`，不 panic）。
struct UnifiedFields<'a> {
    channel: &'a str,
    name: &'a str,
    sha256: &'a str,
    text: &'a str,
    runs: Vec<&'a str>,
}

fn extract(unified: &serde_json::Value) -> Result<UnifiedFields<'_>, String> {
    let obj = unified
        .as_object()
        .ok_or_else(|| "unified: expected JSON object".to_string())?;
    let channel = obj
        .get("channel")
        .and_then(serde_json::Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "unified.channel: expected non-empty string".to_string())?;
    let text = obj
        .get("text")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| "unified.text: expected string".to_string())?;
    let source = obj
        .get("source")
        .and_then(serde_json::Value::as_object)
        .ok_or_else(|| "unified.source: expected object".to_string())?;
    let name = source
        .get("name")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| "unified.source.name: expected string".to_string())?;
    let sha256 = source
        .get("sha256")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| "unified.source.sha256: expected string".to_string())?;
    let runs = obj
        .get("runs")
        .and_then(serde_json::Value::as_array)
        .ok_or_else(|| "unified.runs: expected array".to_string())?;
    let mut run_refs = Vec::with_capacity(runs.len());
    for (idx, run) in runs.iter().enumerate() {
        let run = run
            .as_str()
            .ok_or_else(|| format!("unified.runs[{idx}]: expected string"))?;
        run_refs.push(run);
    }
    Ok(UnifiedFields {
        channel,
        name,
        sha256,
        text,
        runs: run_refs,
    })
}

/// 把 document-router 的统一输出（`build_unified` 的产物）收口后
/// 追加到 `ir.appendix`（已有内容则换行追加），并返回落进去的 SanitizedText。
///
/// 输入必须是 `build_unified` 的形状；形状不对返回 `Err(String)`（不 panic），
/// 且 `ir` **保持原样**——校验与拼接全部完成之后才写回。
pub fn attach_to_ir(
    ir: &mut ReportIr,
    unified: &serde_json::Value,
    max_bytes: usize,
) -> Result<SanitizedText, String> {
    let fields = extract(unified)?;
    let sanitized = sanitize(fields.text, max_bytes);

    let mut block = String::with_capacity(sanitized.markdown.len() + 256);
    block.push_str("### 不可信文档摘录\n");
    block.push_str(&format!(
        "- 来源：{}（channel {}）\n",
        one_line(fields.name),
        one_line(fields.channel)
    ));
    block.push_str(&format!("- sha256：{}\n", one_line(fields.sha256)));
    block.push_str(&format!(
        "- 原始字节：{}（截断：{}）\n",
        sanitized.original_bytes,
        if sanitized.truncated { "是" } else { "否" }
    ));
    let runs = if fields.runs.is_empty() {
        "（无）".to_string()
    } else {
        fields
            .runs
            .iter()
            .map(|r| one_line(r))
            .collect::<Vec<_>>()
            .join(", ")
    };
    block.push_str(&format!("- ToolRun：{runs}\n"));
    block.push('\n');
    block.push_str(&sanitized.markdown);

    let appendix = ir.appendix.get_or_insert_with(String::new);
    if !appendix.is_empty() && !appendix.ends_with('\n') {
        appendix.push('\n');
    }
    if !appendix.is_empty() {
        appendix.push('\n');
    }
    appendix.push_str(&block);

    Ok(sanitized)
}
