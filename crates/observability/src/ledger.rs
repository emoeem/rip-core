//! 读 `docs/phase10/perf-baseline/log.jsonl`（autoresearch 计量账本）。
//!
//! 账本里混着两类行：`type=config`（一次性的实验配置）与 `type=run`
//! （每次计量的结果）。这里只认 `run`，且**只认有数值的行**——`status=noop`
//! 的基线记录本身就是一次有效计量（首版基线就是 noop 落下的），不能因为
//! status 不是 success 就丢掉。
//!
//! 其它 type（未来的 init/log）一律跳过：账本是开放格式，多一种行不该让
//! 导出崩掉。

use std::path::Path;

#[derive(Debug, Clone, PartialEq)]
pub struct PerfRun {
    pub run: u64,
    /// 主指标（账本的 `metric` 字段），历史口径是 `assemble_ms`。
    pub assemble_ms: Option<f64>,
    /// 次指标，历史口径是 `metrics.dispatch_ms`。
    pub dispatch_ms: Option<f64>,
    pub timestamp: Option<String>,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct LedgerSnapshot {
    pub runs: Vec<PerfRun>,
}

impl LedgerSnapshot {
    /// 最近一次记录（按行序，账本是 append-only，所以最后一条就是最新）。
    pub fn latest(&self) -> Option<&PerfRun> {
        self.runs.last()
    }

    /// 读文件；文件不存在返回 `Ok(None)`（导出侧据此少打几条样本）。
    pub fn load(path: &Path) -> Result<Option<Self>, String> {
        match std::fs::read_to_string(path) {
            Ok(raw) => Self::parse(&raw).map(Some),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(format!("read {}: {err}", path.display())),
        }
    }

    pub fn parse(raw: &str) -> Result<Self, String> {
        let mut runs = Vec::new();
        for (idx, line) in raw.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let value: serde_json::Value = serde_json::from_str(line)
                .map_err(|err| format!("line {}: 不是合法 JSON: {err}", idx + 1))?;
            if value.get("type").and_then(|v| v.as_str()) != Some("run") {
                continue;
            }
            let run = value.get("run").and_then(|v| v.as_u64()).unwrap_or(0);
            runs.push(PerfRun {
                run,
                assemble_ms: value.get("metric").and_then(|v| v.as_f64()),
                dispatch_ms: value
                    .get("metrics")
                    .and_then(|m| m.get("dispatch_ms"))
                    .and_then(|v| v.as_f64()),
                timestamp: value
                    .get("timestamp")
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
            });
        }
        Ok(Self { runs })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = concat!(
        r#"{"type":"config","segment":1,"metricName":"assemble_ms","createdAt":"2026-11-14T09:09:52.584Z"}"#,
        "\n",
        r#"{"type":"run","run":1,"status":"noop","metric":2.399,"metrics":{"dispatch_ms":0.474},"timestamp":"2026-11-14T09:10:11.347Z"}"#,
        "\n",
        r#"{"type":"run","run":2,"status":"success","metric":2.463,"metrics":{"dispatch_ms":0.454},"timestamp":"2026-12-11T02:00:00.000Z"}"#,
        "\n",
    );

    #[test]
    fn only_run_lines_and_noop_counts() {
        let snap = LedgerSnapshot::parse(SAMPLE).expect("parse");
        assert_eq!(snap.runs.len(), 2, "config 行必须被跳过");
        assert_eq!(snap.runs[0].assemble_ms, Some(2.399));
        assert_eq!(snap.runs[0].dispatch_ms, Some(0.474));
    }

    #[test]
    fn latest_is_last_run() {
        let snap = LedgerSnapshot::parse(SAMPLE).expect("parse");
        let latest = snap.latest().expect("latest");
        assert_eq!(latest.run, 2);
        assert_eq!(latest.assemble_ms, Some(2.463));
    }

    #[test]
    fn missing_fields_yield_no_samples() {
        let raw = r#"{"type":"run","run":7}"#;
        let snap = LedgerSnapshot::parse(raw).expect("parse");
        assert_eq!(snap.runs.len(), 1);
        assert_eq!(snap.runs[0].assemble_ms, None);
        assert_eq!(snap.runs[0].dispatch_ms, None);
    }

    #[test]
    fn bad_json_reports_line_number() {
        let err = LedgerSnapshot::parse("{\"type\":\"run\"}\nnot-json\n").unwrap_err();
        assert!(err.contains("line 2"), "错误信息要指出坏行: {err}");
    }

    #[test]
    fn missing_file_yields_none() {
        let missing = std::path::Path::new("/nonexistent/rip-ledger.jsonl");
        assert!(LedgerSnapshot::load(missing).expect("load").is_none());
    }
}
