//! Prometheus textfile 渲染（`node_exporter --collector.textfile.directory` 的格式）。
//!
//! 格式细节按 exposition format 的硬约束来，且**只做 gauge**：这些数字都是
//! 「最近一次量到的值」，没有 counter 语义（`rip_perf_runs_total` 虽然叫 total，
//! 但它是账本行数快照，不是单调计数器，所以 TYPE 仍是 gauge，命名保留 `_total`
//! 会误导——因此这里叫 `rip_perf_runs`，见 `compose`）。
//!
//! 三条写法约束：
//! 1. 每条样本前必须有 `# HELP` 与 `# TYPE`，否则部分采集器会丢样本；
//! 2. 值不写 `NaN`/`inf`（`f64` 能表示，Prometheus 也收，但会让告警静默失效），
//!    非有限值直接跳过并留一条 `# SKIPPED` 注释；
//! 3. 同一 name 只出现一次 TYPE（重名会被采集器判为格式错误）。

#[derive(Debug, Clone, PartialEq)]
pub struct Sample {
    pub name: String,
    pub help: String,
    pub value: f64,
}

impl Sample {
    pub fn gauge(name: &str, help: &str, value: f64) -> Self {
        Self {
            name: name.to_string(),
            help: help.to_string(),
            value,
        }
    }
}

/// 渲染成 textfile。返回的字符串以换行结尾（textfile collector 要求文件以
/// 换行收尾，否则最后一条样本可能被截断读取）。
pub fn render_textfile(samples: &[Sample]) -> String {
    let mut out = String::new();
    let mut seen: Vec<&str> = Vec::new();
    for sample in samples {
        if !sample.value.is_finite() {
            out.push_str(&format!(
                "# SKIPPED {} value is not finite ({})\n",
                sample.name, sample.value
            ));
            continue;
        }
        if !seen.contains(&sample.name.as_str()) {
            seen.push(&sample.name);
            out.push_str(&format!(
                "# HELP {} {}\n",
                sample.name,
                escape_help(&sample.help)
            ));
            out.push_str(&format!("# TYPE {} gauge\n", sample.name));
        }
        out.push_str(&format!("{} {}\n", sample.name, format_value(sample.value)));
    }
    out
}

/// HELP 文本里的反斜杠与换行必须转义（否则整份文件解析失败）。
fn escape_help(raw: &str) -> String {
    raw.replace('\\', "\\\\").replace('\n', "\\n")
}

/// 整数值不带小数点，其余保留三位（与文档里印出来的精度一致，方便人肉对账）。
fn format_value(value: f64) -> String {
    if value.fract() == 0.0 && value.abs() < 1e15 {
        format!("{}", value as i64)
    } else {
        format!("{value:.3}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_help_type_and_value() {
        let text = render_textfile(&[Sample::gauge("rip_x", "说明", 1.5)]);
        assert_eq!(text, "# HELP rip_x 说明\n# TYPE rip_x gauge\nrip_x 1.500\n");
    }

    #[test]
    fn integer_values_have_no_decimals() {
        let text = render_textfile(&[Sample::gauge("rip_n", "h", 200.0)]);
        assert!(text.ends_with("rip_n 200\n"), "实际: {text}");
    }

    #[test]
    fn duplicate_name_emits_type_once() {
        let text = render_textfile(&[
            Sample::gauge("rip_x", "h", 1.0),
            Sample::gauge("rip_x", "h", 2.0),
        ]);
        assert_eq!(text.matches("# TYPE rip_x gauge").count(), 1, "{text}");
        assert_eq!(text.matches("rip_x 1\n").count(), 1, "{text}");
        assert!(text.contains("rip_x 2\n"), "{text}");
    }

    #[test]
    fn non_finite_is_skipped_with_comment() {
        let text = render_textfile(&[Sample::gauge("rip_bad", "h", f64::NAN)]);
        assert!(text.starts_with("# SKIPPED rip_bad"), "{text}");
        assert!(!text.contains("# TYPE rip_bad"));
    }

    #[test]
    fn help_escapes_newline_and_backslash() {
        let text = render_textfile(&[Sample::gauge("rip_x", "a\\b\nc", 1.0)]);
        assert!(text.contains("# HELP rip_x a\\\\b\\nc"), "{text}");
    }
}
