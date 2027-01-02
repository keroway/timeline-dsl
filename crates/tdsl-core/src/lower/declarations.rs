use tdsl_parser::ast;

use crate::error::LoweringError;
use crate::ir::{Meta, SUPPORTED_CALENDAR, TimelineUnit, supported_timeline_units};

use super::compare_time_values;
use super::context::LoweringContext;

/// `timeline.range` を省略したときの表示範囲。省略は W213 で報告する。
pub(crate) const DEFAULT_TIMELINE_RANGE: (i64, i64) = (0, 2000);

/// import ブロック内の各 item が `<import>.<name>` で参照される名前（宣言順）。
/// Pass 1 の重複検査と Pass 3 の解決で同じ規則を使う。
pub(super) fn import_item_names(items: &[ast::ImportItem]) -> Vec<String> {
    let mut unnamed_query_index = 0usize;
    items
        .iter()
        .map(|item| match item {
            ast::ImportItem::Entity { qid, alias } => {
                alias.clone().unwrap_or_else(|| qid.to_lowercase())
            }
            ast::ImportItem::Query { alias, .. } => alias.clone().unwrap_or_else(|| {
                let name = format!("query_{unnamed_query_index}");
                unnamed_query_index += 1;
                name
            }),
        })
        .collect()
}

impl LoweringContext {
    /// Pass 1: Collect timeline meta and lane declarations.
    pub(crate) fn pass1_declarations(&mut self, file: &ast::File, line_offsets: Option<&[usize]>) {
        for stmt in &file.statements {
            // エラーに添える位置。push_error() がこれを読む（#760）。
            self.current_span = Some(stmt.span);
            match &stmt.node {
                ast::Statement::Timeline(t) => {
                    if self.meta.is_some() {
                        self.push_error(LoweringError::MultipleTimelines);
                        continue;
                    }
                    // `continue` しない理由は下の calendar と同じ（#1289）。
                    if let Some(range) = &t.range
                        && let Err(err) = compare_time_values(&range.start, &range.end)
                    {
                        self.push_error(err);
                    }
                    let color_map = t
                        .color_map
                        .iter()
                        .cloned()
                        .collect::<std::collections::BTreeMap<_, _>>();
                    let (
                        range_yy,
                        range_start_month,
                        range_start_day,
                        range_start_hour,
                        range_start_minute,
                        range_start_second,
                        range_start_offset_minutes,
                        range_end_month,
                        range_end_day,
                        range_end_hour,
                        range_end_minute,
                        range_end_second,
                        range_end_offset_minutes,
                    ) = match t.range.as_ref() {
                        Some(r) => (
                            (r.start.year(), r.end.year()),
                            r.start.month(),
                            r.start.day(),
                            r.start.hour(),
                            r.start.minute(),
                            r.start.second(),
                            r.start.offset_minutes(),
                            r.end.month(),
                            r.end.day(),
                            r.end.hour(),
                            r.end.minute(),
                            r.end.second(),
                            r.end.offset_minutes(),
                        ),
                        None => (
                            DEFAULT_TIMELINE_RANGE,
                            None,
                            None,
                            None,
                            None,
                            None,
                            None,
                            None,
                            None,
                            None,
                            None,
                            None,
                            None,
                        ),
                    };

                    let unit = match t.unit.as_deref() {
                        Some(value) => match TimelineUnit::parse(value) {
                            Some(unit) => unit,
                            None => {
                                self.push_error(LoweringError::UnknownTimelineUnit {
                                    value: value.to_string(),
                                    expected: supported_timeline_units(),
                                });
                                // calendar と同じく meta は組み立てて続行する（#1178）。
                                TimelineUnit::Year
                            }
                        },
                        None => TimelineUnit::Year,
                    };

                    // 日付計算は proleptic_gregorian 固定。未対応値・誤字は黙って無視せず拒否する（#953）。
                    // エラーを積んだうえで meta は組み立てて続行する（`continue` すると meta が
                    // 無いまま後続で「No timeline block found」が重複して出て、原因を見誤らせる）。
                    if let Some(value) = t.calendar.as_deref()
                        && value != SUPPORTED_CALENDAR
                    {
                        let detail = if value == "julian" {
                            format!(
                                "julian (only {SUPPORTED_CALENDAR} is supported; julian calendar dates are not implemented)"
                            )
                        } else {
                            format!("{value} (unknown calendar; supported: {SUPPORTED_CALENDAR})")
                        };
                        self.push_error(LoweringError::UnsupportedCalendar(detail));
                    }
                    let calendar = SUPPORTED_CALENDAR.to_string();

                    self.meta = Some(Meta {
                        title: t.title.clone().unwrap_or_else(|| t.name.clone()),
                        unit: unit.as_str().to_string(),
                        range: range_yy,
                        range_start_month,
                        range_start_day,
                        range_start_hour,
                        range_start_minute,
                        range_start_second,
                        range_start_offset_minutes,
                        range_end_month,
                        range_end_day,
                        range_end_hour,
                        range_end_minute,
                        range_end_second,
                        range_end_offset_minutes,
                        calendar,
                        color_map,
                    });
                }
                ast::Statement::Lane(l) => {
                    self.lower_lane_decl(l, None, &stmt.span, line_offsets);
                }
                ast::Statement::Group(g) => {
                    for l in &g.lanes {
                        self.lower_lane_decl(l, Some(&g.label), &stmt.span, line_offsets);
                    }
                }
                ast::Statement::Import(imp) => {
                    // alias は「`as` 指定 ?? source_type」。Pass 3 の
                    // `import_alias` と同じ規則で揃えること（片方だけ変えると
                    // 検出漏れになる）。
                    let alias = imp.alias.clone().unwrap_or_else(|| imp.source_type.clone());
                    if !self.import_aliases_seen.insert(alias.clone()) {
                        self.push_error(LoweringError::DuplicateImportAlias(alias.clone()));
                    }
                    let mut names = std::collections::HashSet::new();
                    for name in import_item_names(&imp.items) {
                        if !names.insert(name.clone()) {
                            self.push_error(LoweringError::DuplicateImportItemName {
                                import: alias.clone(),
                                name,
                            });
                        }
                    }
                }
                ast::Statement::Template(t) => {
                    let key = t.alias.clone().unwrap_or_else(|| t.name.clone());
                    if self.templates.contains_key(&key) {
                        self.push_error(LoweringError::DuplicateTemplate(key.clone()));
                        continue;
                    }
                    self.templates.insert(key, t.clone());
                }
                _ => {}
            }
        }
        // ループを抜けたら位置を捨てる。以降のエラー（NoTimeline 等、
        // ファイル全体に対するもの）に直前 statement の位置を
        // 添えてしまわないため（#760）。
        self.current_span = None;
        if self.meta.is_none() {
            self.push_error(LoweringError::NoTimeline);
        }
    }
}
