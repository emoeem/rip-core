//! P2：选择策略的判据面（纯函数全序 + 装配面真的换了装填顺序）。

use context_broker::strategy::{compare, OrderKey, StrategyKind};
use std::cmp::Ordering;

fn key(item: &str, hits: usize, score: f64, tokens: u64) -> OrderKey {
    OrderKey {
        relevance_hits: hits,
        score,
        est_tokens: tokens,
        item_id: item.to_string(),
    }
}

#[test]
fn default_strategy_matches_historical_order() {
    let a = key("a-big", 3, 0.5, 900);
    let b = key("b-small", 1, 0.9, 10);
    // 历史口径：relevance 命中数降序优先，token 量不参与。
    assert_eq!(compare(StrategyKind::Relevance, &a, &b), Ordering::Less);
    assert_eq!(compare(StrategyKind::Relevance, &b, &a), Ordering::Greater);
    assert!(StrategyKind::default() == StrategyKind::Relevance);
}

#[test]
fn cheapest_first_flips_on_token_size() {
    let a = key("a-big", 3, 0.5, 900);
    let b = key("b-small", 1, 0.9, 10);
    assert_eq!(
        compare(StrategyKind::CheapestFirst, &a, &b),
        Ordering::Greater
    );
    assert_eq!(compare(StrategyKind::CheapestFirst, &b, &a), Ordering::Less);
}

#[test]
fn same_tokens_falls_back_to_relevance_then_id() {
    let a = key("a", 2, 0.1, 50);
    let b = key("b", 2, 0.1, 50);
    // 完全同键：item_id 稳定序兜底。
    assert_eq!(compare(StrategyKind::CheapestFirst, &a, &b), Ordering::Less);
    assert_eq!(
        compare(StrategyKind::CheapestFirst, &b, &a),
        Ordering::Greater
    );
    assert_eq!(
        compare(StrategyKind::CheapestFirst, &a, &a),
        Ordering::Equal
    );
}

#[test]
fn strategy_parse_rejects_unknown_value() {
    assert_eq!(
        StrategyKind::parse("relevance").unwrap(),
        StrategyKind::Relevance
    );
    assert_eq!(
        StrategyKind::parse("cheapest_first").unwrap(),
        StrategyKind::CheapestFirst
    );
    let err = StrategyKind::parse("ml_ranked").expect_err("unknown strategy must fail");
    assert!(err.to_string().contains("cheapest_first"), "got: {err}");
}

#[test]
fn strategy_roundtrips_through_wire_value() {
    for kind in StrategyKind::ALL {
        assert_eq!(StrategyKind::parse(kind.as_str()).unwrap(), kind);
    }
}

#[test]
fn sort_is_total_and_stable_for_both_strategies() {
    let mut items = [
        key("c", 1, 0.2, 30),
        key("a", 1, 0.2, 10),
        key("b", 2, 0.1, 10),
    ];
    items.sort_by(|x, y| compare(StrategyKind::CheapestFirst, x, y));
    let order: Vec<&str> = items.iter().map(|k| k.item_id.as_str()).collect();
    // 便宜优先：同价（10 tokens）时回落到 relevance，b(2 hits) 先于 a(1 hit)；
    // c 更贵（30 tokens）排最后。
    assert_eq!(order, vec!["b", "a", "c"]);

    items.sort_by(|x, y| compare(StrategyKind::Relevance, x, y));
    let order: Vec<&str> = items.iter().map(|k| k.item_id.as_str()).collect();
    assert_eq!(order, vec!["b", "a", "c"]);
}
