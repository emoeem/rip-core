# 派发侧 soak 实测

> 生成：`scripts/soak_dispatch.sh 100000`　日期：2026-12-11T16:06:29+08:00　墙钟：13s
> 载具：`crates/runtime-gateway/tests/multi_runner_failover.rs::soak_dispatch_latency`（`#[ignore]`，不进 CI）

## 机器上下文

```text
kernel : Linux 7.3.8-1-cachyos-bore-lto
cpu    : AMD Ryzen 7 7735H with Radeon Graphics
rustc  : rustc 1.99.1 (58cf8f9c3 2026-10-13)
iters  : 100000
```

## 结果

```text
SOAK dispatch n=100000 window=100 mean_ms=0.131 windows=1000
SOAK latency window_first_p95=0.167 window_last_p95=0.275 window_max_p95=0.326
SOAK rss start_kb=12368 end_kb=85072 delta_mib=71.0
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 5 filtered out; finished in 13.18s
```

## 这份证据能证明什么、不能证明什么

**能证明**：在本机 debug profile 下连续 100000 次 `Gateway::dispatch` 全链零报错；
每 100 次一个窗口的 p95 序列没有台阶（看 `window_first_p95` vs `window_last_p95` vs `window_max_p95`）；
常驻内存增长在 256 MiB 判据内。

**不能证明**：真 Runner 在位、真工具执行、跨网络、release profile、小时级窗口；
内存库本身会随 dispatch 行数增长，所以 delta 里含有**合法**的行增长，不是纯泄漏信号——
判据只用来抓「离谱量级」，不能当内存基线。
