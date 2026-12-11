//! External-consumer conformance for the typed retrieval request/response (v2).
//!
//! 纯逻辑：只构造请求、跑 `validate()`，不打开任何索引/库。这里要证明的是
//! 「v2 请求的边界在编译期就有形状、在运行期 fail-closed」，而不是检索质量。

use knowledge_contracts::error::ContractError;
use knowledge_contracts::retrieval_v2::{
    RetrievalFiltersV2, RetrievalRequestV2, MAX_KEYWORD_BYTES, MAX_LIMIT, MAX_OFFSET,
    MAX_WORKSPACE_ID_BYTES,
};

fn base_request() -> RetrievalRequestV2 {
    RetrievalRequestV2 {
        keywords: vec!["fuzzing".to_string()],
        filters: RetrievalFiltersV2::default(),
        limit: 10,
        offset: 0,
        workspace_id: "default".to_string(),
    }
}

/// 断言失败原因里点名了哪个判据（消息可读，便于排障），并强制 module 一致。
fn expect_retrieval_invalid(request: &RetrievalRequestV2) -> String {
    match request.validate() {
        Err(ContractError::Invalid { module, reason }) => {
            assert_eq!(
                module, "retrieval",
                "rejection must be attributed to the retrieval contract"
            );
            reason
        }
        other => panic!("expected ContractError::Invalid, got {other:?}"),
    }
}

#[test]
fn valid_request_passes_validation() {
    base_request().validate().unwrap();

    // 边界内侧：每个上限都恰好取值仍应通过。
    let mut edge = base_request();
    edge.limit = MAX_LIMIT;
    edge.offset = MAX_OFFSET;
    edge.filters.min_quality = Some(1.0);
    edge.workspace_id = "w".repeat(MAX_WORKSPACE_ID_BYTES);
    edge.keywords = vec!["k".repeat(MAX_KEYWORD_BYTES)];
    edge.validate().unwrap();

    // 多关键词（含中文）同 shard。
    let mut multi = base_request();
    multi.keywords = vec!["fuzzing".to_string(), "端口扫描".to_string()];
    multi.validate().unwrap();
}

#[test]
fn empty_keywords_rejected() {
    let mut empty = base_request();
    empty.keywords.clear();
    expect_retrieval_invalid(&empty);

    // 全空白与空列表是两条判据，都要判红。
    let mut blank = base_request();
    blank.keywords = vec!["   ".to_string(), "\t\n".to_string()];
    expect_retrieval_invalid(&blank);
}

#[test]
fn limit_zero_and_over_max_rejected() {
    let mut zero = base_request();
    zero.limit = 0;
    let reason = expect_retrieval_invalid(&zero);
    assert!(
        reason.contains("limit"),
        "zero-limit reason should name limit, got {reason}"
    );

    let mut over = base_request();
    over.limit = MAX_LIMIT + 1;
    let reason = expect_retrieval_invalid(&over);
    assert!(
        reason.contains("MAX_LIMIT"),
        "over-limit reason should name the cap, got {reason}"
    );
}

#[test]
fn offset_over_hard_cap_rejected() {
    let mut over = base_request();
    over.offset = MAX_OFFSET + 1;
    let reason = expect_retrieval_invalid(&over);
    assert!(
        reason.contains("MAX_OFFSET"),
        "offset reason should name the cap, got {reason}"
    );

    // 上限本身合法（避免把 off-by-one 写成「>= 就拒」）。
    let mut at_cap = base_request();
    at_cap.offset = MAX_OFFSET;
    at_cap.validate().unwrap();
}

#[test]
fn quality_out_of_range_rejected() {
    for bad in [-0.1_f64, 1.1_f64, f64::NAN] {
        let mut request = base_request();
        request.filters.min_quality = Some(bad);
        expect_retrieval_invalid(&request);
    }

    // 无穷同样不可用（NaN 之外的另一类非有限值）。
    let mut infinite = base_request();
    infinite.filters.min_quality = Some(f64::INFINITY);
    expect_retrieval_invalid(&infinite);
}

#[test]
fn workspace_id_over_128_bytes_rejected() {
    let mut over = base_request();
    over.workspace_id = "w".repeat(MAX_WORKSPACE_ID_BYTES + 1);
    expect_retrieval_invalid(&over);

    // 控制字符（含换行）不许进租户标识。
    let mut control = base_request();
    control.workspace_id = "tenant\n1".to_string();
    expect_retrieval_invalid(&control);
}

#[test]
fn nul_byte_in_keyword_rejected() {
    let mut nul = base_request();
    nul.keywords = vec!["fuzz\u{0}ing".to_string()];
    let reason = expect_retrieval_invalid(&nul);
    assert!(
        reason.contains("NUL"),
        "NUL rejection should say why, got {reason}"
    );
}

#[test]
fn error_module_is_retrieval_for_every_rejection() {
    // 逐条重放上面所有失败例，统一断言 module == "retrieval"——防「报了个
    // 别的模块的错」被各自的测试漏掉（假绿）。
    let mut cases: Vec<(&str, RetrievalRequestV2)> = Vec::new();

    let mut empty = base_request();
    empty.keywords.clear();
    cases.push(("empty keywords", empty));

    let mut blank = base_request();
    blank.keywords = vec!["  ".to_string()];
    cases.push(("blank keywords", blank));

    let mut long_keyword = base_request();
    long_keyword.keywords = vec!["k".repeat(MAX_KEYWORD_BYTES + 1)];
    cases.push(("keyword too long", long_keyword));

    let mut zero = base_request();
    zero.limit = 0;
    cases.push(("limit zero", zero));

    let mut over_limit = base_request();
    over_limit.limit = MAX_LIMIT + 1;
    cases.push(("limit over cap", over_limit));

    let mut over_offset = base_request();
    over_offset.offset = MAX_OFFSET + 1;
    cases.push(("offset over cap", over_offset));

    for bad in [-0.1_f64, 1.1_f64, f64::NAN] {
        let mut request = base_request();
        request.filters.min_quality = Some(bad);
        cases.push(("min_quality out of range", request));
    }

    let mut long_ws = base_request();
    long_ws.workspace_id = "w".repeat(MAX_WORKSPACE_ID_BYTES + 1);
    cases.push(("workspace_id too long", long_ws));

    let mut nul = base_request();
    nul.keywords = vec!["k\u{0}".to_string()];
    cases.push(("NUL in keyword", nul));

    for (label, request) in cases {
        match request.validate() {
            Err(ContractError::Invalid { module, .. }) => assert_eq!(
                module, "retrieval",
                "case `{label}` rejected under the wrong module"
            ),
            other => panic!("case `{label}`: expected Invalid, got {other:?}"),
        }
    }
}
