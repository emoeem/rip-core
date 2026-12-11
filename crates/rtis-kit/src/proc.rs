//! 子进程执行：带超时、捕获 stdout/stderr、绝不抛异常。
//!
//! 对应 Python 各处 `subprocess.run(cmd, capture_output=True, text=True, timeout=T)`。
//! 唯一一处要小心的是超时语义：Python 的 `TimeoutExpired` 会先 kill 再抛，
//! 这里同样在超时点 kill 并 `wait()` 回收，避免留下僵尸进程。

use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[cfg(unix)]
use std::os::unix::process::CommandExt;

/// 一次子进程执行的原始结果。
#[derive(Debug, Clone, Default)]
pub struct Output {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
    /// 是否因超时被杀。
    pub timed_out: bool,
}

impl Output {
    /// 成功退出（退出码 0 且没超时）。
    pub fn is_ok(&self) -> bool {
        !self.timed_out && self.code == 0
    }
}

/// 跑一个命令并等待（带超时），不喂 stdin。
///
/// 超时后进程被 kill 并回收，返回的 [`Output::timed_out`] 为 `true`。
pub fn run(cmd: &[String], timeout: Duration, cwd: Option<&Path>) -> std::io::Result<Output> {
    run_with_input(cmd, timeout, cwd, None)
}

/// 跑一个命令，把 `input` 写进 stdin 再等它结束（带超时）。
///
/// 为什么输出必须用线程读：管道缓冲只有 64KB，子进程写满就阻塞，
/// 而主线程还在 `try_wait` 轮询 —— 双方互等，表现为「命令卡死到超时」。
/// 知识桥一次 `search` 的 JSON 就可能超过这个量级，所以这里是硬需求而非优化。
pub fn run_with_input(
    cmd: &[String],
    timeout: Duration,
    cwd: Option<&Path>,
    input: Option<String>,
) -> std::io::Result<Output> {
    let mut command = Command::new(&cmd[0]);
    command
        .args(&cmd[1..])
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(dir) = cwd {
        command.current_dir(dir);
    }
    // 独立进程组：超时要连孙进程一起收。`sh -c "sleep 30"` 这类命令在部分
    // shell 下不 exec，kill 只打死 sh，`sleep` 变成孤儿并继续持有 stdout/stderr
    // 管道 —— 读线程 `join()` 就会一直等到它自然退出（CI 上实测 30.00s 才返回，
    // 超时形同虚设）。成组 kill 才能真的提前返回。
    #[cfg(unix)]
    command.process_group(0);

    let mut child = command.spawn()?;

    if let Some(text) = input {
        if let Some(mut si) = child.stdin.take() {
            // 写线程：子进程可能不读完就退出，写失败属正常，不能 panic。
            std::thread::spawn(move || {
                let _ = si.write_all(text.as_bytes());
            });
        }
    }

    let mut so = child.stdout.take();
    let mut se = child.stderr.take();
    let h_out = so.take().map(|mut h| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = h.read_to_end(&mut buf);
            buf
        })
    });
    let h_err = se.take().map(|mut h| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = h.read_to_end(&mut buf);
            buf
        })
    });

    let deadline = Instant::now() + timeout;
    let code;
    let timed_out;
    loop {
        match child.try_wait()? {
            Some(status) => {
                code = status.code().unwrap_or(-1);
                timed_out = false;
                break;
            }
            None => {
                if Instant::now() >= deadline {
                    #[cfg(unix)]
                    {
                        // 负 pid = 整个进程组（见上方 process_group(0)）。
                        unsafe {
                            libc::kill(-(child.id() as i32), libc::SIGKILL);
                        }
                    }
                    let _ = child.kill();
                    let _ = child.wait();
                    code = -1;
                    timed_out = true;
                    break;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }

    let stdout = h_out
        .and_then(|h| h.join().ok())
        .map(|b| String::from_utf8_lossy(&b).to_string())
        .unwrap_or_default();
    let stderr = h_err
        .and_then(|h| h.join().ok())
        .map(|b| String::from_utf8_lossy(&b).to_string())
        .unwrap_or_default();
    Ok(Output {
        code,
        stdout,
        stderr,
        timed_out,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sh(script: &str) -> Vec<String> {
        vec!["sh".into(), "-c".into(), script.into()]
    }

    #[test]
    fn captures_stdout_and_exit_code() {
        let o = run(&sh("printf 'hello'"), Duration::from_secs(5), None).unwrap();
        assert_eq!(o.stdout, "hello");
        assert_eq!(o.code, 0);
        assert!(o.is_ok());
    }

    #[test]
    fn captures_stderr_and_nonzero_exit() {
        let o = run(
            &sh("printf 'boom' >&2; exit 3"),
            Duration::from_secs(5),
            None,
        )
        .unwrap();
        assert_eq!(o.stderr, "boom");
        assert_eq!(o.code, 3);
        assert!(!o.is_ok());
    }

    #[test]
    fn timeout_kills_the_child() {
        let t0 = Instant::now();
        let o = run(&sh("sleep 30"), Duration::from_millis(120), None).unwrap();
        assert!(o.timed_out);
        assert!(!o.is_ok());
        // 必须真的提前返回，不能被 sleep 30 拖住。
        assert!(t0.elapsed() < Duration::from_secs(5), "{:?}", t0.elapsed());
    }

    /// shell 不 exec 时必须连孙进程一起收：`sleep 30; true` 是复合命令，
    /// `sh` 会 fork 出 `sleep` 并等它 —— 只 kill sh 的话 `sleep` 变成孤儿继续
    /// 持有管道，读线程 join 会一直等（CI 上正是这条路径吃满 30s）。
    #[test]
    fn timeout_kills_grandchildren_too() {
        let t0 = Instant::now();
        let o = run(&sh("sleep 30; true"), Duration::from_millis(120), None).unwrap();
        assert!(o.timed_out);
        assert!(
            t0.elapsed() < Duration::from_secs(5),
            "孙进程没被收掉，等了 {:?}",
            t0.elapsed()
        );
    }

    #[test]
    fn cwd_is_honoured() {
        let o = run(&sh("pwd"), Duration::from_secs(5), Some(Path::new("/tmp"))).unwrap();
        assert_eq!(o.stdout.trim(), "/tmp");
    }
}
