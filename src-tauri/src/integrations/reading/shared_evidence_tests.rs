use super::*;
#[test]
fn different_topics_can_share_a_paragraph_without_repeating_every_constraint_in_each_point() {
    let fact = Fact {
        event_id: "e".into(),
        start: 0,
        end: 100,
        quote: "Do not pay 500 USD unless approved by 2026-12-31.".into(),
        text: String::new(),
        kind: "critical_source".into(),
    };
    let facts = vec![(0, fact.clone()), (1, fact)];
    let complete = json!({"points":[{"topic":"付款条件","summary":"审批通过前不得付款500美元。","evidence":[0]},{"topic":"处理期限","summary":"截止时间为2026年12月31日。","evidence":[1]}]});
    assert!(validate(&complete, &facts, "zh").is_ok());
    let missing = json!({"points":[{"topic":"付款条件","summary":"审批通过前不得付款500美元。","evidence":[0,1]}]});
    assert!(validate(&missing, &facts, "zh").is_err());
}
