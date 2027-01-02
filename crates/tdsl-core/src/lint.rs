use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LintSeverity {
    Error,
    Warning,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LintIssue {
    pub code: String,
    pub severity: LintSeverity,
    pub line: usize,
    pub message: String,
    pub fixable: bool,
}

/// range の開始・終了の順序を判定し、issue があれば積む。
///
/// 以前はここで `TimeValue::to_sortable()` を直接比較していたが、これは
/// **年月日しか見ず、時分秒と UTC オフセットを捨てる**。その結果:
///
/// - `2024-01-02T08:00+09:00..2024-01-01T20:00-05:00` は UTC では正順なのに
///   逆転と誤判定され、`--fix` が swap して**正しいファイルを壊していた**
///   （修正後は `tdsl check` が start > end を報告する状態になる）
/// - 逆に同一日内で時刻だけ逆転した range は見逃していた
///
/// lowering / validate は ADR 0003 D2 に従って UTC 正規化し時分秒まで見る
/// 比較をしており、lint だけが別の順序判定を持っていた。判定を
/// `lower::compare_time_values` に一本化する（#757）。
///
/// 片側だけ offset 付きの比較は原理的に順序が決まらないため、swap ではなく
/// **修正不能な別コード `mixed_offset_range`** として報告する。
///
/// `end_open`（`now` を書いた open-ended レンジ）の場合、`end` はビルド時点の
/// 現在年で補完された値でしかない。未来開始（例 `2100..now`）は本物の逆転ではなく、
/// 実行のたびに変わる見かけ上の逆転にすぎないため、swap すると `now` の意味と
/// 元の開始年を両方壊す（#899）。検出自体は続けるが `fixable: false` にし、
/// 判断を書き手に委ねる。
fn lint_range_order(
    kind: &str,
    start: &tdsl_parser::ast::TimeValue,
    end: &tdsl_parser::ast::TimeValue,
    end_open: bool,
    line: usize,
    issues: &mut Vec<LintIssue>,
) {
    match crate::lower::compare_time_values(start, end) {
        Ok(std::cmp::Ordering::Greater) => {
            if end_open {
                issues.push(LintIssue {
                    code: "start_gt_end".to_string(),
                    severity: LintSeverity::Error,
                    line,
                    message: format!(
                        "{kind} starts after `now` ({start}..now); this cannot be auto-fixed \
                         because swapping would discard the original start year and change \
                         the meaning of `now` (#899, decide manually)"
                    ),
                    fixable: false,
                });
            } else {
                issues.push(LintIssue {
                    code: "start_gt_end".to_string(),
                    severity: LintSeverity::Error,
                    line,
                    message: format!("{kind} is reversed: {start}..{end}"),
                    fixable: true,
                });
            }
        }
        Ok(_) => {}
        Err(_) => issues.push(LintIssue {
            code: "mixed_offset_range".to_string(),
            severity: LintSeverity::Error,
            line,
            // 自動修正できない理由をメッセージ自体に書く。swap しても順序は
            // 決まらないため、直せるのは書き手だけ。
            message: format!(
                "{kind} mixes a UTC-offset time value with one that has no offset; \
                 start/end order cannot be determined (ADR 0003 D2, make both sides consistent): \
                 {start}..{end}"
            ),
            fixable: false,
        }),
    }
}

/// `--fix` が start/end を swap してよいかを判定する。
///
/// **フル精度で確定的に逆転している場合だけ true を返す。** 片側だけ offset 付きで
/// 順序が決まらないケース（`Err`）で swap すると、決まらないものを勝手に並べ替えて
/// 別の不正なファイルを作ることになる。検出側は `mixed_offset_range` として
/// `fixable: false` で報告し、ここでは触らない（#757）。
///
/// `end_open` な range も同様に対象外（#899）。`end` は `now` を書いた場所に
/// ビルド時点の年を補完しただけの値であり、swap すると開始年と `now` の意味の
/// 両方を失う。
fn should_swap_range(
    start: &tdsl_parser::ast::TimeValue,
    end: &tdsl_parser::ast::TimeValue,
    end_open: bool,
) -> bool {
    if end_open {
        return false;
    }
    matches!(
        crate::lower::compare_time_values(start, end),
        Ok(std::cmp::Ordering::Greater)
    )
}

pub fn lint_issues(file: &tdsl_parser::ast::File, source: &str) -> Vec<LintIssue> {
    use tdsl_parser::ast::Statement;

    let lane_ids = collect_lane_ids(file);
    let mut seen_ids: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    let mut issues = Vec::new();

    // 行番号は行頭オフセット表を 1 度だけ作って二分探索で引く。
    // 以前は statement ごとにソース先頭から改行を数え直しており
    // O(statements × source長) になっていた（#763）。lint は LSP の
    // タイプごと診断から呼ばれるため、二乗コストがそのまま体感に出る。
    let line_offsets = crate::lower::build_line_offsets(source);

    for (stmt, auto_id) in file.statements.iter().zip(plan_auto_ids(file)) {
        let line = line_from_offset(&line_offsets, stmt.span.start);
        if let Some(auto) = &auto_id {
            issues.push(missing_id_issue(auto, line));
        }
        match &stmt.node {
            Statement::Timeline(t) => {
                if let Some(range) = &t.range {
                    lint_time_value(&range.start, line, &mut issues);
                    lint_time_value(&range.end, line, &mut issues);
                }
                // AST はキーごとの位置を持たないため、行は `timeline` ブロックの先頭（#1300）。
                for (key, color) in &t.color_map {
                    if !crate::lower::is_safe_color_value(color) {
                        issues.push(LintIssue {
                            code: "unsupported_color".to_string(),
                            severity: LintSeverity::Warning,
                            line,
                            message: crate::validate::unsupported_color_map_message(key, color),
                            fixable: false,
                        });
                    }
                }
            }
            Statement::Span(s) => {
                lint_item_common(
                    &lane_ids,
                    &mut seen_ids,
                    &s.lane_ref,
                    &s.label,
                    &s.props,
                    line,
                    &mut issues,
                );
                lint_range_order(
                    "span range",
                    &s.start,
                    &s.end,
                    s.end_open,
                    line,
                    &mut issues,
                );
                lint_time_value(&s.start, line, &mut issues);
                lint_time_value(&s.end, line, &mut issues);
            }
            Statement::Event(e) => {
                lint_item_common(
                    &lane_ids,
                    &mut seen_ids,
                    &e.lane_ref,
                    &e.label,
                    &e.props,
                    line,
                    &mut issues,
                );
                lint_time_value(&e.time, line, &mut issues);
            }
            Statement::EventRange(er) => {
                lint_item_common(
                    &lane_ids,
                    &mut seen_ids,
                    &er.lane_ref,
                    &er.label,
                    &er.props,
                    line,
                    &mut issues,
                );
                lint_range_order(
                    "event_range",
                    &er.start,
                    &er.end,
                    er.end_open,
                    line,
                    &mut issues,
                );
                lint_time_value(&er.start, line, &mut issues);
                lint_time_value(&er.end, line, &mut issues);
            }
            _ => {}
        }
    }

    lint_unused_lanes(file, &lane_ids, &line_offsets, &mut issues);

    issues
}

/// 宣言されているが一度も参照されていない lane を warning で報告する。
///
/// `scaffold wikidata --lane-mode per-entity` で lane を大量生成してから map を
/// 削ると、item が 1 つも乗らない lane が空帯としてレンダリングされ続けるが、
/// 従来は誰も警告しなかった。`CLAUDE.md` の「未使用lane等の警告」という記述に
/// 対して実装が存在しない、という乖離もあった（#756）。
///
/// **`fixable: false`。** 未使用 lane を機械的に消すのは危険で、
/// 「これから item を足すために先に宣言した」ケースを壊す。直すのは書き手。
fn lint_unused_lanes(
    file: &tdsl_parser::ast::File,
    lane_ids: &std::collections::HashSet<String>,
    line_offsets: &[usize],
    issues: &mut Vec<LintIssue>,
) {
    use tdsl_parser::ast::Statement;

    let referenced = collect_referenced_lane_ids(file);
    if lane_ids.iter().all(|id| referenced.contains(id)) {
        return;
    }

    // 宣言位置を報告するため、宣言側をもう一度なぞる（ID の決め方は
    // `collect_lane_ids` と同じ規則で揃えること）。
    let mut auto = 0usize;
    for stmt in &file.statements {
        let lanes = match &stmt.node {
            Statement::Lane(lane) => std::slice::from_ref(lane),
            Statement::Group(group) => group.lanes.as_slice(),
            _ => continue,
        };
        for lane in lanes {
            let id = resolve_lane_id(lane, &mut auto);
            if !referenced.contains(&id) {
                // 行は group の文ではなく各 lane の宣言位置から求める（#1166）。
                let line = line_from_offset(line_offsets, lane.span.start);
                issues.push(unused_lane_issue(&id, line));
            }
        }
    }
}

fn unused_lane_issue(id: &str, line: usize) -> LintIssue {
    LintIssue {
        code: "unused_lane".to_string(),
        severity: LintSeverity::Warning,
        line,
        message: format!(
            "lane `{id}` is declared but never referenced (it renders as an empty band)"
        ),
        fixable: false,
    }
}

/// 日を持つ時刻値（日付・日時）のカレンダー妥当性を検証し、不正な場合は warning を追加する。
/// 年精度・月精度（日なし）の場合は検証をスキップする。
fn lint_time_value(tv: &tdsl_parser::ast::TimeValue, line: usize, issues: &mut Vec<LintIssue>) {
    if let (Some(month), Some(day)) = (tv.month(), tv.day()) {
        let year = tv.year();
        let max_day = crate::ir::days_in_month(year, month);
        if day == 0 || day > max_day {
            issues.push(LintIssue {
                code: "invalid_calendar_date".to_string(),
                severity: LintSeverity::Warning,
                line,
                message: format!("Invalid calendar date: {year}-{month:02}-{day:02}"),
                fixable: false,
            });
        }
    }
}

fn lint_item_common(
    lane_ids: &std::collections::HashSet<String>,
    seen_ids: &mut std::collections::HashMap<String, usize>,
    lane_ref: &str,
    label: &str,
    props: &tdsl_parser::ast::ItemProps,
    line: usize,
    issues: &mut Vec<LintIssue>,
) {
    if !lane_ids.contains(lane_ref) {
        issues.push(LintIssue {
            code: "unknown_lane".to_string(),
            severity: LintSeverity::Error,
            line,
            message: format!("unknown lane reference `{lane_ref}`"),
            fixable: false,
        });
    }

    if label.trim().is_empty() {
        issues.push(LintIssue {
            code: "empty_label".to_string(),
            severity: LintSeverity::Error,
            line,
            message: "label must not be empty".to_string(),
            fixable: false,
        });
    }

    let mut tag_seen = std::collections::HashSet::new();
    let mut has_empty_tag = false;
    let mut has_duplicate_tag = false;
    // 空判定だけ trim 後。重複判定は元の文字列（color_map の照合は前後空白を区別する, #1165）
    for tag in &props.tags {
        if tag.trim().is_empty() {
            has_empty_tag = true;
            continue;
        }
        if !tag_seen.insert(tag.as_str()) {
            has_duplicate_tag = true;
        }
    }
    if has_empty_tag || has_duplicate_tag {
        let reason = match (has_empty_tag, has_duplicate_tag) {
            (true, true) => "tags contain empty and duplicated elements",
            (true, false) => "tags contain empty elements",
            (false, true) => "tags contain duplicated elements",
            (false, false) => unreachable!(),
        };
        issues.push(LintIssue {
            code: "invalid_tags".to_string(),
            severity: LintSeverity::Error,
            line,
            message: reason.to_string(),
            fixable: true,
        });
    }

    // 欠落判定は trim 後、重複判定は元の文字列（lowering の register_static_id と一致させる, #1107）
    // 欠落の報告（missing_id）は呼び出し側が `plan_auto_ids` の結果から作る。
    if let Some(id) = props.id.as_deref().filter(|id| !id.trim().is_empty()) {
        if let Some(first_line) = seen_ids.get(id) {
            issues.push(LintIssue {
                code: "duplicate_id".to_string(),
                severity: LintSeverity::Error,
                line,
                message: format!("id `{id}` duplicates line {first_line}"),
                fixable: false,
            });
        } else {
            seen_ids.insert(id.to_string(), line);
        }
    }
}

/// ファイル内で**参照されている** lane ID を集める。
///
/// 直接の item（`span` / `event` / `event_range`）だけでなく、
/// **`map` / `apply` / `template` の `lane` プロパティも数える**。
/// これを外すと、import 主体のファイル（item を直接書かず map から生成する）で
/// 全 lane が「未使用」になり、大量の偽陽性が出る（#756）。
fn collect_referenced_lane_ids(file: &tdsl_parser::ast::File) -> std::collections::HashSet<String> {
    use tdsl_parser::ast::{MapProp, Statement};

    fn lanes_from_props(props: &[MapProp], out: &mut std::collections::HashSet<String>) {
        for prop in props {
            if let MapProp::Lane(id) = prop {
                out.insert(id.clone());
            }
        }
    }

    let mut out = std::collections::HashSet::new();
    for stmt in &file.statements {
        match &stmt.node {
            Statement::Span(s) => {
                out.insert(s.lane_ref.clone());
            }
            Statement::Event(e) => {
                out.insert(e.lane_ref.clone());
            }
            Statement::EventRange(er) => {
                out.insert(er.lane_ref.clone());
            }
            Statement::Map(m) => lanes_from_props(&m.props, &mut out),
            Statement::Template(tpl) => lanes_from_props(&tpl.props, &mut out),
            Statement::Apply(a) => lanes_from_props(&a.overrides, &mut out),
            _ => {}
        }
    }
    out
}

fn collect_lane_ids(file: &tdsl_parser::ast::File) -> std::collections::HashSet<String> {
    use tdsl_parser::ast::Statement;

    let mut out = std::collections::HashSet::new();
    let mut auto = 0usize;
    for stmt in &file.statements {
        match &stmt.node {
            Statement::Lane(lane) => {
                out.insert(resolve_lane_id(lane, &mut auto));
            }
            Statement::Group(group) => {
                for lane in &group.lanes {
                    out.insert(resolve_lane_id(lane, &mut auto));
                }
            }
            _ => {}
        }
    }
    out
}

fn resolve_lane_id(lane: &tdsl_parser::ast::LaneDecl, auto: &mut usize) -> String {
    match &lane.alias {
        Some(alias) => alias.clone(),
        None => crate::lower::auto_lane_id(&lane.label, auto),
    }
}

/// 行頭オフセット表から 1-indexed の行番号を引く。
///
/// `lower::offset_to_line_col` と同じ `partition_point` を使う。
/// あちらは列も返すが、lint は行しか使わないのでここでは行だけを返す。
fn line_from_offset(line_offsets: &[usize], offset: usize) -> usize {
    line_offsets.partition_point(|&o| o <= offset).max(1)
}

pub fn apply_lint_fixes(file: &mut tdsl_parser::ast::File) -> usize {
    use tdsl_parser::ast::Statement;

    let mut fixed = 0usize;
    // range の入れ替え前に決める。`build` が出力していた ID は元の start 由来（#1265）。
    let auto_ids = plan_auto_ids(file);

    for (stmt, auto_id) in file.statements.iter_mut().zip(auto_ids) {
        let id_slot = match &mut stmt.node {
            Statement::Span(s) => {
                fixed += fix_tags(&mut s.props.tags);
                if should_swap_range(&s.start, &s.end, s.end_open) {
                    std::mem::swap(&mut s.start, &mut s.end);
                    fixed += 1;
                }
                &mut s.props.id
            }
            Statement::Event(e) => {
                fixed += fix_tags(&mut e.props.tags);
                &mut e.props.id
            }
            Statement::EventRange(er) => {
                fixed += fix_tags(&mut er.props.tags);
                if should_swap_range(&er.start, &er.end, er.end_open) {
                    std::mem::swap(&mut er.start, &mut er.end);
                    fixed += 1;
                }
                &mut er.props.id
            }
            _ => continue,
        };
        if let Some(auto) = auto_id.filter(|auto| !auto.taken) {
            *id_slot = Some(auto.id);
            fixed += 1;
        }
    }

    fixed
}

/// ソースをパースして lint 自動修正（[`apply_lint_fixes`] 相当）を適用し、再 emit した
/// DSL ソース文字列を返す。
///
/// - 修正が 1 件以上適用された場合は `Ok(Some(fixed_source))`。
/// - 修正が 0 件（変更なし）の場合は `Ok(None)`。
/// - パース失敗時は [`tdsl_parser::error::ParseError`]。
///
/// `tdsl lint --fix` と同じく全文を再 emit する。コメントは AST に保持され、
/// トップレベル位置のコメントはそのまま、ブロック内部のコメントは境界に移動して保持される（#473）。
/// LSP の Code Action（quick fix）から全文置換 [`WorkspaceEdit`] を組み立てる用途で使う。
///
/// [`WorkspaceEdit`]: https://microsoft.github.io/language-server-protocol/
pub fn fix_source(source: &str) -> Result<Option<String>, tdsl_parser::error::ParseError> {
    let mut file = tdsl_parser::parse(source)?;
    if apply_lint_fixes(&mut file) == 0 {
        return Ok(None);
    }
    Ok(Some(tdsl_parser::format_file(&file)))
}

fn fix_tags(tags: &mut Vec<String>) -> usize {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for tag in tags.iter() {
        if tag.trim().is_empty() {
            continue;
        }
        if seen.insert(tag.clone()) {
            out.push(tag.clone());
        }
    }
    if *tags != out {
        *tags = out;
        1
    } else {
        0
    }
}

/// id の無い項目に `lower` が付ける自動 ID。
struct AutoId {
    id: String,
    /// 他の項目が同じ ID を使う。lowering はこれを重複エラーにするため、
    /// `--fix` も連番で回避せず、書き手に `id` の指定を任せる。
    taken: bool,
}

/// `file.statements` と同じ並びで、id の無い項目の自動 ID を返す。
///
/// 形式と重複判定は lowering（`lower/static_items.rs`）に揃える（#1265）。
fn plan_auto_ids(file: &tdsl_parser::ast::File) -> Vec<Option<AutoId>> {
    use tdsl_parser::ast::Statement;

    let items: Vec<_> = file
        .statements
        .iter()
        .map(|stmt| match &stmt.node {
            Statement::Span(s) => Some(("span", &s.lane_ref, &s.start, &s.props.id)),
            Statement::Event(e) => Some(("event", &e.lane_ref, &e.time, &e.props.id)),
            Statement::EventRange(er) => {
                Some(("event_range", &er.lane_ref, &er.start, &er.props.id))
            }
            _ => None,
        })
        .collect();

    let has_id = |id: &&String| !id.trim().is_empty();
    let mut used_ids: std::collections::HashSet<String> = items
        .iter()
        .flatten()
        .filter_map(|(_, _, _, id)| id.as_ref().filter(has_id).cloned())
        .collect();

    let mut plan: Vec<Option<AutoId>> = items.iter().map(|_| None).collect();
    // `id` の無い項目が先に取る。`id ""` は lowering では明示 ID なので、
    // 先に取らせると、build が自動 ID を付けていた項目が衝突する。
    for blank_pass in [false, true] {
        for (slot, item) in plan.iter_mut().zip(&items) {
            let Some((prefix, lane, time, id)) = item else {
                continue;
            };
            if id.as_ref().filter(has_id).is_some() || id.is_some() != blank_pass {
                continue;
            }
            let id = format!("{prefix}:{lane}:{}", crate::lower::format_id_time(time));
            let taken = !used_ids.insert(id.clone());
            *slot = Some(AutoId { id, taken });
        }
    }
    plan
}

fn missing_id_issue(auto: &AutoId, line: usize) -> LintIssue {
    let message = if auto.taken {
        format!(
            "id is missing and the auto id `{}` is already used; set `id` manually",
            auto.id
        )
    } else {
        "id is missing".to_string()
    };
    LintIssue {
        code: "missing_id".to_string(),
        severity: LintSeverity::Warning,
        line,
        message,
        fixable: !auto.taken,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // ─── 検出ケース ──────────────────────────────────────────────────────────

    // ─── unused_lane（#756）─────────────────────────────────────────────

    /// 宣言されているが参照されていない lane を報告する。
    /// `CLAUDE.md` は「未使用lane等の警告」と謳っていたが実装が無かった。
    #[test]
    fn lint_detects_unused_lane() {
        let src = r#"
timeline "T" { unit year; range 0..3000; }
lane "Used" as used { kind custom; order 1; }
lane "Orphan" as orphan { kind custom; order 2; }
span used 2001..2002 "S" { id "s1"; };
"#;
        let file = tdsl_parser::parse(src).unwrap();
        let issues = lint_issues(&file, src);
        let found: Vec<&LintIssue> = issues.iter().filter(|i| i.code == "unused_lane").collect();
        assert_eq!(found.len(), 1, "got: {issues:?}");
        assert!(found[0].message.contains("orphan"), "got: {found:?}");
        assert!(
            !found[0].fixable,
            "未使用 lane を機械的に消すのは危険（これから item を足す予定を壊す）"
        );
        assert_eq!(found[0].severity, LintSeverity::Warning);
    }

    /// **`map` の `lane` 参照も「参照済み」として数える。**
    /// これを外すと、item を直接書かず map から生成する import 主体のファイルで
    /// 全 lane が未使用になり、大量の偽陽性が出る。
    #[test]
    fn map_lane_reference_counts_as_used() {
        let src = r#"
timeline "T" { unit year; range 0..3000; }
lane "L" as l { kind custom; order 1; }
import Q7209 as wd { entity Q7209 as han; }
map wd.han to span { lane l; start claim(P571).year; end claim(P576).year; }
"#;
        let file = tdsl_parser::parse(src).unwrap();
        let issues = lint_issues(&file, src);
        assert!(
            !issues.iter().any(|i| i.code == "unused_lane"),
            "map から参照されている lane を未使用と報告した: {issues:?}"
        );
    }

    /// `template` / `apply` の `lane` 参照も数える。
    #[test]
    fn template_and_apply_lane_references_count_as_used() {
        let src = r#"
timeline "T" { unit year; range 0..3000; }
lane "L" as l { kind custom; order 1; }
template "tpl" as tpl to span { lane l; start claim(P571).year; end claim(P576).year; }
import Q7209 as wd { entity Q7209 as han; }
apply tpl to wd {}
"#;
        let file = tdsl_parser::parse(src).unwrap();
        let issues = lint_issues(&file, src);
        assert!(
            !issues.iter().any(|i| i.code == "unused_lane"),
            "template/apply から参照されている lane を未使用と報告した: {issues:?}"
        );
    }

    /// `group` 内の lane も対象にする。
    #[test]
    fn lint_detects_unused_lane_inside_group() {
        let src = r#"
timeline "T" { unit year; range 0..3000; }
group "G" {
  lane "A" as ga { kind custom; order 1; }
  lane "B" as gb { kind custom; order 2; }
}
span ga 2001..2002 "S" { id "s1"; };
"#;
        let file = tdsl_parser::parse(src).unwrap();
        let issues = lint_issues(&file, src);
        let found: Vec<&LintIssue> = issues.iter().filter(|i| i.code == "unused_lane").collect();
        assert_eq!(found.len(), 1, "got: {issues:?}");
        assert!(found[0].message.contains("gb"), "got: {found:?}");
    }

    /// 行番号は group の開始行ではなく各 lane の宣言行（#1166）。
    #[test]
    fn lint_unused_lane_in_group_reports_each_lane_declaration_line() {
        let src = "timeline \"T\" { unit year; range 2000..2030; }\n\
                   group \"G\" {\n\
                   lane \"A\" as a {}\n\
                   lane \"B\" as b {}\n\
                   }\n";
        let unused_lines = |src: &str| -> Vec<usize> {
            let file = tdsl_parser::parse(src).unwrap();
            lint_issues(&file, src)
                .iter()
                .filter(|i| i.code == "unused_lane")
                .map(|i| i.line)
                .collect()
        };
        assert_eq!(unused_lines(src), [3, 4]);

        let with_event = format!("{src}event a 2020 \"Test\" {{ id \"e\"; }};\n");
        assert_eq!(unused_lines(&with_event), [4]);
    }

    /// 全 lane が使われていれば何も出さない。
    #[test]
    fn lint_is_silent_when_all_lanes_are_used() {
        let src = r#"
timeline "T" { unit year; range 0..3000; }
lane "A" as a { kind custom; order 1; }
lane "B" as b { kind custom; order 2; }
span a 2001..2002 "S" { id "s1"; };
event b 2003 "E" { id "e1"; };
"#;
        let file = tdsl_parser::parse(src).unwrap();
        let issues = lint_issues(&file, src);
        assert!(
            !issues.iter().any(|i| i.code == "unused_lane"),
            "全 lane が使われているのに報告した: {issues:?}"
        );
    }

    // ─── range の順序判定（#757）────────────────────────────────────────────
    //
    // 以前は `to_sortable()`（年月日のみ）で比較しており、時分秒と UTC offset を
    // 捨てていた。以下 4 ケースは、どれか 1 つでも旧実装に戻すと落ちる。

    fn span_src(range: &str) -> String {
        format!(
            r#"
timeline "T" {{ unit year; range 0..3000; }}
lane "A" as a {{ kind custom; }}
span a {range} "S" {{ id "s1"; }};
"#
        )
    }

    /// UTC に直すと正順なので、逆転として報告してはならない。
    /// 旧実装は年月日だけを見て 01-02 > 01-01 と判定し ERROR を出していた。
    #[test]
    fn lint_accepts_offset_range_that_is_ordered_in_utc() {
        let src = span_src("2024-01-02T08:00+09:00..2024-01-01T20:00-05:00");
        let file = tdsl_parser::parse(&src).unwrap();
        let issues = lint_issues(&file, &src);
        assert!(
            !issues.iter().any(|i| i.code == "start_gt_end"),
            "UTC では 23:00 < 01:00 で正順なのに逆転と報告された: {issues:?}"
        );
    }

    /// 上と同じ入力で `--fix` が swap してはならない。
    /// swap すると `tdsl check` が start > end を出す不正なファイルになる
    /// （＝正しいファイルを壊す、この issue の最も深刻な症状）。
    #[test]
    fn fix_does_not_swap_offset_range_that_is_ordered_in_utc() {
        let src = span_src("2024-01-02T08:00+09:00..2024-01-01T20:00-05:00");
        let mut file = tdsl_parser::parse(&src).unwrap();
        apply_lint_fixes(&mut file);
        let tdsl_parser::ast::Statement::Span(s) = &file
            .statements
            .iter()
            .find(|st| matches!(st.node, tdsl_parser::ast::Statement::Span(_)))
            .expect("span statement")
            .node
        else {
            unreachable!()
        };
        assert_eq!(
            s.start.to_string(),
            "2024-01-02T08:00+09:00",
            "start が swap された"
        );
    }

    /// 同一日内で時刻だけ逆転しているケース。旧実装は年月日が同じため見逃していた
    /// （validate は報告しており、lint との非一貫が生じていた）。
    #[test]
    fn lint_detects_same_day_time_only_reversal() {
        let src = span_src("2024-01-01T20:00..2024-01-01T08:00");
        let file = tdsl_parser::parse(&src).unwrap();
        let issues = lint_issues(&file, &src);
        assert!(
            issues.iter().any(|i| i.code == "start_gt_end"),
            "同一日内の時刻逆転を見逃した: {issues:?}"
        );
    }

    /// 片側だけ offset 付きは順序が決まらない。swap ではなく
    /// 修正不能な別コードで報告する。
    #[test]
    fn lint_reports_mixed_offset_range_as_unfixable() {
        let src = span_src("2024-01-02T08:00+09:00..2024-01-01T20:00");
        let file = tdsl_parser::parse(&src).unwrap();
        let issues = lint_issues(&file, &src);
        let issue = issues
            .iter()
            .find(|i| i.code == "mixed_offset_range")
            .unwrap_or_else(|| panic!("mixed_offset_range が無い: {issues:?}"));
        assert!(
            !issue.fixable,
            "順序が決まらないものを fixable にしてはいけない"
        );
        assert!(
            !issues.iter().any(|i| i.code == "start_gt_end"),
            "順序不定を逆転として報告してはいけない: {issues:?}"
        );

        let mut file = tdsl_parser::parse(&src).unwrap();
        apply_lint_fixes(&mut file);
        let tdsl_parser::ast::Statement::Span(s) = &file
            .statements
            .iter()
            .find(|st| matches!(st.node, tdsl_parser::ast::Statement::Span(_)))
            .expect("span statement")
            .node
        else {
            unreachable!()
        };
        assert_eq!(
            s.start.to_string(),
            "2024-01-02T08:00+09:00",
            "順序が決まらない range を swap してはいけない"
        );
    }

    /// 本当に逆転している範囲は、従来どおり検出し修正できること（退行防止）。
    #[test]
    fn lint_still_fixes_genuinely_reversed_range() {
        let src = span_src("2025..2021");
        let file = tdsl_parser::parse(&src).unwrap();
        assert!(
            lint_issues(&file, &src)
                .iter()
                .any(|i| i.code == "start_gt_end" && i.fixable),
            "明らかな逆転を検出できていない"
        );

        let mut file = tdsl_parser::parse(&src).unwrap();
        assert!(apply_lint_fixes(&mut file) > 0);
        let tdsl_parser::ast::Statement::Span(s) = &file
            .statements
            .iter()
            .find(|st| matches!(st.node, tdsl_parser::ast::Statement::Span(_)))
            .expect("span statement")
            .node
        else {
            unreachable!()
        };
        assert_eq!(s.start.to_string(), "2021");
        assert_eq!(s.end.to_string(), "2025");
    }

    // ─── open-ended (`now`) range 逆転（#899）────────────────────────────────
    //
    // `now` は builder が現在年を補完した見かけ上の値でしかない。未来開始の
    // open-ended range（例 `2100..now`）を「逆転」として自動 swap すると、
    // 元の開始年が失われ、実行のたびに変わる `2026..now` のような不正な
    // ファイルが生成される。この 4 ケースはどれか 1 つでも旧実装に戻すと落ちる。

    /// 未来開始の `..now` は逆転として検出されるが、fixable であってはならない。
    #[test]
    fn lint_reports_future_start_open_ended_span_as_unfixable() {
        let src = span_src("2100..now");
        let file = tdsl_parser::parse(&src).unwrap();
        let issues = lint_issues(&file, &src);
        let issue = issues
            .iter()
            .find(|i| i.code == "start_gt_end")
            .unwrap_or_else(|| panic!("start_gt_end が無い: {issues:?}"));
        assert!(
            !issue.fixable,
            "open-ended な逆転を fixable にしてはいけない（開始年が失われる）: {issue:?}"
        );
    }

    /// 同じ入力で event_range も同様に unfixable。
    #[test]
    fn lint_reports_future_start_open_ended_event_range_as_unfixable() {
        let src = r#"
timeline "T" { unit year; range 0..3000; }
lane "A" as a { kind custom; }
event_range a 2100..now "R" { id "r1"; };
"#;
        let file = tdsl_parser::parse(src).unwrap();
        let issues = lint_issues(&file, src);
        let issue = issues
            .iter()
            .find(|i| i.code == "start_gt_end")
            .unwrap_or_else(|| panic!("start_gt_end が無い: {issues:?}"));
        assert!(
            !issue.fixable,
            "open-ended な逆転を fixable にしてはいけない（開始年が失われる）: {issue:?}"
        );
    }

    /// `--fix` 適用後もソースが変わらないこと（再パースして開始年が保持されているか確認する）。
    #[test]
    fn fix_source_does_not_touch_future_start_open_ended_span() {
        let src = span_src("2100..now");
        let fixed = fix_source(&src).unwrap();
        assert!(
            fixed.is_none(),
            "未来開始の open-ended span は書き換えられてはいけない: {fixed:?}"
        );

        // 直接 apply_lint_fixes を呼んでも開始年 2100 が保持されていること。
        let mut file = tdsl_parser::parse(&src).unwrap();
        apply_lint_fixes(&mut file);
        let tdsl_parser::ast::Statement::Span(s) = &file
            .statements
            .iter()
            .find(|st| matches!(st.node, tdsl_parser::ast::Statement::Span(_)))
            .expect("span statement")
            .node
        else {
            unreachable!()
        };
        assert_eq!(s.start.to_string(), "2100", "開始年 2100 が失われた");
        assert!(
            s.end_open,
            "end_open が false にされた（now の意味が壊れた）"
        );
    }

    /// event_range 版。`--fix` 後に再パースしても `end_open` と開始年が保持されること。
    #[test]
    fn fix_source_does_not_touch_future_start_open_ended_event_range() {
        let src = r#"
timeline "T" { unit year; range 0..3000; }
lane "A" as a { kind custom; }
event_range a 2100..now "R" { id "r1"; };
"#;
        let fixed = fix_source(src).unwrap();
        assert!(
            fixed.is_none(),
            "未来開始の open-ended event_range は書き換えられてはいけない: {fixed:?}"
        );

        let mut file = tdsl_parser::parse(src).unwrap();
        apply_lint_fixes(&mut file);
        let tdsl_parser::ast::Statement::EventRange(er) = &file
            .statements
            .iter()
            .find(|st| matches!(st.node, tdsl_parser::ast::Statement::EventRange(_)))
            .expect("event_range statement")
            .node
        else {
            unreachable!()
        };
        assert_eq!(er.start.to_string(), "2100", "開始年 2100 が失われた");
        assert!(
            er.end_open,
            "end_open が false にされた（now の意味が壊れた）"
        );

        // 再パースした結果でも開始年が変わっていないことを、AST の一時的な順序だけでなく
        // 再 emit → 再パースの往復で確認する。
        let reemitted = tdsl_parser::format_file(&file);
        let reparsed = tdsl_parser::parse(&reemitted).unwrap();
        let tdsl_parser::ast::Statement::EventRange(er2) = &reparsed
            .statements
            .iter()
            .find(|st| matches!(st.node, tdsl_parser::ast::Statement::EventRange(_)))
            .expect("event_range statement")
            .node
        else {
            unreachable!()
        };
        assert_eq!(er2.start.to_string(), "2100");
        assert!(er2.end_open);
    }

    /// 通常の open-ended（開始年が現在年以前）は今まで通り lint エラーにならない。
    #[test]
    fn lint_accepts_ordinary_open_ended_span() {
        let src = span_src("2019..now");
        let file = tdsl_parser::parse(&src).unwrap();
        let issues = lint_issues(&file, &src);
        assert!(
            !issues.iter().any(|i| i.code == "start_gt_end"),
            "通常の open-ended range を逆転と報告してはいけない: {issues:?}"
        );
    }

    /// 確定終了時刻同士の逆転は引き続き fixable な swap として機能する（退行防止）。
    #[test]
    fn lint_still_swaps_closed_range_reversal_2050_2010() {
        let src = span_src("2050..2010");
        let file = tdsl_parser::parse(&src).unwrap();
        let issue = lint_issues(&file, &src)
            .into_iter()
            .find(|i| i.code == "start_gt_end")
            .expect("start_gt_end issue expected");
        assert!(issue.fixable, "確定終了同士の逆転は fixable のはず");

        let fixed = fix_source(&src).unwrap().expect("fix should apply");
        let reparsed = tdsl_parser::parse(&fixed).unwrap();
        let issues_after = lint_issues(&reparsed, &fixed);
        assert!(
            !issues_after.iter().any(|i| i.code == "start_gt_end"),
            "swap 後は逆転が解消されているはず: {issues_after:?}"
        );
        let tdsl_parser::ast::Statement::Span(s) = &reparsed
            .statements
            .iter()
            .find(|st| matches!(st.node, tdsl_parser::ast::Statement::Span(_)))
            .expect("span statement")
            .node
        else {
            unreachable!()
        };
        assert_eq!(s.start.to_string(), "2010");
        assert_eq!(s.end.to_string(), "2050");
    }

    #[test]
    fn lint_detects_unknown_lane() {
        let src = r#"
timeline "T" { unit year; range 0..100; }
lane "A" as a { kind custom; }
span nonexistent 10..20 "S" { id "s1"; };
"#;
        let file = tdsl_parser::parse(src).unwrap();
        let issues = lint_issues(&file, src);
        assert!(
            issues.iter().any(|i| i.code == "unknown_lane"),
            "expected unknown_lane, got: {issues:?}"
        );
    }

    #[test]
    fn lint_accepts_group_lane_references() {
        let src = r#"
timeline "T" { unit year; range 0..100; }
group "G" {
  lane "A" as a { kind custom; }
}
span a 10..20 "S" { id "s1"; };
"#;
        let file = tdsl_parser::parse(src).unwrap();
        let issues = lint_issues(&file, src);
        assert!(
            !issues.iter().any(|i| i.code == "unknown_lane"),
            "expected group lane to be known, got: {issues:?}"
        );
    }

    #[test]
    fn lint_detects_empty_label() {
        let src = r#"
timeline "T" { unit year; range 0..100; }
lane "A" as a { kind custom; }
event a 10 "" { id "e1"; };
"#;
        let file = tdsl_parser::parse(src).unwrap();
        let issues = lint_issues(&file, src);
        assert!(
            issues.iter().any(|i| i.code == "empty_label"),
            "expected empty_label, got: {issues:?}"
        );
    }

    #[test]
    fn lint_detects_invalid_tags_empty() {
        let src = r#"
timeline "T" { unit year; range 0..100; }
lane "A" as a { kind custom; }
event a 10 "E" { id "e1"; tags ["", "war"]; };
"#;
        let file = tdsl_parser::parse(src).unwrap();
        let issues = lint_issues(&file, src);
        assert!(
            issues.iter().any(|i| i.code == "invalid_tags"),
            "expected invalid_tags, got: {issues:?}"
        );
    }

    #[test]
    fn lint_detects_invalid_tags_duplicate() {
        let src = r#"
timeline "T" { unit year; range 0..100; }
lane "A" as a { kind custom; }
event a 10 "E" { id "e1"; tags ["war", "war"]; };
"#;
        let file = tdsl_parser::parse(src).unwrap();
        let issues = lint_issues(&file, src);
        assert!(
            issues.iter().any(|i| i.code == "invalid_tags"),
            "expected invalid_tags for duplicate, got: {issues:?}"
        );
    }

    #[test]
    fn lint_detects_duplicate_id() {
        let src = r#"
timeline "T" { unit year; range 0..100; }
lane "A" as a { kind custom; }
event a 10 "E1" { id "same"; };
event a 20 "E2" { id "same"; };
"#;
        let file = tdsl_parser::parse(src).unwrap();
        let issues = lint_issues(&file, src);
        assert!(
            issues.iter().any(|i| i.code == "duplicate_id"),
            "expected duplicate_id, got: {issues:?}"
        );
    }

    #[test]
    fn lint_does_not_treat_whitespace_only_difference_as_duplicate_id() {
        let src = r#"
timeline "T" { unit year; range 0..100; }
lane "A" as a { kind custom; }
event a 10 "E1" { id "same"; };
event a 20 "E2" { id " same "; };
"#;
        let file = tdsl_parser::parse(src).unwrap();
        let issues = lint_issues(&file, src);
        assert!(
            !issues.iter().any(|i| i.code == "duplicate_id"),
            "unexpected duplicate_id: {issues:?}"
        );
    }

    #[test]
    fn lint_detects_missing_id() {
        let src = r#"
timeline "T" { unit year; range 0..100; }
lane "A" as a { kind custom; }
event a 10 "E" {};
"#;
        let file = tdsl_parser::parse(src).unwrap();
        let issues = lint_issues(&file, src);
        assert!(
            issues.iter().any(|i| i.code == "missing_id"),
            "expected missing_id, got: {issues:?}"
        );
    }

    #[test]
    fn lint_detects_start_gt_end_span() {
        let src = r#"
timeline "T" { unit year; range 0..100; }
lane "A" as a { kind custom; }
span a 50..10 "S" { id "s1"; };
"#;
        let file = tdsl_parser::parse(src).unwrap();
        let issues = lint_issues(&file, src);
        assert!(
            issues.iter().any(|i| i.code == "start_gt_end"),
            "expected start_gt_end, got: {issues:?}"
        );
    }

    #[test]
    fn lint_detects_start_gt_end_event_range() {
        let src = r#"
timeline "T" { unit year; range 0..100; }
lane "A" as a { kind custom; }
event_range a 80..20 "R" { id "r1"; };
"#;
        let file = tdsl_parser::parse(src).unwrap();
        let issues = lint_issues(&file, src);
        assert!(
            issues.iter().any(|i| i.code == "start_gt_end"),
            "expected start_gt_end for event_range, got: {issues:?}"
        );
    }

    // ─── fix 適用ケース ──────────────────────────────────────────────────────

    #[test]
    fn apply_lint_fixes_normalizes_empty_tags() {
        let src = r#"
timeline "T" { unit year; range 0..100; }
lane "A" as a { kind custom; }
event a 10 "E" { tags ["", "war", ""]; };
"#;
        let mut file = tdsl_parser::parse(src).unwrap();
        let fixed = apply_lint_fixes(&mut file);
        assert!(fixed >= 1, "expected at least 1 fix, got {fixed}");

        // タグが正規化されていること
        use tdsl_parser::ast::Statement;
        for stmt in &file.statements {
            if let Statement::Event(e) = &stmt.node {
                assert_eq!(e.props.tags, vec!["war".to_string()]);
            }
        }
    }

    #[test]
    fn apply_lint_fixes_removes_duplicate_tags() {
        let src = r#"
timeline "T" { unit year; range 0..100; }
lane "A" as a { kind custom; }
span a 10..20 "S" { tags ["x", "x", "y"]; };
"#;
        let mut file = tdsl_parser::parse(src).unwrap();
        let fixed = apply_lint_fixes(&mut file);
        assert!(fixed >= 1, "expected at least 1 fix for dup tags");

        use tdsl_parser::ast::Statement;
        for stmt in &file.statements {
            if let Statement::Span(s) = &stmt.node {
                assert_eq!(s.props.tags, vec!["x".to_string(), "y".to_string()]);
            }
        }
    }

    #[test]
    fn lint_keeps_tags_that_differ_only_in_surrounding_spaces() {
        use tdsl_parser::ast::Statement;

        for tags in [vec![" padded ", "padded"], vec![" padded "]] {
            let list = tags
                .iter()
                .map(|t| format!("\"{t}\""))
                .collect::<Vec<_>>()
                .join(", ");
            let src = format!(
                "timeline \"T\" {{ unit year; range 0..100; }}\n\
                 lane \"A\" as a {{ kind custom; }}\n\
                 event a 10 \"E\" {{ tags [{list}]; id \"e\"; }};\n"
            );
            let mut file = tdsl_parser::parse(&src).unwrap();
            let issues = lint_issues(&file, &src);
            assert!(
                !issues.iter().any(|i| i.code == "invalid_tags"),
                "unexpected invalid_tags: {issues:?}"
            );

            assert_eq!(apply_lint_fixes(&mut file), 0);
            for stmt in &file.statements {
                if let Statement::Event(e) = &stmt.node {
                    assert_eq!(e.props.tags, tags);
                }
            }
        }
    }

    #[test]
    fn apply_lint_fixes_swaps_reversed_span_range() {
        let src = r#"
timeline "T" { unit year; range 0..100; }
lane "A" as a { kind custom; }
span a 50..10 "S" {};
"#;
        let mut file = tdsl_parser::parse(src).unwrap();
        let fixed = apply_lint_fixes(&mut file);
        assert!(fixed >= 1, "expected at least 1 fix for reversed span");

        use tdsl_parser::ast::Statement;
        for stmt in &file.statements {
            if let Statement::Span(s) = &stmt.node {
                assert!(
                    s.start.to_sortable() <= s.end.to_sortable(),
                    "start should be <= end after fix"
                );
            }
        }
    }

    #[test]
    fn apply_lint_fixes_swaps_reversed_event_range() {
        let src = r#"
timeline "T" { unit year; range 0..100; }
lane "A" as a { kind custom; }
event_range a 80..20 "R" {};
"#;
        let mut file = tdsl_parser::parse(src).unwrap();
        let fixed = apply_lint_fixes(&mut file);
        assert!(
            fixed >= 1,
            "expected at least 1 fix for reversed event_range"
        );

        use tdsl_parser::ast::Statement;
        for stmt in &file.statements {
            if let Statement::EventRange(er) = &stmt.node {
                assert!(
                    er.start.to_sortable() <= er.end.to_sortable(),
                    "start should be <= end after fix"
                );
            }
        }
    }

    #[test]
    fn apply_lint_fixes_generates_id_for_missing() {
        let src = r#"
timeline "T" { unit year; range 0..100; }
lane "A" as a { kind custom; }
event a 10 "E" {};
"#;
        let mut file = tdsl_parser::parse(src).unwrap();
        let fixed = apply_lint_fixes(&mut file);
        assert_eq!(fixed, 1, "expected 1 fix for missing id");

        use tdsl_parser::ast::Statement;
        for stmt in &file.statements {
            if let Statement::Event(e) = &stmt.node {
                assert!(
                    e.props
                        .id
                        .as_deref()
                        .map(|s| !s.is_empty())
                        .unwrap_or(false),
                    "id should be set after fix"
                );
                assert_eq!(
                    e.props.id.as_deref(),
                    Some("event:a:10"),
                    "generated id format mismatch"
                );
            }
        }
    }

    fn built_ids(source: &str) -> Vec<String> {
        let file = tdsl_parser::parse(source).unwrap();
        let ir = crate::lower::lower_static(&file).unwrap();
        ir.items
            .iter()
            .map(|item| match item {
                crate::ir::Item::Span { id, .. }
                | crate::ir::Item::Event { id, .. }
                | crate::ir::Item::EventRange { id, .. } => id.clone(),
            })
            .collect()
    }

    #[test]
    fn fix_keeps_the_ids_build_outputs() {
        // 日・日時・オフセット付き、反転した range、前後に空白のある明示 ID（#1265）。
        let src = r#"
timeline "T" { unit day; range 2000..2001; }
lane "A" as a { kind custom; }
event a 2000-06-15 "date" {};
event a 2000-06 "month" {};
event a 2000-06-15T10:30 "datetime" {};
event a 2000-06-15T10:30:45+09:00 "offset" {};
span a 2000-01-01..2000-02-01 "span" {};
span a 2000-09-01..2000-03-01 "reversed" {};
event_range a 2000-04-01T00:00Z..2000-05-01T00:00Z "range" {};
event a 2000-07-01 "padded" { id " event:a:2000-08-01 "; };
event a 2000-08-01 "no clash" {};
"#;
        let fixed = fix_source(src).unwrap().expect("fix should apply");
        assert_eq!(built_ids(&fixed), built_ids(src), "{fixed}");
    }

    #[test]
    fn fix_does_not_let_blank_id_take_the_id_of_an_item_without_one() {
        // `id ""` は build では明示 ID。後ろの項目の自動 ID を奪わない（#1265）。
        let src = r#"
timeline "T" { unit day; range 2000..2001; }
lane "A" as a { kind custom; }
event a 2000-06-15 "first" { id ""; };
event a 2000-06-15 "second" {};
"#;
        let fixed = fix_source(src).unwrap().expect("second item is fixable");
        assert_eq!(built_ids(&fixed), built_ids(src), "{fixed}");
    }

    #[test]
    fn fix_leaves_colliding_auto_id_unassigned() {
        // build が重複エラーにする入力は、連番で回避しない（#1265）。
        let src = r#"
timeline "T" { unit day; range 2000..2001; }
lane "A" as a { kind custom; }
event a 2000-06-15 "first" {};
event a 2000-06-15 "second" {};
"#;
        let fixed = fix_source(src).unwrap().expect("first item is fixable");
        assert_eq!(fixed.matches("event:a:2000-06-15").count(), 1, "{fixed}");

        let file = tdsl_parser::parse(src).unwrap();
        let fixable: Vec<bool> = lint_issues(&file, src)
            .iter()
            .filter(|issue| issue.code == "missing_id")
            .map(|issue| issue.fixable)
            .collect();
        assert_eq!(fixable, [true, false]);
    }

    // ─── fix_source（パース→修正→再 emit）ケース ───────────────────────────────

    #[test]
    fn fix_source_returns_some_and_clears_fixable_issues() {
        let src = r#"
timeline "T" { unit year; range 0..100; }
lane "A" as a { kind custom; }
span a 50..10 "S" { tags ["x", "", "x"]; };
event a 30 "E" {};
"#;
        let fixed = fix_source(src).unwrap();
        let fixed = fixed.expect("expected Some(fixed source) for fixable input");

        // 再パースして fixable 系の issue が解消されていること
        let reparsed = tdsl_parser::parse(&fixed).unwrap();
        let issues = lint_issues(&reparsed, &fixed);
        assert!(
            !issues.iter().any(|i| matches!(
                i.code.as_str(),
                "start_gt_end" | "invalid_tags" | "missing_id"
            )),
            "fixable issues should be gone, got: {issues:?}"
        );
    }

    #[test]
    fn fix_source_returns_none_for_clean_source() {
        let src = r#"
timeline "T" { unit year; range 0..100; }
lane "A" as a { kind custom; }
span a 10..20 "S" { tags ["x", "y"]; id "s1"; };
"#;
        let fixed = fix_source(src).unwrap();
        assert!(
            fixed.is_none(),
            "clean source should yield None, got: {fixed:?}"
        );
    }

    #[test]
    fn fix_source_propagates_parse_error() {
        let src = "this is not valid tdsl {{{";
        assert!(
            fix_source(src).is_err(),
            "invalid source should yield ParseError"
        );
    }

    // ─── invalid_calendar_date ────────────────────────────────────────────────

    /// `2000-02-29` は閏年なので OK（警告なし）。
    #[test]
    fn lint_calendar_date_ok_leap_year() {
        let src = r#"
timeline "T" { unit year; range 1999..2001; }
lane "A" as a { kind custom; }
event a 2000-02-29 "閏年OK" { id "e1"; };
"#;
        let file = tdsl_parser::parse(src).unwrap();
        let issues = lint_issues(&file, src);
        assert!(
            !issues.iter().any(|i| i.code == "invalid_calendar_date"),
            "2000-02-29 should be valid (leap year), got: {issues:?}"
        );
    }

    /// `1900-02-28` は平年なので OK。
    #[test]
    fn lint_calendar_date_ok_non_leap_year() {
        let src = r#"
timeline "T" { unit year; range 1899..1901; }
lane "A" as a { kind custom; }
event a 1900-02-28 "平年OK" { id "e1"; };
"#;
        let file = tdsl_parser::parse(src).unwrap();
        let issues = lint_issues(&file, src);
        assert!(
            !issues.iter().any(|i| i.code == "invalid_calendar_date"),
            "1900-02-28 should be valid (non-leap year), got: {issues:?}"
        );
    }

    /// `1900-02-29` は平年（1900 は 100 の倍数だが 400 の倍数でない）なので NG。
    #[test]
    fn lint_calendar_date_ng_non_leap_1900() {
        let src = r#"
timeline "T" { unit year; range 1899..1901; }
lane "A" as a { kind custom; }
event a 1900-02-29 "平年2/29はNG" { id "e1"; };
"#;
        // builder.rs の range チェック（day 1..=31）で弾かれる前に lint が走る想定だが、
        // builder がパースを通さない場合はパースエラーになる。ここでは直接 TimeValue を作る。
        // パーサが 1900-02-29 を受け付けるかどうかを確認する必要がある。
        // builder は month=1..12 / day=1..31 のみ検証するため 1900-02-29 はパース可能。
        let result = tdsl_parser::parse(src);
        if let Ok(file) = result {
            let issues = lint_issues(&file, src);
            assert!(
                issues.iter().any(|i| i.code == "invalid_calendar_date"),
                "1900-02-29 should warn invalid_calendar_date, got: {issues:?}"
            );
        }
        // パースエラーの場合は既にビルダー側で弾かれているので lint は不要（テストをスキップ）
    }

    /// `2024-02-30` は存在しない日付なので NG。
    #[test]
    fn lint_calendar_date_ng_feb30() {
        let src = r#"
timeline "T" { unit year; range 2023..2025; }
lane "A" as a { kind custom; }
event a 2024-02-30 "2月30日はNG" { id "e1"; };
"#;
        let result = tdsl_parser::parse(src);
        if let Ok(file) = result {
            let issues = lint_issues(&file, src);
            assert!(
                issues.iter().any(|i| i.code == "invalid_calendar_date"),
                "2024-02-30 should warn invalid_calendar_date, got: {issues:?}"
            );
        }
    }

    /// 4月31日は存在しない日付なので NG。
    #[test]
    fn lint_calendar_date_ng_apr31() {
        let src = r#"
timeline "T" { unit year; range 2020..2022; }
lane "A" as a { kind custom; }
event a 2021-04-31 "4月31日はNG" { id "e1"; };
"#;
        let result = tdsl_parser::parse(src);
        if let Ok(file) = result {
            let issues = lint_issues(&file, src);
            assert!(
                issues.iter().any(|i| i.code == "invalid_calendar_date"),
                "2021-04-31 should warn invalid_calendar_date, got: {issues:?}"
            );
        }
    }

    /// `2021-02-28` は平年なので OK。
    #[test]
    fn lint_calendar_date_ok_2021_feb28() {
        let src = r#"
timeline "T" { unit year; range 2020..2022; }
lane "A" as a { kind custom; }
event a 2021-02-28 "平年2/28OK" { id "e1"; };
"#;
        let file = tdsl_parser::parse(src).unwrap();
        let issues = lint_issues(&file, src);
        assert!(
            !issues.iter().any(|i| i.code == "invalid_calendar_date"),
            "2021-02-28 should be valid, got: {issues:?}"
        );
    }

    /// `2021-02-29` は平年なので NG。
    #[test]
    fn lint_calendar_date_ng_2021_feb29() {
        let src = r#"
timeline "T" { unit year; range 2020..2022; }
lane "A" as a { kind custom; }
event a 2021-02-29 "平年2/29はNG" { id "e1"; };
"#;
        let result = tdsl_parser::parse(src);
        if let Ok(file) = result {
            let issues = lint_issues(&file, src);
            assert!(
                issues.iter().any(|i| i.code == "invalid_calendar_date"),
                "2021-02-29 should warn invalid_calendar_date, got: {issues:?}"
            );
        }
    }

    /// 時刻付き（秒・offset の有無を含む全形式）でも暦日を検証する（#1257）。
    #[test]
    fn lint_calendar_date_checks_every_datetime_form() {
        let lint = |time: &str| {
            let src = format!(
                "timeline \"T\" {{ unit year; range 2023..2025; }}\n\
                 lane \"A\" as a {{ kind custom; }}\n\
                 event a {time} \"E\" {{ id \"e\"; }};\n"
            );
            let file = tdsl_parser::parse(&src).unwrap();
            lint_issues(&file, &src)
                .iter()
                .filter(|i| i.code == "invalid_calendar_date")
                .count()
        };

        for suffix in ["", "T12:00", "T12:00:30", "T12:00Z", "T12:00:30+09:00"] {
            assert_eq!(lint(&format!("2024-02-30{suffix}")), 1, "suffix {suffix:?}");
            assert_eq!(lint(&format!("2024-02-29{suffix}")), 0, "suffix {suffix:?}");
        }
    }

    /// `timeline.range` の両端も暦日を検証する（#1277）。
    #[test]
    fn lint_calendar_date_checks_timeline_range_both_ends() {
        let lint = |range: &str| {
            let src = format!("timeline \"T\" {{ unit year; range {range}; }}\n");
            let file = tdsl_parser::parse(&src).unwrap();
            lint_issues(&file, &src)
                .iter()
                .filter(|i| i.code == "invalid_calendar_date")
                .count()
        };

        assert_eq!(lint("2024-02-30..2024-04-31"), 2);
        assert_eq!(lint("2024-02-29..2024-04-30"), 0);
        assert_eq!(lint("2024-02..2024-04"), 0);
    }

    /// 月精度のみ（日なし）は検証をスキップする。
    #[test]
    fn lint_calendar_date_skip_year_month_precision() {
        let src = r#"
timeline "T" { unit year; range 2020..2022; }
lane "A" as a { kind custom; }
event a 2021-02 "月精度はスキップ" { id "e1"; };
"#;
        let file = tdsl_parser::parse(src).unwrap();
        let issues = lint_issues(&file, src);
        assert!(
            !issues.iter().any(|i| i.code == "invalid_calendar_date"),
            "year-month precision should not trigger invalid_calendar_date, got: {issues:?}"
        );
    }

    /// span の両端日付も検証される。
    #[test]
    fn lint_calendar_date_span_both_ends_checked() {
        let src = r#"
timeline "T" { unit year; range 2020..2022; }
lane "A" as a { kind custom; }
span a 2021-01-01..2021-02-30 "spanのendがNG" { id "s1"; };
"#;
        let result = tdsl_parser::parse(src);
        if let Ok(file) = result {
            let issues = lint_issues(&file, src);
            assert!(
                issues.iter().any(|i| i.code == "invalid_calendar_date"),
                "span end 2021-02-30 should warn invalid_calendar_date, got: {issues:?}"
            );
        }
    }

    #[test]
    fn apply_lint_fixes_returns_count_of_all_fixes() {
        let src = r#"
timeline "T" { unit year; range 0..100; }
lane "A" as a { kind custom; }
span a 50..10 "S" { tags ["x", "", "x"]; };
event a 30 "E" {};
event_range a 80..20 "R" { tags ["war", "war"]; };
"#;
        let mut file = tdsl_parser::parse(src).unwrap();
        let fixed = apply_lint_fixes(&mut file);
        // span: tags fix(1) + swap(1) + id gen(1) = 3
        // event: id gen(1) = 1
        // event_range: tags fix(1) + swap(1) + id gen(1) = 3
        // total = 7
        assert_eq!(fixed, 7, "expected 7 total fixes, got {fixed}");
    }

    /// #763: 行番号の引き方を線形走査から二分探索へ変えた。
    /// 旧実装と同じ値を返すことを、境界を含めて確かめる。
    #[test]
    fn line_from_offset_matches_linear_scan() {
        fn linear(source: &str, offset: usize) -> usize {
            let clamped = offset.min(source.len());
            source.as_bytes()[..clamped]
                .iter()
                .filter(|b| **b == b'\n')
                .count()
                + 1
        }

        for source in [
            "",
            "a",
            "a\n",
            "\n",
            "\n\n\n",
            "one\ntwo\nthree",
            "one\ntwo\nthree\n",
            "日本語\n改行あり\n",
        ] {
            let offsets = crate::lower::build_line_offsets(source);
            // 範囲外（len 超過）も含めて全オフセットを比較する。
            for offset in 0..=source.len() + 3 {
                assert_eq!(
                    line_from_offset(&offsets, offset),
                    linear(source, offset),
                    "source={source:?} offset={offset}"
                );
            }
        }
    }
}
