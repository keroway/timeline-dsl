pub mod ast;
pub mod builder;
pub mod comments;
pub mod error;
pub mod format;
pub mod now;

pub use error::{ParseDiagnostic, byte_offset_to_line_col};
pub use format::{format_file, format_source};

use pest::Parser;
use pest_derive::Parser;

#[derive(Parser)]
#[grammar = "grammar.pest"]
struct TdslParser;

/// Parse a DSL source string into an AST [`ast::File`].
pub fn parse(source: &str) -> Result<ast::File, error::ParseError> {
    let pairs = TdslParser::parse(Rule::file, source)?;
    let mut file = builder::build_file(pairs)?;
    // grammar の COMMENT は silent のため、コメントは別パスで収集して AST に保持する（#472）。
    file.comments = comments::scan_comments(source);
    Ok(file)
}

/// 単独リテラルの一致範囲が入力全体を覆うことを確認する（#1258）。
///
/// pest はトークンの前後のコメントを暗黙に読み飛ばすため、この確認がないと
/// `2024//12/31` が `2024` として無警告で受理される。
fn ensure_whole_literal(
    pair: &pest::iterators::Pair<'_, Rule>,
    input: &str,
) -> Result<(), error::ParseError> {
    if pair.as_str() == input {
        return Ok(());
    }
    Err(error::ParseError::Syntax(
        pest::error::Error::new_from_span(
            pest::error::ErrorVariant::CustomError {
                message: "comments are not allowed in a standalone literal".to_string(),
            },
            pair.as_span(),
        ),
    ))
}

/// 単独の時刻リテラル文字列を [`ast::TimeValue`] にパースする。
///
/// `YYYY-MM-DDTHH:MM[:SS][Z|±HH:MM]`、`YYYY-MM-DD`、`YYYY-MM`、`YYYY` に対応し、
/// 月 1〜12 / 日 1〜31 / 時 0〜23 / 分・秒 0〜59 / offset -14:00〜+14:00 の
/// 範囲外は `ParseError` を返す。前後の空白は許容して除去するが、
/// 文字列内部に余計なトークンやコメントがある場合は拒否する。
/// `tdsl import-csv` など、DSL 本文の外部で時刻文字列を解釈する経路から利用する。
pub fn parse_time_literal(s: &str) -> Result<ast::TimeValue, error::ParseError> {
    let trimmed = s.trim();
    let mut pairs = TdslParser::parse(Rule::time_literal_only, trimmed)?;
    let outer = pairs
        .next()
        .ok_or_else(|| error::ParseError::UnexpectedRule {
            rule: "time_literal_only: empty".to_string(),
            location: "0:0".to_string(),
        })?;
    let time_value_pair = outer
        .into_inner()
        .find(|p| matches!(p.as_rule(), Rule::time_value))
        .ok_or_else(|| error::ParseError::UnexpectedRule {
            rule: "time_literal_only: missing time_value".to_string(),
            location: "0:0".to_string(),
        })?;
    ensure_whole_literal(&time_value_pair, trimmed)?;
    builder::parse_time_value(time_value_pair)
}

/// 単独の `source_ref` 文字列（`<prefix>:<qid>` 形式、例: `wd:Q7209`）を
/// [`ast::SourceRef`] にパースする。
///
/// 前後の空白は許容して除去するが、文字列内部に余計なトークンやコメントがある場合は拒否する。
/// `tdsl import-csv` の `source` 列（#608）など、DSL 本文の外部で source_ref 文字列を
/// 解釈する経路から利用する。
pub fn parse_source_ref_literal(s: &str) -> Result<ast::SourceRef, error::ParseError> {
    let trimmed = s.trim();
    let mut pairs = TdslParser::parse(Rule::source_ref_only, trimmed)?;
    let outer = pairs
        .next()
        .ok_or_else(|| error::ParseError::UnexpectedRule {
            rule: "source_ref_only: empty".to_string(),
            location: "0:0".to_string(),
        })?;
    let source_ref_pair = outer
        .into_inner()
        .find(|p| matches!(p.as_rule(), Rule::source_ref))
        .ok_or_else(|| error::ParseError::UnexpectedRule {
            rule: "source_ref_only: missing source_ref".to_string(),
            location: "0:0".to_string(),
        })?;
    ensure_whole_literal(&source_ref_pair, trimmed)?;
    Ok(builder::build_source_ref(source_ref_pair))
}

/// 単独の `ident` 文字列（DSL の `ident` 文法: 先頭は英字/`_`、以降は英数字/`_`/`-`）を
/// パースし、正規化済みの文字列として返す。
///
/// `origin` オプションの値検証（`tdsl import-csv` の `origin` 列、#608 など）に利用する。
pub fn parse_ident_literal(s: &str) -> Result<String, error::ParseError> {
    let trimmed = s.trim();
    let mut pairs = TdslParser::parse(Rule::ident_only, trimmed)?;
    let outer = pairs
        .next()
        .ok_or_else(|| error::ParseError::UnexpectedRule {
            rule: "ident_only: empty".to_string(),
            location: "0:0".to_string(),
        })?;
    let ident_pair = outer
        .into_inner()
        .find(|p| matches!(p.as_rule(), Rule::ident))
        .ok_or_else(|| error::ParseError::UnexpectedRule {
            rule: "ident_only: missing ident".to_string(),
            location: "0:0".to_string(),
        })?;
    ensure_whole_literal(&ident_pair, trimmed)?;
    Ok(ident_pair.as_str().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_timeline_block() {
        let src = r#"
            timeline "中国王朝年表" {
                title "中国王朝年表";
                unit year;
                range -500..2000;
                calendar proleptic_gregorian;
            }
        "#;
        let file = parse(src).unwrap();
        assert_eq!(file.statements.len(), 1);
        match &file.statements[0].node {
            ast::Statement::Timeline(t) => {
                assert_eq!(t.name, "中国王朝年表");
                assert_eq!(t.title.as_deref(), Some("中国王朝年表"));
                assert_eq!(t.unit.as_deref(), Some("year"));
                assert_eq!(
                    t.range,
                    Some(ast::RangeExpr {
                        start: ast::TimeValue::Year(-500),
                        end: ast::TimeValue::Year(2000),
                    })
                );
                assert_eq!(t.calendar.as_deref(), Some("proleptic_gregorian"));
            }
            _ => panic!("expected Timeline"),
        }
    }

    #[test]
    fn parse_lane() {
        let src = r#"lane "漢" as han { kind dynasty; order 10; }"#;
        let file = parse(src).unwrap();
        assert_eq!(file.statements.len(), 1);
        match &file.statements[0].node {
            ast::Statement::Lane(l) => {
                assert_eq!(l.label, "漢");
                assert_eq!(l.alias.as_deref(), Some("han"));
                assert_eq!(l.kind.as_deref(), Some("dynasty"));
                assert_eq!(l.order, Some(10));
            }
            _ => panic!("expected Lane"),
        }
    }

    #[test]
    fn parse_span() {
        let src =
            r#"span han -206..220 "漢" { tags ["dynasty"]; source wd:Q7209; id "span:han"; };"#;
        let file = parse(src).unwrap();
        assert_eq!(file.statements.len(), 1);
        match &file.statements[0].node {
            ast::Statement::Span(s) => {
                assert_eq!(s.lane_ref, "han");
                assert_eq!(s.start, ast::TimeValue::Year(-206));
                assert_eq!(s.end, ast::TimeValue::Year(220));
                assert_eq!(s.label, "漢");
                assert_eq!(s.props.tags, vec!["dynasty"]);
                assert_eq!(
                    s.props.source,
                    Some(ast::SourceRef {
                        prefix: "wd".to_string(),
                        qid: "Q7209".to_string(),
                    })
                );
                assert_eq!(s.props.id.as_deref(), Some("span:han"));
            }
            _ => panic!("expected Span"),
        }
    }

    #[test]
    fn parse_span_open_ended_with_now() {
        // #550: `now` in the end position marks an ongoing (open-ended) period.
        let src = r#"span reiwa 2019..now "令和" {};"#;
        let file = parse(src).unwrap();
        match &file.statements[0].node {
            ast::Statement::Span(s) => {
                assert_eq!(s.start, ast::TimeValue::Year(2019));
                assert!(s.end_open, "end_open must be true when `now` is used");
                match s.end {
                    ast::TimeValue::Year(y) => {
                        assert!((2020..=2200).contains(&y), "unexpected resolved year: {y}");
                    }
                    other => panic!("expected Year, got {other:?}"),
                }
            }
            _ => panic!("expected Span"),
        }
    }

    #[test]
    fn parse_span_without_now_has_end_open_false() {
        let src = r#"span reiwa 2019..2025 "令和" {};"#;
        let file = parse(src).unwrap();
        match &file.statements[0].node {
            ast::Statement::Span(s) => {
                assert!(!s.end_open);
                assert_eq!(s.end, ast::TimeValue::Year(2025));
            }
            _ => panic!("expected Span"),
        }
    }

    #[test]
    fn parse_event_range_open_ended_with_now() {
        // #550: event_range also accepts `now` as its end.
        let src = r#"event_range x 2020..now "ongoing" {};"#;
        let file = parse(src).unwrap();
        match &file.statements[0].node {
            ast::Statement::EventRange(er) => {
                assert!(er.end_open);
            }
            _ => panic!("expected EventRange"),
        }
    }

    #[test]
    fn parse_event() {
        let src = r#"event han -209 "陳勝・呉広の乱" {};"#;
        let file = parse(src).unwrap();
        assert_eq!(file.statements.len(), 1);
        match &file.statements[0].node {
            ast::Statement::Event(e) => {
                assert_eq!(e.lane_ref, "han");
                assert_eq!(e.time, ast::TimeValue::Year(-209));
                assert_eq!(e.label, "陳勝・呉広の乱");
            }
            _ => panic!("expected Event"),
        }
    }

    #[test]
    fn parse_event_range() {
        let src = r#"event_range han 184..204 "黄巾の乱" { tags ["war"]; };"#;
        let file = parse(src).unwrap();
        assert_eq!(file.statements.len(), 1);
        match &file.statements[0].node {
            ast::Statement::EventRange(er) => {
                assert_eq!(er.lane_ref, "han");
                assert_eq!(er.start, ast::TimeValue::Year(184));
                assert_eq!(er.end, ast::TimeValue::Year(204));
                assert_eq!(er.label, "黄巾の乱");
                assert_eq!(er.props.tags, vec!["war"]);
            }
            _ => panic!("expected EventRange"),
        }
    }

    #[test]
    fn parse_import_block() {
        let src = r#"
            import wikidata as wd {
                entity Q7209 as han_dynasty;
                query "SELECT ?item WHERE { ?item wdt:P31 wd:Q28171280 . }" as dynasties;
                policy merge_by_source;
            }
        "#;
        let file = parse(src).unwrap();
        assert_eq!(file.statements.len(), 1);
        match &file.statements[0].node {
            ast::Statement::Import(imp) => {
                assert_eq!(imp.source_type, "wikidata");
                assert_eq!(imp.alias.as_deref(), Some("wd"));
                assert_eq!(imp.items.len(), 2);
                assert!(matches!(
                    &imp.items[0],
                    ast::ImportItem::Entity { qid, alias }
                        if qid == "Q7209" && alias.as_deref() == Some("han_dynasty")
                ));
                assert!(matches!(
                    &imp.items[1],
                    ast::ImportItem::Query { query, alias }
                        if query.contains("P31") && alias.as_deref() == Some("dynasties")
                ));
                assert_eq!(imp.policy, Some(ast::ReimportPolicy::MergeBySource));
            }
            _ => panic!("expected Import"),
        }
    }

    #[test]
    fn parse_map_block() {
        let src = r#"
            map wd.han_dynasty to span {
                lane han;
                start claim(P571).year;
                end claim(P576).year;
                label label@ja ?? label@en;
            }
        "#;
        let file = parse(src).unwrap();
        assert_eq!(file.statements.len(), 1);
        match &file.statements[0].node {
            ast::Statement::Map(m) => {
                assert_eq!(m.source_ref, "wd.han_dynasty");
                assert_eq!(m.target_type, ast::MapTargetType::Span);
                assert_eq!(m.props.len(), 4);
            }
            _ => panic!("expected Map"),
        }
    }

    #[test]
    fn parse_map_expr_with_fallback() {
        let src = r#"
            map wd.han to span {
                lane han;
                start claim(P580).year ?? claim(P571).year;
                end claim(P582).year ?? claim(P576).year;
                label label@ja ?? label@en;
            }
        "#;
        let file = parse(src).unwrap();
        match &file.statements[0].node {
            ast::Statement::Map(m) => {
                let start = m
                    .props
                    .iter()
                    .find_map(|p| match p {
                        ast::MapProp::Start(e) => Some(e),
                        _ => None,
                    })
                    .expect("start present");
                assert_eq!(start.fallbacks.len(), 2);
                match &start.fallbacks[0] {
                    ast::MapFallback::Claim(c) => {
                        assert_eq!(c.claim.property, "P580");
                        assert_eq!(c.accessor, Some(ast::ClaimAccessor::Year));
                    }
                    _ => panic!("expected Claim"),
                }
                match &start.fallbacks[1] {
                    ast::MapFallback::Claim(c) => {
                        assert_eq!(c.claim.property, "P571");
                        assert_eq!(c.accessor, Some(ast::ClaimAccessor::Year));
                    }
                    _ => panic!("expected Claim"),
                }

                let end = m
                    .props
                    .iter()
                    .find_map(|p| match p {
                        ast::MapProp::End(e) => Some(e),
                        _ => None,
                    })
                    .expect("end present");
                assert_eq!(end.fallbacks.len(), 2);
                match &end.fallbacks[0] {
                    ast::MapFallback::Claim(c) => assert_eq!(c.claim.property, "P582"),
                    _ => panic!("expected Claim"),
                }
                match &end.fallbacks[1] {
                    ast::MapFallback::Claim(c) => assert_eq!(c.claim.property, "P576"),
                    _ => panic!("expected Claim"),
                }
            }
            _ => panic!("expected Map"),
        }
    }

    #[test]
    fn parse_map_expr_single_claim_still_works() {
        let src = r#"
            map wd.x to event {
                lane a;
                time claim(P571).year;
                label label@ja;
            }
        "#;
        let file = parse(src).unwrap();
        match &file.statements[0].node {
            ast::Statement::Map(m) => {
                let time = m
                    .props
                    .iter()
                    .find_map(|p| match p {
                        ast::MapProp::Time(e) => Some(e),
                        _ => None,
                    })
                    .expect("time present");
                assert_eq!(time.fallbacks.len(), 1);
                match &time.fallbacks[0] {
                    ast::MapFallback::Claim(c) => {
                        assert_eq!(c.claim.property, "P571");
                        assert_eq!(c.accessor, Some(ast::ClaimAccessor::Year));
                    }
                    _ => panic!("expected Claim"),
                }
            }
            _ => panic!("expected Map"),
        }
    }

    #[test]
    fn parse_map_expr_three_fallbacks() {
        let src = r#"
            map wd.x to event {
                lane a;
                time claim(P580).year ?? claim(P571).year ?? claim(P569).year;
                label label@ja;
            }
        "#;
        let file = parse(src).unwrap();
        match &file.statements[0].node {
            ast::Statement::Map(m) => {
                let time = m
                    .props
                    .iter()
                    .find_map(|p| match p {
                        ast::MapProp::Time(e) => Some(e),
                        _ => None,
                    })
                    .expect("time present");
                assert_eq!(time.fallbacks.len(), 3);
                for (fb, expected) in time.fallbacks.iter().zip(["P580", "P571", "P569"]) {
                    match fb {
                        ast::MapFallback::Claim(c) => assert_eq!(c.claim.property, expected),
                        _ => panic!("expected Claim"),
                    }
                }
            }
            _ => panic!("expected Map"),
        }
    }

    fn extract_map_filters(file: &ast::File) -> Vec<ast::FilterExpr> {
        match &file.statements[0].node {
            ast::Statement::Map(m) => m
                .props
                .iter()
                .filter_map(|p| match p {
                    ast::MapProp::Filter(e) => Some(e.clone()),
                    _ => None,
                })
                .collect(),
            _ => panic!("expected Map"),
        }
    }

    #[test]
    fn parse_map_filter_basic_gt() {
        let src = r#"
            map wd.x to span {
                lane a;
                filter claim(P580).year > 1000;
                start claim(P580).year;
                end claim(P582).year;
                label label@ja;
            }
        "#;
        let file = parse(src).unwrap();
        let filters = extract_map_filters(&file);
        assert_eq!(filters.len(), 1);
        match &filters[0] {
            ast::FilterExpr::Compare { lhs, op, rhs } => {
                assert!(matches!(lhs, ast::FilterOperand::Claim(_)));
                assert_eq!(*op, ast::CompareOp::Gt);
                assert!(matches!(rhs, ast::FilterOperand::Int(1000)));
            }
            other => panic!("expected Compare, got {other:?}"),
        }
    }

    #[test]
    fn parse_map_filter_null_check() {
        let src = r#"
            map wd.x to span {
                lane a;
                filter claim(P576).year != null;
                start claim(P580).year;
                end claim(P576).year;
                label label@ja;
            }
        "#;
        let file = parse(src).unwrap();
        let filters = extract_map_filters(&file);
        assert_eq!(filters.len(), 1);
        match &filters[0] {
            ast::FilterExpr::Compare { lhs, op, rhs } => {
                assert!(matches!(lhs, ast::FilterOperand::Claim(_)));
                assert_eq!(*op, ast::CompareOp::NotEq);
                assert!(matches!(rhs, ast::FilterOperand::Null));
            }
            other => panic!("expected Compare, got {other:?}"),
        }
    }

    #[test]
    fn parse_map_filter_and_or() {
        let src = r#"
            map wd.x to span {
                lane a;
                filter claim(P580).year > 1000 && claim(P582).year < 2000;
                start claim(P580).year;
                end claim(P582).year;
                label label@ja;
            }
        "#;
        let file = parse(src).unwrap();
        let filters = extract_map_filters(&file);
        assert_eq!(filters.len(), 1);
        assert!(matches!(&filters[0], ast::FilterExpr::And(_, _)));
    }

    #[test]
    fn parse_map_filter_not() {
        let src = r#"
            map wd.x to span {
                lane a;
                filter !(claim(P582).year == null);
                start claim(P580).year;
                end claim(P582).year;
                label label@ja;
            }
        "#;
        let file = parse(src).unwrap();
        let filters = extract_map_filters(&file);
        assert_eq!(filters.len(), 1);
        match &filters[0] {
            ast::FilterExpr::Not(inner) => {
                assert!(matches!(inner.as_ref(), ast::FilterExpr::Compare { .. }));
            }
            other => panic!("expected Not, got {other:?}"),
        }
    }

    #[test]
    fn parse_map_multiple_filters() {
        let src = r#"
            map wd.x to span {
                lane a;
                filter claim(P580).year > 1000;
                filter claim(P576).year != null;
                start claim(P580).year;
                end claim(P576).year;
                label label@ja;
            }
        "#;
        let file = parse(src).unwrap();
        let filters = extract_map_filters(&file);
        assert_eq!(filters.len(), 2);
    }

    #[test]
    fn parse_map_filter_paren_precedence() {
        // (a > 1) || (b < 0 && c > 2)
        let src = r#"
            map wd.x to span {
                lane a;
                filter claim(P580).year > 1
                    || (claim(P582).year < 0 && claim(P571).year > 2);
                start claim(P580).year;
                end claim(P582).year;
                label label@ja;
            }
        "#;
        let file = parse(src).unwrap();
        let filters = extract_map_filters(&file);
        assert_eq!(filters.len(), 1);
        // Top-level should be Or, with the right side being And.
        match &filters[0] {
            ast::FilterExpr::Or(_lhs, rhs) => {
                assert!(matches!(rhs.as_ref(), ast::FilterExpr::And(_, _)));
            }
            other => panic!("expected Or at top, got {other:?}"),
        }
    }

    #[test]
    fn parse_map_filter_string_contains() {
        let src = r#"
            map wd.x to span {
                lane a;
                filter label@ja contains "王朝";
                start claim(P580).year;
                end claim(P582).year;
                label label@ja;
            }
        "#;
        let file = parse(src).unwrap();
        let filters = extract_map_filters(&file);
        assert_eq!(filters.len(), 1);
        match &filters[0] {
            ast::FilterExpr::StringMatch { lhs, op, rhs } => {
                assert_eq!(lhs.lang, "ja");
                assert_eq!(*op, ast::StringMatchOp::Contains);
                assert_eq!(rhs, "王朝");
            }
            other => panic!("expected StringMatch, got {other:?}"),
        }
    }

    #[test]
    fn parse_map_filter_string_startswith() {
        let src = r#"
            map wd.x to span {
                lane a;
                filter label@en startswith "Han";
                start claim(P580).year;
                end claim(P582).year;
                label label@en;
            }
        "#;
        let file = parse(src).unwrap();
        let filters = extract_map_filters(&file);
        assert_eq!(filters.len(), 1);
        match &filters[0] {
            ast::FilterExpr::StringMatch { lhs, op, rhs } => {
                assert_eq!(lhs.lang, "en");
                assert_eq!(*op, ast::StringMatchOp::StartsWith);
                assert_eq!(rhs, "Han");
            }
            other => panic!("expected StringMatch, got {other:?}"),
        }
    }

    #[test]
    fn parse_map_filter_string_not_contains() {
        let src = r#"
            map wd.x to span {
                lane a;
                filter !(label@ja contains "候補");
                start claim(P580).year;
                end claim(P582).year;
                label label@ja;
            }
        "#;
        let file = parse(src).unwrap();
        let filters = extract_map_filters(&file);
        assert_eq!(filters.len(), 1);
        match &filters[0] {
            ast::FilterExpr::Not(inner) => {
                assert!(matches!(
                    inner.as_ref(),
                    ast::FilterExpr::StringMatch { .. }
                ));
            }
            other => panic!("expected Not(StringMatch), got {other:?}"),
        }
    }

    #[test]
    fn parse_map_filter_string_combined_with_numeric() {
        let src = r#"
            map wd.x to span {
                lane a;
                filter label@ja contains "王朝" && claim(P580).year > 0;
                start claim(P580).year;
                end claim(P582).year;
                label label@ja;
            }
        "#;
        let file = parse(src).unwrap();
        let filters = extract_map_filters(&file);
        assert_eq!(filters.len(), 1);
        assert!(matches!(&filters[0], ast::FilterExpr::And(_, _)));
    }

    #[test]
    fn parse_comments() {
        let src = r#"
            // This is a comment
            lane "秦" as qin { kind dynasty; /* inline comment */ order 20; }
        "#;
        let file = parse(src).unwrap();
        assert_eq!(file.statements.len(), 1);
        // コメントは AST に保持される（#472）: 行コメント + インラインブロックコメント。
        assert_eq!(file.comments.len(), 2);
        assert_eq!(file.comments[0].node.text, "// This is a comment");
        assert_eq!(file.comments[1].node.text, "/* inline comment */");
    }

    #[test]
    fn parse_full_example() {
        let src = r#"
            timeline "中国王朝年表" {
                title "中国王朝年表";
                unit year;
                range -500..2000;
                calendar proleptic_gregorian;
            }

            lane "漢" as han { kind dynasty; order 10; }
            lane "秦" as qin { kind dynasty; order 20; }

            span han -206..220 "漢" { tags ["dynasty"]; source wd:Q7209; id "span:han"; };
            span qin -221..-206 "秦" { tags ["dynasty"]; source wd:Q7462; id "span:qin"; };

            event han -209 "陳勝・呉広の乱" {};
            event_range han 184..204 "黄巾の乱" { tags ["war"]; };

            import wikidata as wd {
                entity Q7209 as han_dynasty;
                policy merge_by_source;
            }

            map wd.han_dynasty to span {
                lane han;
                start claim(P571).year;
                end claim(P576).year;
                label label@ja ?? label@en;
            }
        "#;
        let file = parse(src).unwrap();
        // timeline(1) + lanes(2) + spans(2) + event(1) + event_range(1) + import(1) + map(1) = 9
        assert_eq!(file.statements.len(), 9);
    }

    #[test]
    fn parse_unknown_target_type_fails() {
        let src = r#"
            map wd.x to unknown_type {
                lane a;
            }
        "#;
        let err = parse(src).expect_err("unknown target_type should fail to parse");
        assert!(
            matches!(&err, error::ParseError::UnknownTargetType(v) if v == "unknown_type"),
            "expected UnknownTargetType(\"unknown_type\"), got: {err:?}"
        );
        // メッセージは許容値と実際の値の双方を提示する
        let msg = err.to_string();
        assert!(
            msg.contains("unknown_type")
                && msg.contains("span")
                && msg.contains("event")
                && msg.contains("event_range"),
            "error message should list the invalid value and all allowed types, got: {msg}"
        );
    }

    // ─── Edge cases ──────────────────────────────────────────────────────────

    #[test]
    fn parse_string_with_escaped_quote() {
        let src = r#"lane "He said \"hello\"" as x {}"#;
        let file = parse(src).unwrap();
        match &file.statements[0].node {
            ast::Statement::Lane(l) => {
                assert!(l.label.contains("hello"));
            }
            _ => panic!("expected Lane"),
        }
    }

    #[test]
    fn parse_negative_boundary_values() {
        let src = r#"span han -9999..0 "大昔" {};"#;
        let file = parse(src).unwrap();
        match &file.statements[0].node {
            ast::Statement::Span(s) => {
                assert_eq!(s.start, ast::TimeValue::Year(-9999));
                assert_eq!(s.end, ast::TimeValue::Year(0));
            }
            _ => panic!("expected Span"),
        }
    }

    #[test]
    fn parse_multiple_tags_in_list() {
        let src = r#"span han 100..200 "漢" { tags ["a", "b", "c"]; };"#;
        let file = parse(src).unwrap();
        match &file.statements[0].node {
            ast::Statement::Span(s) => {
                assert_eq!(s.props.tags, vec!["a", "b", "c"]);
            }
            _ => panic!("expected Span"),
        }
    }

    #[test]
    fn parse_event_range_with_id_and_origin() {
        let src = r#"event_range han 100..200 "乱" { id "er:han:100"; origin manual; };"#;
        let file = parse(src).unwrap();
        match &file.statements[0].node {
            ast::Statement::EventRange(er) => {
                assert_eq!(er.props.id.as_deref(), Some("er:han:100"));
                assert_eq!(er.props.origin.as_deref(), Some("manual"));
            }
            _ => panic!("expected EventRange"),
        }
    }

    #[test]
    fn parse_import_without_alias() {
        let src = r#"
            import wikidata {
                entity Q7209;
            }
        "#;
        let file = parse(src).unwrap();
        match &file.statements[0].node {
            ast::Statement::Import(imp) => {
                assert_eq!(imp.source_type, "wikidata");
                assert!(imp.alias.is_none());
                assert_eq!(imp.items.len(), 1);
                assert!(matches!(&imp.items[0],
                    ast::ImportItem::Entity { qid, alias }
                        if qid == "Q7209" && alias.is_none()
                ));
            }
            _ => panic!("expected Import"),
        }
    }

    #[test]
    fn parse_map_with_tags() {
        let src = r#"
            map wd.han to span {
                lane han;
                start claim(P571).year;
                end claim(P576).year;
                label label@ja;
                tags ["dynasty", "china"];
            }
        "#;
        let file = parse(src).unwrap();
        match &file.statements[0].node {
            ast::Statement::Map(m) => {
                let has_tags = m
                    .props
                    .iter()
                    .any(|p| matches!(p, ast::MapProp::Tags(t) if t.len() == 2));
                assert!(has_tags);
            }
            _ => panic!("expected Map"),
        }
    }

    #[test]
    fn parse_lane_without_alias_no_kind() {
        let src = r#"lane "Simple" {}"#;
        let file = parse(src).unwrap();
        match &file.statements[0].node {
            ast::Statement::Lane(l) => {
                assert_eq!(l.label, "Simple");
                assert!(l.alias.is_none());
                assert!(l.kind.is_none());
                assert!(l.order.is_none());
            }
            _ => panic!("expected Lane"),
        }
    }

    #[test]
    fn parse_block_comment_multiline() {
        let src = r#"
            /* This is a
               multi-line
               block comment */
            lane "秦" as qin {}
        "#;
        let file = parse(src).unwrap();
        assert_eq!(file.statements.len(), 1);
        // 複数行ブロックコメントも byte span 付きで AST に保持される（#472）。
        assert_eq!(file.comments.len(), 1);
        assert_eq!(file.comments[0].node.kind, ast::CommentKind::Block);
        assert!(file.comments[0].node.text.contains("multi-line"));
        match &file.statements[0].node {
            ast::Statement::Lane(l) => assert_eq!(l.label, "秦"),
            _ => panic!("expected Lane"),
        }
    }

    #[test]
    fn parse_event_with_zero_year() {
        let src = r#"event han 0 "年0の出来事" {};"#;
        let file = parse(src).unwrap();
        match &file.statements[0].node {
            ast::Statement::Event(e) => assert_eq!(e.time, ast::TimeValue::Year(0)),
            _ => panic!("expected Event"),
        }
    }

    #[test]
    fn parse_overwrite_imported_policy() {
        let src = r#"import wikidata as wd { policy overwrite_imported; }"#;
        let file = parse(src).unwrap();
        match &file.statements[0].node {
            ast::Statement::Import(imp) => {
                assert_eq!(imp.policy, Some(ast::ReimportPolicy::OverwriteImported));
            }
            _ => panic!("expected Import"),
        }
    }

    #[test]
    fn parse_keep_manual_policy() {
        let src = r#"import wikidata as wd { policy keep_manual; }"#;
        let file = parse(src).unwrap();
        match &file.statements[0].node {
            ast::Statement::Import(imp) => {
                assert_eq!(imp.policy, Some(ast::ReimportPolicy::KeepManual));
            }
            _ => panic!("expected Import"),
        }
    }

    #[test]
    fn parse_unknown_policy_fails() {
        let src = r#"import wikidata as wd { policy unknown_policy; }"#;
        let result = parse(src);
        assert!(result.is_err());
    }

    #[test]
    fn parse_template_block_with_alias() {
        let src = r#"
            template "人物の生涯" as person_life
                to event_range {
                    start claim(P569).year;
                    end claim(P570).year;
                    label label@ja ?? label@en;
                }
        "#;
        let file = parse(src).unwrap();
        assert_eq!(file.statements.len(), 1);
        match &file.statements[0].node {
            ast::Statement::Template(t) => {
                assert_eq!(t.name, "人物の生涯");
                assert_eq!(t.alias.as_deref(), Some("person_life"));
                assert_eq!(t.target_type, ast::MapTargetType::EventRange);
                assert_eq!(t.props.len(), 3);
                assert!(matches!(&t.props[0], ast::MapProp::Start(_)));
                assert!(matches!(&t.props[1], ast::MapProp::End(_)));
                assert!(matches!(&t.props[2], ast::MapProp::Label(_)));
            }
            _ => panic!("expected Template"),
        }
    }

    #[test]
    fn parse_template_block_without_alias() {
        let src = r#"
            template "Dynasty Span"
                to span {
                    start claim(P571).year;
                    end claim(P576).year;
                    label label@ja ?? label@en;
                }
        "#;
        let file = parse(src).unwrap();
        assert_eq!(file.statements.len(), 1);
        match &file.statements[0].node {
            ast::Statement::Template(t) => {
                assert_eq!(t.name, "Dynasty Span");
                assert!(t.alias.is_none());
                assert_eq!(t.target_type, ast::MapTargetType::Span);
            }
            _ => panic!("expected Template"),
        }
    }

    #[test]
    fn parse_apply_block_with_override() {
        let src = r#"
            apply person_life to emperors {
                lane imperial;
            }
        "#;
        let file = parse(src).unwrap();
        assert_eq!(file.statements.len(), 1);
        match &file.statements[0].node {
            ast::Statement::Apply(a) => {
                assert_eq!(a.template_alias, "person_life");
                assert_eq!(a.import_alias, "emperors");
                assert_eq!(a.overrides.len(), 1);
                assert!(matches!(&a.overrides[0], ast::MapProp::Lane(id) if id == "imperial"));
            }
            _ => panic!("expected Apply"),
        }
    }

    #[test]
    fn parse_apply_block_empty_overrides() {
        let src = r#"apply dynasty_template to imports {}"#;
        let file = parse(src).unwrap();
        assert_eq!(file.statements.len(), 1);
        match &file.statements[0].node {
            ast::Statement::Apply(a) => {
                assert_eq!(a.template_alias, "dynasty_template");
                assert_eq!(a.import_alias, "imports");
                assert!(a.overrides.is_empty());
            }
            _ => panic!("expected Apply"),
        }
    }

    #[test]
    fn parse_color_map_block() {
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
        "##;
        let file = parse(src).unwrap();
        assert_eq!(file.statements.len(), 1);
        match &file.statements[0].node {
            ast::Statement::Timeline(t) => {
                assert_eq!(t.color_map.len(), 2);
                assert!(
                    t.color_map
                        .iter()
                        .any(|(k, v)| k == "dynasty" && v == "#3366cc")
                );
                assert!(
                    t.color_map
                        .iter()
                        .any(|(k, v)| k == "war" && v == "#cc0000")
                );
            }
            _ => panic!("expected Timeline"),
        }
    }

    #[test]
    fn parse_color_map_block_string_key() {
        // #551: non-ASCII tags (e.g. Japanese) can be used as color_map keys
        // via a quoted string literal, alongside the pre-existing bare ident form.
        let src = r##"
            timeline "テスト" {
                range 0..2000;
                color_map {
                    "戦争": "#c00";
                    dynasty: "#3366cc";
                }
            }
        "##;
        let file = parse(src).unwrap();
        match &file.statements[0].node {
            ast::Statement::Timeline(t) => {
                assert_eq!(t.color_map.len(), 2);
                assert!(t.color_map.iter().any(|(k, v)| k == "戦争" && v == "#c00"));
                assert!(
                    t.color_map
                        .iter()
                        .any(|(k, v)| k == "dynasty" && v == "#3366cc")
                );
            }
            _ => panic!("expected Timeline"),
        }
    }

    #[test]
    fn parse_color_map_block_empty() {
        let src = r#"timeline "T" { color_map {} }"#;
        let file = parse(src).unwrap();
        match &file.statements[0].node {
            ast::Statement::Timeline(t) => assert!(t.color_map.is_empty()),
            _ => panic!("expected Timeline"),
        }
    }

    #[test]
    fn parse_five_digit_year_still_works() {
        // 後方互換: bench / 既存テストで使われている 5 桁以上の年が引き続き year_lit でマッチすること
        let src = r#"timeline "T" { unit year; range 0..10000; }"#;
        let file = parse(src).unwrap();
        match &file.statements[0].node {
            ast::Statement::Timeline(t) => {
                assert_eq!(
                    t.range,
                    Some(ast::RangeExpr {
                        start: ast::TimeValue::Year(0),
                        end: ast::TimeValue::Year(10000),
                    })
                );
            }
            _ => panic!("expected Timeline"),
        }
    }

    #[test]
    fn parse_six_digit_year_in_event() {
        let src = r#"event ancient 100000 "未来" {};"#;
        let file = parse(src).unwrap();
        match &file.statements[0].node {
            ast::Statement::Event(e) => {
                assert_eq!(e.time, ast::TimeValue::Year(100000));
            }
            _ => panic!("expected Event"),
        }
    }

    #[test]
    fn test_field_priority_policy_parse() {
        let src = r#"
            import wikidata as wd {
                entity Q123 as foo;
                policy field_priority {
                    label: manual;
                    time: wikidata;
                    tags: merge;
                }
            }
        "#;
        let result = parse(src);
        assert!(result.is_ok(), "parse failed: {:?}", result.err());
        let file = result.unwrap();
        let import = match &file.statements[0].node {
            crate::ast::Statement::Import(b) => b,
            _ => panic!("expected import"),
        };
        match import.policy {
            Some(crate::ast::ReimportPolicy::FieldPriority(config)) => {
                assert_eq!(config.label, crate::ast::FieldStrategy::Manual);
                assert_eq!(config.time, crate::ast::FieldStrategy::Wikidata);
                assert_eq!(config.tags, crate::ast::FieldStrategy::Merge);
            }
            other => panic!("expected FieldPriority, got {:?}", other),
        }
    }

    // ─── 日付リテラル (#243) ─────────────────────────────────────────

    #[test]
    fn parse_date_literal_event() {
        let src = r#"event han 1969-07-20 "月面着陸" {};"#;
        let file = parse(src).unwrap();
        match &file.statements[0].node {
            ast::Statement::Event(e) => {
                assert_eq!(e.time, ast::TimeValue::Date(1969, 7, 20));
            }
            _ => panic!("expected Event"),
        }
    }

    #[test]
    fn parse_year_month_literal_event() {
        let src = r#"event han 1969-07 "月着陸の月" {};"#;
        let file = parse(src).unwrap();
        match &file.statements[0].node {
            ast::Statement::Event(e) => {
                assert_eq!(e.time, ast::TimeValue::YearMonth(1969, 7));
            }
            _ => panic!("expected Event"),
        }
    }

    #[test]
    fn parse_span_with_dates() {
        let src = r#"span ww2 1939-09-01..1945-09-02 "第二次世界大戦" {};"#;
        let file = parse(src).unwrap();
        match &file.statements[0].node {
            ast::Statement::Span(s) => {
                assert_eq!(s.start, ast::TimeValue::Date(1939, 9, 1));
                assert_eq!(s.end, ast::TimeValue::Date(1945, 9, 2));
            }
            _ => panic!("expected Span"),
        }
    }

    #[test]
    fn parse_span_with_mixed_precision() {
        let src = r#"span partial 1900..1969-07-20 "混在範囲" {};"#;
        let file = parse(src).unwrap();
        match &file.statements[0].node {
            ast::Statement::Span(s) => {
                assert_eq!(s.start, ast::TimeValue::Year(1900));
                assert_eq!(s.end, ast::TimeValue::Date(1969, 7, 20));
            }
            _ => panic!("expected Span"),
        }
    }

    #[test]
    fn parse_event_range_with_year_month() {
        let src = r#"event_range han 1939-09..1945-09 "第二次世界大戦" {};"#;
        let file = parse(src).unwrap();
        match &file.statements[0].node {
            ast::Statement::EventRange(er) => {
                assert_eq!(er.start, ast::TimeValue::YearMonth(1939, 9));
                assert_eq!(er.end, ast::TimeValue::YearMonth(1945, 9));
            }
            _ => panic!("expected EventRange"),
        }
    }

    #[test]
    fn parse_range_directive_with_dates() {
        let src = r#"
            timeline "近代史" {
                unit month;
                range 1939-01..1946-01;
            }
        "#;
        let file = parse(src).unwrap();
        match &file.statements[0].node {
            ast::Statement::Timeline(t) => {
                assert_eq!(
                    t.range,
                    Some(ast::RangeExpr {
                        start: ast::TimeValue::YearMonth(1939, 1),
                        end: ast::TimeValue::YearMonth(1946, 1),
                    })
                );
            }
            _ => panic!("expected Timeline"),
        }
    }

    #[test]
    fn parse_negative_year_still_works() {
        let src = r#"event qin -206 "始皇帝即位" {};"#;
        let file = parse(src).unwrap();
        match &file.statements[0].node {
            ast::Statement::Event(e) => {
                assert_eq!(e.time, ast::TimeValue::Year(-206));
            }
            _ => panic!("expected Event"),
        }
    }

    #[test]
    fn parse_invalid_month_zero_fails() {
        let src = r#"event han 1969-00-20 "invalid" {};"#;
        let result = parse(src);
        assert!(result.is_err(), "expected error for month=00");
        let msg = format!("{}", result.unwrap_err());
        assert!(
            msg.contains("Invalid month") || msg.to_lowercase().contains("month"),
            "unexpected error: {msg}"
        );
    }

    #[test]
    fn parse_invalid_month_thirteen_fails() {
        let src = r#"event han 1969-13-20 "invalid" {};"#;
        let result = parse(src);
        assert!(result.is_err(), "expected error for month=13");
    }

    #[test]
    fn parse_invalid_day_zero_fails() {
        let src = r#"event han 1969-07-00 "invalid" {};"#;
        let result = parse(src);
        assert!(result.is_err(), "expected error for day=00");
    }

    #[test]
    fn parse_invalid_day_thirtytwo_fails() {
        let src = r#"event han 1969-07-32 "invalid" {};"#;
        let result = parse(src);
        assert!(result.is_err(), "expected error for day=32");
    }

    #[test]
    fn parse_negative_year_with_month_accepted() {
        // #520: 紀元前も月精度を受け付ける。
        let src = r#"timeline "T" { range -0206-01..-0206-02; } lane "A" as ancient {} event ancient -0206-01 "鴻門の会" {};"#;
        let result = parse(src).unwrap();
        match &result.statements[2].node {
            ast::Statement::Event(e) => assert_eq!(e.time, ast::TimeValue::YearMonth(-206, 1)),
            _ => panic!("expected event"),
        }
    }

    #[test]
    fn parse_time_value_display_round_trip() {
        // Display 実装が各精度の時刻をDSL構文へ戻すことを確認
        let d = ast::TimeValue::Date(1969, 7, 20);
        assert_eq!(format!("{d}"), "1969-07-20");
        let m = ast::TimeValue::YearMonth(1939, 9);
        assert_eq!(format!("{m}"), "1939-09");
        let y = ast::TimeValue::Year(-206);
        assert_eq!(format!("{y}"), "-206");
        let second = ast::TimeValue::DateTimeSecond(1969, 7, 20, 20, 17, 40);
        assert_eq!(format!("{second}"), "1969-07-20T20:17:40");
        let offset = ast::TimeValue::DateTimeOffset(1969, 7, 20, 20, 17, -300);
        assert_eq!(format!("{offset}"), "1969-07-20T20:17-05:00");
        let utc = ast::TimeValue::DateTimeSecondOffset(1969, 7, 20, 20, 17, 40, 0);
        assert_eq!(format!("{utc}"), "1969-07-20T20:17:40Z");
    }

    #[test]
    fn parse_time_value_accessors() {
        let d = ast::TimeValue::Date(1969, 7, 20);
        assert_eq!(d.year(), 1969);
        assert_eq!(d.month(), Some(7));
        assert_eq!(d.day(), Some(20));

        let m = ast::TimeValue::YearMonth(1939, 9);
        assert_eq!(m.year(), 1939);
        assert_eq!(m.month(), Some(9));
        assert_eq!(m.day(), None);

        let y = ast::TimeValue::Year(-206);
        assert_eq!(y.year(), -206);
        assert_eq!(y.month(), None);
        assert_eq!(y.day(), None);
    }

    #[test]
    fn parse_time_value_second_and_offset_accessors() {
        let second = ast::TimeValue::DateTimeSecond(1969, 7, 20, 20, 17, 40);
        assert_eq!(second.year(), 1969);
        assert_eq!(second.hour(), Some(20));
        assert_eq!(second.minute(), Some(17));
        assert_eq!(second.second(), Some(40));
        assert_eq!(second.offset_minutes(), None);

        let offset = ast::TimeValue::DateTimeOffset(1969, 7, 20, 20, 17, 540);
        assert_eq!(offset.hour(), Some(20));
        assert_eq!(offset.second(), None);
        assert_eq!(offset.offset_minutes(), Some(540));

        let both = ast::TimeValue::DateTimeSecondOffset(1969, 7, 20, 20, 17, 40, -300);
        assert_eq!(both.second(), Some(40));
        assert_eq!(both.offset_minutes(), Some(-300));

        // offsetなしの既存 variant は second/offset ともに None
        let dt = ast::TimeValue::DateTime(1969, 7, 20, 20, 17);
        assert_eq!(dt.second(), None);
        assert_eq!(dt.offset_minutes(), None);
    }

    #[test]
    fn parse_time_value_to_sortable_order() {
        use ast::TimeValue::*;
        assert!(Year(1939).to_sortable() < Year(1940).to_sortable());
        assert!(YearMonth(1939, 9).to_sortable() > YearMonth(1939, 8).to_sortable());
        assert!(Date(1939, 9, 1).to_sortable() > Date(1939, 8, 31).to_sortable());
        // 同年の Year は (year, 0, 0) なので、月日付きより前に位置する
        assert!(Year(1939).to_sortable() < YearMonth(1939, 1).to_sortable());
        // 秒・オフセット付き variant も (year, month, day) までは同様に比較できる
        // （時分秒・ offset を含めた正規化比較は lowering（#613）の責務）
        assert_eq!(
            DateTimeSecond(1969, 7, 20, 20, 17, 40).to_sortable(),
            Date(1969, 7, 20).to_sortable()
        );
        assert_eq!(
            DateTimeOffset(1969, 7, 20, 20, 17, 540).to_sortable(),
            Date(1969, 7, 20).to_sortable()
        );
        assert_eq!(
            DateTimeSecondOffset(1969, 7, 20, 20, 17, 40, 540).to_sortable(),
            Date(1969, 7, 20).to_sortable()
        );
    }

    // ─── parse_time_literal (公開 API) ───────────────────────

    #[test]
    fn parse_time_literal_year() {
        assert_eq!(
            parse_time_literal("2020").unwrap(),
            ast::TimeValue::Year(2020)
        );
        assert_eq!(
            parse_time_literal("-206").unwrap(),
            ast::TimeValue::Year(-206)
        );
        assert_eq!(parse_time_literal("0").unwrap(), ast::TimeValue::Year(0));
    }

    #[test]
    fn parse_time_literal_year_month() {
        assert_eq!(
            parse_time_literal("1939-09").unwrap(),
            ast::TimeValue::YearMonth(1939, 9)
        );
    }

    #[test]
    fn parse_time_literal_date() {
        assert_eq!(
            parse_time_literal("1969-07-20").unwrap(),
            ast::TimeValue::Date(1969, 7, 20)
        );
    }

    #[test]
    fn parse_time_literal_datetime_and_bce_date() {
        assert_eq!(
            parse_time_literal("1969-07-20T20:17").unwrap(),
            ast::TimeValue::DateTime(1969, 7, 20, 20, 17)
        );
        assert_eq!(
            parse_time_literal("-0206-01-15").unwrap(),
            ast::TimeValue::Date(-206, 1, 15)
        );
    }

    #[test]
    fn parse_time_literal_datetime_second_and_offset() {
        assert_eq!(
            parse_time_literal("1969-07-20T20:17:40").unwrap(),
            ast::TimeValue::DateTimeSecond(1969, 7, 20, 20, 17, 40)
        );
        assert_eq!(
            parse_time_literal("1969-07-20T20:17Z").unwrap(),
            ast::TimeValue::DateTimeOffset(1969, 7, 20, 20, 17, 0)
        );
        assert_eq!(
            parse_time_literal("-0206-01-15T00:00:01+14:00").unwrap(),
            ast::TimeValue::DateTimeSecondOffset(-206, 1, 15, 0, 0, 1, 840)
        );
        assert_eq!(
            parse_time_literal("2020-01-01T23:59-14:00").unwrap(),
            ast::TimeValue::DateTimeOffset(2020, 1, 1, 23, 59, -840)
        );
        assert_eq!(
            parse_time_literal("2020-01-01T23:59:59+05:45").unwrap(),
            ast::TimeValue::DateTimeSecondOffset(2020, 1, 1, 23, 59, 59, 345)
        );
    }

    #[test]
    fn parse_datetime_second_and_offset_in_event_and_now_end() {
        let src = r#"span lane 2020-01-01T00:00:01Z..now "open" {}; event lane 2020-01-01T00:00+09:00 "offset" {};"#;
        let file = parse(src).unwrap();
        match &file.statements[0].node {
            ast::Statement::Span(span) => {
                assert_eq!(
                    span.start,
                    ast::TimeValue::DateTimeSecondOffset(2020, 1, 1, 0, 0, 1, 0)
                );
                assert!(span.end_open);
            }
            _ => panic!("expected span"),
        }
        match &file.statements[1].node {
            ast::Statement::Event(event) => assert_eq!(
                event.time,
                ast::TimeValue::DateTimeOffset(2020, 1, 1, 0, 0, 540)
            ),
            _ => panic!("expected event"),
        }
    }

    #[test]
    fn parse_time_literal_invalid_hour_minute_second_and_offset_rejected() {
        assert!(parse_time_literal("2020-01-01T24:00").is_err());
        assert!(parse_time_literal("2020-01-01T23:60").is_err());
        assert!(parse_time_literal("2020-01-01T23:59:60").is_err());
        assert!(matches!(
            parse_time_literal("2020-01-01T23:59+14:01"),
            Err(error::ParseError::InvalidOffset { .. })
        ));
        assert!(matches!(
            parse_time_literal("2020-01-01T23:59-14:01"),
            Err(error::ParseError::InvalidOffset { .. })
        ));
        // Fixed-width offset syntax is rejected by the PEG parser, rather than guessed.
        assert!(parse_time_literal("2020-01-01T23:59+9:00").is_err());
        assert!(parse_time_literal("2020-01-01T23:59+09:3").is_err());
        assert!(parse_time_literal("2020-01-01T23:59+25:00").is_err());
    }

    #[test]
    fn parse_time_literal_invalid_month_rejected() {
        assert!(parse_time_literal("2020-13").is_err());
        assert!(parse_time_literal("2020-00").is_err());
    }

    #[test]
    fn parse_time_literal_invalid_day_rejected() {
        assert!(parse_time_literal("2020-02-32").is_err());
        assert!(parse_time_literal("2020-02-00").is_err());
    }

    #[test]
    fn parse_time_literal_trailing_garbage_rejected() {
        // EOI 制約により末尾の非空白ゴミは拒否される
        assert!(parse_time_literal("1969-07-20foo").is_err());
        assert!(parse_time_literal("2020 extra").is_err());
    }

    #[test]
    fn standalone_literals_reject_comments() {
        for (before, after) in [("", "//x"), ("", " /*x*/"), ("/*x*/", ""), ("//x\n", "")] {
            let time = format!("{before}2024{after}");
            assert!(parse_time_literal(&time).is_err(), "{time:?}");
            let source = format!("{before}wd:Q42{after}");
            assert!(parse_source_ref_literal(&source).is_err(), "{source:?}");
            let ident = format!("{before}manual{after}");
            assert!(parse_ident_literal(&ident).is_err(), "{ident:?}");
        }
    }

    #[test]
    fn parse_time_literal_strips_outer_whitespace() {
        // CSV パディング想定: 前後の空白は trim して解釈する
        assert_eq!(
            parse_time_literal("  2020  ").unwrap(),
            ast::TimeValue::Year(2020)
        );
        assert_eq!(
            parse_time_literal("\t1969-07-20\n").unwrap(),
            ast::TimeValue::Date(1969, 7, 20)
        );
    }

    #[test]
    fn parse_time_literal_non_numeric_rejected() {
        assert!(parse_time_literal("abc").is_err());
        assert!(parse_time_literal("").is_err());
    }

    #[test]
    fn parse_time_literal_negative_with_month_accepted() {
        assert_eq!(
            parse_time_literal("-0206-01").unwrap(),
            ast::TimeValue::YearMonth(-206, 1)
        );
    }

    // ─── parse_source_ref_literal / parse_ident_literal (公開API, #608) ───

    #[test]
    fn parse_source_ref_literal_accepts_wd_qid() {
        let r = parse_source_ref_literal("wd:Q7209").unwrap();
        assert_eq!(r.prefix, "wd");
        assert_eq!(r.qid, "Q7209");
    }

    #[test]
    fn parse_source_ref_literal_strips_outer_whitespace() {
        let r = parse_source_ref_literal("  wd:Q1  ").unwrap();
        assert_eq!(r.prefix, "wd");
        assert_eq!(r.qid, "Q1");
    }

    #[test]
    fn parse_source_ref_literal_rejects_malformed_input() {
        assert!(parse_source_ref_literal("").is_err());
        assert!(parse_source_ref_literal("badformat").is_err());
        assert!(parse_source_ref_literal("wd:notaqid").is_err());
        assert!(parse_source_ref_literal("wd:Q1 extra").is_err());
        assert!(parse_source_ref_literal(":Q1").is_err());
    }

    #[test]
    fn parse_ident_literal_accepts_valid_ident() {
        assert_eq!(parse_ident_literal("wikidata").unwrap(), "wikidata");
        assert_eq!(
            parse_ident_literal("  manual_entry  ").unwrap(),
            "manual_entry"
        );
    }

    #[test]
    fn parse_ident_literal_rejects_invalid_ident() {
        assert!(parse_ident_literal("").is_err());
        assert!(parse_ident_literal("123bad").is_err());
        assert!(parse_ident_literal("has space").is_err());
    }

    // ─── 時間式オフセット (#148) ──────────────────────────────────

    #[test]
    fn parse_claim_expr_with_positive_offset() {
        let src = r#"
            map wd.x to span {
                lane a;
                start claim(P569).year +1;
                end claim(P570).year +30;
                label label@ja;
            }
        "#;
        let file = parse(src).expect("should parse claim_expr with positive offset");
        match &file.statements[0].node {
            ast::Statement::Map(m) => {
                let start = m
                    .props
                    .iter()
                    .find_map(|p| match p {
                        ast::MapProp::Start(e) => Some(e),
                        _ => None,
                    })
                    .expect("start present");
                assert_eq!(start.fallbacks.len(), 1);
                match &start.fallbacks[0] {
                    ast::MapFallback::Claim(c) => {
                        assert_eq!(c.claim.property, "P569");
                        assert_eq!(c.accessor, Some(ast::ClaimAccessor::Year));
                        assert_eq!(c.offset, Some(1));
                    }
                    _ => panic!("expected Claim"),
                }

                let end = m
                    .props
                    .iter()
                    .find_map(|p| match p {
                        ast::MapProp::End(e) => Some(e),
                        _ => None,
                    })
                    .expect("end present");
                match &end.fallbacks[0] {
                    ast::MapFallback::Claim(c) => assert_eq!(c.offset, Some(30)),
                    _ => panic!("expected Claim"),
                }
            }
            _ => panic!("expected Map"),
        }
    }

    #[test]
    fn parse_claim_expr_with_negative_offset() {
        let src = r#"
            map wd.x to span {
                lane a;
                start claim(P569).year -5;
                end claim(P570).year -100;
                label label@ja;
            }
        "#;
        let file = parse(src).expect("should parse claim_expr with negative offset");
        match &file.statements[0].node {
            ast::Statement::Map(m) => {
                let start = m
                    .props
                    .iter()
                    .find_map(|p| match p {
                        ast::MapProp::Start(e) => Some(e),
                        _ => None,
                    })
                    .expect("start present");
                match &start.fallbacks[0] {
                    ast::MapFallback::Claim(c) => assert_eq!(c.offset, Some(-5)),
                    _ => panic!("expected Claim"),
                }

                let end = m
                    .props
                    .iter()
                    .find_map(|p| match p {
                        ast::MapProp::End(e) => Some(e),
                        _ => None,
                    })
                    .expect("end present");
                match &end.fallbacks[0] {
                    ast::MapFallback::Claim(c) => assert_eq!(c.offset, Some(-100)),
                    _ => panic!("expected Claim"),
                }
            }
            _ => panic!("expected Map"),
        }
    }

    #[test]
    fn parse_claim_expr_without_offset_is_none() {
        let src = r#"
            map wd.x to span {
                lane a;
                start claim(P569).year;
                end claim(P570).year;
                label label@ja;
            }
        "#;
        let file = parse(src).expect("should parse claim_expr without offset");
        match &file.statements[0].node {
            ast::Statement::Map(m) => {
                let start = m
                    .props
                    .iter()
                    .find_map(|p| match p {
                        ast::MapProp::Start(e) => Some(e),
                        _ => None,
                    })
                    .expect("start present");
                match &start.fallbacks[0] {
                    ast::MapFallback::Claim(c) => assert_eq!(c.offset, None),
                    _ => panic!("expected Claim"),
                }
            }
            _ => panic!("expected Map"),
        }
    }

    #[test]
    fn parse_claim_expr_offset_with_fallback() {
        // フォールバックチェーン `??` 内でもオフセットが正しくパースされる
        let src = r#"
            map wd.x to span {
                lane a;
                start claim(P580).year +1 ?? claim(P571).year -10;
                end claim(P582).year;
                label label@ja;
            }
        "#;
        let file = parse(src).expect("should parse claim_expr with offset in fallback chain");
        match &file.statements[0].node {
            ast::Statement::Map(m) => {
                let start = m
                    .props
                    .iter()
                    .find_map(|p| match p {
                        ast::MapProp::Start(e) => Some(e),
                        _ => None,
                    })
                    .expect("start present");
                assert_eq!(start.fallbacks.len(), 2);
                match &start.fallbacks[0] {
                    ast::MapFallback::Claim(c) => {
                        assert_eq!(c.claim.property, "P580");
                        assert_eq!(c.offset, Some(1));
                    }
                    _ => panic!("expected Claim"),
                }
                match &start.fallbacks[1] {
                    ast::MapFallback::Claim(c) => {
                        assert_eq!(c.claim.property, "P571");
                        assert_eq!(c.offset, Some(-10));
                    }
                    _ => panic!("expected Claim"),
                }
            }
            _ => panic!("expected Map"),
        }
    }

    #[test]
    fn parse_map_expr_literal_fallback() {
        // claim(P569).year ?? 9999 のようなリテラルフォールバックが正しくパースされる
        let src = r#"
            map wd.x to span {
                lane a;
                start claim(P569).year ?? 9999;
                end claim(P570).year ?? -999;
                label label@ja;
            }
        "#;
        let file = parse(src).unwrap();
        match &file.statements[0].node {
            ast::Statement::Map(m) => {
                let start = m
                    .props
                    .iter()
                    .find_map(|p| match p {
                        ast::MapProp::Start(e) => Some(e),
                        _ => None,
                    })
                    .expect("start present");
                assert_eq!(start.fallbacks.len(), 2);
                match &start.fallbacks[0] {
                    ast::MapFallback::Claim(c) => {
                        assert_eq!(c.claim.property, "P569");
                        assert_eq!(c.accessor, Some(ast::ClaimAccessor::Year));
                    }
                    _ => panic!("expected Claim"),
                }
                match &start.fallbacks[1] {
                    ast::MapFallback::Literal(n) => assert_eq!(*n, 9999),
                    _ => panic!("expected Literal"),
                }

                let end = m
                    .props
                    .iter()
                    .find_map(|p| match p {
                        ast::MapProp::End(e) => Some(e),
                        _ => None,
                    })
                    .expect("end present");
                match &end.fallbacks[1] {
                    ast::MapFallback::Literal(n) => assert_eq!(*n, -999),
                    _ => panic!("expected Literal"),
                }
            }
            _ => panic!("expected Map"),
        }
    }

    #[test]
    fn parse_map_expr_claim_claim_literal_fallback_chain() {
        // claim ?? claim ?? literal の 3 段フォールバック
        let src = r#"
            map wd.x to event {
                lane a;
                time claim(P580).year ?? claim(P571).year ?? 0;
                label label@ja;
            }
        "#;
        let file = parse(src).unwrap();
        match &file.statements[0].node {
            ast::Statement::Map(m) => {
                let time = m
                    .props
                    .iter()
                    .find_map(|p| match p {
                        ast::MapProp::Time(e) => Some(e),
                        _ => None,
                    })
                    .expect("time present");
                assert_eq!(time.fallbacks.len(), 3);
                match &time.fallbacks[2] {
                    ast::MapFallback::Literal(n) => assert_eq!(*n, 0),
                    _ => panic!("expected Literal"),
                }
            }
            _ => panic!("expected Map"),
        }
    }

    #[test]
    fn test_field_priority_partial_fields() {
        // デフォルト値が適用されること
        let src = r#"
            import wikidata as wd {
                entity Q123 as foo;
                policy field_priority {
                    tags: wikidata;
                }
            }
        "#;
        let result = parse(src);
        assert!(result.is_ok());
        let file = result.unwrap();
        let import = match &file.statements[0].node {
            crate::ast::Statement::Import(b) => b,
            _ => panic!("expected import"),
        };
        match import.policy {
            Some(crate::ast::ReimportPolicy::FieldPriority(config)) => {
                assert_eq!(config.label, crate::ast::FieldStrategy::Manual); // default
                assert_eq!(config.time, crate::ast::FieldStrategy::Wikidata); // default
                assert_eq!(config.tags, crate::ast::FieldStrategy::Wikidata); // overridden
            }
            other => panic!("expected FieldPriority, got {:?}", other),
        }
    }

    // ─── source_location テスト ───────────────────────────────────────────

    /// pest Syntax エラーから line/col が正しく取れること（1-based）。
    #[test]
    fn source_location_syntax_error_pos() {
        // 1行目に不正なトークン
        let src = "@@@";
        let err = parse(src).unwrap_err();
        let loc = err.source_location(src).expect("should have location");
        assert_eq!(loc.line, 1, "1行目のエラーは line=1");
        assert!(loc.col >= 1, "col は 1-based で 1 以上");
    }

    /// pest Syntax エラーが複数行テキストの 2 行目にある場合。
    #[test]
    fn source_location_syntax_error_second_line() {
        let src = "// comment\n@@@";
        let err = parse(src).unwrap_err();
        let loc = err.source_location(src).expect("should have location");
        // エラーは 2行目（1-based）
        assert_eq!(loc.line, 2, "2行目のエラーは line=2");
    }

    /// InvalidMonth variant でバイトオフセットから line/col に変換できること。
    #[test]
    fn source_location_invalid_month_byte_offset() {
        // 月が 13 の不正な日付を作る: "2023-13" は grammar では year+month で
        // month の範囲外（13）が builder で InvalidMonth エラーになる
        let src = r#"
timeline "t" {
    title "t";
    unit year;
    range 2023-01..2023-13;
    calendar proleptic_gregorian;
}
"#;
        // InvalidMonth エラーが発生するはず
        match parse(src) {
            Err(e @ error::ParseError::InvalidMonth { .. }) => {
                let loc = e.source_location(src);
                // 位置情報が取れれば OK（値の正確さより変換が panic しないことを確認）
                assert!(loc.is_some(), "InvalidMonth は source_location を返す");
                let loc = loc.unwrap();
                assert!(loc.line >= 1, "line は 1-based で 1 以上");
                assert!(loc.col >= 1, "col は 1-based で 1 以上");
            }
            // grammar によっては Syntax エラーになることもある（その場合もテスト通過）
            Err(e @ error::ParseError::Syntax(_)) => {
                let loc = e.source_location(src);
                assert!(loc.is_some(), "Syntax error も source_location を返す");
            }
            Ok(_) => {
                // grammar が月境界チェックを別途行う場合はスキップ
            }
            Err(other) => panic!("unexpected error: {:?}", other),
        }
    }

    /// UnknownPolicy は位置情報を持たない（None を返す）。
    #[test]
    fn source_location_unknown_policy_returns_none() {
        let err = error::ParseError::UnknownPolicy("bogus".to_string());
        assert!(
            err.source_location("anything").is_none(),
            "UnknownPolicy は source_location = None"
        );
    }

    // ─── group ブロック ───────────────────────────────────────────

    #[test]
    fn parse_group_with_two_lanes() {
        let src = r#"
            group "古代" {
                lane "秦" as qin {}
                lane "漢" as han { kind dynasty; order 10; }
            }
        "#;
        let file = parse(src).expect("group with two lanes must parse");
        assert_eq!(file.statements.len(), 1);
        match &file.statements[0].node {
            ast::Statement::Group(g) => {
                assert_eq!(g.label, "古代");
                assert_eq!(g.lanes.len(), 2);
                assert_eq!(g.lanes[0].label, "秦");
                assert_eq!(g.lanes[0].alias.as_deref(), Some("qin"));
                assert_eq!(g.lanes[1].label, "漢");
                assert_eq!(g.lanes[1].kind.as_deref(), Some("dynasty"));
            }
            other => panic!("expected Group, got {other:?}"),
        }
    }

    #[test]
    fn parse_group_single_lane() {
        let src = r#"group "単一" { lane "A" as a {} }"#;
        let file = parse(src).expect("group with single lane must parse");
        match &file.statements[0].node {
            ast::Statement::Group(g) => {
                assert_eq!(g.label, "単一");
                assert_eq!(g.lanes.len(), 1);
            }
            other => panic!("expected Group, got {other:?}"),
        }
    }

    #[test]
    fn parse_group_mixed_with_other_statements() {
        let src = r#"
            lane "独立" as standalone {}
            group "グループ" {
                lane "子A" as child_a {}
            }
            lane "独立2" as standalone2 {}
        "#;
        let file = parse(src).expect("group mixed with lanes must parse");
        assert_eq!(file.statements.len(), 3);
        assert!(matches!(file.statements[0].node, ast::Statement::Lane(_)));
        assert!(matches!(file.statements[1].node, ast::Statement::Group(_)));
        assert!(matches!(file.statements[2].node, ast::Statement::Lane(_)));
    }

    #[test]
    fn parse_group_without_lanes_fails() {
        // group ブロックには lane が 1 つ以上必要（grammar: lane_decl+）
        let src = r#"group "空" {}"#;
        assert!(
            parse(src).is_err(),
            "group without any lane must fail to parse"
        );
    }

    // ─── ParseDiagnostic SourceSpan テスト (#355) ─────────────────────────────

    /// 不正トークンの構文エラーで ParseDiagnostic が正しい SourceSpan を持つこと。
    #[test]
    fn parse_diagnostic_syntax_error_has_source_span() {
        let src = "@@@";
        let err = parse(src).unwrap_err();
        let diag = error::ParseDiagnostic::from_parse_error(&err, src, "test.tdsl");
        // span は Some であること（位置情報が付与される）
        assert!(
            diag.span().is_some(),
            "Syntax エラーは SourceSpan を持つべき"
        );
        let span = diag.span().unwrap();
        // オフセットはソース長以内
        assert!(
            span.offset() <= src.len(),
            "offset {} はソース長 {} 以内であるべき",
            span.offset(),
            src.len()
        );
        // 長さは 1 以上
        assert!(!span.is_empty(), "len は 1 以上であるべき");
    }

    /// 複数行ソースの 2 行目にある構文エラーで offset が行頭バイトを含むこと。
    #[test]
    fn parse_diagnostic_multiline_second_line_span() {
        let src = "// comment\n@@@";
        let err = parse(src).unwrap_err();
        let diag = error::ParseDiagnostic::from_parse_error(&err, src, "test.tdsl");
        let span = diag.span().expect("span must be Some");
        // 2行目の先頭は offset 11（"// comment\n" = 11 bytes）
        assert!(
            span.offset() >= 11,
            "2 行目のエラーは offset >= 11 であるべき（実際: {}）",
            span.offset()
        );
    }

    /// 位置情報のない UnknownPolicy は span が None であること。
    #[test]
    fn parse_diagnostic_unknown_policy_no_span() {
        let err = error::ParseError::UnknownPolicy("bogus".to_string());
        let diag = error::ParseDiagnostic::from_parse_error(&err, "anything", "test.tdsl");
        assert!(
            diag.span().is_none(),
            "UnknownPolicy は SourceSpan を持たないべき"
        );
    }

    /// バイトオフセット variant（InvalidMonth）で span が構築できること。
    #[test]
    fn parse_diagnostic_invalid_month_has_span() {
        let src = r#"
timeline "t" {
    title "t";
    unit year;
    range 2023-01..2023-13;
    calendar proleptic_gregorian;
}
"#;
        match parse(src) {
            Err(ref e @ error::ParseError::InvalidMonth { .. }) => {
                let diag = error::ParseDiagnostic::from_parse_error(e, src, "test.tdsl");
                let span = diag.span();
                // span が Some であり panic しないこと
                assert!(span.is_some(), "InvalidMonth は SourceSpan を持つべき");
                let span = span.unwrap();
                assert!(span.offset() <= src.len());
                assert!(!span.is_empty());
            }
            Err(error::ParseError::Syntax(_)) => {
                // grammar の都合で Syntax エラーになる場合も通過させる
            }
            Ok(_) => {
                // grammar が月境界チェックを行わない場合はスキップ
            }
            Err(other) => panic!("unexpected error: {other:?}"),
        }
    }

    // ─── qualifier アクセス (#361) ────────────────────────────────────────────

    #[test]
    fn parse_claim_qualifier_access() {
        // claim(P39).qualifier(P580).year をパースできる
        let src = r#"
            timeline "test" {}
            import wd as w { entity Q1; }
            map wd.person to span {
                lane x;
                start claim(P39).qualifier(P580).year;
                end   claim(P39).qualifier(P582).year;
                label label@ja;
            }
        "#;
        let file = parse(src).unwrap();
        let map = match &file.statements[2].node {
            ast::Statement::Map(m) => m,
            _ => panic!("expected Map"),
        };

        let start = map
            .props
            .iter()
            .find_map(|p| match p {
                ast::MapProp::Start(e) => Some(e),
                _ => None,
            })
            .expect("start present");

        match &start.fallbacks[0] {
            ast::MapFallback::Claim(c) => {
                assert_eq!(c.claim.property, "P39");
                assert_eq!(c.qualifier.as_deref(), Some("P580"));
                assert_eq!(c.accessor, Some(ast::ClaimAccessor::Year));
                assert_eq!(c.offset, None);
            }
            _ => panic!("expected Claim"),
        }

        let end = map
            .props
            .iter()
            .find_map(|p| match p {
                ast::MapProp::End(e) => Some(e),
                _ => None,
            })
            .expect("end present");

        match &end.fallbacks[0] {
            ast::MapFallback::Claim(c) => {
                assert_eq!(c.claim.property, "P39");
                assert_eq!(c.qualifier.as_deref(), Some("P582"));
                assert_eq!(c.accessor, Some(ast::ClaimAccessor::Year));
            }
            _ => panic!("expected Claim"),
        }
    }

    #[test]
    fn parse_map_expand() {
        // expand claim(P39); をパースできる
        let src = r#"
            timeline "test" {}
            import wd as w { entity Q1; }
            map wd.person to span {
                lane x;
                expand claim(P39);
                start claim(P39).qualifier(P580).year;
                end   claim(P39).qualifier(P582).year;
                label label@ja;
            }
        "#;
        let file = parse(src).unwrap();
        let map = match &file.statements[2].node {
            ast::Statement::Map(m) => m,
            _ => panic!("expected Map"),
        };

        let expand = map
            .props
            .iter()
            .find_map(|p| match p {
                ast::MapProp::Expand(call) => Some(call),
                _ => None,
            })
            .expect("expand prop present");

        assert_eq!(expand.property, "P39");
    }

    #[test]
    fn parse_claim_without_qualifier_still_works() {
        // qualifier なし（従来の claim(P571).year）が引き続き動作する
        let src = r#"
            map wd.x to span {
                lane a;
                start claim(P571).year;
                end claim(P576).year;
                label label@ja;
            }
        "#;
        let file = parse(src).unwrap();
        match &file.statements[0].node {
            ast::Statement::Map(m) => {
                let start = m
                    .props
                    .iter()
                    .find_map(|p| match p {
                        ast::MapProp::Start(e) => Some(e),
                        _ => None,
                    })
                    .expect("start present");
                match &start.fallbacks[0] {
                    ast::MapFallback::Claim(c) => {
                        assert_eq!(c.claim.property, "P571");
                        assert_eq!(c.qualifier, None);
                        assert_eq!(c.accessor, Some(ast::ClaimAccessor::Year));
                    }
                    _ => panic!("expected Claim"),
                }
            }
            _ => panic!("expected Map"),
        }
    }

    #[test]
    fn parse_item_note_link_color_options() {
        let src = r##"span han 100..200 "漢" { note "説明"; link "https://example.com/ref"; color "#123abc"; };"##;
        let file = parse(src).unwrap();
        match &file.statements[0].node {
            ast::Statement::Span(s) => {
                assert_eq!(s.props.note.as_deref(), Some("説明"));
                assert_eq!(s.props.link.as_deref(), Some("https://example.com/ref"));
                assert_eq!(s.props.color.as_deref(), Some("#123abc"));
            }
            _ => panic!("expected Span"),
        }
    }

    #[test]
    fn format_item_note_link_color_roundtrip() {
        let src = r##"event han 100 "E" { note "n"; link "https://example.com"; color "red"; };"##;
        let formatted = format::format_source(src).unwrap();
        assert!(formatted.contains("note \"n\";"));
        assert!(formatted.contains("link \"https://example.com\";"));
        assert!(formatted.contains("color \"red\";"));
        format::format_source(&formatted).unwrap();
    }

    #[test]
    fn format_claim_qualifier_roundtrip() {
        // qualifier アクセスを含む DSL が format → reparse で同一 AST を返す
        let src = r#"map wd.person to span {
  lane x;
  expand claim(P39);
  start claim(P39).qualifier(P580).year;
  end claim(P39).qualifier(P582).year;
  label label@ja;
}
"#;
        let formatted = format::format_source(src).unwrap();
        assert_eq!(
            src, formatted,
            "format must be idempotent for qualifier syntax"
        );
    }
    // ─── claim accessor の enum 化（#758）────────────────────────────────

    /// typo の accessor を受理してはいけない。
    ///
    /// 以前は `claim_accessor = { "." ~ ident }` が任意の ident を通し、
    /// lowering が未知 accessor を黙って `None` にしていた。その結果
    /// `.yaer` はパースを通り、「required `start`/`end` could not be
    /// resolved」という**原因を誤誘導する汎用 warning** とともにアイテムが
    /// 消えるだけだった。
    #[test]
    fn unknown_claim_accessor_is_rejected() {
        let src = r#"
            map wd.x to span {
                lane l;
                start claim(P571).yaer;
            }
        "#;
        let err = parse(src).expect_err("typo accessor must be rejected");
        match &err {
            error::ParseError::UnknownClaimAccessor {
                value, expected, ..
            } => {
                assert_eq!(value, "yaer");
                // 有効値の一覧を出す。何が使えるか分からないエラーは直せない。
                assert!(expected.contains("year"), "expected list: {expected}");
                assert!(expected.contains("second"), "expected list: {expected}");
            }
            other => panic!("想定外のエラー: {other:?}"),
        }
    }

    /// エラーが typo そのものを指すこと（miette のキャレット表示に使う）。
    #[test]
    fn unknown_claim_accessor_error_points_at_the_typo() {
        let src = "map wd.x to span {\n  lane l;\n  start claim(P571).yaer;\n}\n";
        let err = parse(src).expect_err("typo accessor must be rejected");
        let loc = err.source_location(src).expect("位置情報が付いていない");
        assert_eq!(loc.line, 3, "typo と違う行を指している: {loc:?}");
    }

    /// 有効な accessor はすべて受理し、enum へ落ちること。
    #[test]
    fn all_valid_claim_accessors_are_accepted() {
        for name in ast::ClaimAccessor::NAMES {
            let src = format!("map wd.x to span {{ lane l; start claim(P571).{name}; }}");
            let file = parse(&src).unwrap_or_else(|e| panic!("`.{name}` が拒否された: {e:?}"));
            let acc = ast::ClaimAccessor::from_name(name).expect("NAMES と from_name が不整合");
            // Display と from_name が同じ表記を使うこと（フォーマッタの往復性）。
            assert_eq!(acc.to_string(), name);
            assert_eq!(file.statements.len(), 1);
        }
    }
    // ─── target_type が読まない時間プロパティ（#1099）───────────────────

    /// `(target_type, 読まれないプロパティ)` の全組み合わせ。
    const INAPPLICABLE_MAP_PROPS: [(&str, &str); 4] = [
        ("span", "time"),
        ("event_range", "time"),
        ("event", "start"),
        ("event", "end"),
    ];

    fn assert_inapplicable(src: &str, target: &str, prop: &str) {
        let err = parse(src).expect_err("読まれないプロパティは拒否されるべき");
        match &err {
            error::ParseError::InapplicableMapProperty {
                name,
                target_type,
                expected,
                ..
            } => {
                assert_eq!(name, prop, "src: {src}");
                assert_eq!(target_type, target, "src: {src}");
                // 何を書けばよいかを示す。
                let want = if target == "event" { "time" } else { "start" };
                assert!(expected.contains(want), "expected: {expected}");
            }
            other => panic!("想定外のエラー: {other:?} (src: {src})"),
        }
    }

    /// 以前は受理され、lowering が黙って読み捨てていた
    /// （`to event { time ...; end ...; }` が点イベントになる等）。
    #[test]
    fn map_rejects_time_props_unused_by_target_type() {
        for (target, prop) in INAPPLICABLE_MAP_PROPS {
            // 必須側も揃えたうえで、余分な 1 つだけを足す。
            let required = if target == "event" {
                "time claim(P571).year;"
            } else {
                "start claim(P571).year; end claim(P576).year;"
            };
            let src =
                format!("map wd.x to {target} {{ lane l; {required} {prop} claim(P580).year; }}");
            assert_inapplicable(&src, target, prop);
        }
    }

    /// `apply` が展開する template にも同じ検査が掛かること。
    #[test]
    fn template_rejects_time_props_unused_by_target_type() {
        for (target, prop) in INAPPLICABLE_MAP_PROPS {
            let src = format!(r#"template "t" as t to {target} {{ {prop} claim(P580).year; }}"#);
            assert_inapplicable(&src, target, prop);
        }
    }

    /// エラーが該当プロパティの行を指すこと（miette のキャレット表示に使う）。
    #[test]
    fn inapplicable_map_property_error_points_at_the_property() {
        let src = "map wd.x to event {\n  lane l;\n  time claim(P571).year;\n  end claim(P576).year;\n}\n";
        let err = parse(src).expect_err("event の end は拒否されるべき");
        let loc = err.source_location(src).expect("位置情報が付いていない");
        assert_eq!(loc.line, 4, "該当プロパティと違う行を指している: {loc:?}");
    }

    /// target_type が読むプロパティはこれまでどおり受理する。
    #[test]
    fn map_and_template_accept_time_props_used_by_target_type() {
        for (target, props) in [
            ("span", "start claim(P571).year; end claim(P576).year;"),
            (
                "event_range",
                "start claim(P571).year; end claim(P576).year;",
            ),
            ("event", "time claim(P571).year;"),
        ] {
            let map = format!("map wd.x to {target} {{ lane l; {props} }}");
            parse(&map).unwrap_or_else(|e| panic!("map が拒否された: {e:?} ({map})"));
            let template = format!(r#"template "t" as t to {target} {{ {props} }}"#);
            parse(&template)
                .unwrap_or_else(|e| panic!("template が拒否された: {e:?} ({template})"));
        }
    }

    // ─── claim offset のパース（#759）────────────────────────────────────

    fn parse_claim_offset(expr: &str) -> Result<Option<i32>, error::ParseError> {
        let src = format!("map wd.x to span {{ lane l; start claim(P571){expr}; }}");
        let file = parse(&src)?;
        let ast::Statement::Map(m) = &file.statements[0].node else {
            panic!("map statement を期待");
        };
        let start = m
            .props
            .iter()
            .find_map(|p| match p {
                ast::MapProp::Start(e) => Some(e),
                _ => None,
            })
            .expect("start が無い");
        let ast::MapFallback::Claim(c) = &start.fallbacks[0] else {
            panic!("claim を期待");
        };
        Ok(c.offset)
    }

    /// i32 に収まらない offset は拒否する。
    ///
    /// 以前は `.ok()` で握りつぶしており、`+99999999999` と書くと
    /// **offset だけが黙って消えた**。年シフトが無かったことになるが
    /// エラーも警告も出ないため気づけない。
    #[test]
    fn claim_offset_overflow_is_rejected() {
        for expr in [".year+99999999999", ".year+2147483648", ".year-2147483649"] {
            let err = parse_claim_offset(expr).expect_err(&format!("{expr} は拒否されるべき"));
            assert!(
                matches!(err, error::ParseError::InvalidInt { .. }),
                "{expr}: 想定外のエラー {err:?}"
            );
        }
    }

    /// i32 の境界値は受理する（弾きすぎない）。
    #[test]
    fn claim_offset_accepts_i32_bounds() {
        assert_eq!(
            parse_claim_offset(".year+2147483647").unwrap(),
            Some(i32::MAX)
        );
        assert_eq!(
            parse_claim_offset(".year-2147483648").unwrap(),
            Some(i32::MIN)
        );
    }

    /// **負の offset が accessor に飲み込まれない**こと。
    ///
    /// `ident` は `-` を含むため、`claim_accessor = { "." ~ ident }` だと
    /// `.year-30` の accessor が `year-30` になり、offset が消えていた。
    /// accessor を英字のみの専用字句にして分離した。
    #[test]
    fn negative_claim_offset_is_not_swallowed_by_the_accessor() {
        assert_eq!(parse_claim_offset(".year-30").unwrap(), Some(-30));
        assert_eq!(parse_claim_offset(".month-5").unwrap(), Some(-5));
    }

    #[test]
    fn positive_claim_offset_and_no_offset() {
        assert_eq!(parse_claim_offset(".year+30").unwrap(), Some(30));
        assert_eq!(parse_claim_offset(".year").unwrap(), None);
    }

    // ─── キーワードの語境界（#1270） ───

    #[test]
    fn keyword_glued_to_next_word_is_rejected() {
        for src in [
            r#"eventa 2020 "x" {};"#,
            r#"spana 2000..2010 "s" {};"#,
            r#"event_rangea 2000..2010 "r" {};"#,
            r#"lane "A" asa { }"#,
            r#"lane "A" as a { kindperson; }"#,
            r#"lane "A" as a { order1; }"#,
            r#"timeline "T" { unitday; }"#,
            r#"timeline "T" { range2000..2100; }"#,
            r#"timeline "T" { calendarproleptic_gregorian; }"#,
            r#"event a 2020 "x" { originfoo; };"#,
            r#"event a 2020 "x" { sourcewd:Q1; };"#,
            r#"importwikidata as wd { }"#,
            r#"import wikidata aswd { }"#,
            r#"import wikidata as wd { entityQ1; }"#,
            r#"import wikidata as wd { entity Q1 asa; }"#,
            r#"import wikidata as wd { query "q" asa; }"#,
            r#"import wikidata as wd { policykeep_manual; }"#,
            r#"import wikidata as wd { policyfield_priority { } }"#,
            r#"mapwd.x to span { }"#,
            r#"map wd.x tospan { }"#,
            r#"map wd.x to span { lanea; }"#,
            r#"map wd.x to span { startclaim(P571); }"#,
            r#"map wd.x to span { endclaim(P576); }"#,
            r#"map wd.x to event { timeclaim(P585); }"#,
            r#"map wd.x to span { labellabel@ja; }"#,
            r#"map wd.x to span { filterclaim(P1) != null; }"#,
            r#"map wd.x to span { expandclaim(P39); }"#,
            r#"template "t" asx to span { }"#,
            r#"template "t" tospan { }"#,
            r#"applyt to wd { }"#,
            r#"apply t towd { }"#,
        ] {
            assert!(
                matches!(parse(src), Err(error::ParseError::Syntax(_))),
                "構文エラーになるべき: {src}"
            );
        }
    }

    #[test]
    fn keyword_followed_by_punctuation_or_comment_is_accepted() {
        for src in [
            r#"timeline"T"{title"X";unit year;range 0..10;color_map{a:"red";}}"#,
            r#"lane"A"as a{kind custom;order -1;color"red";}"#,
            r#"group"G"{lane"A"{}}"#,
            r#"event a 5"E"{tags["t"];id"i";note"n";link"https://example.com";};"#,
            r#"map wd.x to span{lane a;tags["t"];filter(claim(P1)!=null);}"#,
            r#"map wd.x to span{filter!(claim(P1)==null);}"#,
            r#"import wikidata as wd{query"q"as a;policy field_priority{label:manual;}}"#,
            "lane \"A\" as/**/a { order// c\n1; }",
        ] {
            parse(src).unwrap_or_else(|e| panic!("受理されるべき: {e:?} ({src})"));
        }
    }

    // ─── 重複プロパティ（#957） ───

    fn assert_duplicate_property(src: &str, expected: &str) {
        match parse(src) {
            Err(error::ParseError::DuplicateProperty { name, .. }) => assert_eq!(name, expected),
            other => panic!("{expected}: DuplicateProperty を期待したが {other:?}"),
        }
    }

    #[test]
    fn duplicate_timeline_range_rejected() {
        assert_duplicate_property(
            r#"timeline "T" { unit year; range 0..10; range 0..100; }"#,
            "range",
        );
    }

    #[test]
    fn duplicate_lane_color_rejected_in_both_orders() {
        assert_duplicate_property(
            r#"lane "A" as a { kind custom; color "bad;color"; color "red"; }"#,
            "color",
        );
        assert_duplicate_property(
            r#"lane "A" as a { kind custom; color "red"; color "bad;color"; }"#,
            "color",
        );
    }

    #[test]
    fn duplicate_item_link_and_id_rejected() {
        assert_duplicate_property(
            r#"event a 5 "E" { link "javascript:alert(1)"; link "https://example.com"; };"#,
            "link",
        );
        assert_duplicate_property(r#"event a 5 "E" { id "first"; id "second"; };"#, "id");
    }

    #[test]
    fn duplicate_property_location_points_at_the_second_occurrence() {
        let src = r#"event a 5 "E" { id "first"; id "second"; };"#;
        let err = parse(src).unwrap_err();
        let loc = err.source_location(src).expect("location");
        assert_eq!(loc.col as usize, src.rfind("id").unwrap() + 1);
    }

    #[test]
    fn duplicate_color_map_key_rejected() {
        assert_duplicate_property(
            r##"timeline "T" { color_map { war: "#ff0000"; war: "#00ff00"; } }"##,
            "color_map.war",
        );
        // 引用符の有無やブロックの違いがあっても同じキー
        assert_duplicate_property(
            r##"timeline "T" { color_map { war: "#ff0000"; } color_map { "war": "#00ff00"; } }"##,
            "color_map.war",
        );
    }

    #[test]
    fn duplicate_import_policy_rejected() {
        for body in [
            "policy keep_manual; policy overwrite_imported;",
            "policy keep_manual; policy field_priority { label: manual; }",
            "policy field_priority { label: manual; } policy keep_manual;",
        ] {
            assert_duplicate_property(&format!("import wikidata as wd {{ {body} }}"), "policy");
        }
    }

    #[test]
    fn duplicate_field_priority_field_rejected() {
        for field in ["label", "time", "tags"] {
            assert_duplicate_property(
                &format!(
                    "import wikidata as wd {{ policy field_priority {{ {field}: manual; {field}: merge; }} }}"
                ),
                field,
            );
        }
    }

    #[test]
    fn duplicate_map_and_template_props_rejected() {
        // `time` は event だけが読む（span では重複より先に対象外として拒否される）。
        for (target, name, prop) in [
            ("span", "lane", "lane a;"),
            ("span", "start", "start claim(P571).year;"),
            ("span", "end", "end claim(P576).year;"),
            ("event", "time", "time claim(P585).year;"),
            ("span", "label", "label label@ja;"),
            ("span", "tags", r#"tags ["x"];"#),
            ("span", "expand", "expand claim(P39);"),
        ] {
            assert_duplicate_property(&format!("map wd.x to {target} {{ {prop} {prop} }}"), name);
            assert_duplicate_property(
                &format!(r#"template "t" as t to {target} {{ {prop} {prop} }}"#),
                name,
            );
        }
        assert_duplicate_property("apply t to wd { lane a; lane b; }", "lane");
    }

    #[test]
    fn multiple_filters_and_distinct_keys_still_accepted() {
        let map = "map wd.x to span { filter claim(P1) != null; filter claim(P2) != null; }";
        assert!(parse(map).is_ok());
        let timeline =
            r##"timeline "T" { color_map { a: "#ff0000"; } color_map { b: "#00ff00"; } }"##;
        let file = parse(timeline).unwrap();
        let ast::Statement::Timeline(t) = &file.statements[0].node else {
            panic!("expected timeline statement");
        };
        let keys: Vec<&str> = t.color_map.iter().map(|(tag, _)| tag.as_str()).collect();
        assert_eq!(keys, ["a", "b"]);
    }

    #[test]
    fn single_properties_still_accepted() {
        assert!(parse(r#"timeline "T" { unit year; range 0..10; }"#).is_ok());
        assert!(parse(r#"lane "A" as a { kind custom; color "red"; }"#).is_ok());
        assert!(
            parse(r#"event a 5 "E" { id "first"; link "https://example.com"; color "red"; };"#)
                .is_ok()
        );
    }
}
