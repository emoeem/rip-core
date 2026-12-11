# 延迟百分位实测（p50 / p95 / p99）

> 生成：`scripts/perf_percentiles.sh 200`　日期：2026-12-11T16:04:33+08:00
> 与 `docs/phase10/PERF-BASELINE.md` 同一载具、同一口径（debug profile、离线 vendored、内存库全链迁移）。

## 机器上下文

```text
kernel : Linux 7.3.8-1-cachyos-bore-lto
cpu    : AMD Ryzen 7 7735H with Radeon Graphics
rustc  : rustc 1.99.1 (58cf8f9c3 2026-10-13)
iters  : 200
```

## 采集结果

```text
METRIC assemble_ms=1.059
PERCENTILE assemble_ms n=200 p50=1.059 p95=1.826 p99=2.044
METRIC dispatch_ms=0.123
PERCENTILE dispatch_ms n=200 p50=0.123 p95=0.254 p99=0.406
```

## 怎么读这三个数

- **p50** 是「常态」：与 `PERF-BASELINE.md` 的 median 应当同量级，差一个数量级说明机器或代码变了。
- **p95** 是「二十分之一会撞到」：任何面向用户的超时预算至少要 > p95，否则正常流量就开始超时。
- **p99** 是「很少但一定会有」：告警阈值应设在 p99 之上再留余量；把它当 SLA 数字去承诺是错的（样本 n=200，p99 只有约 200 分之 1 的分辨率）。

尾部偏长（p99 ≫ p50）在 debug profile 下通常来自分配器与页缓存抖动，不代表发布 profile 的表现；
要做容量结论必须用 release profile 重跑同一脚本，并记录 profile。
