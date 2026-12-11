//! 通用小工具：UTC 时间戳、CJK 宽度、临时文件、子进程超时。
//!
//! 这些能力被 `rt`（原 `rt.py`）、`rtis-task`（原 `rtis.py`）、`rtis-eri`
//! （原 `eri_adapter.py`）共用，放在库里只保留一份实现。
//!
//! 为什么时间戳手写而不是引入 `chrono`：本仓库走 `vendor/` 离线构建，
//! `chrono` 虽然 vendored，但默认 feature 会牵入 `iana-time-zone` 等一串
//! 额外包，为一个 `%Y-%m-%dT%H:%M:%SZ` 格式化去扩依赖面不划算。下面的
//! 公历换算只有 30 行，且已有单测钉住与 Python `strftime` 的逐字节一致。

/// 当前 UTC 毫秒精度 ISO8601（`2026-12-03T01:02:03.456Z`）。
///
/// 与 Python `datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%S.%f")[:-3] + "Z"`
/// 同形，`rt.py` 的 `now_iso()` 用的就是这个。
/// Python `json.dumps(v, ensure_ascii=False)` 的默认布局（`", "` / `": "` 分隔）。
///
/// `serde_json::to_string` 是紧凑格式（`","` / `":"`）。MCP 的 `content[].text` 虽然
/// 由客户端 `JSON.parse` 消费，但两个实现在同一个协议字段里吐不同字节，会给"到底是不是
/// 同一个服务"的排查平添干扰；这里让 Rust 侧的字节与 Python 完全一致。
pub fn py_json(v: &serde_json::Value) -> String {
    let mut out = Vec::new();
    let mut ser = serde_json::Serializer::with_formatter(&mut out, PyLayout);
    serde::Serialize::serialize(v, &mut ser).ok();
    String::from_utf8(out).unwrap_or_default()
}

/// 按给定键序拼对象 JSON（`serde_json::Map` 是 BTreeMap，无法保序）。
///
/// 用于「回执字段顺序是人读顺序」的场合：`{ok, total, created, updated, failed}`
/// 按字母序会变成 `{created, failed, ok, total, updated}`，对着日志核对时很别扭，
/// 与 Python 版也不再是同一串字节。
pub fn py_json_ordered(pairs: &[(&str, serde_json::Value)]) -> String {
    let body: Vec<String> = pairs
        .iter()
        .map(|(k, v)| {
            format!(
                "{}: {}",
                py_json(&serde_json::Value::String((*k).into())),
                py_json(v)
            )
        })
        .collect();
    format!("{{{}}}", body.join(", "))
}

/// `json.dumps` 默认分隔符布局。
struct PyLayout;

impl serde_json::ser::Formatter for PyLayout {
    fn begin_array_value<W>(&mut self, w: &mut W, first: bool) -> std::io::Result<()>
    where
        W: ?Sized + std::io::Write,
    {
        if first {
            Ok(())
        } else {
            w.write_all(b", ")
        }
    }
    fn begin_object_key<W>(&mut self, w: &mut W, first: bool) -> std::io::Result<()>
    where
        W: ?Sized + std::io::Write,
    {
        if first {
            Ok(())
        } else {
            w.write_all(b", ")
        }
    }
    fn begin_object_value<W>(&mut self, w: &mut W) -> std::io::Result<()>
    where
        W: ?Sized + std::io::Write,
    {
        w.write_all(b": ")
    }
}

pub fn now_iso_ms() -> String {
    let (secs, ms) = split_now();
    format_iso(secs, Some(ms))
}

/// 当前 UTC 秒精度 ISO8601（`2026-12-03T01:02:03Z`）。
///
/// 对应 `eri_adapter.py` / `shadow_compare.py` 的
/// `strftime("%Y-%m-%dT%H:%M:%SZ")`：**没有**小数位。
pub fn now_iso_secs() -> String {
    let (secs, _) = split_now();
    format_iso(secs, None)
}

/// 把 Unix 秒 + 可选毫秒格式化成 ISO8601。`ms = None` 时省略小数部分。
pub fn format_iso(epoch_secs: i64, ms: Option<u32>) -> String {
    let (mut days, rem) = (epoch_secs.div_euclid(86_400), epoch_secs.rem_euclid(86_400));
    let mut year = 1970i64;
    loop {
        let leap = is_leap(year);
        let yd = if leap { 366 } else { 365 };
        if days < yd {
            break;
        }
        days -= yd;
        year += 1;
    }
    let mdays = month_days(year);
    let mut month = 1usize;
    for (i, d) in mdays.iter().enumerate() {
        if days < *d {
            month = i + 1;
            break;
        }
        days -= *d;
    }
    let base = format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
        year,
        month,
        days + 1,
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    );
    match ms {
        Some(v) => format!("{base}.{v:03}Z"),
        None => format!("{base}Z"),
    }
}

fn is_leap(year: i64) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn month_days(year: i64) -> [i64; 12] {
    [
        31,
        if is_leap(year) { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ]
}

fn split_now() -> (i64, u32) {
    use std::time::{SystemTime, UNIX_EPOCH};
    let d = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    (d.as_secs() as i64, d.subsec_millis())
}

/// 从某个时刻起的毫秒数（对应 Python `time.perf_counter()` 的用途：
/// 只需要单调差，不需要挂钟语义）。
pub fn elapsed_ms(since: std::time::Instant) -> f64 {
    // Python 侧 `round(..., 1)`，这里保留一位小数后返回，由调用方决定怎么打印。
    let micros = since.elapsed().as_micros() as f64;
    (micros / 1000.0 * 10.0).round() / 10.0
}

/// CJK 全角字符的显示宽度（终端对齐用）。与 `rt.py` 的 `_cwidth` 同判据：
/// 全角/宽字符占 2 列，其余 1 列。
pub fn char_width(ch: char) -> usize {
    let c = ch as u32;
    let wide = matches!(c,
        0x1100..=0x115F | 0x2E80..=0x303E | 0x3041..=0x33FF | 0x3400..=0x4DBF
        | 0x4E00..=0x9FFF | 0xA000..=0xA4CF | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF
        | 0xFE10..=0xFE19 | 0xFE30..=0xFE6F | 0xFF00..=0xFF60 | 0xFFE0..=0xFFE6
        | 0x1F300..=0x1F64F | 0x1F900..=0x1F9FF | 0x20000..=0x3FFFD
    );
    if wide {
        2
    } else {
        1
    }
}

/// 字符串显示宽度（CJK 双宽）。
pub fn display_width(s: &str) -> usize {
    s.chars().map(char_width).sum()
}

/// 按显示宽度右侧补空格到 `width`（超宽则原样返回）。
pub fn pad_width(s: &str, width: usize) -> String {
    let w = display_width(s);
    if w >= width {
        s.to_string()
    } else {
        format!("{s}{}", " ".repeat(width - w))
    }
}

/// 生成一个进程内唯一的临时文件路径（对应 `tempfile.mkstemp` 的用途）。
///
/// 不引入 `tempfile` crate：本仓库 `vendor/` 里没有它，而这里只需要
/// 「同目录内不撞名」这一个能力。用 pid + 单调计数 + 纳秒即可。
pub fn temp_path(suffix: &str) -> std::path::PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    std::env::temp_dir().join(format!(
        "rtis-{}-{}-{}{}",
        std::process::id(),
        n,
        nanos,
        suffix
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn epoch_zero_renders_as_1970_utc() {
        assert_eq!(format_iso(0, None), "1970-01-01T00:00:00Z");
        assert_eq!(format_iso(0, Some(0)), "1970-01-01T00:00:00.000Z");
    }

    #[test]
    fn known_timestamps_match_python_strftime() {
        // 由 python3 生成并逐字节核对过的样本。
        assert_eq!(format_iso(1_700_000_000, None), "2023-11-14T22:13:20Z");
        assert_eq!(
            format_iso(1_700_000_000, Some(123)),
            "2023-11-14T22:13:20.123Z"
        );
        // 闰日、年末、世纪闰年规则各打一发。
        assert_eq!(format_iso(1_709_164_800, None), "2024-02-29T00:00:00Z");
        assert_eq!(format_iso(1_735_689_599, None), "2024-12-31T23:59:59Z");
        assert_eq!(format_iso(951_782_400, None), "2000-02-29T00:00:00Z");
        assert_eq!(format_iso(4_107_542_400, None), "2100-03-01T00:00:00Z");
    }

    #[test]
    fn now_iso_shapes_are_stable() {
        let ms = now_iso_ms();
        assert_eq!(ms.len(), 24, "{ms}");
        assert!(ms.ends_with('Z'));
        assert_eq!(ms.as_bytes()[10], b'T');
        assert_eq!(ms.as_bytes()[19], b'.');
        let secs = now_iso_secs();
        assert_eq!(secs.len(), 20, "{secs}");
        assert!(secs.ends_with('Z'));
    }

    #[test]
    fn cjk_counts_as_two_columns() {
        assert_eq!(display_width("abc"), 3);
        assert_eq!(display_width("上传"), 4);
        assert_eq!(display_width("a上传"), 5);
        assert_eq!(pad_width("上传", 6), "上传  ");
        assert_eq!(pad_width("abcdef", 3), "abcdef");
    }

    #[test]
    fn temp_paths_do_not_collide() {
        let a = temp_path(".json");
        let b = temp_path(".json");
        assert_ne!(a, b);
        assert!(a.to_string_lossy().ends_with(".json"));
    }

    #[test]
    fn elapsed_ms_is_small_and_non_negative() {
        let t = std::time::Instant::now();
        std::thread::sleep(std::time::Duration::from_millis(5));
        let e = elapsed_ms(t);
        assert!((0.0..10_000.0).contains(&e), "{e}");
    }
}
