use std::collections::HashMap;

use super::helpers::{MockWikidataClient, make_entity, make_time_statement};
use crate::{error, ir, lower};
use tdsl_wikidata::WikidataEntity;
use tdsl_wikidata::entity::{DataValue, LabelValue, Snak, Statement, TimeValue};

#[tokio::test]
async fn lower_with_wikidata_supports_query_import_mapping_multiple_entities() {
    let src = r#"
        timeline "Dynasties" { unit year; range -500..1000; }
        lane "Dynasty" as dynasty { kind dynasty; order 1; }

        import wikidata as wd {
            query "SELECT ?item WHERE { ?item wdt:P31 wd:Q28171280 . }" as chinese_dynasties;
        }

        map wd.chinese_dynasties to span {
            lane dynasty;
            start claim(P571).year;
            end claim(P576).year;
            label label@ja ?? label@en;
            tags ["imported"];
        }
    "#;

    let file = tdsl_parser::parse(src).unwrap();

    let mut entities = HashMap::new();
    entities.insert("Q7183".to_string(), make_entity("Q7183", "秦", -221, -206));
    entities.insert("Q7209".to_string(), make_entity("Q7209", "漢", -206, 220));
    let client = MockWikidataClient {
        entities,
        query_results: vec![
            "Q7209".to_string(),
            "Q7183".to_string(),
            "Q7209".to_string(),
        ],
    };

    let ir = lower::lower_with_wikidata(&file, &client).await.unwrap();

    assert_eq!(ir.items.len(), 2);
    assert_eq!(ir.imports.len(), 2);
    assert!(ir.imports.iter().any(|r| r.qid == "Q7183"));
    assert!(ir.imports.iter().any(|r| r.qid == "Q7209"));

    let labels: Vec<&str> = ir
        .items
        .iter()
        .map(|item| match item {
            ir::Item::Span { label, .. } => label.as_str(),
            _ => panic!("expected span"),
        })
        .collect();
    assert!(labels.contains(&"秦"));
    assert!(labels.contains(&"漢"));
}

#[tokio::test]
async fn lower_with_wikidata_keep_manual_skips_conflicting_imported_item() {
    let src = r#"
        timeline "Policy" { unit year; range -500..1000; }
        lane "Dynasty" as dynasty { kind dynasty; order 1; }

        span dynasty -206..220 "手動の漢" { id "span:q7209:-206"; origin manual; };

        import wikidata as wd {
            entity Q7209 as han_dynasty;
            policy keep_manual;
        }

        map wd.han_dynasty to span {
            lane dynasty;
            start claim(P571).year;
            end claim(P576).year;
            label label@ja ?? label@en;
            tags ["imported"];
        }
    "#;

    let file = tdsl_parser::parse(src).unwrap();
    let mut entities = HashMap::new();
    entities.insert("Q7209".to_string(), make_entity("Q7209", "漢", -206, 220));
    let client = MockWikidataClient {
        entities,
        query_results: vec![],
    };

    let ir = lower::lower_with_wikidata(&file, &client).await.unwrap();
    assert_eq!(ir.items.len(), 1);
    assert_eq!(ir.imports.len(), 0);
    match &ir.items[0] {
        ir::Item::Span { label, origin, .. } => {
            assert_eq!(label, "手動の漢");
            assert_eq!(origin.as_deref(), Some("manual"));
        }
        _ => panic!("expected span"),
    }
}

#[tokio::test]
async fn lower_with_wikidata_overwrite_imported_replaces_previous_imported_item() {
    let src = r#"
        timeline "Policy" { unit year; range -500..1000; }
        lane "Dynasty" as dynasty { kind dynasty; order 1; }

        import wikidata as wd {
            entity Q7209 as han_single;
            query "SELECT ?item WHERE { VALUES ?item { wd:Q7209 } }" as han_group;
            policy overwrite_imported;
        }

        map wd.han_single to span {
            lane dynasty;
            start claim(P571).year;
            end claim(P576).year;
            label label@ja ?? label@en;
            tags ["first"];
        }

        map wd.han_group to span {
            lane dynasty;
            start claim(P571).year;
            end claim(P576).year;
            label label@ja ?? label@en;
            tags ["second"];
        }
    "#;

    let file = tdsl_parser::parse(src).unwrap();
    let mut entities = HashMap::new();
    entities.insert("Q7209".to_string(), make_entity("Q7209", "漢", -206, 220));
    let client = MockWikidataClient {
        entities,
        query_results: vec!["Q7209".to_string()],
    };

    let ir = lower::lower_with_wikidata(&file, &client).await.unwrap();
    assert_eq!(ir.items.len(), 1);
    assert_eq!(ir.imports.len(), 1);
    match &ir.items[0] {
        ir::Item::Span { tags, .. } => {
            assert_eq!(tags, &vec!["second".to_string()]);
        }
        _ => panic!("expected span"),
    }
    assert_eq!(ir.imports[0].mapped_to, "span:q7209:-206");
}

#[tokio::test]
async fn lower_wikidata_entity_without_label_skips_item() {
    // An entity with no label results in empty label → item is skipped
    let src = r#"
        timeline "Test" { unit year; range -500..1000; }
        lane "Dynasty" as dynasty { kind dynasty; order 1; }

        import wikidata as wd {
            entity Q9999 as nolabel;
        }

        map wd.nolabel to span {
            lane dynasty;
            start claim(P571).year;
            end claim(P576).year;
            label label@ja ?? label@en;
        }
    "#;

    // Entity with no labels
    let mut entity = make_entity("Q9999", "", -100, 100);
    entity.labels.clear();

    let file = tdsl_parser::parse(src).unwrap();
    let mut entities = HashMap::new();
    entities.insert("Q9999".to_string(), entity);
    let client = MockWikidataClient {
        entities,
        query_results: vec![],
    };

    let (ir, warnings) = lower::lower_with_wikidata_and_diagnostics(&file, &client, None)
        .await
        .unwrap();
    assert_eq!(ir.items.len(), 0);
    assert!(
        warnings
            .iter()
            .any(|w| w.contains("`label` could not be resolved")),
        "expected an unresolved-label warning, got: {warnings:?}"
    );
    assert!(
        !warnings.iter().any(|w| w.contains("empty string")),
        "unresolved label should not be reported as an empty string, got: {warnings:?}"
    );
}

#[tokio::test]
async fn lower_wikidata_entity_with_empty_label_skips_item() {
    // An entity whose label resolves to the empty string (as opposed to being
    // entirely absent) must be distinguished from the unresolved case (#826).
    let src = r#"
        timeline "Test" { unit year; range -500..1000; }
        lane "Dynasty" as dynasty { kind dynasty; order 1; }

        import wikidata as wd {
            entity Q9998 as emptylabel;
        }

        map wd.emptylabel to span {
            lane dynasty;
            start claim(P571).year;
            end claim(P576).year;
            label label@ja ?? label@en;
        }
    "#;

    // Entity whose `ja` label resolves to the empty string.
    let entity = make_entity("Q9998", "", -100, 100);

    let file = tdsl_parser::parse(src).unwrap();
    let mut entities = HashMap::new();
    entities.insert("Q9998".to_string(), entity);
    let client = MockWikidataClient {
        entities,
        query_results: vec![],
    };

    let (ir, warnings) = lower::lower_with_wikidata_and_diagnostics(&file, &client, None)
        .await
        .unwrap();
    assert_eq!(ir.items.len(), 0);
    assert!(
        warnings
            .iter()
            .any(|w| w.contains("`label` resolved to an empty string")),
        "expected an empty-string label warning, got: {warnings:?}"
    );
    assert!(
        !warnings.iter().any(|w| w.contains("could not be resolved")),
        "empty label should not be reported as unresolved, got: {warnings:?}"
    );
}

#[tokio::test]
async fn lower_wikidata_entity_missing_claim_skips_item() {
    // An entity without P571 (start year) results in None → span not generated
    let src = r#"
        timeline "Test" { unit year; range -500..1000; }
        lane "Dynasty" as dynasty { kind dynasty; order 1; }

        import wikidata as wd {
            entity Q7209 as han;
        }

        map wd.han to span {
            lane dynasty;
            start claim(P571).year;
            end claim(P576).year;
            label label@ja;
        }
    "#;

    let mut entity = make_entity("Q7209", "漢", -206, 220);
    entity.claims.remove("P571"); // Remove start claim

    let file = tdsl_parser::parse(src).unwrap();
    let mut entities = HashMap::new();
    entities.insert("Q7209".to_string(), entity);
    let client = MockWikidataClient {
        entities,
        query_results: vec![],
    };

    let ir = lower::lower_with_wikidata(&file, &client).await.unwrap();
    assert_eq!(ir.items.len(), 0);
}

#[tokio::test]
async fn lower_with_template_apply_generates_items() {
    let src = r#"
        timeline "Test" { unit year; range -500..1000; }
        lane "Dynasty" as dynasty { kind dynasty; order 1; }

        template "王朝スパン" as dynasty_tpl
            to span {
                start claim(P571).year;
                end claim(P576).year;
                label label@ja ?? label@en;
            }

        import wikidata as wd {
            entity Q7209 as han;
        }

        apply dynasty_tpl to wd {
            lane dynasty;
        }
    "#;

    let file = tdsl_parser::parse(src).unwrap();
    let mut entities = HashMap::new();
    entities.insert("Q7209".to_string(), make_entity("Q7209", "漢", -206, 220));
    let client = MockWikidataClient {
        entities,
        query_results: vec![],
    };

    let ir = lower::lower_with_wikidata(&file, &client).await.unwrap();
    assert_eq!(ir.items.len(), 1);
    match &ir.items[0] {
        ir::Item::Span {
            lane,
            label,
            start,
            end,
            ..
        } => {
            assert_eq!(lane, "dynasty");
            assert_eq!(label, "漢");
            assert_eq!(*start, -206);
            assert_eq!(*end, 220);
        }
        _ => panic!("expected span"),
    }
}

#[tokio::test]
async fn lower_apply_lane_override_works() {
    let src = r#"
        timeline "Test" { unit year; range -500..1000; }
        lane "History" as history { kind custom; order 1; }
        lane "Dynasty" as dynasty { kind dynasty; order 2; }

        template "スパンテンプレート" as tpl
            to span {
                lane history;
                start claim(P571).year;
                end claim(P576).year;
                label label@ja ?? label@en;
            }

        import wikidata as wd {
            entity Q7209 as han;
        }

        apply tpl to wd {
            lane dynasty;
        }
    "#;

    let file = tdsl_parser::parse(src).unwrap();
    let mut entities = HashMap::new();
    entities.insert("Q7209".to_string(), make_entity("Q7209", "漢", -206, 220));
    let client = MockWikidataClient {
        entities,
        query_results: vec![],
    };

    let ir = lower::lower_with_wikidata(&file, &client).await.unwrap();
    assert_eq!(ir.items.len(), 1);
    match &ir.items[0] {
        ir::Item::Span { lane, .. } => {
            // override should win over template's lane
            assert_eq!(lane, "dynasty");
        }
        _ => panic!("expected span"),
    }
}

#[tokio::test]
async fn lower_apply_unknown_template_is_error() {
    let src = r#"
        timeline "Test" { unit year; range -500..1000; }
        lane "Dynasty" as dynasty { kind dynasty; order 1; }

        import wikidata as wd {
            entity Q7209 as han;
        }

        apply nonexistent_template to wd {
            lane dynasty;
        }
    "#;

    let file = tdsl_parser::parse(src).unwrap();
    let mut entities = HashMap::new();
    entities.insert("Q7209".to_string(), make_entity("Q7209", "漢", -206, 220));
    let client = MockWikidataClient {
        entities,
        query_results: vec![],
    };

    let result = lower::lower_with_wikidata(&file, &client).await;
    assert!(result.is_err());
    let errors = result.unwrap_err();
    assert!(
        errors
            .iter()
            .any(|e| matches!(&e.error, error::LoweringError::UnknownTemplate(_)))
    );
}

#[tokio::test]
async fn lower_apply_with_sparql_query_no_duplicates() {
    // Regression test: apply block with a SPARQL query import must not create duplicate items.
    // Previously, query entities were processed twice — once from import_entities and once from
    // import_groups — causing DuplicateItemId errors under merge_by_source policy.
    let src = r#"
        timeline "Test" { unit year; range -500..1000; }
        lane "Dynasty" as dynasty { kind dynasty; order 1; }

        template "スパンテンプレート" as tpl
            to span {
                lane dynasty;
                start claim(P571).year;
                end claim(P576).year;
                label label@ja ?? label@en;
            }

        import wikidata as wd {
            query "SELECT ?item WHERE { ?item wdt:P31 wd:Q783794 }" as dynasties;
        }

        apply tpl to wd {}
    "#;

    let file = tdsl_parser::parse(src).unwrap();
    let mut entities = HashMap::new();
    entities.insert("Q7209".to_string(), make_entity("Q7209", "漢", -206, 220));
    entities.insert("Q7183".to_string(), make_entity("Q7183", "秦", -221, -206));
    let client = MockWikidataClient {
        entities,
        query_results: vec!["Q7209".to_string(), "Q7183".to_string()],
    };

    let ir = lower::lower_with_wikidata(&file, &client).await.unwrap();
    // Must produce exactly 2 items (one per entity), not 4.
    assert_eq!(ir.items.len(), 2);
}

#[tokio::test]
async fn lower_apply_orders_items_by_import_key() {
    // #1084: apply の出力順は HashMap の反復順ではなく import キー順（ここでは QID 文字列順）。
    let src = r#"
        timeline "Test" { unit year; range -500..1000; }
        lane "Dynasty" as dynasty { kind dynasty; order 1; }

        template "スパンテンプレート" as tpl
            to span {
                lane dynasty;
                start claim(P571).year;
                end claim(P576).year;
                label label@ja;
            }

        import wikidata as wd {
            query "SELECT ?item WHERE { ?item wdt:P31 wd:Q783794 }" as dynasties;
        }

        apply tpl to wd {}
    "#;

    let file = tdsl_parser::parse(src).unwrap();
    let query_results: Vec<String> = (1..=12).rev().map(|n| format!("Q{n}")).collect();
    let entities = query_results
        .iter()
        .map(|qid| (qid.clone(), make_entity(qid, qid, 0, 10)))
        .collect();
    let client = MockWikidataClient {
        entities,
        query_results: query_results.clone(),
    };

    let ir = lower::lower_with_wikidata(&file, &client).await.unwrap();

    let mut expected = query_results;
    expected.sort();
    let actual: Vec<_> = ir.imports.iter().map(|r| r.qid.clone()).collect();
    assert_eq!(actual, expected);
    let labels: Vec<_> = ir
        .items
        .iter()
        .map(|item| match item {
            crate::ir::Item::Span { label, .. } => label.clone(),
            other => panic!("unexpected item: {other:?}"),
        })
        .collect();
    assert_eq!(labels, expected);
}

#[tokio::test]
async fn sparql_query_over_limit_warns_and_keeps_first_in_qid_string_order() {
    // #1085: 51 件返るクエリは警告を出し、QID 文字列順の先頭 50 件を残す。
    let src = r#"
        timeline "Test" { unit year; range -500..1000; }
        lane "Dynasty" as dynasty { kind dynasty; order 1; }

        import wikidata as wd {
            query "SELECT ?item WHERE { ?item wdt:P31 wd:Q783794 }" as dynasties;
        }

        map wd.dynasties to span {
            lane dynasty;
            start claim(P571).year;
            end claim(P576).year;
            label label@ja;
        }
    "#;

    let file = tdsl_parser::parse(src).unwrap();
    // 返却順は降順にして、返却順に依存しないことも確認する。
    let query_results: Vec<String> = (1..=51).rev().map(|n| format!("Q{n}")).collect();
    let entities = query_results
        .iter()
        .map(|qid| (qid.clone(), make_entity(qid, qid, 0, 1)))
        .collect();
    let client = MockWikidataClient {
        entities,
        query_results: query_results.clone(),
    };

    let (ir, warnings) = lower::lower_with_wikidata_and_diagnostics(&file, &client, None)
        .await
        .unwrap();

    assert!(
        warnings.iter().any(|w| w.contains("import 'wd'")
            && w.contains("'dynasties'")
            && w.contains("51 entities")
            && w.contains("limit of 50")),
        "切り捨て警告が出ること: {warnings:?}"
    );
    let labels: Vec<&str> = ir
        .items
        .iter()
        .map(|item| match item {
            ir::Item::Span { label, .. } => label.as_str(),
            other => panic!("expected span, got: {other:?}"),
        })
        .collect();
    let mut expected = query_results;
    expected.sort();
    expected.truncate(50);
    // 文字列順で末尾の Q9 が落ちる。
    assert!(!expected.iter().any(|q| q == "Q9"));
    assert_eq!(labels, expected);

    // IR 側: 残った項目の出典と、import の記録も同じ 50 件になる。
    let sources: Vec<(Option<&str>, Option<&str>)> = ir
        .items
        .iter()
        .map(|item| match item {
            ir::Item::Span { source, origin, .. } => (source.as_deref(), origin.as_deref()),
            other => panic!("expected span, got: {other:?}"),
        })
        .collect();
    for ((source, origin), qid) in sources.iter().zip(&expected) {
        assert_eq!(*source, Some(format!("wd:{qid}").as_str()));
        assert_eq!(*origin, Some("wikidata"));
    }
    let imported: Vec<&str> = ir.imports.iter().map(|r| r.qid.as_str()).collect();
    assert_eq!(imported, expected);

    // 50 件すべては長いので、両端と件数だけを固定する。
    insta::assert_json_snapshot!(serde_json::json!({
        "item_count": ir.items.len(),
        "first_item": ir.items.first(),
        "last_item": ir.items.last(),
        "import_count": ir.imports.len(),
        "first_import": ir.imports.first(),
        "source_count": ir.sources.len(),
        "first_source": ir.sources.first(),
    }));
}

#[tokio::test]
async fn eval_map_expr_unknown_accessor_returns_none() {
    // .month のような未対応アクセサは None を返し、アイテムが生成されない
    let src = r#"
        timeline "Test" { unit year; range -500..1000; }
        lane "Dynasty" as dynasty { kind dynasty; order 1; }

        import wikidata as wd {
            entity Q7209 as han;
        }

        map wd.han to span {
            lane dynasty;
            start claim(P571).month;
            end claim(P576).year;
            label label@ja ?? label@en;
        }
    "#;

    let file = tdsl_parser::parse(src).unwrap();
    let mut entities = HashMap::new();
    entities.insert("Q7209".to_string(), make_entity("Q7209", "漢", -206, 220));
    let client = MockWikidataClient {
        entities,
        query_results: vec![],
    };

    let ir = lower::lower_with_wikidata(&file, &client).await.unwrap();
    // start が None になるためアイテムは生成されない
    assert_eq!(ir.items.len(), 0);
}

#[tokio::test]
async fn eval_map_expr_falls_back_when_first_missing() {
    // P580/P582 が無い → P571/P576 にフォールバック
    let src = r#"
        timeline "Test" { unit year; range -500..1000; }
        lane "Dynasty" as dynasty { kind dynasty; order 1; }

        import wikidata as wd {
            entity Q7209 as han;
        }

        map wd.han to span {
            lane dynasty;
            start claim(P580).year ?? claim(P571).year;
            end claim(P582).year ?? claim(P576).year;
            label label@ja;
        }
    "#;

    let file = tdsl_parser::parse(src).unwrap();
    let mut entities = HashMap::new();
    // make_entity は P571=-206, P576=220 のみ設定（P580/P582 は無し）
    entities.insert("Q7209".to_string(), make_entity("Q7209", "漢", -206, 220));
    let client = MockWikidataClient {
        entities,
        query_results: vec![],
    };

    let ir = lower::lower_with_wikidata(&file, &client).await.unwrap();
    assert_eq!(ir.items.len(), 1);
    match &ir.items[0] {
        ir::Item::Span { start, end, .. } => {
            assert_eq!(*start, -206); // P580 無し → P571 採用
            assert_eq!(*end, 220); // P582 無し → P576 採用
        }
        _ => panic!("expected Span"),
    }
}

#[tokio::test]
async fn eval_map_expr_uses_first_when_present() {
    // P580/P582 と P571/P576 両方ある → 短絡評価で P580/P582 採用
    let src = r#"
        timeline "Test" { unit year; range -500..1000; }
        lane "Dynasty" as dynasty { kind dynasty; order 1; }

        import wikidata as wd {
            entity Q1 as e;
        }

        map wd.e to span {
            lane dynasty;
            start claim(P580).year ?? claim(P571).year;
            end claim(P582).year ?? claim(P576).year;
            label label@ja;
        }
    "#;

    let file = tdsl_parser::parse(src).unwrap();
    let mut entity = make_entity("Q1", "test", -206, 220);
    // P580=100, P582=300 を追加で仕込む
    entity
        .claims
        .insert("P580".to_string(), vec![make_time_statement("P580", 100)]);
    entity
        .claims
        .insert("P582".to_string(), vec![make_time_statement("P582", 300)]);
    let mut entities = HashMap::new();
    entities.insert("Q1".to_string(), entity);
    let client = MockWikidataClient {
        entities,
        query_results: vec![],
    };

    let ir = lower::lower_with_wikidata(&file, &client).await.unwrap();
    assert_eq!(ir.items.len(), 1);
    match &ir.items[0] {
        ir::Item::Span { start, end, .. } => {
            assert_eq!(*start, 100); // P580 が存在するため採用（P571 は使わない）
            assert_eq!(*end, 300); // P582 が存在するため採用（P576 は使わない）
        }
        _ => panic!("expected Span"),
    }
}

#[tokio::test]
async fn eval_map_expr_all_missing_skips_item() {
    // 全 fallback とも空 → アイテム生成されない
    let src = r#"
        timeline "Test" { unit year; range -500..1000; }
        lane "Dynasty" as dynasty { kind dynasty; order 1; }

        import wikidata as wd {
            entity Q7209 as han;
        }

        map wd.han to span {
            lane dynasty;
            start claim(P580).year ?? claim(P9999).year;
            end claim(P582).year ?? claim(P576).year;
            label label@ja;
        }
    "#;

    let file = tdsl_parser::parse(src).unwrap();
    let mut entities = HashMap::new();
    entities.insert("Q7209".to_string(), make_entity("Q7209", "漢", -206, 220));
    let client = MockWikidataClient {
        entities,
        query_results: vec![],
    };

    let ir = lower::lower_with_wikidata(&file, &client).await.unwrap();
    // start のフォールバック両方とも None → アイテムスキップ
    assert_eq!(ir.items.len(), 0);
}

// ─── literal fallback in map_expr (issue #359) ─────────────

#[tokio::test]
async fn eval_map_expr_literal_fallback_used_when_claim_missing() {
    // claim(P580) が存在しない → リテラル 9999 が採用される
    let src = r#"
        timeline "Test" { unit year; range -500..10000; }
        lane "Dynasty" as dynasty { kind dynasty; order 1; }

        import wikidata as wd {
            entity Q1 as x;
        }

        map wd.x to span {
            lane dynasty;
            start claim(P580).year ?? 0;
            end claim(P582).year ?? 9999;
            label label@ja;
        }
    "#;

    let file = tdsl_parser::parse(src).unwrap();
    // make_entity は P571/P576 のみを持つ — P580/P582 は欠損
    let entity = make_entity("Q1", "テスト", 100, 200);
    let mut entities = HashMap::new();
    entities.insert("Q1".to_string(), entity);
    let client = MockWikidataClient {
        entities,
        query_results: vec![],
    };

    let ir = lower::lower_with_wikidata(&file, &client).await.unwrap();
    assert_eq!(ir.items.len(), 1);
    match &ir.items[0] {
        ir::Item::Span { start, end, .. } => {
            assert_eq!(*start, 0); // リテラルフォールバック 0
            assert_eq!(*end, 9999); // リテラルフォールバック 9999
        }
        _ => panic!("expected Span"),
    }
}

#[tokio::test]
async fn eval_map_expr_claim_wins_over_literal_fallback() {
    // claim(P580) が存在する場合はリテラルフォールバックを使わない
    let src = r#"
        timeline "Test" { unit year; range -500..10000; }
        lane "Dynasty" as dynasty { kind dynasty; order 1; }

        import wikidata as wd {
            entity Q1 as x;
        }

        map wd.x to span {
            lane dynasty;
            start claim(P580).year ?? 0;
            end claim(P582).year ?? 9999;
            label label@ja;
        }
    "#;

    let file = tdsl_parser::parse(src).unwrap();
    let mut entity = make_entity("Q1", "テスト", 100, 200);
    // P580/P582 を明示的に追加する
    entity
        .claims
        .insert("P580".to_string(), vec![make_time_statement("P580", 150)]);
    entity
        .claims
        .insert("P582".to_string(), vec![make_time_statement("P582", 350)]);
    let mut entities = HashMap::new();
    entities.insert("Q1".to_string(), entity);
    let client = MockWikidataClient {
        entities,
        query_results: vec![],
    };

    let ir = lower::lower_with_wikidata(&file, &client).await.unwrap();
    assert_eq!(ir.items.len(), 1);
    match &ir.items[0] {
        ir::Item::Span { start, end, .. } => {
            assert_eq!(*start, 150); // P580 の値を使用（リテラル 0 ではない）
            assert_eq!(*end, 350); // P582 の値を使用（リテラル 9999 ではない）
        }
        _ => panic!("expected Span"),
    }
}

// ─── filter clause (issue #142) ─────────────────────────

#[tokio::test]
async fn filter_excludes_entity_when_false() {
    // P571=500 の entity に対し `filter ... > 1000` → 除外
    let src = r#"
        timeline "Test" { unit year; range -500..2000; }
        lane "Dynasty" as dynasty { kind dynasty; order 1; }

        import wikidata as wd {
            entity Q7209 as han;
        }

        map wd.han to span {
            lane dynasty;
            filter claim(P571).year > 1000;
            start claim(P571).year;
            end claim(P576).year;
            label label@ja;
        }
    "#;

    let file = tdsl_parser::parse(src).unwrap();
    let mut entities = HashMap::new();
    entities.insert("Q7209".to_string(), make_entity("Q7209", "漢", 500, 700));
    let client = MockWikidataClient {
        entities,
        query_results: vec![],
    };

    let ir = lower::lower_with_wikidata(&file, &client).await.unwrap();
    assert_eq!(ir.items.len(), 0);
}

#[tokio::test]
async fn filter_includes_entity_when_true() {
    // P571=1500 の entity に対し `filter ... > 1000` → 含まれる
    let src = r#"
        timeline "Test" { unit year; range 0..2000; }
        lane "Dynasty" as dynasty { kind dynasty; order 1; }

        import wikidata as wd {
            entity Q7209 as han;
        }

        map wd.han to span {
            lane dynasty;
            filter claim(P571).year > 1000;
            start claim(P571).year;
            end claim(P576).year;
            label label@ja;
        }
    "#;

    let file = tdsl_parser::parse(src).unwrap();
    let mut entities = HashMap::new();
    entities.insert("Q7209".to_string(), make_entity("Q7209", "漢", 1500, 1700));
    let client = MockWikidataClient {
        entities,
        query_results: vec![],
    };

    let ir = lower::lower_with_wikidata(&file, &client).await.unwrap();
    assert_eq!(ir.items.len(), 1);
}

#[tokio::test]
async fn filter_null_check_excludes_when_absent() {
    // P576 を欠いた entity に `filter claim(P576).year != null;` → 除外
    let src = r#"
        timeline "Test" { unit year; range -500..2000; }
        lane "Dynasty" as dynasty { kind dynasty; order 1; }

        import wikidata as wd {
            entity Q1 as e;
        }

        map wd.e to span {
            lane dynasty;
            filter claim(P576).year != null;
            start claim(P571).year;
            end claim(P571).year;
            label label@ja;
        }
    "#;

    let file = tdsl_parser::parse(src).unwrap();
    // P571 のみ持つ entity を作る (P576 不在)
    let mut labels = HashMap::new();
    labels.insert(
        "ja".to_string(),
        LabelValue {
            language: "ja".to_string(),
            value: "現存王朝".to_string(),
        },
    );
    let mut claims = HashMap::new();
    claims.insert("P571".to_string(), vec![make_time_statement("P571", 100)]);
    let entity = WikidataEntity {
        id: "Q1".to_string(),
        labels,
        claims,
    };
    let mut entities = HashMap::new();
    entities.insert("Q1".to_string(), entity);
    let client = MockWikidataClient {
        entities,
        query_results: vec![],
    };

    let ir = lower::lower_with_wikidata(&file, &client).await.unwrap();
    assert_eq!(ir.items.len(), 0);
}

#[tokio::test]
async fn multiple_filters_are_anded() {
    // 2 つの filter のうち片方が false → 除外
    let src = r#"
        timeline "Test" { unit year; range -500..2000; }
        lane "Dynasty" as dynasty { kind dynasty; order 1; }

        import wikidata as wd {
            entity Q7209 as han;
        }

        map wd.han to span {
            lane dynasty;
            filter claim(P571).year > 0;
            filter claim(P576).year > 999;
            start claim(P571).year;
            end claim(P576).year;
            label label@ja;
        }
    "#;

    let file = tdsl_parser::parse(src).unwrap();
    // P571=100 > 0 (true), P576=500 > 999 (false) → 除外される
    let mut entities = HashMap::new();
    entities.insert("Q7209".to_string(), make_entity("Q7209", "test", 100, 500));
    let client = MockWikidataClient {
        entities,
        query_results: vec![],
    };

    let ir = lower::lower_with_wikidata(&file, &client).await.unwrap();
    assert_eq!(ir.items.len(), 0);
}

// ─── string filter (issue #360) ─────────────────────────────────────────

#[tokio::test]
async fn filter_string_contains_includes_matching_entity() {
    let src = r#"
        timeline "Test" { unit year; range -500..2000; }
        lane "Dynasty" as dynasty { kind dynasty; order 1; }

        import wikidata as wd {
            entity Q7209 as han;
        }

        map wd.han to span {
            lane dynasty;
            filter label@ja contains "漢";
            start claim(P571).year;
            end claim(P576).year;
            label label@ja;
        }
    "#;

    let file = tdsl_parser::parse(src).unwrap();
    let mut entities = HashMap::new();
    entities.insert(
        "Q7209".to_string(),
        make_entity("Q7209", "漢帝国", -206, 220),
    );
    let client = MockWikidataClient {
        entities,
        query_results: vec![],
    };

    let ir = lower::lower_with_wikidata(&file, &client).await.unwrap();
    assert_eq!(ir.items.len(), 1);
}

#[tokio::test]
async fn filter_string_contains_excludes_non_matching_entity() {
    let src = r#"
        timeline "Test" { unit year; range -500..2000; }
        lane "Dynasty" as dynasty { kind dynasty; order 1; }

        import wikidata as wd {
            entity Q7209 as han;
        }

        map wd.han to span {
            lane dynasty;
            filter label@ja contains "秦";
            start claim(P571).year;
            end claim(P576).year;
            label label@ja;
        }
    "#;

    let file = tdsl_parser::parse(src).unwrap();
    let mut entities = HashMap::new();
    entities.insert(
        "Q7209".to_string(),
        make_entity("Q7209", "漢帝国", -206, 220),
    );
    let client = MockWikidataClient {
        entities,
        query_results: vec![],
    };

    let ir = lower::lower_with_wikidata(&file, &client).await.unwrap();
    assert_eq!(ir.items.len(), 0);
}

#[tokio::test]
async fn filter_string_startswith_includes_matching_entity() {
    let src = r#"
        timeline "Test" { unit year; range -500..2000; }
        lane "Dynasty" as dynasty { kind dynasty; order 1; }

        import wikidata as wd {
            entity Q7209 as han;
        }

        map wd.han to span {
            lane dynasty;
            filter label@ja startswith "漢";
            start claim(P571).year;
            end claim(P576).year;
            label label@ja;
        }
    "#;

    let file = tdsl_parser::parse(src).unwrap();
    let mut entities = HashMap::new();
    entities.insert(
        "Q7209".to_string(),
        make_entity("Q7209", "漢帝国", -206, 220),
    );
    let client = MockWikidataClient {
        entities,
        query_results: vec![],
    };

    let ir = lower::lower_with_wikidata(&file, &client).await.unwrap();
    assert_eq!(ir.items.len(), 1);
}

#[tokio::test]
async fn filter_string_not_contains_excludes_matching_entity() {
    let src = r#"
        timeline "Test" { unit year; range -500..2000; }
        lane "Dynasty" as dynasty { kind dynasty; order 1; }

        import wikidata as wd {
            entity Q7209 as han;
        }

        map wd.han to span {
            lane dynasty;
            filter !(label@ja contains "漢");
            start claim(P571).year;
            end claim(P576).year;
            label label@ja;
        }
    "#;

    let file = tdsl_parser::parse(src).unwrap();
    let mut entities = HashMap::new();
    entities.insert(
        "Q7209".to_string(),
        make_entity("Q7209", "漢帝国", -206, 220),
    );
    let client = MockWikidataClient {
        entities,
        query_results: vec![],
    };

    let ir = lower::lower_with_wikidata(&file, &client).await.unwrap();
    assert_eq!(ir.items.len(), 0);
}

#[tokio::test]
async fn filter_string_missing_lang_label_excludes_entity() {
    let src = r#"
        timeline "Test" { unit year; range -500..2000; }
        lane "Dynasty" as dynasty { kind dynasty; order 1; }

        import wikidata as wd {
            entity Q7209 as han;
        }

        map wd.han to span {
            lane dynasty;
            filter label@fr contains "Han";
            start claim(P571).year;
            end claim(P576).year;
            label label@ja;
        }
    "#;

    let file = tdsl_parser::parse(src).unwrap();
    let mut entities = HashMap::new();
    // entity has only ja label, no fr label
    entities.insert(
        "Q7209".to_string(),
        make_entity("Q7209", "漢帝国", -206, 220),
    );
    let client = MockWikidataClient {
        entities,
        query_results: vec![],
    };

    let ir = lower::lower_with_wikidata(&file, &client).await.unwrap();
    assert_eq!(ir.items.len(), 0);
}

/// ja ラベルのみを持つエンティティに `filter` を適用して IR を生成する。
async fn lower_with_filter(filter: &str) -> crate::ir::TimelineIr {
    let src = format!(
        r#"
        timeline "Test" {{ unit year; range -500..2000; }}
        lane "Dynasty" as dynasty {{ kind dynasty; order 1; }}

        import wikidata as wd {{
            entity Q7209 as han;
        }}

        map wd.han to span {{
            lane dynasty;
            filter {filter};
            start claim(P571).year;
            end claim(P576).year;
            label label@ja;
        }}
    "#
    );

    let file = tdsl_parser::parse(&src).unwrap();
    let mut entities = HashMap::new();
    entities.insert(
        "Q7209".to_string(),
        make_entity("Q7209", "漢帝国", -206, 220),
    );
    let client = MockWikidataClient {
        entities,
        query_results: vec![],
    };

    lower::lower_with_wikidata(&file, &client).await.unwrap()
}

/// 同上で、生成される item 数だけを返す。
async fn count_items_with_filter(filter: &str) -> usize {
    lower_with_filter(filter).await.items.len()
}

#[tokio::test]
async fn filter_string_missing_lang_label_ir_snapshot() {
    insta::assert_json_snapshot!(
        "filter_missing_lang_label_excluded",
        lower_with_filter(r#"!(label@fr contains "Han")"#).await
    );
    insta::assert_json_snapshot!(
        "filter_missing_lang_label_unknown_or_true",
        lower_with_filter(r#"label@fr contains "Han" || claim(P571).year < 0"#).await
    );
}

#[tokio::test]
async fn filter_string_negation_of_missing_lang_label_excludes_entity() {
    for filter in [
        r#"!(label@fr contains "Han")"#,
        r#"!(label@fr startswith "Han")"#,
        r#"!(!(label@fr contains "Han"))"#,
        r#"label@fr contains """#,
    ] {
        assert_eq!(count_items_with_filter(filter).await, 0, "filter: {filter}");
    }
}

#[tokio::test]
async fn filter_string_missing_lang_label_combined_with_logical_operators() {
    // 欠落は「不明」: 他方の項だけで結果が決まる場合に限り、その結果になる。
    for (filter, expected) in [
        (r#"label@fr contains "Han" || claim(P571).year < 0"#, 1),
        (r#"claim(P571).year < 0 || label@fr contains "Han""#, 1),
        (r#"label@fr contains "Han" || claim(P571).year > 0"#, 0),
        (r#"!(label@fr contains "Han" || claim(P571).year > 0)"#, 0),
        (r#"label@fr contains "Han" && claim(P571).year < 0"#, 0),
        (r#"!(label@fr contains "Han" && claim(P571).year < 0)"#, 0),
        (r#"!(label@fr contains "Han" && claim(P571).year > 0)"#, 1),
        (r#"!(claim(P571).year > 0 && label@fr contains "Han")"#, 1),
    ] {
        assert_eq!(
            count_items_with_filter(filter).await,
            expected,
            "filter: {filter}"
        );
    }
}

// ─── claim_expr offset (#148) ────────────────────────────────────────────

#[tokio::test]
async fn eval_claim_expr_positive_offset_applied_to_year() {
    // start claim(P569).year +1: 誕生年 + 1 = span start になる
    let src = r#"
        timeline "Test" { unit year; range 0..2000; }
        lane "People" as people { kind custom; order 1; }

        import wikidata as wd {
            entity Q1 as person;
        }

        map wd.person to span {
            lane people;
            start claim(P571).year +1;
            end claim(P576).year -5;
            label label@ja;
        }
    "#;

    let file = tdsl_parser::parse(src).unwrap();

    // P571=100, P576=220 の entity を作る
    let mut labels = HashMap::new();
    labels.insert(
        "ja".to_string(),
        LabelValue {
            language: "ja".to_string(),
            value: "テスト人物".to_string(),
        },
    );
    let mut claims = HashMap::new();
    claims.insert("P571".to_string(), vec![make_time_statement("P571", 100)]);
    claims.insert("P576".to_string(), vec![make_time_statement("P576", 220)]);
    let entity = WikidataEntity {
        id: "Q1".to_string(),
        labels,
        claims,
    };
    let mut entities = HashMap::new();
    entities.insert("Q1".to_string(), entity);
    let client = MockWikidataClient {
        entities,
        query_results: vec![],
    };

    let ir = lower::lower_with_wikidata(&file, &client).await.unwrap();
    assert_eq!(ir.items.len(), 1);
    match &ir.items[0] {
        ir::Item::Span { start, end, .. } => {
            assert_eq!(*start, 101); // 100 + 1
            assert_eq!(*end, 215); // 220 - 5
        }
        _ => panic!("expected Span"),
    }
}

#[tokio::test]
async fn eval_claim_expr_negative_offset_applied_to_year() {
    // start claim(P571).year -30: 30年前
    let src = r#"
        timeline "Test" { unit year; range -100..2000; }
        lane "People" as people { kind custom; order 1; }

        import wikidata as wd {
            entity Q1 as person;
        }

        map wd.person to event {
            lane people;
            time claim(P571).year -30;
            label label@ja;
        }
    "#;

    let file = tdsl_parser::parse(src).unwrap();

    let mut labels = HashMap::new();
    labels.insert(
        "ja".to_string(),
        LabelValue {
            language: "ja".to_string(),
            value: "test".to_string(),
        },
    );
    let mut claims = HashMap::new();
    claims.insert("P571".to_string(), vec![make_time_statement("P571", 200)]);
    let entity = WikidataEntity {
        id: "Q1".to_string(),
        labels,
        claims,
    };
    let mut entities = HashMap::new();
    entities.insert("Q1".to_string(), entity);
    let client = MockWikidataClient {
        entities,
        query_results: vec![],
    };

    let ir = lower::lower_with_wikidata(&file, &client).await.unwrap();
    assert_eq!(ir.items.len(), 1);
    match &ir.items[0] {
        ir::Item::Event { time, .. } => {
            assert_eq!(*time, 170); // 200 - 30
        }
        _ => panic!("expected Event"),
    }
}

#[tokio::test]
async fn eval_claim_expr_zero_offset_is_noop() {
    // オフセット 0 はオフセットなしと同じ結果
    let src = r#"
        timeline "Test" { unit year; range -500..1000; }
        lane "Dynasty" as dynasty { kind dynasty; order 1; }

        import wikidata as wd {
            entity Q7209 as han;
        }

        map wd.han to span {
            lane dynasty;
            start claim(P571).year +0;
            end claim(P576).year +0;
            label label@ja;
        }
    "#;

    let file = tdsl_parser::parse(src).unwrap();
    let mut entities = HashMap::new();
    entities.insert("Q7209".to_string(), make_entity("Q7209", "漢", -206, 220));
    let client = MockWikidataClient {
        entities,
        query_results: vec![],
    };

    let ir = lower::lower_with_wikidata(&file, &client).await.unwrap();
    assert_eq!(ir.items.len(), 1);
    match &ir.items[0] {
        ir::Item::Span { start, end, .. } => {
            assert_eq!(*start, -206);
            assert_eq!(*end, 220);
        }
        _ => panic!("expected Span"),
    }
}

#[tokio::test]
async fn unknown_lane_stops_before_wikidata_fetch() {
    // 未宣言 lane があるとき、Wikidata フェッチ前に early exit して UnknownLane を返す。
    // MockWikidataClient は空（Q99999 不在）なので、pass3 が実行されると
    // LoweringError::Wikidata(NotFound) が追加される。
    // early exit が正しく機能すれば Wikidata エラーは含まれない。
    let src = r#"
        timeline "Test" { unit year; range 0..2000; }
        lane "A" as a { kind dynasty; }

        span nonexistent_lane 100..200 "Foo" {};

        import wikidata as wd {
            entity Q99999 as some_entity;
        }

        map wd.some_entity to span {
            lane a;
            start claim(P571).year;
            end claim(P576).year;
            label label@ja;
        }
    "#;

    let file = tdsl_parser::parse(src).unwrap();
    let client = MockWikidataClient {
        entities: HashMap::new(),
        query_results: vec![],
    };

    let result = lower::lower_with_wikidata(&file, &client).await;
    assert!(result.is_err());
    let errors = result.unwrap_err();
    assert!(
        errors
            .iter()
            .any(|e| matches!(&e.error, error::LoweringError::UnknownLane(_))),
        "UnknownLane エラーが含まれていること"
    );
    assert!(
        !errors
            .iter()
            .any(|e| matches!(&e.error, error::LoweringError::Wikidata(_))),
        "Wikidata フェッチは UnknownLane エラー検出後は実行されないこと"
    );
}

#[tokio::test]
async fn lower_with_wikidata_warns_when_required_field_unresolved() {
    // エンティティに P571/P576 が無いため start/end が解決できず、
    // span は 1 件も生成されないが、エラーではなく warning として報告される。
    let src = r#"
        timeline "T" { unit year; range -500..1000; }
        lane "Dynasty" as dynasty { kind dynasty; order 1; }

        import wikidata as wd {
            entity Q7209 as han_dynasty;
        }

        map wd.han_dynasty to span {
            lane dynasty;
            start claim(P571).year;
            end claim(P576).year;
            label label@ja ?? label@en;
        }
    "#;

    let file = tdsl_parser::parse(src).unwrap();

    // 時刻 claim を持たないエンティティ（label のみ）。
    let mut labels = HashMap::new();
    labels.insert(
        "ja".to_string(),
        LabelValue {
            language: "ja".to_string(),
            value: "漢".to_string(),
        },
    );
    let entity = WikidataEntity {
        id: "Q7209".to_string(),
        labels,
        claims: HashMap::new(),
    };
    let mut entities = HashMap::new();
    entities.insert("Q7209".to_string(), entity);
    let client = MockWikidataClient {
        entities,
        query_results: vec![],
    };

    let (ir, warnings) = lower::lower_with_wikidata_and_diagnostics(&file, &client, None)
        .await
        .unwrap();

    assert_eq!(
        ir.items.len(),
        0,
        "必須フィールド未解決でアイテムは生成されない"
    );
    assert!(
        warnings
            .iter()
            .any(|w| w.contains("Q7209") && w.contains("span")),
        "未解決を示す warning が報告されること: {warnings:?}"
    );
}

/// #613 (ADR 0003 D5) end-to-end: Wikidata の time precision 14（秒）が
/// claim(...).second 経由で最終 IR の `time_second` まで伝播することを確認する。
/// Wikidata は offset を提供しないため `time_offset_minutes` は常に `None`（D5）。
#[tokio::test]
async fn lower_with_wikidata_precision_14_second_propagates_to_ir_time_second() {
    let src = r#"
        timeline "T" { unit year; range -500..1000; }
        lane "Dynasty" as dynasty { kind dynasty; order 1; }

        import wikidata as wd {
            entity Q1 as launch;
        }

        map wd.launch to event {
            lane dynasty;
            time claim(P571).second;
            label label@ja ?? label@en;
        }
    "#;
    let file = tdsl_parser::parse(src).unwrap();

    let mut labels = HashMap::new();
    labels.insert(
        "ja".to_string(),
        LabelValue {
            language: "ja".to_string(),
            value: "発射".to_string(),
        },
    );
    let mut claims = HashMap::new();
    claims.insert(
        "P571".to_string(),
        vec![Statement {
            mainsnak: Snak {
                snaktype: "value".to_string(),
                property: "P571".to_string(),
                datavalue: Some(DataValue::Time {
                    value: TimeValue {
                        time: "+2024-01-01T10:00:42Z".to_string(),
                        precision: 14,
                        calendarmodel: "http://www.wikidata.org/entity/Q1985727".to_string(),
                    },
                }),
            },
            rank: "normal".to_string(),
            qualifiers: HashMap::new(),
        }],
    );
    let entity = WikidataEntity {
        id: "Q1".to_string(),
        labels,
        claims,
    };
    let mut entities = HashMap::new();
    entities.insert("Q1".to_string(), entity);
    let client = MockWikidataClient {
        entities,
        query_results: vec![],
    };

    let ir = lower::lower_with_wikidata(&file, &client).await.unwrap();
    assert_eq!(ir.items.len(), 1);
    match &ir.items[0] {
        ir::Item::Event {
            time_second,
            time_offset_minutes,
            ..
        } => {
            assert_eq!(
                *time_second,
                Some(42),
                "precision=14 の秒が IR に伝播されるべき"
            );
            assert_eq!(
                *time_offset_minutes, None,
                "Wikidata は offset を提供しないため常に None (ADR 0003 D5)"
            );
        }
        other => panic!("expected event, got: {other:?}"),
    }
}

/// A `.second` accessor must not invent a second for lower-precision Wikidata values.
/// It remains unresolved and evaluates the explicit `??` fallback instead.
#[tokio::test]
async fn lower_with_wikidata_second_accessor_uses_fallback_below_precision_14() {
    let src = r#"
        timeline "T" { unit year; range 1900..2100; }
        lane "Launch" as launch { kind event; order 1; }

        import wikidata as wd {
            entity Q1 as launch;
        }

        map wd.launch to event {
            lane launch;
            time claim(P571).second ?? 2000;
            label label@en;
        }
    "#;
    let file = tdsl_parser::parse(src).unwrap();

    let mut labels = HashMap::new();
    labels.insert(
        "en".to_string(),
        LabelValue {
            language: "en".to_string(),
            value: "Launch".to_string(),
        },
    );
    let mut claims = HashMap::new();
    claims.insert(
        "P571".to_string(),
        vec![Statement {
            mainsnak: Snak {
                snaktype: "value".to_string(),
                property: "P571".to_string(),
                datavalue: Some(DataValue::Time {
                    value: TimeValue {
                        time: "+2024-01-01T10:00:00Z".to_string(),
                        precision: 13,
                        calendarmodel: "http://www.wikidata.org/entity/Q1985727".to_string(),
                    },
                }),
            },
            rank: "normal".to_string(),
            qualifiers: HashMap::new(),
        }],
    );
    let entity = WikidataEntity {
        id: "Q1".to_string(),
        labels,
        claims,
    };
    let mut entities = HashMap::new();
    entities.insert("Q1".to_string(), entity);
    let client = MockWikidataClient {
        entities,
        query_results: vec![],
    };

    let ir = lower::lower_with_wikidata(&file, &client).await.unwrap();
    assert_eq!(ir.items.len(), 1);
    match &ir.items[0] {
        ir::Item::Event {
            time, time_second, ..
        } => {
            assert_eq!(*time, 2000, "explicit fallback should be used");
            assert_eq!(*time_second, None, "fallback must not invent seconds");
        }
        other => panic!("expected event, got: {other:?}"),
    }
}

// ─── 複数 import × 複数 map（#763）──────────────────────────────────────

/// **import が 2 つ以上あるとき、片方の map 処理でもう片方が失われないこと。**
///
/// #763 で `apply_map_to_entity` の借用衝突を `entity.clone()` ではなく
/// `mem::take` で解消したが、実装中に**外側の表を一時値のまま `.remove()` して
/// 残りの import を捨てる**バグを一度作った。既存テストは import が 1 つの
/// ケースしか無く、これを検出できなかった。
#[tokio::test]
async fn multiple_imports_survive_mapping_each_other() {
    let src = r#"
        timeline "T" { unit year; range -500..1000; }
        lane "L" as l { kind custom; order 1; }

        import Q7183 as first { entity Q7183 as qin; }
        import Q7209 as second { entity Q7209 as han; }

        map first.qin to span {
            lane l;
            start claim(P571).year;
            end claim(P576).year;
            label label@ja;
        }

        map second.han to span {
            lane l;
            start claim(P571).year;
            end claim(P576).year;
            label label@ja;
        }
    "#;

    let file = tdsl_parser::parse(src).unwrap();

    let mut entities = HashMap::new();
    entities.insert("Q7183".to_string(), make_entity("Q7183", "秦", -221, -206));
    entities.insert("Q7209".to_string(), make_entity("Q7209", "漢", -206, 220));
    let client = MockWikidataClient {
        entities,
        query_results: vec![],
    };

    let ir = lower::lower_with_wikidata(&file, &client).await.unwrap();

    let labels: Vec<&str> = ir
        .items
        .iter()
        .map(|item| match item {
            ir::Item::Span { label, .. } => label.as_str(),
            _ => panic!("expected span"),
        })
        .collect();
    assert!(
        labels.contains(&"秦"),
        "1 つ目の import が失われた: {labels:?}"
    );
    assert!(
        labels.contains(&"漢"),
        "2 つ目の import が失われた: {labels:?}"
    );
    assert_eq!(ir.items.len(), 2, "got: {labels:?}");
}

// ─── 取得言語（#1261）───────────────────────────────────────────────────

/// `get_entity` に渡された言語一覧を記録する mock。
struct LangRecordingClient {
    inner: MockWikidataClient,
    calls: std::sync::Mutex<Vec<Vec<String>>>,
}

#[async_trait::async_trait]
impl tdsl_wikidata::WikidataClient for LangRecordingClient {
    async fn get_entity(
        &self,
        qid: &str,
        langs: &[&str],
    ) -> Result<WikidataEntity, tdsl_wikidata::WikidataError> {
        self.calls
            .lock()
            .unwrap()
            .push(langs.iter().map(|l| l.to_string()).collect());
        self.inner.get_entity(qid, langs).await
    }

    async fn get_entity_by_sitelink(
        &self,
        site: &str,
        title: &str,
        langs: &[&str],
    ) -> Result<WikidataEntity, tdsl_wikidata::WikidataError> {
        self.inner.get_entity_by_sitelink(site, title, langs).await
    }

    async fn search_entities(
        &self,
        query: &str,
        lang: &str,
        limit: usize,
    ) -> Result<Vec<tdsl_wikidata::SearchResult>, tdsl_wikidata::WikidataError> {
        self.inner.search_entities(query, lang, limit).await
    }

    async fn sparql_query(&self, query: &str) -> Result<Vec<String>, tdsl_wikidata::WikidataError> {
        self.inner.sparql_query(query).await
    }
}

/// `entity` と `query` の両方を持つ import を lowering し、`get_entity` の言語一覧を返す。
async fn requested_langs(rest: &str) -> Vec<Vec<String>> {
    let src = format!(
        r#"
        timeline "T" {{ unit year; range -500..1000; }}
        lane "L" as l {{ kind custom; order 1; }}
        import wikidata as wd {{ entity Q7183 as qin; query "a" as q; }}
        {rest}
    "#
    );
    let file = tdsl_parser::parse(&src).unwrap();
    let mut entities = HashMap::new();
    entities.insert("Q7183".to_string(), make_entity("Q7183", "秦", -221, -206));
    entities.insert("Q7209".to_string(), make_entity("Q7209", "漢", -206, 220));
    let client = LangRecordingClient {
        inner: MockWikidataClient {
            entities,
            query_results: vec!["Q7209".to_string()],
        },
        calls: Default::default(),
    };
    lower::lower_with_wikidata(&file, &client).await.unwrap();
    client.calls.into_inner().unwrap()
}

#[tokio::test]
async fn import_requests_languages_referenced_by_map_template_and_filter() {
    let calls = requested_langs(
        r#"
        map wd.qin to span {
            lane l;
            filter !(label@de contains "x") && (label@ko startswith "y" || claim(P571).year < 0);
            start claim(P571).year;
            end claim(P576).year;
            label label@fr ?? label@en;
        }
        template "T" as t to span {
            lane l;
            start claim(P571).year;
            end claim(P576).year;
            label label@zh ?? label@fr;
        }
        apply t to wd {}
        "#,
    )
    .await;

    let expected = ["ja", "en", "de", "fr", "ko", "zh"].map(String::from);
    assert_eq!(calls, [expected.to_vec(), expected.to_vec()]);
}

/// ja / en だけを使うファイルは、キャッシュキーになる言語一覧が変わらない。
#[tokio::test]
async fn import_languages_stay_ja_en_without_other_references() {
    let calls = requested_langs(
        r#"
        map wd.qin to span {
            lane l;
            filter label@en contains "x" || claim(P571).year < 0;
            start claim(P571).year;
            end claim(P576).year;
            label label@ja ?? label@en;
        }
        "#,
    )
    .await;

    let expected = ["ja", "en"].map(String::from);
    assert_eq!(calls, [expected.to_vec(), expected.to_vec()]);
}

/// `import wikidata as wd { <body> }` を lowering し、衝突した参照名を返す。
async fn colliding_names(body: &str, query_results: &[&str]) -> Vec<String> {
    let src = format!(
        r#"
        timeline "T" {{ unit year; range -500..1000; }}
        lane "Dynasty" as dynasty {{ kind dynasty; order 1; }}
        import wikidata as wd {{ {body} }}
    "#
    );
    let file = tdsl_parser::parse(&src).unwrap();
    let mut entities = HashMap::new();
    entities.insert("Q7183".to_string(), make_entity("Q7183", "秦", -221, -206));
    entities.insert("Q7209".to_string(), make_entity("Q7209", "漢", -206, 220));
    let client = MockWikidataClient {
        entities,
        query_results: query_results.iter().map(|q| q.to_string()).collect(),
    };

    match lower::lower_with_wikidata(&file, &client).await {
        Ok(_) => Vec::new(),
        Err(errs) => errs
            .into_iter()
            .map(|e| {
                assert!(e.span.is_some(), "位置が無い: {e:?}");
                match e.error {
                    error::LoweringError::DuplicateImportItemName { import, name } => {
                        assert_eq!(import, "wd");
                        name
                    }
                    other => panic!("unexpected error: {other:?}"),
                }
            })
            .collect(),
    }
}

/// #1106: 同一 import 内の別名衝突は、後勝ちや entity 優先にせずエラーにする。
#[tokio::test]
async fn duplicate_reference_names_within_one_import_are_rejected() {
    // entity 同士
    assert_eq!(
        colliding_names("entity Q7183 as x; entity Q7209 as x;", &[]).await,
        ["x"]
    );
    // query 同士
    assert_eq!(
        colliding_names(r#"query "a" as x; query "b" as x;"#, &["Q7183"]).await,
        ["x"]
    );
    // entity と query（宣言順によらない）
    assert_eq!(
        colliding_names(r#"entity Q7183 as x; query "a" as x;"#, &["Q7209"]).await,
        ["x"]
    );
    assert_eq!(
        colliding_names(r#"query "a" as x; entity Q7183 as x;"#, &["Q7209"]).await,
        ["x"]
    );
    // 明示名と自動名（小文字 QID / query_N）
    assert_eq!(
        colliding_names("entity Q7183; entity Q7209 as q7183;", &[]).await,
        ["q7183"]
    );
    assert_eq!(
        colliding_names(r#"entity Q7183 as query_0; query "a";"#, &["Q7209"]).await,
        ["query_0"]
    );
    // query 結果の自動名と明示名
    assert_eq!(
        colliding_names(r#"entity Q7183 as q7209; query "a" as x;"#, &["Q7209"]).await,
        ["q7209"]
    );
    assert_eq!(
        colliding_names(r#"query "a" as q7209;"#, &["Q7209"]).await,
        ["q7209"]
    );
}

/// 同じ実体を entity と query の両方で取り込むのは衝突ではない。
#[tokio::test]
async fn query_result_matching_an_entity_of_the_same_qid_is_allowed() {
    assert!(
        colliding_names(r#"entity Q7209; query "a" as x;"#, &["Q7209"])
            .await
            .is_empty()
    );
}

/// #1305: DSL の `policy field_priority` で指定した `time` が lowering まで届き、
/// 時点と `end_open` を片方の出典からまとめて取る。
#[tokio::test]
async fn field_priority_time_selects_whole_points_through_lowering() {
    let mut entity = make_entity("Q1", "対象", 1868, 1912);
    for statement in entity.claims.values_mut().flatten() {
        if let Some(DataValue::Time { value }) = &mut statement.mainsnak.datavalue {
            value.time = value.time.replace("-01-01T", "-10-23T");
            value.precision = 11;
        }
    }
    let client = MockWikidataClient {
        entities: HashMap::from([("Q1".to_string(), entity)]),
        query_results: vec![],
    };
    let source = |strategy: &str| {
        format!(
            r#"
            timeline "T" {{ unit year; range 1800..2100; }}
            lane "L" as l {{ kind custom; order 1; }}
            span l 1900..now "手書き" {{ id "span:q1:1868"; }};
            event l 1900-05-05 "手書き" {{ id "event:q1:1868"; }};
            event_range l 1900-05-05..2000-06-06 "手書き" {{ id "event_range:q1:1868"; }};
            import wikidata as wd {{
                policy field_priority {{ time: {strategy}; }}
                entity Q1 as d;
            }}
            map wd.d to span {{
                lane l;
                start claim(P571).day;
                end claim(P576).day;
                label label@ja;
            }}
            map wd.d to event {{ lane l; time claim(P571).day; label label@ja; }}
            map wd.d to event_range {{
                lane l;
                start claim(P571).day;
                end claim(P576).day;
                label label@ja;
            }}
        "#
        )
    };
    let times = |ir: &crate::ir::TimelineIr| -> Vec<serde_json::Value> {
        ir.items
            .iter()
            .map(|item| {
                let mut value = serde_json::to_value(item).unwrap();
                value.as_object_mut().unwrap().retain(|key, _| {
                    key.starts_with("start") || key.starts_with("end") || key.starts_with("time")
                });
                value
            })
            .collect()
    };

    let imported_range = serde_json::json!({
        "start": 1868, "start_month": 10, "start_day": 23,
        "end": 1912, "end_month": 10, "end_day": 23,
    });
    let imported = vec![
        imported_range.clone(),
        serde_json::json!({ "time": 1868, "time_month": 10, "time_day": 23 }),
        imported_range,
    ];

    for strategy in ["manual", "wikidata", "merge"] {
        let file = tdsl_parser::parse(&source(strategy)).unwrap();
        let ir = lower::lower_with_wikidata(&file, &client).await.unwrap();
        let expected = match strategy {
            // 手書きだけを lowering した結果と一致する。
            "manual" => times(&lower::lower_static(&file).unwrap()),
            _ => imported.clone(),
        };
        assert_eq!(times(&ir), expected, "strategy {strategy}");
    }
}

/// 参照名は import ブロックごとに独立している。
#[tokio::test]
async fn same_reference_name_in_different_imports_is_allowed() {
    let src = r#"
        timeline "T" { unit year; range -500..1000; }
        lane "Dynasty" as dynasty { kind dynasty; order 1; }
        import wikidata as a { entity Q7183 as x; }
        import wikidata as b { entity Q7209 as x; }
    "#;
    let file = tdsl_parser::parse(src).unwrap();
    let mut entities = HashMap::new();
    entities.insert("Q7183".to_string(), make_entity("Q7183", "秦", -221, -206));
    entities.insert("Q7209".to_string(), make_entity("Q7209", "漢", -206, 220));
    let client = MockWikidataClient {
        entities,
        query_results: vec![],
    };

    lower::lower_with_wikidata(&file, &client).await.unwrap();
}

/// #1307: 年より粗い精度の値を採用したら警告し、項目は生成する。
/// 通常の claim・expand の qualifier・`??` で選ばれた後続候補を確かめる。
#[tokio::test]
async fn coarse_wikidata_precision_is_warned() {
    for (precision, name) in [
        (6, Some("millennium or coarser")),
        (7, Some("century")),
        (8, Some("decade")),
        (9, None),
        (11, None),
    ] {
        let snak = |property: &str| Snak {
            snaktype: "value".to_string(),
            property: property.to_string(),
            datavalue: Some(DataValue::Time {
                value: TimeValue {
                    time: "+1900-01-01T00:00:00Z".to_string(),
                    precision,
                    calendarmodel: String::new(),
                },
            }),
        };
        let mut entity = make_entity("Q1", "x", 1868, 1869);
        entity.claims.insert(
            "P39".to_string(),
            vec![Statement {
                mainsnak: snak("P39"),
                rank: "normal".to_string(),
                qualifiers: HashMap::from([("P580".to_string(), vec![snak("P580")])]),
            }],
        );
        let client = MockWikidataClient {
            entities: HashMap::from([("Q1".to_string(), entity)]),
            query_results: vec![],
        };
        let src = r#"
            timeline "T" { unit year; range 1800..2000; }
            lane "L" as l { kind custom; order 1; }
            import wikidata as wd { entity Q1 as x; }
            map wd.x to event { lane l; time claim(P999).year ?? claim(P39).year; label label@ja; }
            map wd.x to span {
                lane l;
                expand claim(P39);
                start claim(P39).qualifier(P580).year;
                end 1950;
                label label@ja;
            }
        "#;

        let file = tdsl_parser::parse(src).unwrap();
        let (ir, warnings) = lower::lower_with_wikidata_and_diagnostics(&file, &client, None)
            .await
            .unwrap();

        assert_eq!(ir.items.len(), 2, "precision {precision}");
        let expected = name.map_or_else(Vec::new, |name| {
            vec![
                format!(
                    "Mapped entity Q1 `time`: P39 has only {name} precision; the imported year is approximate"
                ),
                format!(
                    "Mapped entity Q1 (P39#0) `start`: P39 qualifier P580 has only {name} precision; the imported year is approximate"
                ),
            ]
        });
        assert_eq!(warnings, expected, "precision {precision}");
    }
}

/// #1306: accessor は指定精度で切り詰め、元データのより細かい値を IR に入れない。
#[tokio::test]
async fn claim_accessor_truncates_to_requested_precision() {
    for (accessor, expected) in [
        ("month", [Some(10), None, None, None, None]),
        ("day", [Some(10), Some(23), None, None, None]),
        ("hour", [Some(10), Some(23), Some(14), None, None]),
        ("minute", [Some(10), Some(23), Some(14), Some(35), None]),
    ] {
        let src = format!(
            r#"
            timeline "T" {{ unit year; range 1800..1900; }}
            lane "L" as l {{ kind custom; order 1; }}
            import wikidata as wd {{ entity Q1 as x; }}
            map wd.x to event {{ lane l; time claim(P571).{accessor}; label label@ja; }}
        "#
        );
        let file = tdsl_parser::parse(&src).unwrap();
        let mut entity = make_entity("Q1", "x", 1868, 1869);
        entity.claims.insert(
            "P571".to_string(),
            vec![Statement {
                mainsnak: Snak {
                    snaktype: "value".to_string(),
                    property: "P571".to_string(),
                    datavalue: Some(DataValue::Time {
                        value: TimeValue {
                            time: "+1868-10-23T14:35:42Z".to_string(),
                            precision: 14,
                            calendarmodel: String::new(),
                        },
                    }),
                },
                rank: "normal".to_string(),
                qualifiers: HashMap::new(),
            }],
        );
        let client = MockWikidataClient {
            entities: HashMap::from([("Q1".to_string(), entity)]),
            query_results: vec![],
        };

        let ir = lower::lower_with_wikidata(&file, &client).await.unwrap();
        let [
            ir::Item::Event {
                time_month,
                time_day,
                time_hour,
                time_minute,
                time_second,
                ..
            },
        ] = ir.items.as_slice()
        else {
            panic!("expected one event, got: {:?}", ir.items);
        };
        let actual = [
            *time_month,
            *time_day,
            *time_hour,
            *time_minute,
            *time_second,
        ];
        assert_eq!(actual, expected, "accessor: {accessor}");
    }
}
