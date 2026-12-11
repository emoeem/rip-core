//! P2 集成判据：`assemble_with_strategy` 真的改变装填顺序，且默认入口与
//! 历史行为逐字节一致（selection 里 item 顺序 = 装填顺序）。

use context_broker::{
    AssembleRequest, Broker, BudgetPolicy, Candidate, Content, ContentRef, ContextBrokerError,
    ContextItemKind, ContextLayer, ContextSource, IntentConfig, ManifestStore, RulepackSource,
    StrategyKind,
};
use database::{DbPath, Pool, PoolConfig};
use std::path::{Path, PathBuf};
use std::time::Duration;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repo root")
}

fn pool() -> Pool {
    let pool = Pool::open(PoolConfig {
        path: DbPath::Memory,
        readonly: false,
        max_connections: 1,
        busy_timeout: Duration::from_secs(5),
    })
    .expect("memory pool");
    database::migrate(&pool, &repo_root().join("migrations")).expect("migrations");
    pool
}

struct StaticSource {
    items: Vec<Candidate>,
}

impl ContextSource for StaticSource {
    fn id(&self) -> &str {
        "static-strategy"
    }
    fn candidates(
        &self,
        _q: &context_broker::IntentQuery,
        _limit: usize,
    ) -> Result<Vec<Candidate>, ContextBrokerError> {
        Ok(self.items.clone())
    }
    fn load(&self, r: &ContentRef) -> Result<Content, ContextBrokerError> {
        Ok(Content {
            reference: r.clone(),
            est_tokens: 4,
            body: "body".to_string(),
        })
    }
}

fn candidate(item_id: &str, summary_chars: usize) -> Candidate {
    // 装填成本以 `candidate_est_tokens`（按 summary 现场重算）为准，所以两条
    // 候选的差异必须落在 summary 长度上，而不是 est_tokens 字段。
    let summary = format!("kingdee {item_id} {}", "说明".repeat(summary_chars / 2));
    Candidate {
        item_id: item_id.to_string(),
        kind: ContextItemKind::Knowledge,
        layer: ContextLayer::L2,
        title: format!("kingdee {item_id}"),
        summary,
        family: None,
        governance: None,
        quality_grade: None,
        reference: ContentRef {
            source: "static-strategy".to_string(),
            ref_id: item_id.to_string(),
            ref_version: Some("1.0.0".to_string()),
            content_hash: None,
            uri: None,
        },
        est_tokens: summary_chars as u64,
    }
}

fn broker(pool: &Pool) -> Broker {
    let rulepack = RulepackSource::from_dir(&repo_root().join("rulepacks/rip-rules")).unwrap();
    let intent_config = IntentConfig::from_dir(&repo_root().join("rulepacks/rip-rules")).unwrap();
    let sources: Vec<Box<dyn ContextSource>> = vec![
        Box::new(rulepack),
        // aaa-big 便宜序里应排后（900 tokens），zzz-small 排前（12 tokens）；
        // 相关序里两者命中数与分数相同 → item_id 升序 → aaa-big 在前。
        Box::new(StaticSource {
            items: vec![candidate("kb:aaa-big", 900), candidate("kb:zzz-small", 12)],
        }),
    ];
    Broker::new(
        sources,
        BudgetPolicy::default_for(8000).unwrap(),
        intent_config,
        ManifestStore::new(pool.clone()),
        None,
    )
}

fn request(correlation: &str) -> AssembleRequest {
    AssembleRequest {
        task_id: format!("t-strategy-{correlation}"),
        text: "kingdee 检索".to_string(),
        correlation_id: correlation.to_string(),
        trace_id: None,
        actor: "p2-strategy".to_string(),
    }
}

fn kb_order(ctx: &context_broker::AssembledContext) -> Vec<String> {
    // citations 按装配装填序生成（与 selection_seq 同源），是"装填顺序"的
    // 直接投影；manifest 行序按层/写入重排过，不能拿来断装填序。
    ctx.citations
        .iter()
        .map(|c| c.item_id.clone())
        .filter(|id| id.starts_with("kb:"))
        .collect()
}

#[test]
fn cheapest_first_actually_flips_install_order() {
    let pool = pool();
    let broker = broker(&pool);
    let ws = context_broker::WorkspaceId::new("ws-strategy").unwrap();

    let by_relevance = broker
        .assemble_with_strategy(&ws, &request("rel"), StrategyKind::Relevance)
        .expect("assemble relevance");
    let by_cheap = broker
        .assemble_with_strategy(&ws, &request("cheap"), StrategyKind::CheapestFirst)
        .expect("assemble cheapest");

    assert_eq!(
        kb_order(&by_relevance),
        vec!["kb:aaa-big", "kb:zzz-small"],
        "relevance 序：item_id 升序兜底"
    );
    assert_eq!(
        kb_order(&by_cheap),
        vec!["kb:zzz-small", "kb:aaa-big"],
        "cheapest_first 序：小条目先装"
    );
    assert_ne!(
        by_relevance.manifest_id, by_cheap.manifest_id,
        "两次装配必须是不同清单"
    );
}

#[test]
fn default_entry_equals_relevance_strategy() {
    let pool = pool();
    let broker = broker(&pool);
    let ws = context_broker::WorkspaceId::new("ws-strategy-default").unwrap();

    let via_default = broker
        .assemble_in(&ws, &request("default"))
        .expect("assemble_in");
    let via_explicit = broker
        .assemble_with_strategy(&ws, &request("explicit"), StrategyKind::Relevance)
        .expect("assemble explicit");

    assert_eq!(
        kb_order(&via_default),
        kb_order(&via_explicit),
        "默认入口必须与显式 Relevance 同序"
    );
    let a = broker.manifest_in(&ws, &via_default.manifest_id).unwrap();
    let b = broker.manifest_in(&ws, &via_explicit.manifest_id).unwrap();
    assert_eq!(
        a.manifest.selection_hash, b.manifest.selection_hash,
        "同输入同策略 selection_hash 必须相等"
    );
}
