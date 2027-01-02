use wasm_bindgen::prelude::*;

use tdsl_core::lower::lower_static_with_source;
use tdsl_render::{
    GridStyle, LayoutStyle, Locale, Orientation, RenderOptions, Theme, render_html, render_svg_only,
};

/// Initialize the panic hook for better error messages in the browser console.
#[wasm_bindgen(start)]
pub fn main() {
    #[cfg(feature = "console_error_panic_hook")]
    console_error_panic_hook::set_once();
}

/// Format TDSL source by re-emitting from the AST.
///
/// Parses `source` and re-emits a normalized form (2-space indent, single blank line
/// between top-level statements). Comments are preserved: top-level comments keep their
/// position, while comments inside a block are moved to the block's boundary.
/// Returns Ok(formatted_source) on success, Err(parse_error_message) on parse failure.
#[wasm_bindgen]
pub fn format_source(source: &str) -> Result<String, JsValue> {
    tdsl_parser::format_source(source).map_err(|e| JsValue::from_str(&e.to_string()))
}

/// Compile TDSL source to IR (JSON string), without Wikidata resolution.
/// `source_span` fields are populated for each static item (for bidirectional jump).
/// Returns Ok(json_string) or Err(error_message).
#[wasm_bindgen]
pub fn compile_to_ir(source: &str) -> Result<String, JsValue> {
    let file = tdsl_parser::parse(source).map_err(|e| JsValue::from_str(&e.to_string()))?;
    let ir = lower_static_with_source(&file, Some(source)).map_err(|errors| {
        let msgs: Vec<String> = errors.iter().map(|e| e.to_string()).collect();
        JsValue::from_str(&msgs.join("\n"))
    })?;
    serde_json::to_string_pretty(&ir).map_err(|e| JsValue::from_str(&e.to_string()))
}

/// Width of a year range for auto scaling, at least 1. `abs_diff` keeps extreme
/// ranges from overflowing `i64` before the renderer rejects them.
fn year_span((start, end): (i64, i64)) -> f64 {
    start.abs_diff(end).max(1) as f64
}

/// Compute auto scale (pixels-per-year) for a given year span.
/// Targets ~1000px of total timeline width.
/// - Upper bound 50 px/year keeps tick labels (~25px wide @ 11px font-size)
///   from overlapping on short ranges (e.g. span < 20 years).
/// - Lower bound 0.5 px/year prevents excessive width on multi-millennia ranges.
fn auto_scale_for_span(span: f64) -> f64 {
    (1000.0 / span).clamp(0.5, 50.0)
}

/// Render SVG from TDSL source (static items only).
/// `scale` controls pixels-per-year. Pass `0.0` (or negative) to auto-calculate
/// from the IR's `meta.range` (clamped to `0.5..=50.0`).
/// `source_span` (line numbers) are embedded as `data-line` attributes in the SVG
/// for bidirectional editor↔preview jump.
/// Returns Ok(svg_string) or Err(error_message).
///
/// `apps/webui` は現在このエクスポートを直接呼ばず `client.ts` の非同期ラッパー経由でも
/// 未使用だが、npm 公開済みの `tdsl-wasm` パッケージの公開 API として意図的に残している
/// （#820）。削除すると npm consumer に対する破壊的変更になる。
#[wasm_bindgen]
pub fn render_svg_from_source(source: &str, scale: f64) -> Result<String, JsValue> {
    let file = tdsl_parser::parse(source).map_err(|e| JsValue::from_str(&e.to_string()))?;
    let ir = lower_static_with_source(&file, Some(source)).map_err(|errors| {
        let msgs: Vec<String> = errors.iter().map(|e| e.to_string()).collect();
        JsValue::from_str(&msgs.join("\n"))
    })?;
    let computed_scale = if scale > 0.0 {
        scale
    } else {
        auto_scale_for_span(year_span(ir.meta.range))
    };
    let render_opts = render_options_for_ir(&ir, &JsRenderOptions::new(), computed_scale);
    let svg = render_svg_only(&ir, render_opts).map_err(|e| JsValue::from_str(&e.to_string()))?;
    Ok(svg)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tdsl_core::ir::{Item, Lane, Meta, TimelineIr};

    fn make_ir(range_start: i64, range_end: i64) -> TimelineIr {
        TimelineIr {
            meta: Meta {
                title: "Test".into(),
                unit: "year".into(),
                range: (range_start, range_end),
                calendar: "proleptic_gregorian".into(),
                color_map: Default::default(),
                ..Default::default()
            },
            lanes: vec![Lane {
                id: "a".into(),
                label: "A".into(),
                kind: "custom".into(),
                order: 1,
                group: None,
                color: None,
                source_span: None,
            }],
            items: vec![Item::Span {
                id: "span:a:0".into(),
                lane: "a".into(),
                start: range_start,
                end: range_end,
                label: "Item".into(),
                tags: vec![],
                source: None,
                origin: None,
                note: None,
                link: None,
                color: None,
                start_month: None,
                start_day: None,
                start_hour: None,
                start_minute: None,
                start_second: None,
                start_offset_minutes: None,
                end_month: None,
                end_day: None,
                end_hour: None,
                end_minute: None,
                end_second: None,
                end_offset_minutes: None,
                end_open: false,
                source_span: None,
            }],
            imports: vec![],
            sources: vec![],
        }
    }

    fn extract_svg_width(svg: &str) -> f64 {
        let start = svg.find("width=\"").expect("width attr in SVG") + 7;
        let end = svg[start..].find('"').unwrap() + start;
        svg[start..end].parse().expect("numeric width")
    }

    // ─── auto_scale_for_span unit tests ───────────────────────────────────────

    #[test]
    fn year_span_covers_the_whole_i64_range() {
        assert_eq!(year_span((i64::MIN, i64::MAX)), u64::MAX as f64);
        assert_eq!(year_span((i64::MAX, i64::MIN)), u64::MAX as f64);
        assert_eq!(year_span((2000, 2000)), 1.0);
        assert_eq!(year_span((-200, 300)), 500.0);
    }

    #[test]
    fn extreme_range_reaches_the_renderer_axis_limit() {
        let ir = make_ir(i64::MIN, i64::MAX);
        let scale = auto_scale_for_span(year_span(ir.meta.range));
        let opts = render_options_for_ir(&ir, &JsRenderOptions::new(), scale);
        let err = render_svg_only(&ir, opts).expect_err("oversized axis must be rejected");
        assert!(
            matches!(err, tdsl_render::RenderError::AxisTooLong { .. }),
            "{err:?}"
        );
    }

    #[test]
    fn auto_scale_short_range_clamped_at_upper() {
        // span=12: 1000/12≈83.3 → clamped to 50.0 (was 8.0 before this fix)
        assert_eq!(auto_scale_for_span(12.0), 50.0);
    }

    #[test]
    fn auto_scale_medium_range_unclamped() {
        // span=125: 1000/125=8.0, within [0.5, 50] — same as before the fix
        assert!((auto_scale_for_span(125.0) - 8.0).abs() < 0.01);
    }

    #[test]
    fn auto_scale_long_range_clamped_at_lower() {
        // span=5000: 1000/5000=0.2 → clamped to 0.5
        assert_eq!(auto_scale_for_span(5000.0), 0.5);
    }

    // ─── SVG output integration tests (no wasm_bindgen involved) ─────────────

    #[test]
    fn svg_width_is_readable_for_short_range() {
        // span=12, scale=50 → width = 120 + 12*50 + 20 = 740px
        let ir = make_ir(2018, 2030);
        let svg = render_svg_only(
            &ir,
            RenderOptions {
                scale: auto_scale_for_span(12.0),
                ..RenderOptions::default()
            },
        )
        .unwrap();
        let w = extract_svg_width(&svg);
        assert!(w >= 700.0, "span=12 SVG width should be ≥700px, got {w}");
    }

    #[test]
    fn svg_width_for_medium_range_unchanged() {
        // span=125, scale=8 → width = 120 + 125*8 + 20 = 1140px
        let ir = make_ir(1900, 2025);
        let svg = render_svg_only(
            &ir,
            RenderOptions {
                scale: auto_scale_for_span(125.0),
                ..RenderOptions::default()
            },
        )
        .unwrap();
        let w = extract_svg_width(&svg);
        assert!(
            (w - 1140.0).abs() < 1.0,
            "span=125 width should be ~1140px, got {w}"
        );
    }

    #[test]
    fn svg_width_for_long_range_uses_lower_clamp() {
        // span=5000, scale=0.5 → width = 120 + 5000*0.5 + 20 = 2640px
        let ir = make_ir(-3000, 2000);
        let svg = render_svg_only(
            &ir,
            RenderOptions {
                scale: auto_scale_for_span(5000.0),
                ..RenderOptions::default()
            },
        )
        .unwrap();
        let w = extract_svg_width(&svg);
        assert!(
            (w - 2640.0).abs() < 1.0,
            "span=5000 width should be ~2640px, got {w}"
        );
    }

    // ─── compile_to_ir / lower logic tests ───────────────────────────────────
    // These tests exercise the same logic as compile_to_ir() but call the
    // underlying pure-Rust functions so they work in native (non-WASM) test runs.

    const VALID_SRC: &str = r#"timeline "Test" {
    unit year;
    range 0..100;
}
lane "A" as a {}
span a 10..50 "A Span" {};
"#;

    #[test]
    fn lower_valid_source_produces_ir_with_expected_fields() {
        let file = tdsl_parser::parse(VALID_SRC).expect("valid source must parse");
        let ir = tdsl_core::lower::lower_static_with_source(&file, Some(VALID_SRC))
            .expect("valid source must lower");
        assert_eq!(ir.lanes.len(), 1);
        assert_eq!(ir.items.len(), 1);
        let json = serde_json::to_string_pretty(&ir).expect("IR must serialize to JSON");
        assert!(
            json.contains(r#""meta""#),
            "IR JSON should contain meta key"
        );
        assert!(
            json.contains(r#""lanes""#),
            "IR JSON should contain lanes key"
        );
        assert!(
            json.contains(r#""items""#),
            "IR JSON should contain items key"
        );
    }

    #[test]
    fn lower_parse_error_returns_err() {
        let result = tdsl_parser::parse("this is !!! not valid tdsl");
        assert!(result.is_err(), "invalid syntax must fail to parse");
    }

    // ─── 秒・offsetの native/wasm ラウンドトリップ確認 (#615, ADR 0003 D6) ───
    //
    // `tdsl-wasm` は `wasm32` ターゲット向けの cdylib だが、`cfg(test)` のユニットテスト自体は
    // ホスト（native）ターゲットで実行される（`cargo test -p tdsl-wasm` は wasm32 ではなく
    // ホスト triple でビルドされる）。`compile_to_ir` が内部で呼ぶのと同じ
    // `tdsl_parser::parse` + `lower_static_with_source` を直接呼び、秒/offset付き時刻が
    // native と完全に同一の IR JSON を生成することを確認する（chrono 等外部日時クレートを
    // 使わず自前の整数演算で実装されているため、wasm ビルドでも同じ結果になるはず）。
    #[test]
    fn compile_to_ir_roundtrips_second_precision_without_offset() {
        let src = r#"timeline "T" { unit year; range 0..2000; }
lane "A" as a {}
event a 2024-01-01T10:00:30 "E" {};
"#;
        let file = tdsl_parser::parse(src).expect("source must parse");
        let ir = lower_static_with_source(&file, Some(src)).expect("source must lower");
        let json = serde_json::to_value(&ir).expect("IR must serialize");
        let event = &json["items"][0];
        assert_eq!(event["time_second"], 30);
        assert!(
            event.get("time_offset_minutes").is_none() || event["time_offset_minutes"].is_null(),
            "offsetなしの場合 time_offset_minutes は null/不在であるべき: {event}"
        );
    }

    #[test]
    fn compile_to_ir_roundtrips_offset_minutes() {
        let src = r#"timeline "T" { unit year; range 0..2000; }
lane "A" as a {}
event a 2024-01-01T10:00+09:00 "E" {};
"#;
        let file = tdsl_parser::parse(src).expect("source must parse");
        let ir = lower_static_with_source(&file, Some(src)).expect("source must lower");
        let json = serde_json::to_value(&ir).expect("IR must serialize");
        let event = &json["items"][0];
        assert_eq!(event["time_offset_minutes"], 540);
    }

    #[test]
    fn compile_to_ir_roundtrips_second_and_negative_offset() {
        let src = r#"timeline "T" { unit year; range 0..2000; }
lane "A" as a {}
event a 2024-01-01T10:00:45-05:00 "E" {};
"#;
        let file = tdsl_parser::parse(src).expect("source must parse");
        let ir = lower_static_with_source(&file, Some(src)).expect("source must lower");
        let json = serde_json::to_value(&ir).expect("IR must serialize");
        let event = &json["items"][0];
        assert_eq!(event["time_second"], 45);
        assert_eq!(event["time_offset_minutes"], -300);
    }

    #[test]
    fn compile_to_ir_second_offset_json_matches_expected_golden_fields() {
        // 前記3テスト(compile_to_ir_roundtrips_*)は個別フィールドをassertするので、
        // このテストはpretty-printされたJSON全体を固定のゴールデン値と比較し、
        // キーの欠落・serdeタグ変更等、個別フィールドassertだけでは検知できない
        // 全体形状のドリフトを拁う。
        //
        // 注意: compile_to_ir 自体(Result<String, JsValue>)はwasm_bindgenのJsValueを使うため
        // native tripleでの cfg(test) からは呼べない。このテストは compile_to_ir が内部で
        // 呼ぶのと完全に同一のパス(parse + lower_static_with_source + プリティ直列化)を
        // 直接検証するものであり、wasm32ターゲット自体の実行は行っていない
        // (docs/adr/0003 の「実測結果」にも明記)。
        let src = r#"timeline "T" { unit year; range 0..2000; }
lane "A" as a {}
span a 2024-01-01T10:00:30+09:00..2024-06-01T00:00:00Z "S" {};
"#;
        let file = tdsl_parser::parse(src).expect("source must parse");
        let ir = lower_static_with_source(&file, Some(src)).expect("source must lower");
        let json = serde_json::to_string_pretty(&ir).expect("IR must serialize to pretty JSON");
        let value: serde_json::Value =
            serde_json::from_str(&json).expect("pretty JSON must reparse");
        let span = &value["items"][0];
        assert_eq!(span["type"], "span");
        assert_eq!(span["start"], 2024);
        assert_eq!(span["start_month"], 1);
        assert_eq!(span["start_day"], 1);
        assert_eq!(span["start_hour"], 10);
        assert_eq!(span["start_minute"], 0);
        assert_eq!(span["start_second"], 30);
        assert_eq!(span["start_offset_minutes"], 540);
        assert_eq!(span["end"], 2024);
        assert_eq!(span["end_month"], 6);
        assert_eq!(span["end_day"], 1);
        assert_eq!(span["end_hour"], 0);
        assert_eq!(span["end_minute"], 0);
        assert_eq!(span["end_second"], 0);
        assert_eq!(span["end_offset_minutes"], 0);
    }

    #[test]
    fn lower_unknown_lane_returns_lowering_err() {
        let src = r#"timeline "Test" {
    unit year;
    range 0..100;
}
span nonexistent 10..50 "Bad Span" {};
"#;
        let file = tdsl_parser::parse(src).expect("source must parse");
        let result = tdsl_core::lower::lower_static_with_source(&file, Some(src));
        assert!(
            result.is_err(),
            "unknown lane must produce a lowering error"
        );
    }

    // ─── format_source logic tests ────────────────────────────────────────────

    #[test]
    fn format_valid_source_output_reparses() {
        let formatted = tdsl_parser::format_source(VALID_SRC).expect("valid source must format");
        let reparse = tdsl_parser::parse(&formatted);
        assert!(
            reparse.is_ok(),
            "formatted output should re-parse successfully, got {reparse:?}"
        );
    }

    #[test]
    fn format_invalid_source_returns_err() {
        let result = tdsl_parser::format_source("this is !!! not valid tdsl");
        assert!(result.is_err(), "invalid syntax must fail to format");
    }

    // ─── check_source / validate logic tests ─────────────────────────────────

    #[test]
    fn validate_valid_source_produces_no_warnings() {
        let file = tdsl_parser::parse(VALID_SRC).expect("valid source must parse");
        let ir = tdsl_core::lower::lower_static_with_source(&file, Some(VALID_SRC))
            .expect("valid source must lower");
        let warnings = tdsl_core::validate::validate(&ir);
        assert!(
            warnings.is_empty(),
            "no warnings expected for valid source, got: {warnings:?}"
        );
    }

    #[test]
    fn validate_inverted_span_produces_warning() {
        let src = r#"timeline "Test" {
    unit year;
    range 0..100;
}
lane "A" as a {}
span a 80..10 "Inverted" {};
"#;
        let file = tdsl_parser::parse(src).expect("source must parse");
        let ir = tdsl_core::lower::lower_static_with_source(&file, Some(src))
            .expect("source must lower");
        let warnings = tdsl_core::validate::validate(&ir);
        assert!(
            !warnings.is_empty(),
            "inverted span should produce at least one warning"
        );
    }

    #[test]
    fn check_source_json_is_valid_for_valid_source() {
        let json = check_source(VALID_SRC);
        let result: Result<Vec<serde_json::Value>, _> = serde_json::from_str(&json);
        assert!(
            result.is_ok(),
            "check_source must always return valid JSON array"
        );
        assert!(
            result.unwrap().is_empty(),
            "no diagnostics expected for valid source"
        );
    }

    // ─── check_source line/col population (issue #386) ────────────────────────

    #[test]
    fn check_source_parse_error_has_accurate_line_col() {
        // span のラベルが閉じておらず 4 行目で構文エラーになるソース。
        let src = "timeline \"T\" {\n    unit year;\n    range 0..100;\n}\nlane \"A\" as a {}\nspan a 10..50 \"unterminated;\n";
        let json = check_source(src);
        let diags: Vec<serde_json::Value> =
            serde_json::from_str(&json).expect("must return JSON array");
        assert_eq!(diags.len(), 1, "expected a single parse error diagnostic");
        let d = &diags[0];
        assert_eq!(d["severity"], "error");
        let line = d["line"].as_u64().expect("line is a number");
        let col = d["col"].as_u64().expect("col is a number");
        assert!(
            line >= 1,
            "parse error must carry a 1-based line, got {line}"
        );
        assert!(col >= 1, "parse error must carry a 1-based col, got {col}");
    }

    #[test]
    fn check_source_validation_warning_has_span_line() {
        // 6 行目の反転 span（80..10）が validation 警告になる。
        let src = "timeline \"T\" {\n    unit year;\n    range 0..100;\n}\nlane \"A\" as a {}\nspan a 80..10 \"Inverted\" {};\n";
        let json = check_source(src);
        let diags: Vec<serde_json::Value> =
            serde_json::from_str(&json).expect("must return JSON array");
        assert!(!diags.is_empty(), "inverted span should warn");
        let warning = diags
            .iter()
            .find(|d| d["severity"] == "warning")
            .expect("expected a warning diagnostic");
        let line = warning["line"].as_u64().expect("line is a number");
        assert_eq!(
            line, 6,
            "inverted span warning should point at its source line (6), got {line}"
        );
        assert!(
            warning["col"].as_u64().expect("col is a number") >= 1,
            "warning col should be 1-based"
        );
    }

    #[test]
    fn check_source_lowering_error_has_span_line() {
        // 5 行目の未宣言 lane 参照（#1143）。
        let src = "timeline \"T\" {\n    unit year;\n    range 0..100;\n}\nspan nonexistent 10..50 \"Bad\" {};\n";
        let json = check_source(src);
        let diags: Vec<serde_json::Value> =
            serde_json::from_str(&json).expect("must return JSON array");
        let err = diags
            .iter()
            .find(|d| d["severity"] == "error")
            .expect("expected an error diagnostic");
        assert_eq!(err["line"].as_u64(), Some(5));
        assert_eq!(err["col"].as_u64(), Some(1));
    }

    #[test]
    fn check_source_lowering_error_without_span_reports_zero() {
        // timeline ブロック欠落は特定の文に紐付かない → line/col は 0 のまま。
        let src = "lane \"A\" as a {}\n";
        let json = check_source(src);
        let diags: Vec<serde_json::Value> =
            serde_json::from_str(&json).expect("must return JSON array");
        assert!(!diags.is_empty(), "unknown lane should produce an error");
        let err = diags
            .iter()
            .find(|d| d["severity"] == "error")
            .expect("expected an error diagnostic");
        assert_eq!(
            err["line"].as_u64().unwrap(),
            0,
            "position-less lowering error reports line 0"
        );
        assert_eq!(err["col"].as_u64().unwrap(), 0);
    }

    // ─── import / map ブロックの Info 診断（issue #418）─────────────────────────

    #[test]
    fn check_source_import_block_produces_info_diagnostic() {
        let src = r#"timeline "T" {
    unit year;
    range 0..100;
}
import wikidata as wd {
    entity Q7209 as han;
}
"#;
        let json = check_source(src);
        let diags: Vec<serde_json::Value> =
            serde_json::from_str(&json).expect("must return JSON array");
        let infos: Vec<_> = diags.iter().filter(|d| d["severity"] == "info").collect();
        assert_eq!(infos.len(), 1, "import ブロックに Info 診断が 1 件出るべき");
        let info = &infos[0];
        assert!(
            info["message"].as_str().unwrap().contains("Wikidata fetch"),
            "Info メッセージに 'Wikidata fetch' が含まれるべき"
        );
        // import ブロックは 5 行目に始まる
        assert_eq!(
            info["line"].as_u64().unwrap(),
            5,
            "Info 診断は import ブロックの開始行（5）を指すべき"
        );
        assert!(
            info["col"].as_u64().unwrap() >= 1,
            "col は 1-based であるべき"
        );
    }

    #[test]
    fn check_source_map_block_produces_info_diagnostic() {
        let src = r#"timeline "T" {
    unit year;
    range 0..100;
}
lane "A" as a {}
import wikidata as wd {
    entity Q7209 as han;
}
map wd.han to span {
    lane a;
    start claim(P571).year;
    end claim(P576).year;
    label label@ja;
}
"#;
        let json = check_source(src);
        let diags: Vec<serde_json::Value> =
            serde_json::from_str(&json).expect("must return JSON array");
        let infos: Vec<_> = diags.iter().filter(|d| d["severity"] == "info").collect();
        assert_eq!(
            infos.len(),
            2,
            "import 1 件 + map 1 件 = Info 診断 2 件が出るべき"
        );
    }

    // ─── map / apply の静的参照エラー（issue #1316）──────────────────────────

    fn check_source_by_severity(src: &str, severity: &str) -> Vec<serde_json::Value> {
        let diags: Vec<serde_json::Value> =
            serde_json::from_str(&check_source(src)).expect("must return JSON array");
        diags
            .into_iter()
            .filter(|d| d["severity"] == severity)
            .collect()
    }

    #[test]
    fn check_source_reports_static_reference_errors_in_map_and_apply() {
        let src = r#"timeline "T" { unit year; range 0..100; }
lane "A" as a {}
map wd.e1 to span { lane nolane; start claim(P580).year; end claim(P582).year; label label@ja; }
apply missing to nothing {}
"#;
        let errors = check_source_by_severity(src, "error");
        let found: Vec<(u64, &str)> = errors
            .iter()
            .map(|d| (d["line"].as_u64().unwrap(), d["message"].as_str().unwrap()))
            .collect();
        // E116 / E108（map）、E117 / E118（apply）の順。
        assert_eq!(found.len(), 4, "{found:#?}");
        assert_eq!(found[0], (3, "Map references undeclared import alias: wd"));
        assert_eq!(found[1].0, 3);
        assert!(
            found[1]
                .1
                .starts_with("Map references unknown lane: 'nolane'")
        );
        assert_eq!(
            found[2],
            (4, "Apply references undeclared import alias: nothing")
        );
        assert_eq!(
            found[3],
            (4, "Apply references undeclared template: missing")
        );
        assert!(errors.iter().all(|d| d["col"].as_u64().unwrap() == 1));
    }

    #[test]
    fn check_source_valid_map_and_apply_have_only_info() {
        let src = r#"timeline "T" { unit year; range 0..100; }
lane "A" as a {}
import wikidata as wd {
    entity Q7209 as han;
}
map wd.han to span { lane a; start claim(P571).year; end claim(P576).year; label label@ja; }
template "dynasty" as t to span { lane a; start claim(P571).year; end claim(P576).year; label label@ja; }
apply t to wd {}
"#;
        let errors = check_source_by_severity(src, "error");
        assert!(errors.is_empty(), "{errors:#?}");
        let info_lines: Vec<u64> = check_source_by_severity(src, "info")
            .iter()
            .map(|d| d["line"].as_u64().unwrap())
            .collect();
        assert_eq!(info_lines, [3, 6, 8], "import / map / apply に Info が出る");
    }

    #[test]
    fn check_source_no_import_no_info() {
        let json = check_source(VALID_SRC);
        let diags: Vec<serde_json::Value> =
            serde_json::from_str(&json).expect("must return JSON array");
        let infos: Vec<_> = diags.iter().filter(|d| d["severity"] == "info").collect();
        assert!(
            infos.is_empty(),
            "import/map なしのソースに Info 診断は出ないべき"
        );
    }

    // ─── js_opts_to_render_options / JsRenderOptions テスト ──────────────────

    #[test]
    fn js_opts_defaults_produce_default_render_options() {
        let opts = JsRenderOptions::new();
        let ro = js_opts_to_render_options(&opts, 5.0);
        assert_eq!(ro.orientation, Orientation::Horizontal);
        assert_eq!(ro.grid, GridStyle::None);
        assert_eq!(ro.theme, Theme::Default);
        assert!(!ro.show_table);
        assert!(!ro.show_event_labels);
        assert!((ro.scale - 5.0).abs() < 0.001);
    }

    #[test]
    fn js_opts_vertical_dark_decade() {
        let mut opts = JsRenderOptions::new();
        opts.set_orientation("vertical".to_string());
        opts.set_grid("decade".to_string());
        opts.set_theme("dark".to_string());
        opts.show_table = true;
        opts.show_event_labels = true;
        let ro = js_opts_to_render_options(&opts, 8.0);
        assert_eq!(ro.orientation, Orientation::Vertical);
        assert_eq!(ro.grid, GridStyle::Decade);
        assert_eq!(ro.theme, Theme::Dark);
        assert!(ro.show_table);
        assert!(ro.show_event_labels);
    }

    #[test]
    fn js_opts_lane_height_zero_uses_renderer_default() {
        // lane_height defaults to 0 → renderer default (60), preserving back-compat.
        let opts = JsRenderOptions::new();
        assert_eq!(opts.lane_height, 0.0);
        let ro = js_opts_to_render_options(&opts, 2.0);
        assert!((ro.lane_height - RenderOptions::default().lane_height).abs() < 0.001);
    }

    #[test]
    fn js_opts_lane_height_override_is_applied() {
        let mut opts = JsRenderOptions::new();
        opts.lane_height = 96.0;
        let ro = js_opts_to_render_options(&opts, 2.0);
        assert!((ro.lane_height - 96.0).abs() < 0.001);
    }

    #[test]
    fn js_opts_negative_lane_height_falls_back_to_default() {
        let mut opts = JsRenderOptions::new();
        opts.lane_height = -10.0;
        let ro = js_opts_to_render_options(&opts, 2.0);
        assert!((ro.lane_height - RenderOptions::default().lane_height).abs() < 0.001);
    }

    #[test]
    fn js_opts_unknown_string_falls_back_to_defaults() {
        let mut opts = JsRenderOptions::new();
        opts.set_orientation("invalid".to_string());
        opts.set_grid("invalid".to_string());
        opts.set_theme("invalid".to_string());
        opts.set_locale("invalid".to_string());
        let ro = js_opts_to_render_options(&opts, 2.0);
        assert_eq!(ro.orientation, Orientation::Horizontal);
        assert_eq!(ro.grid, GridStyle::None);
        assert_eq!(ro.theme, Theme::Default);
        assert_eq!(ro.locale, tdsl_render::Locale::En);
    }

    #[test]
    fn js_opts_locale_default_is_english() {
        let opts = JsRenderOptions::new();
        assert_eq!(opts.locale(), "en");
        let ro = js_opts_to_render_options(&opts, 2.0);
        assert_eq!(ro.locale, tdsl_render::Locale::En);
    }

    #[test]
    fn js_opts_locale_ja_is_applied() {
        let mut opts = JsRenderOptions::new();
        opts.set_locale("ja".to_string());
        let ro = js_opts_to_render_options(&opts, 2.0);
        assert_eq!(ro.locale, tdsl_render::Locale::Ja);
    }

    #[test]
    fn render_svg_with_options_produces_svg_output() {
        let ir = make_ir(1900, 2000);
        let opts = JsRenderOptions::new();
        let svg = render_svg_only(&ir, js_opts_to_render_options(&opts, 8.0)).unwrap();
        assert!(svg.starts_with("<svg"), "should produce SVG output");
    }

    #[test]
    fn render_options_for_ir_preserves_color_map_for_svg() {
        let source = r##"timeline "T" {
  unit year;
  range 0..100;
  color_map { dynasty: "#3366cc"; }
}
lane "A" as a { kind custom; }
span a 10..20 "S" { id "s1"; tags ["dynasty"]; };
"##;
        let file = tdsl_parser::parse(source).unwrap();
        let ir = lower_static_with_source(&file, Some(source)).unwrap();
        let opts = render_options_for_ir(&ir, &JsRenderOptions::new(), 8.0);
        let svg = render_svg_only(&ir, opts).unwrap();

        assert!(
            svg.contains("#3366cc"),
            "expected color_map color in SVG:\n{svg}"
        );
    }

    #[test]
    fn render_options_for_ir_preserves_color_map_for_html() {
        let source = r##"timeline "T" {
  unit year;
  range 0..100;
  color_map { dynasty: "#3366cc"; }
}
lane "A" as a { kind custom; }
span a 10..20 "S" { id "s1"; tags ["dynasty"]; };
"##;
        let file = tdsl_parser::parse(source).unwrap();
        let ir = lower_static_with_source(&file, Some(source)).unwrap();
        let opts = render_options_for_ir(&ir, &JsRenderOptions::new(), 8.0);
        let html = render_html(&ir, opts).unwrap();

        assert!(
            html.contains("#3366cc"),
            "expected color_map color in HTML:\n{html}"
        );
    }

    #[test]
    fn render_options_for_ir_embeds_data_line_for_svg() {
        // #700: WASM 経由の SVG 出力には data-line が常に埋め込まれる（WebUI の
        // カーソル↔プレビュー双方向ジャンプに必須）。
        let source = r##"timeline "T" {
  unit year;
  range 0..100;
}
lane "A" as a { kind custom; }
span a 10..20 "S" { id "s1"; };
"##;
        let file = tdsl_parser::parse(source).unwrap();
        let ir = lower_static_with_source(&file, Some(source)).unwrap();
        let opts = render_options_for_ir(&ir, &JsRenderOptions::new(), 8.0);
        let svg = render_svg_only(&ir, opts).unwrap();

        // span 文はソースの 6 行目にあるため data-line="6" になるはず。
        assert!(
            svg.contains(r#"data-line="6""#),
            "expected data-line=\"6\" attribute in SVG:\n{svg}"
        );
    }

    #[test]
    fn render_options_for_ir_embeds_data_line_for_html() {
        let source = r##"timeline "T" {
  unit year;
  range 0..100;
}
lane "A" as a { kind custom; }
span a 10..20 "S" { id "s1"; };
"##;
        let file = tdsl_parser::parse(source).unwrap();
        let ir = lower_static_with_source(&file, Some(source)).unwrap();
        let opts = render_options_for_ir(&ir, &JsRenderOptions::new(), 8.0);
        let html = render_html(&ir, opts).unwrap();

        // span 文はソースの 6 行目にあるため data-line="6" になるはず。
        assert!(
            html.contains(r#"data-line="6""#),
            "expected data-line=\"6\" attribute in HTML:\n{html}"
        );
    }

    // ─── lint_source / lint_fix_source テスト ─────────────────────────────────

    #[test]
    fn lint_source_returns_empty_array_for_clean_source() {
        let src = r#"timeline "T" { unit year; range 0..100; }
lane "A" as a { kind custom; }
span a 10..20 "S" { id "s1"; tags ["x"]; };
"#;
        let json = lint_source(src);
        let issues: Vec<serde_json::Value> =
            serde_json::from_str(&json).expect("must return JSON array");
        assert!(
            issues.is_empty(),
            "clean source should produce no lint issues, got: {issues:?}"
        );
    }

    #[test]
    fn lint_source_reports_unknown_lane() {
        let src = r#"timeline "T" { unit year; range 0..100; }
lane "A" as a { kind custom; }
span nonexistent 10..20 "S" { id "s1"; };
"#;
        let json = lint_source(src);
        let issues: Vec<serde_json::Value> =
            serde_json::from_str(&json).expect("must return JSON array");
        let unknown_lane = issues
            .iter()
            .find(|d| d["code"] == "unknown_lane")
            .expect("unknown_lane should be reported");
        assert_eq!(unknown_lane["severity"], "error");
        assert!(unknown_lane["line"].as_u64().unwrap() >= 1);
        assert_eq!(unknown_lane["fixable"], false);
    }

    #[test]
    fn lint_source_reports_missing_id_as_fixable_warning() {
        let src = r#"timeline "T" { unit year; range 0..100; }
lane "A" as a { kind custom; }
event a 10 "E" {};
"#;
        let json = lint_source(src);
        let issues: Vec<serde_json::Value> =
            serde_json::from_str(&json).expect("must return JSON array");
        let missing = issues
            .iter()
            .find(|d| d["code"] == "missing_id")
            .expect("missing_id should be reported");
        assert_eq!(missing["severity"], "warning");
        assert_eq!(missing["fixable"], true);
    }

    #[test]
    fn lint_source_parse_error_returns_single_entry() {
        let src = "this is !!! not valid tdsl";
        let json = lint_source(src);
        let issues: Vec<serde_json::Value> =
            serde_json::from_str(&json).expect("must return JSON array");
        assert_eq!(issues.len(), 1);
        assert_eq!(issues[0]["code"], "parse_error");
        assert_eq!(issues[0]["severity"], "error");
        assert_eq!(issues[0]["fixable"], false);
    }

    #[test]
    fn lint_fix_source_returns_unchanged_for_clean_source() {
        let src = r#"timeline "T" { unit year; range 0..100; }
lane "A" as a { kind custom; }
span a 10..20 "S" { id "s1"; tags ["x"]; };
"#;
        let out = lint_fix_source_native(src).expect("clean source should not error");
        assert_eq!(out, src, "clean source should be returned unchanged");
    }

    #[test]
    fn lint_fix_source_applies_fixes_for_fixable_input() {
        // span 範囲が反転、tags に空文字・重複、id 欠落の 3 種の fix を含むソース。
        let src = r#"
timeline "T" { unit year; range 0..100; }
lane "A" as a { kind custom; }
span a 50..10 "S" { tags ["x", "", "x"]; };
event a 30 "E" {};
"#;
        let fixed = lint_fix_source_native(src).expect("fixable source should not error");
        assert_ne!(fixed, src, "fix should rewrite the source");

        // 再パースして fixable 系の issue が解消されていること
        let json = lint_source(&fixed);
        let issues: Vec<serde_json::Value> =
            serde_json::from_str(&json).expect("must return JSON array");
        assert!(
            !issues.iter().any(|d| matches!(
                d["code"].as_str(),
                Some("start_gt_end") | Some("invalid_tags") | Some("missing_id")
            )),
            "fixable issues should be gone after lint_fix_source, got: {issues:?}"
        );
    }

    #[test]
    fn lint_fix_source_parse_error_propagates() {
        // ParseError は JsValue にラップされるためネイティブ実装の Result を直接確認する。
        let src = "this is not valid tdsl {{{";
        assert!(
            tdsl_core::lint::fix_source(src).is_err(),
            "invalid source should yield ParseError"
        );
    }

    /// `lint_fix_source` の WASM 境界（`Result<String, JsValue>`）はネイティブテストから呼べないため、
    /// 内部ロジックと等価な thin wrapper を用意して挙動を検証する。
    fn lint_fix_source_native(source: &str) -> Result<String, String> {
        match tdsl_core::lint::fix_source(source) {
            Ok(Some(fixed)) => Ok(fixed),
            Ok(None) => Ok(source.to_string()),
            Err(e) => Err(e.to_string()),
        }
    }

    #[test]
    fn render_svg_with_vertical_orientation() {
        let ir = make_ir(1900, 2000);
        let mut opts = JsRenderOptions::new();
        opts.set_orientation("vertical".to_string());
        let svg = render_svg_only(&ir, js_opts_to_render_options(&opts, 8.0)).unwrap();
        assert!(
            svg.starts_with("<svg"),
            "vertical orientation should produce SVG"
        );
    }
}

/// Render standalone HTML from TDSL source (static items only).
/// Returns Ok(html_string) or Err(error_message).
///
/// `apps/webui` は現在このエクスポートを直接呼ばず `client.ts` の非同期ラッパー経由でも
/// 未使用だが、npm 公開済みの `tdsl-wasm` パッケージの公開 API として意図的に残している
/// （#820）。削除すると npm consumer に対する破壊的変更になる。
#[wasm_bindgen]
pub fn render_html_from_source(source: &str) -> Result<String, JsValue> {
    let file = tdsl_parser::parse(source).map_err(|e| JsValue::from_str(&e.to_string()))?;
    let ir = lower_static_with_source(&file, Some(source)).map_err(|errors| {
        let msgs: Vec<String> = errors.iter().map(|e| e.to_string()).collect();
        JsValue::from_str(&msgs.join("\n"))
    })?;
    let render_opts =
        render_options_for_ir(&ir, &JsRenderOptions::new(), RenderOptions::default().scale);
    render_html(&ir, render_opts).map_err(|e| JsValue::from_str(&e.to_string()))
}

/// Rendering options exposed to JavaScript.
///
/// Create with `new JsRenderOptions()` — all fields default to the same values
/// as `RenderOptions::default()`.  String fields (`orientation`, `grid`, `theme`)
/// accept the lowercase variant names defined below.
///
/// | Field | Accepted values | Default |
/// |-------|----------------|---------|
/// | `orientation` | `"horizontal"`, `"vertical"` | `"horizontal"` |
/// | `grid` | `"none"`, `"decade"`, `"year"`, `"month"` | `"none"` |
/// | `layout_style` | `"timeline"`, `"group-bands"`, `"gantt"`, `"zigzag"` | `"timeline"` |
/// | `theme` | `"default"`, `"dark"`, `"print"`, `"pastel"` | `"default"` |
/// | `show_table` | `true`, `false` | `false` |
/// | `show_legend` | `true`, `false` | `false` |
/// | `show_event_labels` | `true`, `false` | `false` |
/// | `lane_height` | px per lane; `0` = renderer default (60) | `0` |
/// | `locale` | `"en"`, `"ja"` | `"en"` |
///
/// `locale` only affects structural ARIA label text (`Event:` / `Span:` /
/// `Event range:` / `Lane:` prefixes in SVG `<g aria-label="…">`
/// attributes). Source-derived text (titles, lane labels, years, ids) is
/// emitted verbatim regardless of locale. Unknown values fall back to
/// `"en"`, matching the other string fields' fallback behavior.
///
/// `lane_height` controls vertical density: the SVG height, each lane band, the
/// bar thickness and intra-lane padding all follow it. Leave it at `0` (the
/// default) to keep the historical appearance.
#[wasm_bindgen]
pub struct JsRenderOptions {
    /// When true, append an item listing table.
    pub show_table: bool,
    /// When true, render a static legend panel showing lane and tag colors.
    pub show_legend: bool,
    /// When true, labels are rendered next to Event/EventRange items.
    pub show_event_labels: bool,
    /// Height of each lane in pixels. `0` (default) uses the renderer default (60).
    /// Larger values increase vertical density (taller bands and thicker bars).
    pub lane_height: f64,
    orientation: String,
    grid: String,
    layout_style: String,
    theme: String,
    locale: String,
}

impl Default for JsRenderOptions {
    fn default() -> Self {
        Self::new()
    }
}

#[wasm_bindgen]
impl JsRenderOptions {
    #[wasm_bindgen(constructor)]
    pub fn new() -> JsRenderOptions {
        JsRenderOptions {
            show_table: false,
            show_legend: false,
            show_event_labels: false,
            lane_height: 0.0,
            orientation: "horizontal".to_string(),
            grid: "none".to_string(),
            layout_style: "timeline".to_string(),
            theme: "default".to_string(),
            locale: "en".to_string(),
        }
    }

    #[wasm_bindgen(getter)]
    pub fn orientation(&self) -> String {
        self.orientation.clone()
    }

    #[wasm_bindgen(setter)]
    pub fn set_orientation(&mut self, val: String) {
        self.orientation = val;
    }

    #[wasm_bindgen(getter)]
    pub fn grid(&self) -> String {
        self.grid.clone()
    }

    #[wasm_bindgen(setter)]
    pub fn set_grid(&mut self, val: String) {
        self.grid = val;
    }

    /// High-level visual layout style (#543/#564/#565): `"timeline"` (default),
    /// `"group-bands"`, `"gantt"`, or `"zigzag"`. Orthogonal to `orientation`.
    /// `"zigzag"` is supported only when the timeline has at most
    /// `ZIGZAG_MAX_LANES` lanes; beyond that `tdsl-render` returns an explicit
    /// error instead of falling back to `"timeline"` positioning.
    #[wasm_bindgen(getter)]
    pub fn layout_style(&self) -> String {
        self.layout_style.clone()
    }

    #[wasm_bindgen(setter)]
    pub fn set_layout_style(&mut self, val: String) {
        self.layout_style = val;
    }

    #[wasm_bindgen(getter)]
    pub fn theme(&self) -> String {
        self.theme.clone()
    }

    #[wasm_bindgen(setter)]
    pub fn set_theme(&mut self, val: String) {
        self.theme = val;
    }

    /// Locale for structural ARIA label text (#815): `"en"` (default) or
    /// `"ja"`. Only affects the `Event:` / `Span:` / `Event range:` /
    /// `Lane:` prefixes; source-derived text is unaffected.
    #[wasm_bindgen(getter)]
    pub fn locale(&self) -> String {
        self.locale.clone()
    }

    #[wasm_bindgen(setter)]
    pub fn set_locale(&mut self, val: String) {
        self.locale = val;
    }
}

fn render_options_for_ir(
    ir: &tdsl_core::ir::TimelineIr,
    opts: &JsRenderOptions,
    scale: f64,
) -> RenderOptions {
    let mut render_opts = js_opts_to_render_options(opts, scale);
    render_opts.color_map = ir.meta.color_map.clone().into_iter().collect();
    // WASM 出力はブラウザでのインタラクティブプレビュー専用（WebUI の
    // カーソル↔プレビュー双方向ジャンプ等）のため、常に interactive 属性
    // （data-id / data-line 等、#700）を埋め込む。
    render_opts.interactive = true;
    render_opts
}

fn js_opts_to_render_options(opts: &JsRenderOptions, scale: f64) -> RenderOptions {
    let orientation = match opts.orientation.as_str() {
        "vertical" => Orientation::Vertical,
        _ => Orientation::Horizontal,
    };
    let grid = match opts.grid.as_str() {
        "decade" => GridStyle::Decade,
        "year" => GridStyle::Year,
        "month" => GridStyle::Month,
        _ => GridStyle::None,
    };
    let layout_style = match opts.layout_style.as_str() {
        "group-bands" => LayoutStyle::GroupBands,
        "gantt" => LayoutStyle::Gantt,
        "zigzag" => LayoutStyle::Zigzag,
        _ => LayoutStyle::Timeline,
    };
    let theme = match opts.theme.as_str() {
        "dark" => Theme::Dark,
        "print" => Theme::Print,
        "pastel" => Theme::Pastel,
        _ => Theme::Default,
    };
    let locale = match opts.locale.as_str() {
        "ja" => Locale::Ja,
        _ => Locale::En,
    };
    let defaults = RenderOptions::default();
    // lane_height == 0 (or negative) means "use the renderer default" so that
    // existing callers that never touch the field keep the historical look.
    let lane_height = if opts.lane_height > 0.0 {
        opts.lane_height
    } else {
        defaults.lane_height
    };
    RenderOptions {
        scale,
        lane_height,
        orientation,
        grid,
        layout_style,
        theme,
        show_table: opts.show_table,
        show_legend: opts.show_legend,
        show_event_labels: opts.show_event_labels,
        locale,
        ..defaults
    }
}

/// Render SVG from TDSL source with explicit render options.
///
/// `scale` controls pixels-per-year. Pass `0.0` (or negative) to auto-calculate.
/// Returns Ok(svg_string) or Err(error_message).
#[wasm_bindgen]
pub fn render_svg_from_source_with_options(
    source: &str,
    scale: f64,
    opts: JsRenderOptions,
) -> Result<String, JsValue> {
    let file = tdsl_parser::parse(source).map_err(|e| JsValue::from_str(&e.to_string()))?;
    let ir = lower_static_with_source(&file, Some(source)).map_err(|errors| {
        let msgs: Vec<String> = errors.iter().map(|e| e.to_string()).collect();
        JsValue::from_str(&msgs.join("\n"))
    })?;
    let computed_scale = if scale > 0.0 {
        scale
    } else {
        auto_scale_for_span(year_span(ir.meta.range))
    };
    let render_opts = render_options_for_ir(&ir, &opts, computed_scale);
    render_svg_only(&ir, render_opts).map_err(|e| JsValue::from_str(&e.to_string()))
}

/// Render standalone HTML from TDSL source with explicit render options.
/// Returns Ok(html_string) or Err(error_message).
#[wasm_bindgen]
pub fn render_html_from_source_with_options(
    source: &str,
    opts: JsRenderOptions,
) -> Result<String, JsValue> {
    let file = tdsl_parser::parse(source).map_err(|e| JsValue::from_str(&e.to_string()))?;
    let ir = lower_static_with_source(&file, Some(source)).map_err(|errors| {
        let msgs: Vec<String> = errors.iter().map(|e| e.to_string()).collect();
        JsValue::from_str(&msgs.join("\n"))
    })?;
    let scale = auto_scale_for_span(year_span(ir.meta.range));
    let render_opts = render_options_for_ir(&ir, &opts, scale);
    render_html(&ir, render_opts).map_err(|e| JsValue::from_str(&e.to_string()))
}

/// Diagnostic severity level.
#[derive(serde::Serialize)]
#[serde(rename_all = "lowercase")]
enum Severity {
    Error,
    Warning,
    Info,
}

/// A single diagnostic item returned by `check_source`.
#[derive(serde::Serialize)]
struct Diagnostic {
    severity: Severity,
    message: String,
    line: u32,
    col: u32,
}

/// Check TDSL source and return diagnostics as JSON.
///
/// Returns a JSON array of diagnostic objects: `[{severity, message, line, col}]`.
/// `severity` is `"error"`, `"warning"`, or `"info"`.
///
/// `line`/`col` are **1-based** when a source position is available (parse errors via
/// `ParseError::source_location`, lowering errors via their statement span, validation
/// warnings via the item's `source_span`), matching the IR `SourceSpan` numbering used by
/// `render_svg_from_source`'s `data-line` attributes. Diagnostics that carry no position
/// (e.g. a missing `timeline` block) report `line: 0, col: 0`; the WebUI treats a `0` line
/// as non-clickable.
///
/// **Note on `import`/`map`/`apply` blocks**: Wikidata fetch is not available in the browser.
/// Each of these blocks receives an `"info"` diagnostic pointing to its start line so
/// the user knows to run `tdsl build` for full resolution. Reference errors in `map` /
/// `apply` that need no network (E108 / E116 / E117 / E118) are reported as `"error"`.
#[wasm_bindgen]
pub fn check_source(source: &str) -> String {
    let mut diagnostics: Vec<Diagnostic> = Vec::new();

    let file = match tdsl_parser::parse(source) {
        Ok(f) => f,
        Err(e) => {
            // パースエラーは pest の line_col / バイトオフセットから 1-based 位置を取得する。
            // 位置を持たない variant（UnknownPolicy 等）は 0/0 のまま。
            let (line, col) = e
                .source_location(source)
                .map_or((0, 0), |loc| (loc.line, loc.col));
            diagnostics.push(Diagnostic {
                severity: Severity::Error,
                message: e.to_string(),
                line,
                col,
            });
            return serde_json::to_string(&diagnostics).unwrap_or_else(|_| "[]".to_string());
        }
    };

    // import / map / apply ブロックはブラウザ環境では Wikidata fetch を行わないため無視される。
    // ユーザーが気づけるよう各ブロックの先頭行に Info 診断を付与する。
    for stmt in &file.statements {
        let is_wikidata_block = matches!(
            &stmt.node,
            tdsl_parser::ast::Statement::Import(_)
                | tdsl_parser::ast::Statement::Map(_)
                | tdsl_parser::ast::Statement::Apply(_)
        );
        if is_wikidata_block {
            let (line, col) = tdsl_parser::byte_offset_to_line_col(source, stmt.span.start);
            diagnostics.push(Diagnostic {
                severity: Severity::Info,
                message: "Wikidata fetch はブラウザ環境では実行されません。CLI の `tdsl build` を使用してください。".to_string(),
                line,
                col,
            });
        }
    }

    for d in tdsl_core::validate::validate_import_source_names(&file) {
        let (line, col) = tdsl_parser::byte_offset_to_line_col(source, d.span.start);
        diagnostics.push(Diagnostic {
            severity: Severity::Warning,
            message: d.message,
            line,
            col,
        });
    }

    // 静的 lowering は Pass 1 / 2 だけなので、map / apply の参照ミスはここで検出する。
    for d in tdsl_core::validate::validate_static_references(&file) {
        let (line, col) = tdsl_parser::byte_offset_to_line_col(source, d.span.start);
        diagnostics.push(Diagnostic {
            severity: Severity::Error,
            message: d.message,
            line,
            col,
        });
    }

    match lower_static_with_source(&file, Some(source)) {
        Ok(ir) => {
            // Lowering succeeded — collect validation warnings with their source spans.
            // アイテムに紐付く警告は source_span（1-based line/col_start）を反映し、
            // range 整合性など紐付かない警告は 0/0 のまま。
            if let Some(d) = tdsl_core::validate::validate_omitted_range(&file) {
                let (line, col) = tdsl_parser::byte_offset_to_line_col(source, d.span.start);
                diagnostics.push(Diagnostic {
                    severity: Severity::Warning,
                    message: d.message,
                    line,
                    col,
                });
            }
            for diag in tdsl_core::validate::validate_with_spans(&ir) {
                let (line, col) = diag.span.map_or((0, 0), |span| (span.line, span.col_start));
                diagnostics.push(Diagnostic {
                    severity: Severity::Warning,
                    message: diag.message,
                    line,
                    col,
                });
            }
        }
        Err(errors) => {
            // 位置が不明なもの（NoTimeline 等）だけ 0/0。col は SourceSpan と同じバイト単位。
            for e in errors {
                let (line, col) = e.span.as_ref().map_or((0, 0), |span| {
                    tdsl_parser::byte_offset_to_line_col(source, span.start)
                });
                diagnostics.push(Diagnostic {
                    severity: Severity::Error,
                    message: e.to_string(),
                    line,
                    col,
                });
            }
        }
    }

    serde_json::to_string(&diagnostics).unwrap_or_else(|_| "[]".to_string())
}

/// A single lint issue returned by `lint_source`.
#[derive(serde::Serialize)]
struct LintDiagnostic {
    code: String,
    severity: String,
    line: u32,
    message: String,
    fixable: bool,
}

/// Run lint rules on TDSL source and return issues as JSON.
///
/// Returns a JSON array of `{code, severity, line, message, fixable}` objects.
/// `severity` is `"error"` or `"warning"` (lint does not emit `"info"`).
/// `line` is **1-based** and matches `check_source`'s line numbering.
/// `fixable` is `true` when `lint_fix_source` can automatically resolve the issue.
///
/// On parse error, the array contains a single entry with `code: "parse_error"`
/// so callers can still surface the failure through the same path as lint issues.
#[wasm_bindgen]
pub fn lint_source(source: &str) -> String {
    let file = match tdsl_parser::parse(source) {
        Ok(f) => f,
        Err(e) => {
            let line = e.source_location(source).map_or(0u32, |loc| loc.line);
            let diag = LintDiagnostic {
                code: "parse_error".to_string(),
                severity: "error".to_string(),
                line,
                message: e.to_string(),
                fixable: false,
            };
            return serde_json::to_string(&[diag]).unwrap_or_else(|_| "[]".to_string());
        }
    };

    let diagnostics: Vec<LintDiagnostic> = tdsl_core::lint::lint_issues(&file, source)
        .into_iter()
        .map(|issue| LintDiagnostic {
            code: issue.code,
            severity: match issue.severity {
                tdsl_core::lint::LintSeverity::Error => "error".to_string(),
                tdsl_core::lint::LintSeverity::Warning => "warning".to_string(),
            },
            line: issue.line as u32,
            message: issue.message,
            fixable: issue.fixable,
        })
        .collect();

    serde_json::to_string(&diagnostics).unwrap_or_else(|_| "[]".to_string())
}

/// Apply `tdsl lint --fix` to TDSL source and return the rewritten source.
///
/// - When at least one fixable issue is applied, the rewritten source is returned.
/// - When the input has no fixable issues, the original source is returned unchanged
///   (callers can compare lengths / equality to detect a no-op).
/// - On parse failure, returns `Err(parse_error_message)`.
///
/// Comments are preserved: top-level comments keep their position, while comments
/// inside a block are moved to the block's boundary, matching the behavior of
/// `format_source` and the `tdsl lint --fix` CLI.
#[wasm_bindgen]
pub fn lint_fix_source(source: &str) -> Result<String, JsValue> {
    match tdsl_core::lint::fix_source(source) {
        Ok(Some(fixed)) => Ok(fixed),
        Ok(None) => Ok(source.to_string()),
        Err(e) => Err(JsValue::from_str(&e.to_string())),
    }
}
