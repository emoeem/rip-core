//! 读两份人读文档里的机读行：
//!
//! - `docs/phase10/PERF-PERCENTILES.md` 的 `PERCENTILE <metric> n=… p50=… p95=… p99=…`
//! - `docs/phase10/SOAK-EVIDENCE.md` 的 `SOAK dispatch … / SOAK latency … / SOAK rss …`
//!
//! 为什么要从 Markdown 里解析而不是让脚本直接写 JSON：这两份文档是给人看的
//! 证据（带机器上下文与「能证明什么」的边界），机读行只是它们里面的一行。
//! 再加一份 JSON 副本就会出现「两份数字不一致谁说了算」的问题。宁可解析
//! 一行格式，也不引入第二份真相。
//!
//! 解析一律**宽松**：认不出的行跳过，缺字段就是 `None`；格式的硬约束由
//! 生成侧（两个脚本的 `grep -q '^PERCENTILE …'`）守。

use std::path::Path;

#[derive(Debug, Clone, PartialEq)]
pub struct MetricPercentiles {
    pub metric: String,
    pub n: u64,
    pub p50: f64,
    pub p95: f64,
    pub p99: f64,
}

impl MetricPercentiles {
    /// 只吐 (stat, value) 三对，校验过「分位必须单调」——生成侧已经按升序算，
    /// 单调性检查是为了抓「文档被手改坏」这种情况，而不是抓算法错。
    pub fn guard_samples(&self) -> Vec<(&'static str, f64)> {
        if !(self.p50 <= self.p95 && self.p95 <= self.p99) {
            return Vec::new();
        }
        vec![("p50", self.p50), ("p95", self.p95), ("p99", self.p99)]
    }
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Percentiles {
    pub metrics: Vec<MetricPercentiles>,
}

impl Percentiles {
    pub fn load(path: &Path) -> Result<Option<Self>, String> {
        match std::fs::read_to_string(path) {
            Ok(raw) => Ok(Some(Self::parse(&raw))),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(format!("read {}: {err}", path.display())),
        }
    }

    pub fn parse(raw: &str) -> Self {
        let mut metrics = Vec::new();
        for line in raw.lines() {
            let Some(rest) = line.trim().strip_prefix("PERCENTILE ") else {
                continue;
            };
            let mut parts = rest.split_whitespace();
            let Some(metric) = parts.next() else { continue };
            let mut n = None;
            let mut p50 = None;
            let mut p95 = None;
            let mut p99 = None;
            for token in parts {
                let Some((key, value)) = token.split_once('=') else {
                    continue;
                };
                match key {
                    "n" => n = value.parse::<u64>().ok(),
                    "p50" => p50 = value.parse::<f64>().ok(),
                    "p95" => p95 = value.parse::<f64>().ok(),
                    "p99" => p99 = value.parse::<f64>().ok(),
                    _ => {}
                }
            }
            let (Some(n), Some(p50), Some(p95), Some(p99)) = (n, p50, p95, p99) else {
                continue;
            };
            metrics.push(MetricPercentiles {
                metric: sanitize_metric(metric),
                n,
                p50,
                p95,
                p99,
            });
        }
        Self { metrics }
    }
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct SoakSnapshot {
    pub iterations: Option<u64>,
    pub mean_ms: Option<f64>,
    pub window_last_p95: Option<f64>,
    pub rss_delta_mib: Option<f64>,
}

impl SoakSnapshot {
    pub fn load(path: &Path) -> Result<Option<Self>, String> {
        match std::fs::read_to_string(path) {
            Ok(raw) => Ok(Some(Self::parse(&raw))),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(format!("read {}: {err}", path.display())),
        }
    }

    pub fn parse(raw: &str) -> Self {
        let mut snap = SoakSnapshot::default();
        for line in raw.lines() {
            let line = line.trim();
            if let Some(rest) = line.strip_prefix("SOAK dispatch ") {
                for token in rest.split_whitespace() {
                    if let Some((key, value)) = token.split_once('=') {
                        if key == "n" {
                            snap.iterations = value.parse().ok();
                        } else if key == "mean_ms" {
                            snap.mean_ms = value.parse().ok();
                        }
                    }
                }
            } else if let Some(rest) = line.strip_prefix("SOAK latency ") {
                for token in rest.split_whitespace() {
                    if let Some((key, value)) = token.split_once('=') {
                        if key == "window_last_p95" {
                            snap.window_last_p95 = value.parse().ok();
                        }
                    }
                }
            } else if let Some(rest) = line.strip_prefix("SOAK rss ") {
                for token in rest.split_whitespace() {
                    if let Some((key, value)) = token.split_once('=') {
                        if key == "delta_mib" {
                            snap.rss_delta_mib = value.parse().ok();
                        }
                    }
                }
            }
        }
        snap
    }
}

/// 指标名只允许 `[a-zA-Z0-9_]`（Prometheus 的硬约束，且样本名不能带点）。
fn sanitize_metric(raw: &str) -> String {
    raw.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_percentile_lines() {
        let raw = "\
# 标题
PERCENTILE assemble_ms n=200 p50=1.059 p95=1.826 p99=2.044
PERCENTILE dispatch_ms n=200 p50=0.123 p95=0.254 p99=0.406
随便一行不算的
";
        let p = Percentiles::parse(raw);
        assert_eq!(p.metrics.len(), 2);
        assert_eq!(p.metrics[0].metric, "assemble_ms");
        assert_eq!(p.metrics[0].n, 200);
        assert_eq!(p.metrics[0].p95, 1.826);
        assert_eq!(p.metrics[1].metric, "dispatch_ms");
    }

    #[test]
    fn incomplete_line_is_skipped() {
        let p = Percentiles::parse("PERCENTILE assemble_ms n=200 p50=1.0\n");
        assert!(p.metrics.is_empty(), "缺 p95/p99 的行不能产生样本");
    }

    #[test]
    fn non_monotonic_percentiles_emit_no_samples() {
        let p = Percentiles::parse("PERCENTILE x n=10 p50=3.0 p95=1.0 p99=2.0\n");
        assert_eq!(p.metrics.len(), 1, "解析仍然成功");
        assert!(
            p.metrics[0].guard_samples().is_empty(),
            "单调性坏了就不许出样本"
        );
    }

    #[test]
    fn parses_soak_lines() {
        let raw = "\
SOAK dispatch n=100000 window=100 mean_ms=0.131 windows=1000
SOAK latency window_first_p95=0.167 window_last_p95=0.275 window_max_p95=0.326
SOAK rss start_kb=12368 end_kb=85072 delta_mib=71.0
";
        let s = SoakSnapshot::parse(raw);
        assert_eq!(s.iterations, Some(100_000));
        assert_eq!(s.mean_ms, Some(0.131));
        assert_eq!(s.window_last_p95, Some(0.275));
        assert_eq!(s.rss_delta_mib, Some(71.0));
    }

    #[test]
    fn metric_name_is_sanitized() {
        assert_eq!(sanitize_metric("assemble.ms/x"), "assemble_ms_x");
    }
}
