//! `rp-error-codes`：查/导跨 crate 统一错误码表。
//!
//! 用法：
//! ```text
//! rp-error-codes list                                  # 全部（TSV：code<TAB>class<TAB>crate）
//! rp-error-codes list --class unavailable               # 按类别过滤
//! rp-error-codes list --area context                    # 按域过滤
//! rp-error-codes show rip.context.context_broker_error.workspace
//! rp-error-codes show --area context --enum context_broker_error --variant workspace
//! rp-error-codes stats                                  # 按域/类别计数
//! rp-error-codes markdown                               # 给文档用的表格
//! ```
//!
//! 退出码：0 = 正常；1 = 查询无命中；2 = 参数错误。
//! 码表是编译进去的静态表（`generated_catalog.rs`），所以这里读不到文件也不会说谎。

use std::collections::BTreeMap;
use std::fmt::Arguments;
use std::io::Write;
use std::process::ExitCode;

use error_codes::{all, by_area, by_class, by_code, lookup, CatalogEntry, Class};

struct Args {
    cmd: String,
    class: Option<String>,
    area: Option<String>,
    enum_name: Option<String>,
    variant: Option<String>,
    code: Option<String>,
    count_only: bool,
    /// 位置参数：`show <code>` 的简写形态。
    positional: Vec<String>,
}

fn usage() -> String {
    "用法: rp-error-codes <list|show|stats|markdown> [选项]\n\
     \n\
     选项:\n\
       --class <validation|not_found|conflict|permission|timeout|cancelled|unavailable|internal>\n\
       --area <域>          --enum <枚举名>          --variant <变体名>\n\
       --code <完整码>      --count\n\
     \n\
     退出码: 0 正常 / 1 无命中 / 2 参数错误"
        .to_string()
}

fn parse_class(s: &str) -> Result<Class, String> {
    Class::ALL
        .iter()
        .copied()
        .find(|c| c.as_str() == s)
        .ok_or_else(|| {
            format!(
                "未知类别 `{s}`（可选：validation/not_found/conflict/permission/\
                 timeout/cancelled/unavailable/internal）"
            )
        })
}

fn parse_args() -> Result<Args, String> {
    let mut argv = std::env::args().skip(1);
    let cmd = argv.next().ok_or_else(|| "缺少子命令".to_string())?;
    if matches!(cmd.as_str(), "-h" | "--help" | "help") {
        return Err(String::new());
    }
    let mut a = Args {
        cmd,
        class: None,
        area: None,
        enum_name: None,
        variant: None,
        code: None,
        count_only: false,
        positional: Vec::new(),
    };
    while let Some(flag) = argv.next() {
        let mut next_value = || argv.next().ok_or_else(|| format!("{flag} 缺少取值"));
        match flag.as_str() {
            "--class" => a.class = Some(next_value()?),
            "--area" => a.area = Some(next_value()?),
            "--enum" => a.enum_name = Some(next_value()?),
            "--variant" => a.variant = Some(next_value()?),
            "--code" => a.code = Some(next_value()?),
            "--count" => a.count_only = true,
            other if other.starts_with('-') => return Err(format!("未知选项 `{other}`")),
            other => a.positional.push(other.to_string()),
        }
    }
    Ok(a)
}

/// 写 stdout 且**忽略写失败**。
///
/// `rp-error-codes list | head` 会在 head 退出后触发 SIGPIPE：标准 `println!` 遇到 EPIPE
/// 直接 panic，还会往 stderr 打一行 "Broken pipe"，那不是用户该看到的输出。
/// 这里是纯诊断信息，写不出去就静默结束（退出码仍反映查询结果）。
fn emit(args: Arguments<'_>) {
    let mut out = std::io::stdout().lock();
    let _ = out.write_fmt(args);
}

fn emit_line() {
    let mut out = std::io::stdout().lock();
    let _ = out.write_all(b"\n");
}

fn fail(msg: &str) {
    let mut err = std::io::stderr().lock();
    let _ = writeln!(err, "rp-error-codes: {msg}");
}

fn matches_filters(e: &CatalogEntry, class: Option<Class>, area: Option<&str>) -> bool {
    if let Some(c) = class {
        if e.class != c {
            return false;
        }
    }
    if let Some(a) = area {
        if e.area != a {
            return false;
        }
    }
    true
}

fn cmd_list(a: &Args) -> Result<ExitCode, String> {
    let class = match &a.class {
        Some(c) => Some(parse_class(c)?),
        None => None,
    };
    let area = a.area.as_deref();
    let hits: Vec<&'static CatalogEntry> = all()
        .iter()
        .filter(|e| matches_filters(e, class, area))
        .collect();

    if a.count_only {
        emit(format_args!("{}\n", hits.len()));
        return Ok(if hits.is_empty() {
            ExitCode::FAILURE
        } else {
            ExitCode::SUCCESS
        });
    }
    for e in &hits {
        emit(format_args!("{}\t{}\t{}\n", e.code, e.class, e.crate_name));
    }
    if hits.is_empty() {
        fail("没有命中的码（过滤条件可能写错）");
        return Ok(ExitCode::FAILURE);
    }
    Ok(ExitCode::SUCCESS)
}

fn cmd_show(a: &Args) -> Result<ExitCode, String> {
    // `show <code>` 的位置参数写法优先于 --code。
    let code_arg = a.positional.first().or(a.code.as_ref());
    let hit: Option<&'static CatalogEntry> = if let Some(code) = code_arg {
        by_code(code)
    } else {
        match (&a.area, &a.enum_name, &a.variant) {
            (Some(area), Some(en), Some(v)) => lookup(area, en, v),
            _ => {
                return Err("show 需要 `<code>` 位置参数或 --code，\
                           或同时给 --area/--enum/--variant"
                    .to_string())
            }
        }
    };
    match hit {
        Some(e) => {
            emit(format_args!("code        {}\n", e.code));
            emit(format_args!("area        {}\n", e.area));
            emit(format_args!("enum        {}\n", e.enum_name));
            emit(format_args!("variant     {}\n", e.variant));
            emit(format_args!(
                "class       {} (http {}, retryable {})\n",
                e.class,
                e.class.http_status(),
                e.class.retryable()
            ));
            emit(format_args!("crate       {}\n", e.crate_name));
            Ok(ExitCode::SUCCESS)
        }
        None => {
            fail("码表里没有这一条（未登记 = 不是契约）");
            Ok(ExitCode::FAILURE)
        }
    }
}

fn cmd_stats() -> Result<ExitCode, String> {
    let mut by_area_map: BTreeMap<&str, usize> = BTreeMap::new();
    for e in all() {
        *by_area_map.entry(e.area).or_default() += 1;
    }
    emit(format_args!("total\t{}\n", all().len()));
    emit_line();
    emit(format_args!("按域:\n"));
    for (area, n) in &by_area_map {
        emit(format_args!("  {area}\t{n}\n"));
    }
    emit_line();
    emit(format_args!("按类别:\n"));
    let mut sum = 0usize;
    for c in Class::ALL {
        let n = by_class(c).count();
        sum += n;
        emit(format_args!(
            "  {}\t{}\thttp {} retryable {}\n",
            c,
            n,
            c.http_status(),
            c.retryable()
        ));
    }
    if sum != all().len() {
        fail(&format!(
            "按类别合计 {sum} ≠ 总表 {}（分类漏了记录）",
            all().len()
        ));
        return Ok(ExitCode::FAILURE);
    }
    Ok(ExitCode::SUCCESS)
}

fn cmd_markdown(a: &Args) -> Result<ExitCode, String> {
    emit(format_args!("| 码 | 类别 | HTTP | 可重试 | 定义位置 |\n"));
    emit(format_args!("| --- | --- | --- | --- | --- |\n"));
    let area = a.area.as_deref();
    let hits: Vec<&'static CatalogEntry> = match area {
        Some(x) => by_area(x).collect(),
        None => all().iter().collect(),
    };
    for e in &hits {
        emit(format_args!(
            "| `{}` | {} | {} | {} | {} |\n",
            e.code,
            e.class,
            e.class.http_status(),
            if e.class.retryable() { "是" } else { "否" },
            e.crate_name
        ));
    }
    if hits.is_empty() {
        fail("没有命中的码");
        return Ok(ExitCode::FAILURE);
    }
    Ok(ExitCode::SUCCESS)
}

fn main() -> ExitCode {
    let a = match parse_args() {
        Ok(a) => a,
        Err(msg) => {
            if msg.is_empty() {
                emit(format_args!("{}\n", usage()));
                return ExitCode::SUCCESS;
            }
            fail(&format!("{msg}\n\n{}", usage()));
            return ExitCode::from(2);
        }
    };
    let res = match a.cmd.as_str() {
        "list" => cmd_list(&a),
        "show" => cmd_show(&a),
        "stats" => cmd_stats(),
        "markdown" => cmd_markdown(&a),
        other => Err(format!("未知子命令 `{other}`")),
    };
    match res {
        Ok(code) => code,
        Err(msg) => {
            fail(&msg);
            ExitCode::from(2)
        }
    }
}
