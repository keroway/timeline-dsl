use crate::{decompile, error, ir, lower};

#[test]
fn lower_ignores_comments_ir_invariant() {
    // コメントの有無に関わらず IR は不変（#473: lowering はコメントを無視）。
    let with_comments = r#"
        // タイムライン設定
        timeline "T" { unit year; range 0..2000; } /* trailing */
        // レーン
        lane "A" as a { kind dynasty; order 1; }
        span a 100..200 "Span A" {}; // span コメント
    "#;
    let without_comments = r#"
        timeline "T" { unit year; range 0..2000; }
        lane "A" as a { kind dynasty; order 1; }
        span a 100..200 "Span A" {};
    "#;
    let ir_a = lower::lower_static(&tdsl_parser::parse(with_comments).unwrap()).unwrap();
    let ir_b = lower::lower_static(&tdsl_parser::parse(without_comments).unwrap()).unwrap();
    assert_eq!(
        serde_json::to_value(&ir_a).unwrap(),
        serde_json::to_value(&ir_b).unwrap(),
        "comments must not affect the lowered IR"
    );
}

#[test]
fn lower_static_basic() {
    let src = r#"
        timeline "Test" { title "Test"; unit year; range 0..2000; }
        lane "A" as a { kind dynasty; order 1; }
        span a 100..200 "Span A" {};
        event a 150 "Event A" {};
        event_range a 120..180 "Range A" { tags ["war"]; };
    "#;
    let file = tdsl_parser::parse(src).unwrap();
    let ir = lower::lower_static(&file).unwrap();

    assert_eq!(ir.meta.title, "Test");
    assert_eq!(ir.lanes.len(), 1);
    assert_eq!(ir.lanes[0].id, "a");
    assert_eq!(ir.items.len(), 3);
}

#[test]
fn lower_static_span_with_now_end_is_open() {
    // #550: `now` marks an open-ended span; IR carries end_open = true and a
    // resolved (current-year) `end` for renderer/back-compat consumers.
    let src = r#"
        timeline "T" { title "T"; unit year; range 2000..2200; }
        lane "A" as a { kind custom; order 1; }
        span a 2019..now "令和" {};
    "#;
    let file = tdsl_parser::parse(src).unwrap();
    let ir = lower::lower_static(&file).unwrap();
    match &ir.items[0] {
        ir::Item::Span {
            start,
            end,
            end_open,
            ..
        } => {
            assert_eq!(*start, 2019);
            assert!(*end_open);
            assert!((2020..=2200).contains(end), "unexpected end year: {end}");
        }
        _ => panic!("expected span"),
    }
}

#[test]
fn lower_static_event_range_with_now_end_is_open() {
    let src = r#"
        timeline "T" { title "T"; unit year; range 2000..2200; }
        lane "A" as a { kind custom; order 1; }
        event_range a 2020..now "ongoing" {};
    "#;
    let file = tdsl_parser::parse(src).unwrap();
    let ir = lower::lower_static(&file).unwrap();
    match &ir.items[0] {
        ir::Item::EventRange { end_open, .. } => {
            assert!(*end_open);
        }
        _ => panic!("expected event_range"),
    }
}

#[test]
fn lower_static_span_without_now_has_end_open_false() {
    let src = r#"
        timeline "T" { title "T"; unit year; range 0..2000; }
        lane "A" as a { kind custom; order 1; }
        span a 100..200 "S" {};
    "#;
    let file = tdsl_parser::parse(src).unwrap();
    let ir = lower::lower_static(&file).unwrap();
    match &ir.items[0] {
        ir::Item::Span { end_open, .. } => {
            assert!(!*end_open);
        }
        _ => panic!("expected span"),
    }
}

#[test]
fn ir_json_omits_end_open_when_false() {
    // Backward compat: end_open must not appear in JSON when false (#550).
    let src = r#"
        timeline "T" { title "T"; unit year; range 0..2000; }
        lane "A" as a { kind custom; order 1; }
        span a 100..200 "S" {};
    "#;
    let file = tdsl_parser::parse(src).unwrap();
    let ir = lower::lower_static(&file).unwrap();
    let json = serde_json::to_string(&ir).unwrap();
    assert!(!json.contains("end_open"));
}

#[test]
fn ir_json_includes_end_open_when_true() {
    let src = r#"
        timeline "T" { title "T"; unit year; range 2000..2200; }
        lane "A" as a { kind custom; order 1; }
        span a 2019..now "令和" {};
    "#;
    let file = tdsl_parser::parse(src).unwrap();
    let ir = lower::lower_static(&file).unwrap();
    let json = serde_json::to_string(&ir).unwrap();
    assert!(json.contains(r#""end_open":true"#));
}

#[test]
fn lower_rejects_unknown_timeline_unit() {
    let src = r#"
        timeline "Test" { unit dey; range 0..100; }
        lane "A" as a { kind custom; }
    "#;
    let file = tdsl_parser::parse(src).unwrap();
    let result = lower::lower_static(&file);
    assert!(result.is_err());
    let errors = result.unwrap_err();
    // 存在する timeline に「No timeline block found」が重ねて出ないこと（#1178）。
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(matches!(
        &errors[0].error,
        error::LoweringError::UnknownTimelineUnit { value, .. } if value == "dey"
    ));
}

#[test]
fn lower_detects_unknown_lane() {
    let src = r#"
        timeline "Test" { unit year; range 0..100; }
        span nonexistent 0..10 "Bad" {};
    "#;
    let file = tdsl_parser::parse(src).unwrap();
    let result = lower::lower_static(&file);
    assert!(result.is_err());
    let errors = result.unwrap_err();
    assert!(
        errors
            .iter()
            .any(|e| matches!(&e.error, error::LoweringError::UnknownLane(_)))
    );
}

#[test]
fn lower_detects_duplicate_lane() {
    let src = r#"
        timeline "Test" { unit year; range 0..100; }
        lane "A" as a { kind dynasty; }
        lane "B" as a { kind dynasty; }
    "#;
    let file = tdsl_parser::parse(src).unwrap();
    let result = lower::lower_static(&file);
    assert!(result.is_err());
}

#[test]
fn lower_auto_generates_ids() {
    let src = r#"
        timeline "Test" { unit year; range 0..2000; }
        lane "A" as a { kind dynasty; }
        span a 100..200 "S" {};
        event a 150 "E" {};
    "#;
    let file = tdsl_parser::parse(src).unwrap();
    let ir = lower::lower_static(&file).unwrap();

    match &ir.items[0] {
        ir::Item::Span { id, .. } => assert_eq!(id, "span:a:100"),
        _ => panic!("expected span"),
    }
    match &ir.items[1] {
        ir::Item::Event { id, .. } => assert_eq!(id, "event:a:150"),
        _ => panic!("expected event"),
    }
}

#[test]
fn ir_json_roundtrip() {
    let src = r#"
        timeline "RT" { title "Roundtrip"; unit year; range -100..100; }
        lane "X" as x { kind custom; order 5; }
        span x -50..50 "Span" { tags ["test"]; };
    "#;
    let file = tdsl_parser::parse(src).unwrap();
    let ir = lower::lower_static(&file).unwrap();

    let json = serde_json::to_string(&ir).unwrap();
    let ir2: ir::TimelineIr = serde_json::from_str(&json).unwrap();
    assert_eq!(ir2.meta.title, "Roundtrip");
    assert_eq!(ir2.lanes.len(), 1);
    assert_eq!(ir2.items.len(), 1);
}

// ─── 月日精度の lowering / 補完ヘルパ (#247) ─────────────────────────

#[test]
fn lower_static_event_with_date_precision() {
    let src = r#"
        timeline "T" { title "T"; unit day; range 1969-07-01..1969-07-31; }
        lane "A" as a { kind custom; order 1; }
        event a 1969-07-20 "月面着陸" {};
    "#;
    let file = tdsl_parser::parse(src).unwrap();
    let ir = lower::lower_static(&file).unwrap();
    match &ir.items[0] {
        ir::Item::Event {
            time,
            time_month,
            time_day,
            ..
        } => {
            assert_eq!(*time, 1969);
            assert_eq!(*time_month, Some(7));
            assert_eq!(*time_day, Some(20));
        }
        _ => panic!("expected event"),
    }
}

#[test]
fn lower_static_event_with_time_of_day_precision() {
    let src = r#"
        timeline "T" { title "T"; unit day; range 1969-07-20T00:00..1969-07-21T00:00; }
        lane "A" as a { kind custom; order 1; }
        event a 1969-07-20T20:17 "月面着陸" {};
    "#;
    let file = tdsl_parser::parse(src).unwrap();
    let ir = lower::lower_static(&file).unwrap();
    assert_eq!(ir.meta.range_start_hour, Some(0));
    assert_eq!(ir.meta.range_end_minute, Some(0));
    match &ir.items[0] {
        ir::Item::Event {
            time_month,
            time_day,
            time_hour,
            time_minute,
            ..
        } => {
            assert_eq!(*time_month, Some(7));
            assert_eq!(*time_day, Some(20));
            assert_eq!(*time_hour, Some(20));
            assert_eq!(*time_minute, Some(17));
        }
        _ => panic!("expected event"),
    }
}

#[test]
fn lower_static_span_with_bce_date_precision() {
    let src = r#"
        timeline "T" { title "T"; unit day; range -0206-01-01..-0206-12-31; }
        lane "A" as a { kind custom; order 1; }
        span a -0206-01-15..-0206-02-20 "BCE" {};
    "#;
    let file = tdsl_parser::parse(src).unwrap();
    let ir = lower::lower_static(&file).unwrap();
    match &ir.items[0] {
        ir::Item::Span {
            start,
            start_month,
            start_day,
            end,
            end_month,
            end_day,
            ..
        } => {
            assert_eq!(*start, -206);
            assert_eq!(*start_month, Some(1));
            assert_eq!(*start_day, Some(15));
            assert_eq!(*end, -206);
            assert_eq!(*end_month, Some(2));
            assert_eq!(*end_day, Some(20));
        }
        _ => panic!("expected span"),
    }
}

#[test]
fn lower_static_span_with_date_precision() {
    let src = r#"
        timeline "T" { title "T"; unit month; range 1939-09-01..1945-09-30; }
        lane "war" as war { kind custom; order 1; }
        span war 1939-09-01..1945-09-02 "WW2" {};
    "#;
    let file = tdsl_parser::parse(src).unwrap();
    let ir = lower::lower_static(&file).unwrap();
    match &ir.items[0] {
        ir::Item::Span {
            start,
            end,
            start_month,
            start_day,
            end_month,
            end_day,
            ..
        } => {
            assert_eq!(*start, 1939);
            assert_eq!(*start_month, Some(9));
            assert_eq!(*start_day, Some(1));
            assert_eq!(*end, 1945);
            assert_eq!(*end_month, Some(9));
            assert_eq!(*end_day, Some(2));
        }
        _ => panic!("expected span"),
    }
}

#[test]
fn lower_static_event_range_with_year_month() {
    let src = r#"
        timeline "T" { title "T"; unit month; range 1939-09..1945-09; }
        lane "war" as war { kind custom; order 1; }
        event_range war 1939-09..1945-09 "WW2" {};
    "#;
    let file = tdsl_parser::parse(src).unwrap();
    let ir = lower::lower_static(&file).unwrap();
    match &ir.items[0] {
        ir::Item::EventRange {
            start,
            end,
            start_month,
            start_day,
            end_month,
            end_day,
            ..
        } => {
            assert_eq!(*start, 1939);
            assert_eq!(*start_month, Some(9));
            assert!(start_day.is_none());
            assert_eq!(*end, 1945);
            assert_eq!(*end_month, Some(9));
            assert!(end_day.is_none());
        }
        _ => panic!("expected event_range"),
    }
}

#[test]
fn lower_meta_range_keeps_precision() {
    let src = r#"
        timeline "T" { title "T"; unit month; range 1939-09..1945-09; }
    "#;
    let file = tdsl_parser::parse(src).unwrap();
    let ir = lower::lower_static(&file).unwrap();
    assert_eq!(ir.meta.range, (1939, 1945));
    assert_eq!(ir.meta.range_start_month, Some(9));
    assert!(ir.meta.range_start_day.is_none());
    assert_eq!(ir.meta.range_end_month, Some(9));
    assert!(ir.meta.range_end_day.is_none());
}

#[test]
fn lower_static_mixed_precision_range() {
    // 仕様 §1.4: 範囲の片端が year、もう片端が date の混在
    let src = r#"
        timeline "T" { title "T"; unit year; range 1900..2000; }
        lane "x" as x { kind custom; order 1; }
        span x 1900..1969-07-20 "Mixed" {};
    "#;
    let file = tdsl_parser::parse(src).unwrap();
    let ir = lower::lower_static(&file).unwrap();
    match &ir.items[0] {
        ir::Item::Span {
            start,
            end,
            start_month,
            end_month,
            end_day,
            ..
        } => {
            assert_eq!(*start, 1900);
            assert!(start_month.is_none());
            assert_eq!(*end, 1969);
            assert_eq!(*end_month, Some(7));
            assert_eq!(*end_day, Some(20));
        }
        _ => panic!("expected span"),
    }
}

#[test]
fn lower_meta_range_year_only_no_precision_fields() {
    // 後方互換: year のみの range では新フィールドはすべて None
    let src = r#"
        timeline "T" { title "T"; unit year; range -500..2000; }
    "#;
    let file = tdsl_parser::parse(src).unwrap();
    let ir = lower::lower_static(&file).unwrap();
    assert_eq!(ir.meta.range, (-500, 2000));
    assert!(ir.meta.range_start_month.is_none());
    assert!(ir.meta.range_start_day.is_none());
    assert!(ir.meta.range_end_month.is_none());
    assert!(ir.meta.range_end_day.is_none());

    // JSON 出力に precision フィールドが現れないこと
    let json = serde_json::to_string(&ir).unwrap();
    assert!(!json.contains("range_start_month"));
    assert!(!json.contains("range_end_month"));
}

#[test]
fn ir_start_frac_year_only_uses_jan_first() {
    assert!((ir::start_frac(1939, None, None) - 1939.0).abs() < 1e-9);
}

#[test]
fn ir_end_frac_year_only_uses_year_end() {
    // 1939-12-31 → 1939 + (11 + 30/31) / 12
    let v = ir::end_frac(1939, None, None);
    let expected = 1939.0 + (11.0 + 30.0 / 31.0) / 12.0;
    assert!(
        (v - expected).abs() < 1e-9,
        "end_frac year-only: got {v}, expected {expected}"
    );
}

#[test]
fn ir_end_frac_year_month_uses_month_end() {
    // 1939-02 → 1939 + (1 + 27/28) / 12（1939は非うるう年で28日）
    let v = ir::end_frac(1939, Some(2), None);
    let expected = 1939.0 + (1.0 + 27.0 / 28.0) / 12.0;
    assert!((v - expected).abs() < 1e-9);

    // 1940-02 → うるう年の29日
    let v = ir::end_frac(1940, Some(2), None);
    let expected = 1940.0 + (1.0 + 28.0 / 29.0) / 12.0;
    assert!((v - expected).abs() < 1e-9);
}

#[test]
fn ir_days_in_month_examples() {
    assert_eq!(ir::days_in_month(2024, 2), 29); // うるう年
    assert_eq!(ir::days_in_month(2025, 2), 28);
    assert_eq!(ir::days_in_month(2000, 2), 29); // 400 で割り切れる
    assert_eq!(ir::days_in_month(1900, 2), 28); // 100 で割り切れるが 400 で割れない
    assert_eq!(ir::days_in_month(2025, 4), 30);
    assert_eq!(ir::days_in_month(2025, 12), 31);
}

#[test]
fn decompile_round_trip_with_date_precision() {
    let src = r#"timeline "T" {
    title "T";
    unit day;
    range 1969-07-01..1969-07-31;
}

lane "A" as a { kind custom; order 1; }

event a 1969-07-20 "月面着陸" { id "event:a:1969"; };
"#;
    let file = tdsl_parser::parse(src).unwrap();
    let ir = lower::lower_static(&file).unwrap();
    let regenerated = decompile::decompile(&ir);

    // 月日精度が保たれていること
    assert!(
        regenerated.contains("1969-07-20"),
        "expected date literal, got:\n{regenerated}"
    );

    // 再パース可能であること（roundtrip）
    let reparsed = tdsl_parser::parse(&regenerated);
    assert!(
        reparsed.is_ok(),
        "decompiled output must reparse: {regenerated}\nerror: {:?}",
        reparsed.err()
    );
}

#[test]
fn decompile_round_trip_with_year_month_range() {
    let src = r#"timeline "T" {
    title "T";
    unit month;
    range 1939-09..1945-09;
}

lane "war" as war { kind custom; order 1; }

event_range war 1939-09..1945-09 "WW2" { id "event_range:war:1939"; };
"#;
    let file = tdsl_parser::parse(src).unwrap();
    let ir = lower::lower_static(&file).unwrap();
    let regenerated = decompile::decompile(&ir);

    assert!(
        regenerated.contains("range 1939-09..1945-09"),
        "expected year-month range, got:\n{regenerated}"
    );
    assert!(
        regenerated.contains("1939-09..1945-09"),
        "expected event_range with year-month, got:\n{regenerated}"
    );

    let reparsed = tdsl_parser::parse(&regenerated);
    assert!(reparsed.is_ok(), "{:?}", reparsed.err());
}

#[test]
fn lower_bc_year_does_not_keep_month_day_from_static() {
    // 仕様 §1.3: 紀元前 (-206) は parser 段階で year 精度のみ。
    // 静的 lowering でも year 精度として落とされること。
    let src = r#"
        timeline "T" { title "T"; unit year; range -300..0; }
        lane "qin" as qin { kind dynasty; order 1; }
        event qin -206 "始皇帝崩御" {};
    "#;
    let file = tdsl_parser::parse(src).unwrap();
    let ir = lower::lower_static(&file).unwrap();
    match &ir.items[0] {
        ir::Item::Event {
            time,
            time_month,
            time_day,
            ..
        } => {
            assert_eq!(*time, -206);
            assert!(time_month.is_none());
            assert!(time_day.is_none());
        }
        _ => panic!("expected event"),
    }
}

#[test]
fn static_event_source_registered_in_sources() {
    let src = r#"
        timeline "Test" { unit year; range 0..2000; }
        lane "A" as a { kind custom; }
        event a 100 "E" { source wd:Q1234; };
        event_range a 100..200 "ER" { source wd:Q5678; };
    "#;
    let file = tdsl_parser::parse(src).unwrap();
    let ir = lower::lower_static(&file).unwrap();

    assert_eq!(ir.sources.len(), 2);
    assert!(ir.sources.iter().any(|s| s.id == "wd:Q1234"));
    assert!(ir.sources.iter().any(|s| s.id == "wd:Q5678"));
}

#[test]
fn japanese_lane_without_alias_gets_auto_id() {
    let src = r#"
        timeline "Test" { unit year; range 0..2000; }
        lane "秦" { kind dynasty; }
        lane "漢" { kind dynasty; }
    "#;
    let file = tdsl_parser::parse(src).unwrap();
    let ir = lower::lower_static(&file).unwrap();

    assert_eq!(ir.lanes.len(), 2);
    assert_eq!(ir.lanes[0].id, "lane_0");
    assert_eq!(ir.lanes[0].label, "秦");
    assert_eq!(ir.lanes[1].id, "lane_1");
    assert_eq!(ir.lanes[1].label, "漢");
}

#[test]
fn static_item_origin_preserved_in_ir() {
    let src = r#"
        timeline "Test" { unit year; range 0..2000; }
        lane "A" as a { kind custom; }
        span a 100..200 "S" { origin manual; };
    "#;
    let file = tdsl_parser::parse(src).unwrap();
    let ir = lower::lower_static(&file).unwrap();

    match &ir.items[0] {
        ir::Item::Span { origin, .. } => assert_eq!(origin.as_deref(), Some("manual")),
        _ => panic!("expected span"),
    }
}

#[test]
fn ir_json_roundtrip_with_origin() {
    let src = r#"
        timeline "Test" { unit year; range 0..100; }
        lane "A" as a { kind custom; }
        span a 10..20 "S" { origin manual; source wd:Q1; };
    "#;
    let file = tdsl_parser::parse(src).unwrap();
    let ir = lower::lower_static(&file).unwrap();

    let json = serde_json::to_string(&ir).unwrap();
    let ir2: ir::TimelineIr = serde_json::from_str(&json).unwrap();

    match &ir2.items[0] {
        ir::Item::Span { origin, source, .. } => {
            assert_eq!(origin.as_deref(), Some("manual"));
            assert_eq!(source.as_deref(), Some("wd:Q1"));
        }
        _ => panic!("expected span"),
    }
    assert_eq!(ir2.sources.len(), 1);
    assert_eq!(ir2.sources[0].id, "wd:Q1");
}

// ─── Edge cases ──────────────────────────────────────────────────────────

#[test]
fn lower_detects_no_timeline() {
    let src = r#"lane "A" as a { kind dynasty; }"#;
    let file = tdsl_parser::parse(src).unwrap();
    let result = lower::lower_static(&file);
    assert!(result.is_err());
    let errors = result.unwrap_err();
    assert!(
        errors
            .iter()
            .any(|e| matches!(&e.error, error::LoweringError::NoTimeline))
    );
}

#[test]
fn lower_detects_multiple_timelines() {
    let src = r#"
        timeline "A" { unit year; range 0..100; }
        timeline "B" { unit year; range 0..100; }
    "#;
    let file = tdsl_parser::parse(src).unwrap();
    let result = lower::lower_static(&file);
    assert!(result.is_err());
    let errors = result.unwrap_err();
    assert!(
        errors
            .iter()
            .any(|e| matches!(&e.error, error::LoweringError::MultipleTimelines))
    );
}

#[test]
fn lower_custom_id_is_preserved() {
    let src = r#"
        timeline "Test" { unit year; range 0..2000; }
        lane "A" as a { kind custom; }
        span a 100..200 "S" { id "my-custom-id"; };
    "#;
    let file = tdsl_parser::parse(src).unwrap();
    let ir = lower::lower_static(&file).unwrap();
    match &ir.items[0] {
        ir::Item::Span { id, .. } => assert_eq!(id, "my-custom-id"),
        _ => panic!("expected span"),
    }
}

#[test]
fn lower_event_range_auto_id_format() {
    let src = r#"
        timeline "Test" { unit year; range 0..2000; }
        lane "A" as a { kind custom; }
        event_range a 50..150 "ER" {};
    "#;
    let file = tdsl_parser::parse(src).unwrap();
    let ir = lower::lower_static(&file).unwrap();
    match &ir.items[0] {
        ir::Item::EventRange { id, .. } => assert_eq!(id, "event_range:a:50"),
        _ => panic!("expected event_range"),
    }
}

#[test]
fn lower_duplicate_item_id_is_error() {
    let src = r#"
        timeline "Test" { unit year; range 0..2000; }
        lane "A" as a { kind custom; }
        span a 100..200 "S1" { id "same-id"; };
        span a 300..400 "S2" { id "same-id"; };
    "#;
    let file = tdsl_parser::parse(src).unwrap();
    let result = lower::lower_static(&file);
    assert!(result.is_err());
    let errors = result.unwrap_err();
    assert!(
        errors
            .iter()
            .any(|e| matches!(&e.error, error::LoweringError::DuplicateItemId(_)))
    );
}

#[test]
fn lower_import_ignored_in_static_mode() {
    // import block should not cause errors in lower_static
    let src = r#"
        timeline "Test" { unit year; range 0..2000; }
        lane "A" as a { kind custom; }
        import wikidata as wd { entity Q7209; }
    "#;
    let file = tdsl_parser::parse(src).unwrap();
    let result = lower::lower_static(&file);
    assert!(result.is_ok());
}

#[test]
fn lower_meta_defaults_when_optional_fields_missing() {
    let src = r#"timeline "Minimal" {}"#;
    let file = tdsl_parser::parse(src).unwrap();
    let ir = lower::lower_static(&file).unwrap();
    assert_eq!(ir.meta.title, "Minimal");
    assert_eq!(ir.meta.unit, "year");
    assert_eq!(ir.meta.range, (0, 2000));
    assert_eq!(ir.meta.calendar, "proleptic_gregorian");
    assert!(ir.meta.color_map.is_empty());
}

#[test]
fn lower_color_map_in_meta() {
    let src = r##"
        timeline "テスト" {
            title "テスト";
            unit year;
            range 0..2000;
            color_map {
                dynasty: "#3366cc";
                war: "#cc0000";
            }
        }
        lane "A" as a { kind dynasty; }
        span a 100..200 "テスト" {};
    "##;
    let file = tdsl_parser::parse(src).unwrap();
    let ir = lower::lower_static(&file).unwrap();
    assert_eq!(ir.meta.color_map.len(), 2);
    assert_eq!(
        ir.meta.color_map.get("dynasty").map(String::as_str),
        Some("#3366cc")
    );
    assert_eq!(
        ir.meta.color_map.get("war").map(String::as_str),
        Some("#cc0000")
    );
}

#[test]
fn lower_color_map_serializes_to_json() {
    let src = r##"
        timeline "T" {
            color_map {
                tag1: "#aabbcc";
            }
        }
    "##;
    let file = tdsl_parser::parse(src).unwrap();
    let ir = lower::lower_static(&file).unwrap();
    let json = serde_json::to_string(&ir).unwrap();
    assert!(json.contains("color_map"));
    assert!(json.contains("tag1"));
    assert!(json.contains("#aabbcc"));
}

#[test]
fn lower_color_map_serializes_in_key_order() {
    // #1084: JSON のキー順は宣言順や HashMap の反復順ではなくキー順に固定する。
    let src = r##"
        timeline "T" {
            color_map {
                h: "#000008"; c: "#000003"; f: "#000006"; a: "#000001";
                g: "#000007"; b: "#000002"; e: "#000005"; d: "#000004";
            }
        }
    "##;
    let file = tdsl_parser::parse(src).unwrap();
    let ir = lower::lower_static(&file).unwrap();
    let json = serde_json::to_string(&ir).unwrap();
    let expected = concat!(
        r##""color_map":{"a":"#000001","b":"#000002","c":"#000003","d":"#000004","##,
        r##""e":"#000005","f":"#000006","g":"#000007","h":"#000008"}"##,
    );
    assert!(json.contains(expected), "unexpected key order: {json}");
}

#[test]
fn lower_static_duplicate_template_is_error() {
    let src = r#"
        timeline "Test" { unit year; range 0..100; }

        template "テンプレート" as tpl
            to span {
                start claim(P571).year;
                end claim(P576).year;
                label label@ja;
            }

        template "別のテンプレート" as tpl
            to event {
                time claim(P571).year;
                label label@ja;
            }
    "#;

    let file = tdsl_parser::parse(src).unwrap();
    let result = lower::lower_static(&file);
    assert!(result.is_err());
    let errors = result.unwrap_err();
    assert!(
        errors
            .iter()
            .any(|e| matches!(&e.error, error::LoweringError::DuplicateTemplate(_)))
    );
}

// ─── source_span regression tests ─────────────────────────────────────────

#[test]
fn lower_static_without_source_has_no_source_span() {
    let src = r#"
        timeline "T" { unit year; range 0..100; }
        lane "A" as a { kind dynasty; }
        span a 10..20 "S" {};
        event a 15 "E" {};
        event_range a 30..40 "R" {};
    "#;
    let file = tdsl_parser::parse(src).unwrap();
    let ir = lower::lower_static(&file).unwrap();
    for item in &ir.items {
        match item {
            ir::Item::Span { source_span, .. } => assert!(source_span.is_none()),
            ir::Item::Event { source_span, .. } => assert!(source_span.is_none()),
            ir::Item::EventRange { source_span, .. } => assert!(source_span.is_none()),
        }
    }
}

#[test]
fn lower_static_with_source_sets_correct_line_numbers() {
    // 各アイテム定義の行番号を検証する。
    // line 1: timeline, line 2: lane, line 3: span, line 4: event, line 5: event_range
    let src = concat!(
        "timeline \"T\" { unit year; range 0..100; }\n",
        "lane \"A\" as a { kind dynasty; }\n",
        "span a 10..20 \"S\" {};\n",
        "event a 15 \"E\" {};\n",
        "event_range a 30..40 \"R\" {};\n",
    );
    let file = tdsl_parser::parse(src).unwrap();
    let ir = lower::lower_static_with_source(&file, Some(src)).unwrap();
    assert_eq!(ir.items.len(), 3);
    for item in &ir.items {
        match item {
            ir::Item::Span {
                source_span, label, ..
            } => {
                let ss = source_span.as_ref().expect("span should have source_span");
                assert_eq!(
                    ss.line, 3,
                    "span '{label}' expected line 3, got {}",
                    ss.line
                );
            }
            ir::Item::Event {
                source_span, label, ..
            } => {
                let ss = source_span.as_ref().expect("event should have source_span");
                assert_eq!(
                    ss.line, 4,
                    "event '{label}' expected line 4, got {}",
                    ss.line
                );
            }
            ir::Item::EventRange {
                source_span, label, ..
            } => {
                let ss = source_span
                    .as_ref()
                    .expect("event_range should have source_span");
                assert_eq!(
                    ss.line, 5,
                    "event_range '{label}' expected line 5, got {}",
                    ss.line
                );
            }
        }
    }
}

#[test]
fn lower_static_with_source_span_col_start_is_one_based() {
    // col_start は 1-based でインデント列を反映する。
    let src = concat!(
        "timeline \"T\" { unit year; range 0..100; }\n",
        "lane \"A\" as a { kind dynasty; }\n",
        "span a 1..2 \"S\" {};\n",
    );
    let file = tdsl_parser::parse(src).unwrap();
    let ir = lower::lower_static_with_source(&file, Some(src)).unwrap();
    let span = ir
        .items
        .iter()
        .find(|i| matches!(i, ir::Item::Span { .. }))
        .unwrap();
    if let ir::Item::Span { source_span, .. } = span {
        let ss = source_span.as_ref().unwrap();
        assert!(
            ss.col_start >= 1,
            "col_start should be ≥1, got {}",
            ss.col_start
        );
        assert_eq!(ss.line, 3, "span should be on line 3, got {}", ss.line);
    }
}

#[test]
fn lower_static_with_source_json_contains_source_span() {
    let src = concat!(
        "timeline \"T\" { unit year; range 0..100; }\n",
        "lane \"A\" as a { kind dynasty; }\n",
        "span a 1..2 \"S\" {};\n",
    );
    let file = tdsl_parser::parse(src).unwrap();
    let ir = lower::lower_static_with_source(&file, Some(src)).unwrap();
    let json = serde_json::to_string(&ir).unwrap();
    assert!(
        json.contains("source_span"),
        "JSON should contain 'source_span'"
    );
    assert!(json.contains("\"line\""), "JSON should contain 'line'");
}

#[test]
fn lower_static_json_omits_source_span_when_none() {
    let src = concat!(
        "timeline \"T\" { unit year; range 0..100; }\n",
        "lane \"A\" as a { kind dynasty; }\n",
        "span a 1..2 \"S\" {};\n",
    );
    let file = tdsl_parser::parse(src).unwrap();
    let ir = lower::lower_static(&file).unwrap();
    let json = serde_json::to_string(&ir).unwrap();
    assert!(
        !json.contains("source_span"),
        "JSON without source should omit 'source_span'"
    );
}

// ─── group ブロックの lowering テスト ───────────────────────────

#[test]
fn lower_group_lanes_carry_group_field() {
    let src = r#"
        timeline "T" { unit year; range 0..2000; }
        group "古代" {
            lane "秦" as qin {}
            lane "漢" as han {}
        }
    "#;
    let file = tdsl_parser::parse(src).unwrap();
    let ir = lower::lower_static(&file).unwrap();
    let qin = ir.lanes.iter().find(|l| l.id == "qin").unwrap();
    let han = ir.lanes.iter().find(|l| l.id == "han").unwrap();
    assert_eq!(qin.group.as_deref(), Some("古代"));
    assert_eq!(han.group.as_deref(), Some("古代"));
}

#[test]
fn lower_standalone_lane_has_no_group() {
    let src = r#"
        timeline "T" { unit year; range 0..2000; }
        lane "独立" as standalone {}
        group "G" { lane "G1" as g1 {} }
    "#;
    let file = tdsl_parser::parse(src).unwrap();
    let ir = lower::lower_static(&file).unwrap();
    let standalone = ir.lanes.iter().find(|l| l.id == "standalone").unwrap();
    let g1 = ir.lanes.iter().find(|l| l.id == "g1").unwrap();
    assert!(
        standalone.group.is_none(),
        "standalone lane must have no group"
    );
    assert_eq!(g1.group.as_deref(), Some("G"));
}

#[test]
fn lower_group_field_absent_in_json_for_standalone_lanes() {
    let src = r#"
        timeline "T" { unit year; range 0..2000; }
        lane "独立" as standalone {}
    "#;
    let file = tdsl_parser::parse(src).unwrap();
    let ir = lower::lower_static(&file).unwrap();
    let json = serde_json::to_string(&ir).unwrap();
    assert!(
        !json.contains("\"group\""),
        "JSON must not contain 'group' field when all lanes are standalone"
    );
}

#[test]
fn lower_group_field_present_in_json_when_group_set() {
    let src = r#"
        timeline "T" { unit year; range 0..2000; }
        group "グループA" { lane "A1" as a1 {} }
    "#;
    let file = tdsl_parser::parse(src).unwrap();
    let ir = lower::lower_static(&file).unwrap();
    let json = serde_json::to_string(&ir).unwrap();
    assert!(
        json.contains("\"group\""),
        "JSON must contain 'group' field when a lane belongs to a group"
    );
    assert!(json.contains("グループA"));
}

#[test]
fn lower_group_duplicate_lane_id_is_error() {
    let src = r#"
        timeline "T" { unit year; range 0..2000; }
        group "G" {
            lane "A" as dup {}
        }
        lane "B" as dup {}
    "#;
    let file = tdsl_parser::parse(src).unwrap();
    let result = lower::lower_static(&file);
    assert!(
        result.is_err(),
        "duplicate lane id across group and standalone must fail"
    );
}

#[test]
fn lower_item_note_link_color_options() {
    let src = r##"
        timeline "T" { unit year; range 0..200; }
        lane "A" as a {}
        span a 10..20 "S" { note "説明"; link "https://example.com/ref"; color "#123abc"; };
    "##;
    let file = tdsl_parser::parse(src).unwrap();
    let ir = lower::lower_static(&file).unwrap();
    match &ir.items[0] {
        ir::Item::Span {
            note, link, color, ..
        } => {
            assert_eq!(note.as_deref(), Some("説明"));
            assert_eq!(link.as_deref(), Some("https://example.com/ref"));
            assert_eq!(color.as_deref(), Some("#123abc"));
        }
        _ => panic!("expected span"),
    }
}

#[test]
fn lower_item_link_rejects_unsafe_scheme() {
    let src = r#"
        timeline "T" { unit year; range 0..200; }
        lane "A" as a {}
        event a 10 "E" { link "javascript:alert(1)"; };
    "#;
    let file = tdsl_parser::parse(src).unwrap();
    let err = format!("{:?}", lower::lower_static(&file).unwrap_err());
    assert!(err.contains("InvalidItemLink"), "got: {err}");
}

#[test]
fn lower_item_color_rejects_unsafe_value() {
    let src = r#"
        timeline "T" { unit year; range 0..200; }
        lane "A" as a {}
        event a 10 "E" { color "url(javascript:alert(1))"; };
    "#;
    let file = tdsl_parser::parse(src).unwrap();
    let err = format!("{:?}", lower::lower_static(&file).unwrap_err());
    assert!(err.contains("InvalidItemColor"), "got: {err}");
}

// ─── 秒精度・オフセット: IR保持・正規化比較 (ADR 0003 D1/D2 / #613) ───

#[test]
fn lower_event_with_second_precision_is_preserved_in_ir() {
    let src = r#"
        timeline "T" { unit year; range 0..2000; }
        lane "A" as a {}
        event a 2024-01-01T10:00:30 "E" {};
    "#;
    let file = tdsl_parser::parse(src).unwrap();
    let ir = lower::lower_static(&file).unwrap();
    match &ir.items[0] {
        ir::Item::Event {
            time_second,
            time_offset_minutes,
            ..
        } => {
            assert_eq!(*time_second, Some(30));
            assert_eq!(*time_offset_minutes, None);
        }
        _ => panic!("expected event"),
    }
}

#[test]
fn lower_event_with_offset_is_preserved_in_ir() {
    let src = r#"
        timeline "T" { unit year; range 0..2000; }
        lane "A" as a {}
        event a 2024-01-01T10:00+09:00 "E" {};
    "#;
    let file = tdsl_parser::parse(src).unwrap();
    let ir = lower::lower_static(&file).unwrap();
    match &ir.items[0] {
        ir::Item::Event {
            time_second,
            time_offset_minutes,
            ..
        } => {
            assert_eq!(*time_second, None);
            assert_eq!(*time_offset_minutes, Some(540));
        }
        _ => panic!("expected event"),
    }
}

#[test]
fn lower_event_with_second_and_offset_json_contains_expected_fields() {
    // #613 reviewer指摘: second/offsetフィールをフィールドレベルだけでなく
    // 実際の JSON シリアライズ結果でも確認する（IR snapshot 相当）。
    let src = r#"
        timeline "T" { unit year; range 0..2000; }
        lane "A" as a {}
        event a 2024-01-01T10:00:30+09:00 "E" {};
    "#;
    let file = tdsl_parser::parse(src).unwrap();
    let ir = lower::lower_static(&file).unwrap();
    let json = serde_json::to_value(&ir).unwrap();
    let item = &json["items"][0];
    assert_eq!(item["time_second"], serde_json::json!(30));
    assert_eq!(item["time_offset_minutes"], serde_json::json!(540));
}

#[test]
fn lower_timeline_range_with_second_and_offset_json_contains_expected_fields() {
    let src = r#"
        timeline "T" { unit year; range 2024-01-01T00:00:00+09:00..2024-01-02T00:00:00+09:00; }
        lane "A" as a {}
    "#;
    let file = tdsl_parser::parse(src).unwrap();
    let ir = lower::lower_static(&file).unwrap();
    let json = serde_json::to_value(&ir).unwrap();
    let meta = &json["meta"];
    assert_eq!(meta["range_start_second"], serde_json::json!(0));
    assert_eq!(meta["range_start_offset_minutes"], serde_json::json!(540));
    assert_eq!(meta["range_end_second"], serde_json::json!(0));
    assert_eq!(meta["range_end_offset_minutes"], serde_json::json!(540));
}

#[test]
fn lower_span_mixing_offset_and_no_offset_endpoints_is_explicit_error() {
    // ADR 0003 D2: offset付きとoffsetなしの比較は曖昧なので明示エラーとする
    // (silent にUTCとみなさない)。
    let src = r#"
        timeline "T" { unit year; range 0..2000; }
        lane "A" as a {}
        span a 2024-01-01T10:00..2024-01-01T11:00:00Z "S" {};
    "#;
    let file = tdsl_parser::parse(src).unwrap();
    let err = format!("{:?}", lower::lower_static(&file).unwrap_err());
    assert!(err.contains("MixedOffsetComparison"), "got: {err}");
}

#[test]
fn lower_timeline_range_mixing_offset_reports_only_mixed_offset_error() {
    // #1289: range の比較に失敗しても timeline はあるので、NoTimeline を重ねて出さない。
    let src = r#"
        timeline "T" { unit year; range -500..2024-03-04T14:00:00Z; }
        lane "A" as a {}
    "#;
    let file = tdsl_parser::parse(src).unwrap();
    let errs = lower::lower_static(&file).unwrap_err();
    assert_eq!(errs.len(), 1, "got: {errs:?}");
    assert!(
        matches!(
            errs[0].error,
            crate::error::LoweringError::MixedOffsetComparison(_, _)
        ),
        "got: {errs:?}"
    );
}

#[test]
fn lower_event_range_with_second_precision_is_preserved_in_ir() {
    let src = r#"
        timeline "T" { unit year; range 0..2000; }
        lane "A" as a {}
        event_range a 2024-01-01T10:00:15..2024-01-01T10:00:45 "ER" {};
    "#;
    let file = tdsl_parser::parse(src).unwrap();
    let ir = lower::lower_static(&file).unwrap();
    match &ir.items[0] {
        ir::Item::EventRange {
            start_second,
            end_second,
            start_offset_minutes,
            end_offset_minutes,
            ..
        } => {
            assert_eq!(*start_second, Some(15));
            assert_eq!(*end_second, Some(45));
            assert_eq!(*start_offset_minutes, None);
            assert_eq!(*end_offset_minutes, None);
        }
        _ => panic!("expected event_range"),
    }
}

#[test]
fn offset_comparison_normalizes_across_day_boundary() {
    use std::cmp::Ordering;
    let late_plus_14 = tdsl_parser::ast::TimeValue::DateTimeOffset(2024, 1, 2, 0, 10, 840);
    let early_utc = tdsl_parser::ast::TimeValue::DateTimeOffset(2024, 1, 1, 10, 20, 0);
    assert_eq!(
        lower::compare_time_values(&late_plus_14, &early_utc).unwrap(),
        Ordering::Less
    );
}

#[test]
fn lower_event_range_offset_same_on_both_endpoints_succeeds() {
    // offset付き同士の比較はUTC正規化して問題なく成功する(ADR 0003 D2)。
    let src = r#"
        timeline "T" { unit year; range 0..2000; }
        lane "A" as a {}
        event_range a 2024-01-01T10:00:00+09:00..2024-01-01T12:00:00+09:00 "ER" {};
    "#;
    let file = tdsl_parser::parse(src).unwrap();
    let ir = lower::lower_static(&file).unwrap();
    assert_eq!(ir.items.len(), 1);
}

#[test]
fn lower_timeline_range_with_offset_is_preserved_in_meta() {
    let src = r#"
        timeline "T" { unit year; range 2024-01-01T00:00Z..2024-01-02T00:00Z; }
        lane "A" as a {}
    "#;
    let file = tdsl_parser::parse(src).unwrap();
    let ir = lower::lower_static(&file).unwrap();
    assert_eq!(ir.meta.range_start_offset_minutes, Some(0));
    assert_eq!(ir.meta.range_end_offset_minutes, Some(0));
}

#[test]
fn lower_minute_precision_without_second_or_offset_still_works() {
    // 後方互換性: 既存の分精度(offsetなし)は引き続き成功し、second/offsetはNoneのまま
    let src = r#"
        timeline "T" { unit year; range 0..2000; }
        lane "A" as a {}
        event a 2024-01-01T10:00 "E" {};
    "#;
    let file = tdsl_parser::parse(src).unwrap();
    let ir = lower::lower_static(&file).unwrap();
    assert_eq!(ir.items.len(), 1);
    match &ir.items[0] {
        ir::Item::Event {
            time_second,
            time_offset_minutes,
            ..
        } => {
            assert_eq!(*time_second, None);
            assert_eq!(*time_offset_minutes, None);
        }
        _ => panic!("expected event"),
    }
}

// ─── lowering エラーの位置情報（#760）─────────────────────────────────────

/// エラーが指す範囲のソース断片を返す。位置が無ければ `None`。
fn error_snippet<'a>(err: &crate::error::SpannedLoweringError, src: &'a str) -> Option<&'a str> {
    err.span.map(|s| &src[s.start..s.end])
}

#[test]
fn lowering_error_carries_the_offending_statement_span() {
    // 該当行を探す手段が無かった（#760）ため、エラーが「どの statement か」を
    // 指せることを検証する。行番号ではなくソース断片で見る（行番号は
    // インデントの変更で壊れるが、断片は内容そのものだから）。
    let src = r#"
timeline "T" { unit year; range 0..3000; }
lane "A" as a {}
event nosuchlane 2005 "unknown lane" { id "e1"; };
"#;
    let file = tdsl_parser::parse(src).unwrap();
    let errs = lower::lower_static(&file).expect_err("unknown lane must fail");
    assert_eq!(errs.len(), 1, "got: {errs:?}");

    let snippet = error_snippet(&errs[0], src).expect("エラーに位置が付いていない");
    assert!(
        snippet.contains("nosuchlane"),
        "違う statement を指している: {snippet:?}"
    );
}

#[test]
fn duplicate_id_error_points_at_the_second_occurrence() {
    // 重複はあとから来た方を直すのが自然なので、2 つ目を指すこと。
    let src = r#"
timeline "T" { unit year; range 0..3000; }
lane "A" as a {}
span a 2001..2002 "first" { id "dup"; };
span a 2003..2004 "second" { id "dup"; };
"#;
    let file = tdsl_parser::parse(src).unwrap();
    let errs = lower::lower_static(&file).expect_err("duplicate id must fail");
    let snippet = error_snippet(&errs[0], src).expect("エラーに位置が付いていない");
    assert!(snippet.contains("second"), "got: {snippet:?}");
}

#[test]
fn file_level_error_has_no_span() {
    // `NoTimeline` はファイル全体に対するエラーで、指すべき statement が無い。
    // ここで直前の statement の位置が漏れていると、無関係な行にキャレットが出る
    // （実装中に実際にこの状態になった。current_span をループ後に戻していなかった）。
    let src = r#"
lane "A" as a {}
"#;
    let file = tdsl_parser::parse(src).unwrap();
    let errs = lower::lower_static(&file).expect_err("missing timeline must fail");
    let no_timeline = errs
        .iter()
        .find(|e| matches!(e.error, crate::error::LoweringError::NoTimeline))
        .expect("NoTimeline が無い");
    assert!(
        no_timeline.span.is_none(),
        "位置不明のエラーに位置が付いている: {:?}",
        no_timeline.span
    );
}

#[test]
fn display_is_unchanged_by_the_span_wrapper() {
    // `to_string()` で表示している呼び出し元（WASM / LSP）の出力を変えないこと。
    // 位置は miette 表示側だけが使う。
    let src = r#"
timeline "T" { unit year; range 0..3000; }
lane "A" as a {}
event nosuchlane 2005 "E" { id "e1"; };
"#;
    let file = tdsl_parser::parse(src).unwrap();
    let errs = lower::lower_static(&file).expect_err("unknown lane must fail");
    assert_eq!(errs[0].to_string(), errs[0].error.to_string());
    assert!(
        !errs[0].to_string().contains("..") || !errs[0].to_string().contains("byte"),
        "Display にオフセットが混ざっている: {}",
        errs[0]
    );
}

// ─── import alias の重複（#761）──────────────────────────────────────────

/// 同じ alias の import ブロックが 2 つあると、以前は 2 つ目が 1 つ目の
/// エンティティ群を `HashMap::insert` で黙って置換していた。
/// lane / template は同条件をエラーにしており、import だけが silent fallback だった。
#[test]
fn duplicate_import_alias_is_rejected() {
    let src = r#"
timeline "T" { unit year; range 0..3000; }
lane "A" as a {}
import Q7209 as wd { entity Q7209 as han; }
import Q8686 as wd { entity Q8686 as tang; }
"#;
    let file = tdsl_parser::parse(src).unwrap();
    let errs = lower::lower_static(&file).expect_err("duplicate import alias must fail");
    assert!(
        errs.iter().any(|e| matches!(
            &e.error,
            error::LoweringError::DuplicateImportAlias(a) if a == "wd"
        )),
        "got: {errs:?}"
    );
}

/// `as` を省略すると alias は `source_type`（= QID）になる。
/// 同じ QID を 2 回 import すると衝突する。
///
/// 起票時は「省略時の alias は `wikidata` になるので、省略した import を
/// 2 つ書くだけで踏む」とされていたが、実測では `source_type` は QID そのもの
/// だった（`import Q7209 {}` → alias `Q7209`）。QID が違えば衝突しない。
/// 実際に踏むのは**同じ QID を 2 回**書いた場合。
#[test]
fn duplicate_import_alias_is_rejected_when_as_is_omitted() {
    let src = r#"
timeline "T" { unit year; range 0..3000; }
lane "A" as a {}
import Q7209 { entity Q7209 as han; }
import Q7209 { entity Q7209 as han2; }
"#;
    let file = tdsl_parser::parse(src).unwrap();
    let errs = lower::lower_static(&file).expect_err("duplicate QID import must fail");
    assert!(
        errs.iter().any(|e| matches!(
            &e.error,
            error::LoweringError::DuplicateImportAlias(a) if a == "Q7209"
        )),
        "got: {errs:?}"
    );
}

/// 別々の QID を alias 省略で import するのは正当。ここを弾くと既存の
/// ファイルが壊れる（退行防止）。
#[test]
fn distinct_import_sources_are_accepted() {
    let src = r#"
timeline "T" { unit year; range 0..3000; }
lane "A" as a {}
import Q7209 { entity Q7209 as han; }
import Q8686 { entity Q8686 as tang; }
"#;
    let file = tdsl_parser::parse(src).unwrap();
    assert!(
        lower::lower_static(&file).is_ok(),
        "異なる QID の import を誤って拒否した"
    );
}

/// エラーが 2 つ目の import ブロックを指すこと（直すのは後から来た方）。
#[test]
fn duplicate_import_alias_error_points_at_the_second_block() {
    let src = r#"
timeline "T" { unit year; range 0..3000; }
lane "A" as a {}
import Q7209 as wd { entity Q7209 as han; }
import Q8686 as wd { entity Q8686 as tang; }
"#;
    let file = tdsl_parser::parse(src).unwrap();
    let errs = lower::lower_static(&file).expect_err("duplicate import alias must fail");
    let dup = errs
        .iter()
        .find(|e| matches!(&e.error, error::LoweringError::DuplicateImportAlias(_)))
        .expect("DuplicateImportAlias が無い");
    let snippet = dup.span.map(|s| &src[s.start..s.end]).expect("位置が無い");
    assert!(snippet.contains("Q8686"), "1 つ目を指している: {snippet:?}");
}

// ─── offline lowering の未解決ブロック警告（#751）────────────────────────

/// `import` / `map` は Pass 3/4 の担当で、静的 lowering では一切実行されない。
/// 以前はその旨がどこにも出ず、`tdsl check` が `OK: … 0 items` と表示して
/// exit 0 していた。「アイテムが 0 件なのは書き方が悪いのか offline だからか」を
/// 利用者が区別できないため、警告として明示する。
#[test]
fn offline_lowering_warns_about_unresolved_import_and_map() {
    let src = r#"
timeline "T" { unit year; range 0..3000; }
lane "A" as a {}
import Q7209 as wd { entity Q7209 as han; }
map wd.han to span { lane a; start claim(P571).year; end claim(P576).year; }
"#;
    let file = tdsl_parser::parse(src).unwrap();
    let (ir, warnings) = lower::lower_static_with_diagnostics(&file, None).unwrap();

    assert_eq!(ir.items.len(), 0, "offline では item は生成されない");
    let joined = warnings.join("\n");
    assert!(
        joined.contains("1 import block(s)") && joined.contains("1 map block(s)"),
        "未解決ブロックの内訳が出ていない: {warnings:?}"
    );
    assert!(
        joined.contains("offline"),
        "offline が原因だと分かる文言が無い: {warnings:?}"
    );
}

/// `apply` も同じく Pass 4 の担当なので数える。
#[test]
fn offline_lowering_warns_about_unresolved_apply() {
    let src = r#"
timeline "T" { unit year; range 0..3000; }
lane "A" as a {}
template "tpl" as tpl to span { lane a; start claim(P571).year; end claim(P576).year; }
import Q7209 as wd { entity Q7209 as han; }
apply tpl to wd {}
"#;
    let file = tdsl_parser::parse(src).unwrap();
    let (_, warnings) = lower::lower_static_with_diagnostics(&file, None).unwrap();
    assert!(
        warnings.join("\n").contains("1 apply block(s)"),
        "apply が数えられていない: {warnings:?}"
    );
}

/// **import / map / apply が無いファイルでは警告を出さない。**
/// ここを出すと、通常のファイルで毎回ノイズが出て警告全体が読まれなくなる。
#[test]
fn offline_lowering_is_silent_without_import_blocks() {
    let src = r#"
timeline "T" { unit year; range 0..3000; }
lane "A" as a {}
span a 2001..2002 "S" { id "s1"; };
"#;
    let file = tdsl_parser::parse(src).unwrap();
    let (ir, warnings) = lower::lower_static_with_diagnostics(&file, None).unwrap();
    assert_eq!(ir.items.len(), 1);
    assert!(
        warnings.is_empty(),
        "import が無いのに警告が出た: {warnings:?}"
    );
}

// ─── lane の color 指定（#747）──────────────────────────────────────────

/// lane に指定した色が IR に載ること。
#[test]
fn lane_color_is_lowered() {
    let src = r##"
timeline "T" { unit year; range 0..3000; }
lane "Fixed" as fixed { kind custom; order 1; color "#ff00aa"; }
lane "Auto" as auto { kind custom; order 2; }
"##;
    let file = tdsl_parser::parse(src).unwrap();
    let ir = lower::lower_static(&file).unwrap();
    let fixed = ir
        .lanes
        .iter()
        .find(|l| l.id == "fixed")
        .expect("fixed lane");
    let auto = ir.lanes.iter().find(|l| l.id == "auto").expect("auto lane");
    assert_eq!(fixed.color.as_deref(), Some("#ff00aa"));
    assert_eq!(auto.color, None, "未指定は None のまま");
}

/// **不正な色値はエラーにする。** 黙ってパレットへフォールバックすると、
/// 打ち間違いが「なぜかこの色にならない」という形でしか現れない。
#[test]
fn invalid_lane_color_is_rejected() {
    let src = r#"
timeline "T" { unit year; range 0..3000; }
lane "L" as l { kind custom; order 1; color "javascript:alert(1)"; }
"#;
    let file = tdsl_parser::parse(src).unwrap();
    let errs = lower::lower_static(&file).expect_err("不正な色は拒否されるべき");
    assert!(
        errs.iter()
            .any(|e| matches!(&e.error, error::LoweringError::InvalidItemColor(_))),
        "got: {errs:?}"
    );
}

/// item の色と同じ検証を使っていること（書式の二重定義を避ける）。
#[test]
fn lane_color_accepts_the_same_formats_as_item_color() {
    for value in [
        "#abc",
        "#aabbcc",
        "#aabbccdd",
        "rebeccapurple",
        "light-blue",
    ] {
        let src = format!(
            r##"
timeline "T" {{ unit year; range 0..3000; }}
lane "L" as l {{ kind custom; order 1; color "{value}"; }}
"##
        );
        let file = tdsl_parser::parse(&src).unwrap();
        let ir =
            lower::lower_static(&file).unwrap_or_else(|e| panic!("`{value}` が拒否された: {e:?}"));
        assert_eq!(ir.lanes[0].color.as_deref(), Some(value));
    }
}

/// #944: 複数行にまたがる宣言は `SourceSpan.end_line` に終了行を保持する。
/// 単一行の宣言では `end_line` を省略し、JSON IR の形が変わらない（互換性）。
#[test]
fn source_span_end_line_is_set_only_for_multiline_declarations() {
    let src = "\
timeline \"T\" { unit year; range 0..2000; }
lane \"L\" as l {
  kind custom;
}
span l 100..200 \"S\" {
  note \"N\";
};
event l 150 \"E\" {
  note \"N\";
};
event_range l 300..400 \"R\" {
  note \"N\";
};
event l 500 \"single\" {};
";
    let file = tdsl_parser::parse(src).unwrap();
    let ir = lower::lower_static_with_source(&file, Some(src)).unwrap();

    // lane: 2〜4 行目
    let lane = ir.lanes[0].source_span.as_ref().unwrap();
    assert_eq!((lane.line, lane.end_line, lane.col_end), (2, Some(4), 2));

    let spans: Vec<&ir::SourceSpan> = ir
        .items
        .iter()
        .map(|item| match item {
            ir::Item::Span { source_span, .. }
            | ir::Item::Event { source_span, .. }
            | ir::Item::EventRange { source_span, .. } => source_span.as_ref().unwrap(),
        })
        .collect();
    // span 5〜7 行目 / event 8〜10 行目 / event_range 11〜13 行目 / 単一行 14 行目
    let got: Vec<(u32, Option<u32>)> = spans.iter().map(|s| (s.line, s.end_line)).collect();
    assert_eq!(
        got,
        [(5, Some(7)), (8, Some(10)), (11, Some(13)), (14, None)]
    );
    assert_eq!(spans[0].end_line(), 7);
    assert_eq!(spans[3].end_line(), 14);

    // 単一行では JSON に `end_line` が出ない。
    let single = serde_json::to_value(spans[3]).unwrap();
    assert!(single.get("end_line").is_none(), "{single}");
    let multi = serde_json::to_value(spans[0]).unwrap();
    assert_eq!(multi["end_line"], 7);
}

/// `end_line` が無い既存の JSON IR も読める（後方互換）。
#[test]
fn source_span_without_end_line_deserializes() {
    let span: ir::SourceSpan =
        serde_json::from_str(r#"{"line":3,"col_start":1,"col_end":9}"#).unwrap();
    assert_eq!(span.end_line, None);
    assert_eq!(span.end_line(), 3);
}

/// #953: 日付計算は proleptic_gregorian 固定。`calendar` の未対応値・誤字は黙って無視せず拒否する。
#[test]
fn calendar_omitted_or_proleptic_gregorian_is_accepted() {
    for decl in ["", "calendar proleptic_gregorian;"] {
        let src = format!(
            r#"timeline "T" {{ unit year; range 0..100; {decl} }}
lane "A" as a {{ kind custom; }}"#
        );
        let ir = lower::lower_static(&tdsl_parser::parse(&src).unwrap())
            .unwrap_or_else(|e| panic!("`{decl}` must lower: {e:?}"));
        assert_eq!(ir.meta.calendar, "proleptic_gregorian");
    }
}

#[test]
fn calendar_julian_and_typo_are_rejected_with_e119() {
    for (value, expected_fragment) in [
        ("julian", "not implemented"),
        ("typo", "unknown calendar"),
        ("gregorian", "unknown calendar"),
    ] {
        let src = format!(
            r#"timeline "T" {{ unit year; range 0..100; calendar {value}; }}
lane "A" as a {{ kind custom; }}"#
        );
        let errors = lower::lower_static(&tdsl_parser::parse(&src).unwrap()).unwrap_err();
        // 原因の 1 件だけが出る（meta 未生成による「No timeline block found」が重複しない）。
        assert_eq!(errors.len(), 1, "{value}: {errors:?}");
        assert_eq!(errors[0].code(), Some("E119"), "{value}");
        let message = errors[0].error.to_string();
        assert!(
            message.contains(value) && message.contains(expected_fragment),
            "{value}: unexpected message: {message}"
        );
    }
}

/// #950: alias 省略 lane のラベルが数字で始まると、自動生成 ID が `ident` 文法を満たさず
/// 参照も decompile 出力の再パースもできなかった。数字始まりの slug は `lane_<slug>` にする。
#[test]
fn auto_lane_id_with_leading_digit_gets_lane_prefix() {
    let src = r#"
        timeline "T" { unit year; range 0..100; }
        lane "123" { kind custom; }
        lane "2024年表" { kind custom; }
        lane "第1章" { kind custom; }
        lane "abc" { kind custom; }
        lane "秦" { kind custom; }
    "#;
    let ir = lower::lower_static(&tdsl_parser::parse(src).unwrap()).unwrap();
    let ids: Vec<&str> = ir.lanes.iter().map(|l| l.id.as_str()).collect();
    // "第1章" の slug は "1"。空 slug の連番（`lane_0`）とは独立した ID になる。
    assert_eq!(ids, ["lane_123", "lane_2024", "lane_1", "abc", "lane_0"]);
}

#[test]
fn auto_lane_id_with_leading_digit_is_referenceable_and_round_trips() {
    let src = r#"
        timeline "T" { unit year; range 0..100; }
        lane "123" { kind custom; }
        event lane_123 10 "E" {};
    "#;
    let ir = lower::lower_static(&tdsl_parser::parse(src).unwrap()).unwrap();
    assert_eq!(ir.lanes[0].id, "lane_123");
    assert!(matches!(&ir.items[0], ir::Item::Event { lane, .. } if lane == "lane_123"));

    let regenerated = decompile::decompile(&ir);
    let reparsed = tdsl_parser::parse(&regenerated)
        .unwrap_or_else(|e| panic!("decompiled output must reparse: {e}\n{regenerated}"));
    let ir2 = lower::lower_static(&reparsed)
        .unwrap_or_else(|e| panic!("decompiled output must lower: {e:?}\n{regenerated}"));
    assert_eq!(ir2.lanes[0].id, "lane_123");
    assert!(matches!(&ir2.items[0], ir::Item::Event { lane, .. } if lane == "lane_123"));
}

/// 数字始まりの自動 ID が既存 lane と衝突する場合は silent に上書きせず `DuplicateLane` で拒否する。
#[test]
fn auto_lane_id_with_leading_digit_collision_is_rejected() {
    let src = r#"
        timeline "T" { unit year; range 0..100; }
        lane "123" { kind custom; }
        lane "lane_123" { kind custom; }
    "#;
    let err = lower::lower_static(&tdsl_parser::parse(src).unwrap()).unwrap_err();
    assert!(
        format!("{err:?}").contains("DuplicateLane"),
        "expected DuplicateLane, got {err:?}"
    );
}
