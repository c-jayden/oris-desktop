#[test]
fn historical_dates_are_bounded_and_end_date_is_inclusive() {
    assert_eq!(
        super::history_dates("2026-10-01", "2026-10-07").unwrap(),
        ("01-Oct-2026".into(), "08-Oct-2026".into())
    );
    assert!(super::history_dates("2026-10-08", "2026-10-07").is_err());
    assert!(super::history_dates("2024-01-01", "2026-10-07").is_err());
    assert!(super::history_dates("2026-10-01\r\nSTORE", "2026-10-07").is_err());
}
