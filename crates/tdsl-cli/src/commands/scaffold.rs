use std::fmt::Write;

use tdsl_wikidata::entity::{DataValue, time_value_to_year};
use tdsl_wikidata::{WikidataClient, WikidataEntity};

use crate::{ScaffoldLaneMode, ScaffoldTargetType};

/// `scaffold wikidata` の CLI 引数をまとめたもの。
///
/// `&str` が 4 つ連続しており、取り違えてもコンパイラは検出できなかった
/// （#805。#772 で `render` に適用したのと同じ是正）。
pub(crate) struct ScaffoldCliOptions<'a> {
    pub qids: &'a str,
    pub timeline: &'a str,
    pub output: Option<&'a std::path::Path>,
    pub lang: &'a str,
    pub target: ScaffoldTargetType,
    pub lane_mode: ScaffoldLaneMode,
    pub single_lane_label: &'a str,
    pub wikidata_timeout: std::time::Duration,
}

pub(crate) fn cmd_scaffold_wikidata(opts: ScaffoldCliOptions<'_>) -> Result<(), String> {
    let ScaffoldCliOptions {
        qids,
        timeline,
        output,
        lang,
        target,
        lane_mode,
        single_lane_label,
        wikidata_timeout,
    } = opts;
    let qids = parse_qids(qids)?;
    let langs = super::parse_langs(lang);
    let timeline = timeline.trim();
    if timeline.is_empty() {
        return Err("timeline must not be empty".to_string());
    }

    let rt = tokio::runtime::Runtime::new().map_err(|e| e.to_string())?;
    let doc = rt.block_on(async {
        let client = tdsl_wikidata::client::HttpWikidataClient::with_timeout(wikidata_timeout)
            .map_err(|e| e.to_string())?;
        let mut entities = Vec::new();
        let langs_ref: Vec<&str> = langs.iter().map(String::as_str).collect();
        for qid in &qids {
            let entity = WikidataClient::get_entity(&client, qid, &langs_ref)
                .await
                .map_err(|e| format!("{qid}: {e}"))?;
            entities.push(entity);
        }
        render_scaffold_tdsl(
            timeline,
            &langs,
            &entities,
            target,
            lane_mode,
            single_lane_label,
        )
    })?;

    if let Some(path) = output {
        std::fs::write(path, &doc)
            .map_err(|e| format!("Failed to write {}: {e}", path.display()))?;
        eprintln!("Written scaffold to {}", path.display());
    } else {
        println!("{doc}");
    }

    Ok(())
}

fn parse_qids(input: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for part in input.split(',') {
        let qid = part.trim().to_ascii_uppercase();
        if qid.is_empty() {
            continue;
        }
        let valid =
            qid.starts_with('Q') && qid.len() > 1 && qid[1..].chars().all(|c| c.is_ascii_digit());
        if !valid {
            return Err(format!("invalid QID: {qid}"));
        }
        if !out.iter().any(|x| x == &qid) {
            out.push(qid);
        }
    }
    if out.is_empty() {
        return Err("qids must include at least one QID".to_string());
    }
    Ok(out)
}

fn render_scaffold_tdsl(
    timeline_title: &str,
    langs: &[String],
    entities: &[WikidataEntity],
    target: ScaffoldTargetType,
    lane_mode: ScaffoldLaneMode,
    single_lane_label: &str,
) -> Result<String, String> {
    validate_time_claims(entities)?;
    let label_expr = build_label_expr(langs);
    let mut rows = Vec::new();
    let mut alias_seen = std::collections::HashSet::new();
    let mut lane_alias_seen = std::collections::HashSet::new();

    for entity in entities {
        let label = entity_label(entity, langs);
        let import_alias = super::make_unique_alias(
            &format!("q{}", entity.id[1..].to_ascii_lowercase()),
            &mut alias_seen,
        );
        let lane_alias = match lane_mode {
            ScaffoldLaneMode::Single => "main".to_string(),
            ScaffoldLaneMode::ByKind => {
                if is_person_entity(entity) {
                    "persons".to_string()
                } else {
                    "entities".to_string()
                }
            }
            ScaffoldLaneMode::PerEntity => {
                let base = super::slug_ascii(&label);
                let fallback = entity.id.to_ascii_lowercase();
                let seed = if base.is_empty() { fallback } else { base };
                super::make_unique_alias(&seed, &mut lane_alias_seen)
            }
        };
        rows.push(ScaffoldRow {
            qid: entity.id.clone(),
            label,
            import_alias,
            lane_alias,
            map_plan: choose_map_plan(entity, target)?,
            entity: entity.clone(),
        });
    }

    let lanes = collect_lanes(&rows, lane_mode, single_lane_label);
    let (range_start, range_end) = estimate_range(&rows);
    let escaped_timeline = super::escape_tdsl_string(timeline_title);

    // 以降の writeln! は書き込み先が String で、std::fmt::Write の実装は
    // 決して失敗しない（infallible）。返る Result を握り潰す unwrap は
    // その意味で安全（implementation-strict.md §4.1: 理由を 1 行残す）。
    let mut s = String::new();
    writeln!(
        s,
        r#"timeline "{title}" {{
    title "{title}";
    unit year;
    range {start}..{end};
    calendar proleptic_gregorian;
}}"#,
        title = escaped_timeline,
        start = range_start,
        end = range_end
    )
    .unwrap();
    s.push('\n');

    for lane in &lanes {
        writeln!(
            s,
            r#"lane "{label}" as {alias} {{ kind {kind}; order {order}; }}"#,
            label = super::escape_tdsl_string(&lane.label),
            alias = lane.alias,
            kind = lane.kind,
            order = lane.order
        )
        .unwrap();
    }
    s.push('\n');

    s.push_str("import wikidata as wd {\n");
    for row in &rows {
        writeln!(s, "    entity {} as {};", row.qid, row.import_alias).unwrap();
    }
    s.push_str("    policy merge_by_source;\n");
    s.push_str("}\n\n");

    for row in &rows {
        writeln!(
            s,
            r#"map wd.{import_alias} to {target} {{
    lane {lane_alias};"#,
            import_alias = row.import_alias,
            target = row.map_plan.target,
            lane_alias = row.lane_alias
        )
        .unwrap();

        if let (Some(start), Some(end)) = (row.map_plan.start, row.map_plan.end) {
            writeln!(s, "    start {start};").unwrap();
            writeln!(s, "    end {end};").unwrap();
        }
        if let Some(time) = row.map_plan.time {
            writeln!(s, "    time {time};").unwrap();
        }

        writeln!(s, "    label {label_expr};").unwrap();
        s.push_str("    tags [\"imported\"];\n");
        writeln!(s, "}} // {}", row.map_plan.reason).unwrap();
        s.push('\n');
    }

    Ok(s)
}

/// scaffold が参照する時刻 claim が変換不能なら、黙って無視せずエラーにする（#923）。
fn validate_time_claims(entities: &[WikidataEntity]) -> Result<(), String> {
    for entity in entities {
        for pid in TIME_PROPERTIES {
            if let Some(DataValue::Time { value }) = entity.claim(pid) {
                time_value_to_year(value)
                    .map_err(|e| format!("{}: invalid time claim {pid}: {e}", entity.id))?;
            }
        }
    }
    Ok(())
}

const TIME_PROPERTIES: [&str; 7] = ["P569", "P570", "P571", "P576", "P580", "P582", "P585"];

#[derive(Clone)]
struct ScaffoldRow {
    qid: String,
    label: String,
    import_alias: String,
    lane_alias: String,
    map_plan: MapPlan,
    entity: WikidataEntity,
}

#[derive(Clone)]
struct LaneDef {
    alias: String,
    label: String,
    kind: String,
    order: i64,
}

#[derive(Clone, Copy)]
struct MapPlan {
    target: &'static str,
    start: Option<&'static str>,
    end: Option<&'static str>,
    time: Option<&'static str>,
    reason: &'static str,
}

fn collect_lanes(
    rows: &[ScaffoldRow],
    lane_mode: ScaffoldLaneMode,
    single_lane_label: &str,
) -> Vec<LaneDef> {
    match lane_mode {
        ScaffoldLaneMode::Single => vec![LaneDef {
            alias: "main".to_string(),
            label: single_lane_label.trim().to_string(),
            kind: "custom".to_string(),
            order: 10,
        }],
        ScaffoldLaneMode::ByKind => vec![
            LaneDef {
                alias: "persons".to_string(),
                label: "人物".to_string(),
                kind: "person".to_string(),
                order: 10,
            },
            LaneDef {
                alias: "entities".to_string(),
                label: "組織・王朝".to_string(),
                kind: "custom".to_string(),
                order: 20,
            },
        ],
        ScaffoldLaneMode::PerEntity => rows
            .iter()
            .enumerate()
            .map(|(i, row)| LaneDef {
                alias: row.lane_alias.clone(),
                label: row.label.clone(),
                kind: if is_person_entity(&row.entity) {
                    "person".to_string()
                } else {
                    "custom".to_string()
                },
                order: ((i as i64) + 1) * 10,
            })
            .collect(),
    }
}

/// 開始と終了の組も point in time も使えないときの event。エンティティが実際に持つ
/// 時刻 claim を優先順に選ぶ（#1262）。P571 が先頭なのは既存の出力を変えないため。
const FALLBACK_EVENTS: [(&str, &str, &str); 7] = [
    (
        "P571",
        "claim(P571).year",
        "候補不足のため inception を暫定使用（要確認）",
    ),
    (
        "P585",
        "claim(P585).year",
        "候補不足のため point in time を暫定使用（要確認）",
    ),
    (
        "P580",
        "claim(P580).year",
        "候補不足のため start time を暫定使用（要確認）",
    ),
    (
        "P569",
        "claim(P569).year",
        "候補不足のため date of birth を暫定使用（要確認）",
    ),
    (
        "P582",
        "claim(P582).year",
        "候補不足のため end time を暫定使用（要確認）",
    ),
    (
        "P576",
        "claim(P576).year",
        "候補不足のため dissolved を暫定使用（要確認）",
    ),
    (
        "P570",
        "claim(P570).year",
        "候補不足のため date of death を暫定使用（要確認）",
    ),
];

fn fallback_event(entity: &WikidataEntity) -> Result<MapPlan, String> {
    FALLBACK_EVENTS
        .iter()
        .find(|(pid, _, _)| claim_year(entity, pid).is_some())
        .map(|&(_, time, reason)| MapPlan {
            target: "event",
            start: None,
            end: None,
            time: Some(time),
            reason,
        })
        .ok_or_else(|| {
            format!(
                "{}: no usable time claim ({})",
                entity.id,
                TIME_PROPERTIES.join(", ")
            )
        })
}

fn choose_map_plan(entity: &WikidataEntity, target: ScaffoldTargetType) -> Result<MapPlan, String> {
    let has = |pid: &str| entity.claim(pid).is_some();

    let span_from_inception = MapPlan {
        target: "span",
        start: Some("claim(P571).year"),
        end: Some("claim(P576).year"),
        time: None,
        reason: "inception/dissolved を利用",
    };
    let span_from_life = MapPlan {
        target: "span",
        start: Some("claim(P569).year"),
        end: Some("claim(P570).year"),
        time: None,
        reason: "date of birth/date of death を利用",
    };
    let range_from_start_end = MapPlan {
        target: "event_range",
        start: Some("claim(P580).year"),
        end: Some("claim(P582).year"),
        time: None,
        reason: "start time/end time を利用",
    };
    let event_from_point = MapPlan {
        target: "event",
        start: None,
        end: None,
        time: Some("claim(P585).year"),
        reason: "point in time を利用",
    };

    let plan = match target {
        ScaffoldTargetType::Span => {
            if has("P571") && has("P576") {
                span_from_inception
            } else if has("P569") && has("P570") {
                span_from_life
            } else if has("P580") && has("P582") {
                range_from_start_end
            } else {
                fallback_event(entity)?
            }
        }
        ScaffoldTargetType::EventRange => {
            if has("P580") && has("P582") {
                range_from_start_end
            } else if has("P571") && has("P576") {
                span_from_inception
            } else if has("P569") && has("P570") {
                span_from_life
            } else {
                fallback_event(entity)?
            }
        }
        ScaffoldTargetType::Event => {
            if has("P585") {
                event_from_point
            } else if has("P571") {
                fallback_event(entity)?
            } else if has("P580") {
                MapPlan {
                    target: "event",
                    start: None,
                    end: None,
                    time: Some("claim(P580).year"),
                    reason: "start time を利用",
                }
            } else if has("P569") {
                MapPlan {
                    target: "event",
                    start: None,
                    end: None,
                    time: Some("claim(P569).year"),
                    reason: "date of birth を利用",
                }
            } else {
                fallback_event(entity)?
            }
        }
        ScaffoldTargetType::Auto => {
            if has("P571") && has("P576") {
                span_from_inception
            } else if has("P569") && has("P570") {
                span_from_life
            } else if has("P580") && has("P582") {
                range_from_start_end
            } else if has("P585") {
                event_from_point
            } else {
                fallback_event(entity)?
            }
        }
    };
    Ok(plan)
}

fn build_label_expr(langs: &[String]) -> String {
    let expr = langs
        .iter()
        .map(|lang| format!("label@{lang}"))
        .collect::<Vec<_>>()
        .join(" ?? ");
    if expr.is_empty() {
        "label@en".to_string()
    } else {
        expr
    }
}

fn entity_label(entity: &WikidataEntity, langs: &[String]) -> String {
    for lang in langs {
        if let Some(v) = entity.labels.get(lang) {
            return v.value.clone();
        }
    }
    if let Some(v) = entity.labels.values().next() {
        return v.value.clone();
    }
    entity.id.clone()
}

fn estimate_range(rows: &[ScaffoldRow]) -> (i64, i64) {
    let mut years = Vec::new();
    for row in rows {
        for pid in TIME_PROPERTIES {
            if let Some(year) = claim_year(&row.entity, pid) {
                years.push(year);
            }
        }
    }
    if years.is_empty() {
        return (0, 2000);
    }
    let min = years.iter().min().copied().unwrap();
    let max = years.iter().max().copied().unwrap();
    (min - 20, max + 20)
}

fn claim_year(entity: &WikidataEntity, pid: &str) -> Option<i64> {
    match entity.claim(pid)? {
        DataValue::Time { value } => time_value_to_year(value).ok(),
        _ => None,
    }
}

fn is_person_entity(entity: &WikidataEntity) -> bool {
    entity.claim("P569").is_some() || entity.claim("P570").is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_qids_dedup_and_validate() {
        let qids = parse_qids("q7209, Q7183, q7209").unwrap();
        assert_eq!(qids, vec!["Q7209", "Q7183"]);
        assert!(parse_qids("X123").is_err());
    }

    #[test]
    fn parse_qids_empty_returns_error() {
        assert!(parse_qids("").is_err());
    }

    #[test]
    fn parse_qids_normalizes_lowercase_to_uppercase() {
        let qids = parse_qids("q1, q2").unwrap();
        assert_eq!(qids, vec!["Q1", "Q2"]);
    }

    #[test]
    fn parse_qids_rejects_non_q_prefix() {
        assert!(parse_qids("P569").is_err());
        assert!(parse_qids("123").is_err());
    }

    #[test]
    fn render_scaffold_contains_import_and_maps() {
        let mut labels = std::collections::HashMap::new();
        labels.insert(
            "ja".to_string(),
            tdsl_wikidata::entity::LabelValue {
                language: "ja".to_string(),
                value: "漢".to_string(),
            },
        );
        let mut claims = std::collections::HashMap::new();
        claims.insert(
            "P571".to_string(),
            vec![tdsl_wikidata::entity::Statement {
                mainsnak: tdsl_wikidata::entity::Snak {
                    snaktype: "value".to_string(),
                    property: "P571".to_string(),
                    datavalue: Some(DataValue::Time {
                        value: tdsl_wikidata::entity::TimeValue {
                            time: "-0206-01-01T00:00:00Z".to_string(),
                            precision: 9,
                            calendarmodel: String::new(),
                        },
                    }),
                },
                rank: "normal".to_string(),
                qualifiers: std::collections::HashMap::new(),
            }],
        );
        claims.insert(
            "P576".to_string(),
            vec![tdsl_wikidata::entity::Statement {
                mainsnak: tdsl_wikidata::entity::Snak {
                    snaktype: "value".to_string(),
                    property: "P576".to_string(),
                    datavalue: Some(DataValue::Time {
                        value: tdsl_wikidata::entity::TimeValue {
                            time: "+0220-01-01T00:00:00Z".to_string(),
                            precision: 9,
                            calendarmodel: String::new(),
                        },
                    }),
                },
                rank: "normal".to_string(),
                qualifiers: std::collections::HashMap::new(),
            }],
        );

        let entity = WikidataEntity {
            id: "Q7209".to_string(),
            labels,
            claims,
        };
        let doc = render_scaffold_tdsl(
            "中国王朝",
            &["ja".to_string(), "en".to_string()],
            &[entity],
            ScaffoldTargetType::Auto,
            ScaffoldLaneMode::PerEntity,
            "項目",
        )
        .unwrap();
        assert!(doc.contains("import wikidata as wd"));
        assert!(doc.contains("entity Q7209 as q7209;"));
        assert!(doc.contains("map wd.q7209 to span"));
        assert!(doc.contains("label label@ja ?? label@en;"));
    }

    fn entity_with_time(pid: &str, time: &str, precision: u8) -> WikidataEntity {
        let mut claims = std::collections::HashMap::new();
        claims.insert(
            pid.to_string(),
            vec![tdsl_wikidata::entity::Statement {
                mainsnak: tdsl_wikidata::entity::Snak {
                    snaktype: "value".to_string(),
                    property: pid.to_string(),
                    datavalue: Some(DataValue::Time {
                        value: tdsl_wikidata::entity::TimeValue {
                            time: time.to_string(),
                            precision,
                            calendarmodel: String::new(),
                        },
                    }),
                },
                rank: "normal".to_string(),
                qualifiers: std::collections::HashMap::new(),
            }],
        );
        WikidataEntity {
            id: "Q1".to_string(),
            labels: std::collections::HashMap::new(),
            claims,
        }
    }

    fn render(entity: WikidataEntity) -> Result<String, String> {
        render_scaffold_tdsl(
            "t",
            &["en".to_string()],
            &[entity],
            ScaffoldTargetType::Auto,
            ScaffoldLaneMode::Single,
            "項目",
        )
    }

    /// 生成した lane 宣言が未知の kind（W204）にならないこと（#1187）。
    #[test]
    fn scaffold_lanes_use_known_kinds_in_all_lane_modes() {
        let person = entity_with_time("P569", "+1868-01-01T00:00:00Z", 9);
        let mut other = entity_with_time("P571", "+1868-01-01T00:00:00Z", 9);
        other.id = "Q2".to_string();
        let entities = [person, other];

        for lane_mode in [
            ScaffoldLaneMode::Single,
            ScaffoldLaneMode::ByKind,
            ScaffoldLaneMode::PerEntity,
        ] {
            let doc = render_scaffold_tdsl(
                "t",
                &["en".to_string()],
                &entities,
                ScaffoldTargetType::Auto,
                lane_mode,
                "項目",
            )
            .unwrap();
            // lane 宣言の検査が目的なので、import を解決しない静的 lowering でよい。
            let file = tdsl_parser::parse(&doc).unwrap();
            let ir = tdsl_core::lower::lower_static(&file).unwrap();
            assert!(!ir.lanes.is_empty(), "{doc}");
            let unknown: Vec<_> = tdsl_core::validate::validate_with_spans(&ir)
                .into_iter()
                .filter(|d| d.code == "W204")
                .map(|d| d.message)
                .collect();
            assert!(unknown.is_empty(), "{unknown:?}\n{doc}");
        }
    }

    #[test]
    fn scaffold_rejects_invalid_time_claim() {
        let err = render(entity_with_time("P571", "garbage", 9)).unwrap_err();
        assert!(err.contains("Q1"), "{err}");
        assert!(err.contains("P571"), "{err}");
    }

    #[test]
    fn scaffold_rejects_invalid_month_for_precision() {
        let err = render(entity_with_time("P585", "+1868-13-01T00:00:00Z", 10)).unwrap_err();
        assert!(err.contains("P585"), "{err}");
    }

    fn render_target(entity: WikidataEntity, target: ScaffoldTargetType) -> Result<String, String> {
        render_scaffold_tdsl(
            "t",
            &["en".to_string()],
            &[entity],
            target,
            ScaffoldLaneMode::Single,
            "項目",
        )
    }

    const ALL_TARGETS: [ScaffoldTargetType; 4] = [
        ScaffoldTargetType::Auto,
        ScaffoldTargetType::Span,
        ScaffoldTargetType::EventRange,
        ScaffoldTargetType::Event,
    ];

    /// エンティティが持たない claim を参照する map を生成しないこと（#1262）。
    #[test]
    fn scaffold_fallback_references_existing_claim_for_every_target() {
        for pid in ["P569", "P580", "P571"] {
            for target in ALL_TARGETS {
                let entity = entity_with_time(pid, "+1868-01-01T00:00:00Z", 9);
                let doc = render_target(entity, target).unwrap();
                assert!(doc.contains("map wd.q1 to event {"), "{doc}");
                assert!(doc.contains(&format!("time claim({pid}).year;")), "{doc}");
                if pid != "P571" {
                    assert!(!doc.contains("P571"), "{doc}");
                    assert!(!doc.contains("inception"), "{doc}");
                }
            }
        }
    }

    #[test]
    fn scaffold_keeps_inception_fallback_comment() {
        let entity = entity_with_time("P571", "+1868-01-01T00:00:00Z", 9);
        let doc = render(entity).unwrap();
        assert!(
            doc.contains("} // 候補不足のため inception を暫定使用（要確認）"),
            "{doc}"
        );
    }

    #[test]
    fn scaffold_rejects_entity_without_time_claim() {
        for target in ALL_TARGETS {
            let mut entity = entity_with_time("P569", "+1868-01-01T00:00:00Z", 9);
            entity.claims.clear();
            let err = render_target(entity, target).unwrap_err();
            assert!(err.contains("Q1: no usable time claim"), "{err}");
        }
    }

    #[test]
    fn scaffold_accepts_valid_time_claim() {
        let doc = render(entity_with_time("P585", "+1868-01-01T00:00:00Z", 9)).unwrap();
        assert!(doc.contains("range 1848..1888;"), "{doc}");
    }
}
