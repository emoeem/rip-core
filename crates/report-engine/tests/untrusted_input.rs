//! B5：不可信文档正文 → 报告附件的收口层测试。
//!
//! 每条都带负控/辨别力：断言的是「收口层做了什么」而不是「没崩」。

use report_engine::ir::ReportIr;
use report_engine::render_markdown;
use report_engine::untrusted::{attach_to_ir, sanitize};
use serde_json::json;

fn is_replaced_control(c: char) -> bool {
    matches!(c, '\u{0}'..='\u{8}' | '\u{B}' | '\u{C}' | '\u{E}'..='\u{1F}' | '\u{7F}')
}

/// 一行里最长的连续反引号串长度。
fn line_backtick_run(line: &str) -> usize {
    let mut longest = 0;
    let mut current = 0;
    for c in line.chars() {
        if c == '`' {
            current += 1;
            longest = longest.max(current);
        } else {
            current = 0;
        }
    }
    longest
}

/// 从 sanitize 输出里解析出围栏长度与围栏内正文（程序数，不肉眼）。
fn parse_fenced(markdown: &str) -> (usize, String) {
    let mut lines = markdown.lines();
    let fence_line = lines.next().expect("fence opening line");
    assert!(
        fence_line.chars().all(|c| c == '`') && !fence_line.is_empty(),
        "first line must be a pure backtick fence, got {fence_line:?}"
    );
    let fence_len = fence_line.len();
    let body: Vec<&str> = lines.take_while(|l| *l != fence_line).collect();
    (fence_len, body.join("\n"))
}

fn base_ir() -> ReportIr {
    let fixture = include_str!("fixtures/main-report.json");
    serde_json::from_str(fixture).expect("fixture deserializes into ReportIr")
}

fn unified(text: &str) -> serde_json::Value {
    json!({
        "channel": "pdf",
        "source": {
            "kind": "file",
            "name": "evil.pdf",
            "bytes": 4096,
            "sha256": "ab".repeat(32),
            "sniff": { "magic": "pdf", "ext": "pdf", "mismatch": false }
        },
        "text": text,
        "metadata": { "pages": 1 },
        "page_anchors": [{ "page": 1, "char_start": 0, "char_end": text.chars().count() }],
        "warnings": [],
        "runs": ["rn-a", "rn-b"]
    })
}

/// 1. 围栏宽度跟随正文最长反引号串；负控证明不是写死。
#[test]
fn fence_width_tracks_longest_backtick_run() {
    let four = sanitize("head ```` tail", 0);
    let (fence_len, body) = parse_fenced(&four.markdown);
    assert_eq!(fence_len, 5, "4 个反引号 → 围栏 5");
    assert!(body.contains("````"));

    // 负控：正文只有 3 个反引号 → 围栏必须是 4（如果写死 4，上面那条就不成立）。
    let three = sanitize("head ``` tail", 0);
    let (fence_len, _) = parse_fenced(&three.markdown);
    assert_eq!(fence_len, 4, "3 个反引号 → 围栏 4");

    // 无正文反引号 → 最小围栏仍是 3。
    let none = sanitize("plain text", 0);
    let (fence_len, _) = parse_fenced(&none.markdown);
    assert_eq!(fence_len, 3);
}

/// 2. 截断落在多字节字符中间 → 回退到 char 边界 + 显式标记。
#[test]
fn truncation_is_on_char_boundary_and_marked() {
    let raw = "中文中文中文"; // 每字 3 字节，共 18 字节
    let out = sanitize(raw, 7); // 7 落在第二个字的中间（6..9）
    assert!(out.truncated);
    assert_eq!(out.original_bytes, 18);
    // String 本身仍是合法 UTF-8（回退到了边界）；再显式验一次字节面。
    let bytes = out.markdown.as_bytes();
    assert!(std::str::from_utf8(bytes).is_ok());
    assert!(
        out.markdown.contains("[TRUNCATED:"),
        "must carry explicit marker, got: {}",
        out.markdown
    );
    // 保留的正文是 6 字节（两个字），不是 7。
    let (_, body) = parse_fenced(&out.markdown);
    assert_eq!(body, "中文", "body must be whole chars only, got {body:?}");
}

/// 3. 控制字符替换成 U+FFFD，`\t \n \r` 原样保留。
#[test]
fn control_chars_replaced_but_whitespace_kept() {
    let out = sanitize("a\u{0}b\tc\nd\re\u{1b}", 0);
    assert_eq!(out.control_chars_replaced, 2);
    assert!(!out.truncated);
    let (_, body) = parse_fenced(&out.markdown);
    assert!(body.contains('\u{FFFD}'), "NUL must become U+FFFD");
    assert!(!body.contains('\u{0}'), "NUL must be gone");
    assert!(!body.contains('\u{1b}'), "ESC must be gone");
    assert!(
        body.contains("a\u{FFFD}b\tc\nd\re\u{FFFD}"),
        "body: {body:?}"
    );
}

/// 4. 干净正文 → 零替换、未截断（防「全替换」假绿）。
#[test]
fn clean_text_reports_zero_replacements() {
    let out = sanitize("正常正文，带标点。\n第二行。", 1000);
    assert_eq!(out.control_chars_replaced, 0);
    assert!(!out.truncated);
    let (_, body) = parse_fenced(&out.markdown);
    assert!(
        !body.contains('\u{FFFD}'),
        "clean text must not gain U+FFFD"
    );
}

/// 5. 追加：原有 appendix 保留在前，新内容在后。
#[test]
fn attach_appends_and_preserves_existing_appendix() {
    let mut ir = base_ir();
    let original = ir.appendix.clone().expect("fixture has appendix");
    let out = attach_to_ir(&mut ir, &unified("正文内容"), 0).expect("attach ok");
    let appendix = ir.appendix.as_deref().unwrap();
    assert!(appendix.contains(&original), "old appendix must survive");
    let old_pos = appendix.find(&original).unwrap();
    let new_pos = appendix.find("正文内容").unwrap();
    assert!(new_pos > old_pos, "new content must follow the old one");
    assert!(appendix.contains(out.markdown.trim_end()));
    assert!(appendix.contains("sha256：") && appendix.contains("ToolRun：rn-a, rn-b"));
}

/// 6. 形状不对 → Err 且 ir.appendix 一个字节都没动。
#[test]
fn attach_rejects_wrong_shape() {
    let mut ir = base_ir();
    let before = ir.appendix.clone();
    let err = attach_to_ir(&mut ir, &json!({"nope": 1}), 0).unwrap_err();
    assert!(
        err.contains("channel"),
        "error names the missing field: {err}"
    );
    assert_eq!(ir.appendix, before, "appendix must be untouched on error");

    // 负控：text 不是字符串也拒。
    let mut bad = unified("x");
    bad["text"] = json!(42);
    assert!(attach_to_ir(&mut ir, &bad, 0).is_err());
    assert_eq!(ir.appendix, before);
}

/// 7. 注入的 markdown 无法提前闭合围栏（程序数，不肉眼）。
#[test]
fn injected_markdown_cannot_escape_fence() {
    let payload = "\n```\n# 注入标题\n```\n";
    let out = sanitize(payload, 0);
    let (fence_len, body) = parse_fenced(&out.markdown);

    // 围栏内最长反引号串（逐行数）必须严格小于围栏长度。
    let longest_inside = body.lines().map(line_backtick_run).max().unwrap_or(0);
    assert!(
        longest_inside < fence_len,
        "longest run inside body {longest_inside} must be < fence {fence_len}"
    );
    // 围栏内的任何一行都不构成闭合围栏（只看 body，闭合围栏本身不算）。
    assert!(
        !body
            .lines()
            .any(|l| l.len() >= fence_len && l.chars().all(|c| c == '`')),
        "no body line may equal the fence"
    );
    // 注入内容仍在围栏里（是被包住而不是被丢掉）。
    assert!(body.contains("# 注入标题"));
}

/// 8. 全链路：build_unified 形状 → attach → render_markdown。
#[test]
fn attach_full_pipeline_from_document_router() {
    let mut ir = base_ir();
    let dirty = "取证摘录\u{0}\u{7f}\n```\n# 注入\n```\n结束";
    attach_to_ir(&mut ir, &unified(dirty), 100_000).expect("attach ok");

    let rendered = render_markdown(&ir);
    assert!(
        rendered.contains("```"),
        "rendered report must contain the fence"
    );
    assert!(rendered.contains("不可信文档摘录"));
    // 没有任何裸控制字符（\t \n \r 除外）。
    let offender = rendered.chars().find(|c| is_replaced_control(*c));
    assert!(
        offender.is_none(),
        "rendered markdown leaked control char: {offender:?}"
    );
}
