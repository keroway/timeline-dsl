#[cfg(feature = "wikidata")]
use tdsl_parser::ast::{self, MapTargetType};
#[cfg(feature = "wikidata")]
use tdsl_wikidata::entity::{DataValue, TimePoint, WikidataEntity, time_value_to_timepoint};

#[cfg(feature = "wikidata")]
use crate::error::LoweringError;
#[cfg(feature = "wikidata")]
use crate::ir::Item;

#[cfg(feature = "wikidata")]
use super::context::LoweringContext;

#[cfg(feature = "wikidata")]
type TimeParts = (Option<u8>, Option<u8>, Option<u8>, Option<u8>, Option<u8>);

#[cfg(feature = "wikidata")]
impl LoweringContext {
    /// Pass 4: Apply map blocks and apply blocks to generate items from imported entities.
    pub(crate) fn pass4_apply_maps(&mut self, file: &ast::File) {
        for stmt in &file.statements {
            // エラーに添える位置。push_error() がこれを読む（#760）。
            self.current_span = Some(stmt.span);
            if let ast::Statement::Apply(apply) = &stmt.node {
                self.process_apply_block(apply);
                continue;
            }
            if let ast::Statement::Map(m) = &stmt.node {
                // Parse source_ref: "wd.han_dynasty" -> import_alias="wd", entity_key="han_dynasty"
                let parts: Vec<&str> = m.source_ref.splitn(2, '.').collect();
                if parts.len() != 2 {
                    self.push_error(LoweringError::UnresolvedImport(m.source_ref.clone()));
                    continue;
                }
                let (import_alias, entity_key) = (parts[0], parts[1]);
                let policy = *self
                    .import_policies
                    .get(import_alias)
                    .unwrap_or(&ast::ReimportPolicy::MergeBySource);

                if !self.import_entities.contains_key(import_alias) {
                    self.push_error(LoweringError::UnresolvedImport(import_alias.to_string()));
                    continue;
                }

                // `apply_map_to_entity` は `&mut self` を取るため、`self.import_entities`
                // を借りたままでは呼べない。以前はそれを回避するために
                // **エンティティ全体（全 claims / labels）を clone** していた（#763）。
                //
                // 代わりに表ごと一時的に `self` から外す。処理後に必ず戻すこと
                // （戻し忘れると以降の map ブロックが「import が無い」になる）。
                // `apply_map_to_entity` はこの表を読まないので、外している間に
                // 参照されることはない。
                // `mem::take` は**外側の表ごと**持ち去るので、変数に受けてから
                // 1 件だけ抜く。一時値のまま `.remove()` すると、残りの
                // import alias が黙って捨てられる（実装中に一度この状態を作った）。
                let mut all_imports = std::mem::take(&mut self.import_entities);
                let entities = all_imports
                    .remove(import_alias)
                    .expect("直前の contains_key で存在を確認済み");
                let group_keys = self
                    .import_groups
                    .get(import_alias)
                    .and_then(|g| g.get(entity_key))
                    .cloned();

                let mut resolved = false;
                if let Some(entity) = entities.get(entity_key) {
                    self.apply_map_to_entity(m, entity, policy);
                    resolved = true;
                } else if let Some(keys) = group_keys {
                    for entity in keys.iter().filter_map(|k| entities.get(k)) {
                        self.apply_map_to_entity(m, entity, policy);
                    }
                    resolved = true;
                }

                // 外した表を戻す。抜いた 1 件を戻してから、外側ごと復元する。
                all_imports.insert(import_alias.to_string(), entities);
                self.import_entities = all_imports;

                if !resolved {
                    self.push_error(LoweringError::UnresolvedEntity(format!(
                        "{}.{}",
                        import_alias, entity_key
                    )));
                }
            }
        }
        // ループを抜けたら位置を捨てる。以降のエラー（NoTimeline 等、
        // ファイル全体に対するもの）に直前 statement の位置を
        // 添えてしまわないため（#760）。
        self.current_span = None;
    }

    pub(crate) fn process_apply_block(&mut self, apply: &ast::ApplyBlock) {
        let template = match self.templates.get(&apply.template_alias).cloned() {
            Some(t) => t,
            None => {
                self.push_error(LoweringError::UnknownTemplate(apply.template_alias.clone()));
                return;
            }
        };

        // map 経路と同じく、エンティティ表を clone せず一時的に `self` から外す。
        // SPARQL の上限は 50 件で、map ブロックごとに全複製すると
        // entity 数 × map 数に比例したコピーになる（#763）。
        if !self.import_entities.contains_key(&apply.import_alias) {
            self.push_error(LoweringError::UnresolvedImport(apply.import_alias.clone()));
            return;
        }
        let mut all_imports = std::mem::take(&mut self.import_entities);
        let entities = all_imports
            .remove(&apply.import_alias)
            .expect("直前の contains_key で存在を確認済み");

        let policy = *self
            .import_policies
            .get(&apply.import_alias)
            .unwrap_or(&ast::ReimportPolicy::MergeBySource);

        // Merge template props with apply overrides (overrides win)
        let merged_props = merge_map_props(&template.props, &apply.overrides);

        // Build a synthetic MapBlock to reuse apply_map_to_entity
        let synthetic_map = ast::MapBlock {
            source_ref: apply.import_alias.clone(),
            target_type: template.target_type,
            props: merged_props,
        };

        // Apply to every entity in the import (both direct entity and query results are
        // stored in import_entities, so a single pass is sufficient).
        for entity in entities.values() {
            self.apply_map_to_entity(&synthetic_map, entity, policy);
        }

        // 外した表を戻す。戻し忘れると以降の apply / map が
        // 「import が無い」になる（テストで固定済み）。
        all_imports.insert(apply.import_alias.clone(), entities);
        self.import_entities = all_imports;
    }

    pub(crate) fn apply_map_to_entity(
        &mut self,
        map: &ast::MapBlock,
        entity: &WikidataEntity,
        policy: ast::ReimportPolicy,
    ) {
        // Check for an expand directive
        let expand_prop = map.props.iter().find_map(|p| {
            if let ast::MapProp::Expand(call) = p {
                Some(call.property.as_str())
            } else {
                None
            }
        });

        if let Some(prop) = expand_prop {
            // Collect non-deprecated statements for the expand property
            let stmts: Vec<&tdsl_wikidata::entity::Statement> = entity
                .statements(prop)
                .iter()
                .filter(|s| s.rank != "deprecated")
                .collect();

            // No statements means nothing to expand — not a silent fallback, just nothing to do
            for (idx, stmt) in stmts.iter().enumerate() {
                self.apply_map_to_entity_with_ctx(
                    map,
                    entity,
                    Some(stmt),
                    Some((prop, idx)),
                    policy,
                );
            }
        } else {
            self.apply_map_to_entity_with_ctx(map, entity, None, None, policy);
        }
    }

    /// Core mapping logic, optionally scoped to a specific Statement context for `expand`.
    ///
    /// `ctx_stmt` — the current statement being iterated in an `expand` loop.
    /// `expand_ctx` — `(expand_property, statement_index)` used to generate unique item IDs
    ///                 when multiple statements are expanded.
    pub(crate) fn apply_map_to_entity_with_ctx(
        &mut self,
        map: &ast::MapBlock,
        entity: &WikidataEntity,
        ctx_stmt: Option<&tdsl_wikidata::entity::Statement>,
        expand_ctx: Option<(&str, usize)>,
        policy: ast::ReimportPolicy,
    ) {
        let mut lane_ref = String::new();
        let mut start: Option<ResolvedTime> = None;
        let mut end: Option<ResolvedTime> = None;
        let mut time: Option<ResolvedTime> = None;
        let mut label: Option<String> = None;
        let mut tags = Vec::new();

        // First pass: evaluate filters; skip this entity if any filter is false.
        // Filters are evaluated without expand context (entity-level filtering).
        for prop in &map.props {
            if let ast::MapProp::Filter(expr) = prop
                && !eval_filter_expr(expr, entity)
            {
                return;
            }
        }

        for prop in &map.props {
            match prop {
                ast::MapProp::Lane(l) => lane_ref = l.clone(),
                ast::MapProp::Start(expr) => start = eval_map_expr(expr, entity, ctx_stmt),
                ast::MapProp::End(expr) => end = eval_map_expr(expr, entity, ctx_stmt),
                ast::MapProp::Time(expr) => time = eval_map_expr(expr, entity, ctx_stmt),
                ast::MapProp::Label(lexpr) => {
                    label = eval_label_expr(lexpr, entity);
                }
                ast::MapProp::Tags(t) => tags = t.clone(),
                ast::MapProp::Filter(_) | ast::MapProp::Expand(_) => {}
            }
        }

        // Validate lane existence
        if !lane_ref.is_empty() && !self.lanes_map.contains_key(&lane_ref) {
            let err = self.make_unknown_mapped_lane_error(&lane_ref);
            self.push_error(err);
            return;
        }

        // Describe the mapping target for diagnostics (entity + optional expand context).
        let target_desc = match expand_ctx {
            Some((prop, idx)) => format!("{} ({prop}#{idx})", entity.id),
            None => entity.id.clone(),
        };

        if lane_ref.is_empty() {
            self.warnings.push(format!(
                "Mapped entity {target_desc} produced no item: required `lane` is unresolved/empty"
            ));
            return;
        }
        let label = match label {
            None => {
                self.warnings.push(format!(
                    "Mapped entity {target_desc} produced no item: required `label` could not be resolved"
                ));
                return;
            }
            Some(l) if l.is_empty() => {
                self.warnings.push(format!(
                    "Mapped entity {target_desc} produced no item: required `label` resolved to an empty string"
                ));
                return;
            }
            Some(l) => l,
        };

        let source_id = format!("wd:{}", entity.id);
        self.sources.push(crate::ir::SourceRecord {
            id: source_id.clone(),
            provider: "wikidata".to_string(),
            license: "CC0".to_string(),
        });

        let item_source = Some(source_id.clone());
        let origin = Some("wikidata".to_string());

        let time_parts =
            |tp: &TimePoint| -> TimeParts { (tp.month, tp.day, tp.hour, tp.minute, tp.second) };

        // Generate item ID. When expand is active, include the property and statement index
        // to ensure uniqueness across multiple statements for the same entity.
        let make_id = |prefix: &str, year: i64| -> String {
            match expand_ctx {
                Some((expand_prop, idx)) => format!(
                    "{prefix}:{}_{}_{idx}:{year}",
                    entity.id.to_lowercase(),
                    expand_prop.to_lowercase()
                ),
                None => format!("{prefix}:{}:{year}", entity.id.to_lowercase()),
            }
        };

        match map.target_type {
            MapTargetType::Span => {
                if let (Some((s, s_claim)), Some((e, e_claim))) = (start, end) {
                    self.warn_coarse_precision(&target_desc, "start", &s, s_claim);
                    self.warn_coarse_precision(&target_desc, "end", &e, e_claim);
                    let id = make_id("span", s.year);
                    let (s_month, s_day, s_hour, s_minute, s_second) = time_parts(&s);
                    let (e_month, e_day, e_hour, e_minute, e_second) = time_parts(&e);
                    let item = Item::Span {
                        id,
                        lane: lane_ref,
                        start: s.year,
                        end: e.year,
                        label,
                        tags,
                        source: item_source,
                        origin,
                        note: None,
                        link: None,
                        color: None,
                        start_month: s_month,
                        start_day: s_day,
                        start_hour: s_hour,
                        start_minute: s_minute,
                        start_second: s_second,
                        // Wikidata は UTC offset を提供しないため常に None（ADR 0003 D5）。
                        start_offset_minutes: None,
                        end_month: e_month,
                        end_day: e_day,
                        end_hour: e_hour,
                        end_minute: e_minute,
                        end_second: e_second,
                        end_offset_minutes: None,
                        end_open: false,
                        source_span: None,
                    };
                    self.insert_imported_item(item, &entity.id, policy);
                } else {
                    self.warnings.push(format!(
                        "Mapped entity {target_desc} produced no `span`: `start`/`end` could not be resolved"
                    ));
                }
            }
            MapTargetType::Event => {
                if let Some((t, t_claim)) = time {
                    self.warn_coarse_precision(&target_desc, "time", &t, t_claim);
                    let id = make_id("event", t.year);
                    let (t_month, t_day, t_hour, t_minute, t_second) = time_parts(&t);
                    let item = Item::Event {
                        id,
                        lane: lane_ref,
                        time: t.year,
                        label,
                        tags,
                        source: item_source,
                        origin,
                        note: None,
                        link: None,
                        color: None,
                        time_month: t_month,
                        time_day: t_day,
                        time_hour: t_hour,
                        time_minute: t_minute,
                        time_second: t_second,
                        // Wikidata は UTC offset を提供しないため常に None（ADR 0003 D5）。
                        time_offset_minutes: None,
                        source_span: None,
                    };
                    self.insert_imported_item(item, &entity.id, policy);
                } else {
                    self.warnings.push(format!(
                        "Mapped entity {target_desc} produced no `event`: `time` could not be resolved"
                    ));
                }
            }
            MapTargetType::EventRange => {
                if let (Some((s, s_claim)), Some((e, e_claim))) = (start, end) {
                    self.warn_coarse_precision(&target_desc, "start", &s, s_claim);
                    self.warn_coarse_precision(&target_desc, "end", &e, e_claim);
                    let id = make_id("event_range", s.year);
                    let (s_month, s_day, s_hour, s_minute, s_second) = time_parts(&s);
                    let (e_month, e_day, e_hour, e_minute, e_second) = time_parts(&e);
                    let item = Item::EventRange {
                        id,
                        lane: lane_ref,
                        start: s.year,
                        end: e.year,
                        label,
                        tags,
                        source: item_source,
                        origin,
                        note: None,
                        link: None,
                        color: None,
                        start_month: s_month,
                        start_day: s_day,
                        start_hour: s_hour,
                        start_minute: s_minute,
                        start_second: s_second,
                        // Wikidata は UTC offset を提供しないため常に None（ADR 0003 D5）。
                        start_offset_minutes: None,
                        end_month: e_month,
                        end_day: e_day,
                        end_hour: e_hour,
                        end_minute: e_minute,
                        end_second: e_second,
                        end_offset_minutes: None,
                        end_open: false,
                        source_span: None,
                    };
                    self.insert_imported_item(item, &entity.id, policy);
                } else {
                    self.warnings.push(format!(
                        "Mapped entity {target_desc} produced no `event_range`: `start`/`end` could not be resolved"
                    ));
                }
            }
        }
    }

    /// 年より粗い精度の値を項目に採用したら警告する（#1307）。年はそのまま使うので、
    /// 警告が無いと概数を確定年と取り違える。
    fn warn_coarse_precision(
        &mut self,
        target_desc: &str,
        field: &str,
        time: &TimePoint,
        claim: Option<&ast::ClaimExpr>,
    ) {
        // リテラルのフォールバックは利用者が書いた年なので対象外。
        let Some(claim) = claim else { return };
        let precision_name = match time.precision {
            9.. => return,
            8 => "decade",
            7 => "century",
            _ => "millennium or coarser",
        };
        let property = match &claim.qualifier {
            Some(qualifier) => format!("{} qualifier {qualifier}", claim.claim.property),
            None => claim.claim.property.clone(),
        };
        self.warnings.push(format!(
            "Mapped entity {target_desc} `{field}`: {property} has only {precision_name} precision; the imported year is approximate"
        ));
    }
}

// ─── Expression Evaluation ──────────────────────────────────

/// 解決した時点と、それを採用した claim 式。リテラルのフォールバックなら `None`。
#[cfg(feature = "wikidata")]
type ResolvedTime<'a> = (TimePoint, Option<&'a ast::ClaimExpr>);

/// Evaluate a map expression with `??` fallback.
/// Supports claim chains (`claim(P580).year ?? claim(P571).year`) and literal fallbacks
/// (`claim(P580).year ?? 9999`). Returns the first resolved value.
///
/// `ctx_stmt` — when `Some`, provides the Statement context for an `expand` loop iteration.
/// This allows `claim(P39).qualifier(P580).year` to resolve against the iterated statement.
#[cfg(feature = "wikidata")]
pub(crate) fn eval_map_expr<'a>(
    expr: &'a ast::MapExpr,
    entity: &WikidataEntity,
    ctx_stmt: Option<&tdsl_wikidata::entity::Statement>,
) -> Option<ResolvedTime<'a>> {
    for fb in &expr.fallbacks {
        match fb {
            ast::MapFallback::Claim(ce) => {
                if let Some(tp) = eval_claim_expr(ce, entity, ctx_stmt) {
                    return Some((tp, Some(ce)));
                }
            }
            ast::MapFallback::Literal(n) => {
                let tp = TimePoint {
                    year: *n,
                    month: None,
                    day: None,
                    hour: None,
                    minute: None,
                    second: None,
                    precision: 9,
                };
                return Some((tp, None));
            }
        }
    }
    None
}

/// Evaluate a single claim expression (e.g. `claim(P571).year`) against a Wikidata entity.
/// Returns a [`TimePoint`] with precision information based on the accessor:
/// - `.year` or no accessor: year only
/// - `.month`: year + month (if precision >= 10)
/// - `.day`: year + month + day (if precision >= 11)
/// - `.hour`: year + month + day + hour (if precision >= 12)
/// - `.minute`: year + month + day + hour + minute (if precision >= 13)
/// - `.second`: year + month + day + hour + minute + second (if precision >= 14, ADR 0003 D5)
///
/// If `expr.offset` is set, the integer offset is added to the resolved year.
///
/// When `expr.qualifier` is set and `ctx_stmt` is provided, resolves the qualifier from
/// `ctx_stmt` (the current expand iteration's Statement).  Without `ctx_stmt`, the first
/// non-deprecated statement's qualifier is used.
#[cfg(feature = "wikidata")]
pub(crate) fn eval_claim_expr(
    expr: &ast::ClaimExpr,
    entity: &WikidataEntity,
    ctx_stmt: Option<&tdsl_wikidata::entity::Statement>,
) -> Option<TimePoint> {
    let dv: &DataValue = if let Some(qual_prop) = &expr.qualifier {
        // Qualifier access
        if let Some(stmt) = ctx_stmt {
            // Inside an expand loop — use the iterated statement's qualifier
            stmt.qualifiers
                .get(qual_prop)?
                .first()
                .and_then(|s| s.datavalue.as_ref())?
        } else {
            // Outside expand — use the first non-deprecated statement's qualifier
            entity.qualifier_claim(&expr.claim.property, qual_prop)?
        }
    } else {
        entity.claim(&expr.claim.property)?
    };

    match dv {
        DataValue::Time { value } => {
            let tp = time_value_to_timepoint(value).ok()?;
            // 元データが要求精度を持たなければ未解決（`??` の次候補へ）。
            // 持つ場合は、要求より細かいフィールドを落とす（#1306）。
            let mut result = match expr.accessor {
                Some(ast::ClaimAccessor::Month) => {
                    tp.month?;
                    TimePoint {
                        day: None,
                        hour: None,
                        minute: None,
                        second: None,
                        ..tp
                    }
                }
                Some(ast::ClaimAccessor::Day) => {
                    tp.day?;
                    TimePoint {
                        hour: None,
                        minute: None,
                        second: None,
                        ..tp
                    }
                }
                Some(ast::ClaimAccessor::Hour) => {
                    tp.hour?;
                    TimePoint {
                        minute: None,
                        second: None,
                        ..tp
                    }
                }
                Some(ast::ClaimAccessor::Minute) => {
                    tp.minute?;
                    TimePoint { second: None, ..tp }
                }
                Some(ast::ClaimAccessor::Second) => {
                    tp.second?;
                    tp
                }
                Some(ast::ClaimAccessor::Year) | None => TimePoint {
                    month: None,
                    day: None,
                    hour: None,
                    minute: None,
                    second: None,
                    ..tp
                },
                // 未知 accessor の `_ => return None` は不要になった。
                // accessor は enum になり、パース時に拒否される（#758）。
            };
            if let Some(off) = expr.offset {
                result.year += i64::from(off);
            }
            Some(result)
        }
        _ => None,
    }
}

/// Evaluate a label expression with fallback (e.g. `label@ja ?? label@en`).
#[cfg(feature = "wikidata")]
pub(crate) fn eval_label_expr(expr: &ast::LabelExpr, entity: &WikidataEntity) -> Option<String> {
    let langs: Vec<&str> = expr.fallbacks.iter().map(|lr| lr.lang.as_str()).collect();
    entity.label_with_fallback(&langs).map(|s| s.to_string())
}

/// Evaluate a filter expression against an entity. Returns `true` if the entity passes.
#[cfg(feature = "wikidata")]
pub(crate) fn eval_filter_expr(expr: &ast::FilterExpr, entity: &WikidataEntity) -> bool {
    eval_filter_truth(expr, entity) == Some(true)
}

/// Three-valued evaluation of a filter expression. `None` means "unknown" (a string
/// match against a missing label), which stays unknown under `!` so that negation
/// cannot turn a missing label into a match.
#[cfg(feature = "wikidata")]
fn eval_filter_truth(expr: &ast::FilterExpr, entity: &WikidataEntity) -> Option<bool> {
    match expr {
        ast::FilterExpr::And(a, b) => {
            match (eval_filter_truth(a, entity), eval_filter_truth(b, entity)) {
                (Some(false), _) | (_, Some(false)) => Some(false),
                (Some(true), Some(true)) => Some(true),
                _ => None,
            }
        }
        ast::FilterExpr::Or(a, b) => {
            match (eval_filter_truth(a, entity), eval_filter_truth(b, entity)) {
                (Some(true), _) | (_, Some(true)) => Some(true),
                (Some(false), Some(false)) => Some(false),
                _ => None,
            }
        }
        ast::FilterExpr::Not(a) => eval_filter_truth(a, entity).map(|v| !v),
        ast::FilterExpr::Compare { lhs, op, rhs } => {
            Some(eval_filter_compare(lhs, *op, rhs, entity))
        }
        ast::FilterExpr::StringMatch { lhs, op, rhs } => {
            let label = entity.labels.get(&lhs.lang)?.value.as_str();
            Some(match op {
                ast::StringMatchOp::Contains => label.contains(rhs.as_str()),
                ast::StringMatchOp::StartsWith => label.starts_with(rhs.as_str()),
            })
        }
    }
}

#[cfg(feature = "wikidata")]
fn eval_filter_compare(
    lhs: &ast::FilterOperand,
    op: ast::CompareOp,
    rhs: &ast::FilterOperand,
    entity: &WikidataEntity,
) -> bool {
    let lv = resolve_filter_operand(lhs, entity);
    let rv = resolve_filter_operand(rhs, entity);
    match (lv, rv) {
        // null-vs-null
        (None, None) => matches!(op, ast::CompareOp::Eq),
        // null-vs-value: only Eq/NotEq are meaningful; order comparisons are false.
        (None, Some(_)) | (Some(_), None) => matches!(op, ast::CompareOp::NotEq),
        (Some(a), Some(b)) => match op {
            ast::CompareOp::Eq => a == b,
            ast::CompareOp::NotEq => a != b,
            ast::CompareOp::Lt => a < b,
            ast::CompareOp::Le => a <= b,
            ast::CompareOp::Gt => a > b,
            ast::CompareOp::Ge => a >= b,
        },
    }
}

/// Resolve a filter operand to an optional integer value.
/// `null` and unevaluable claim expressions both yield `None`.
/// Filter expressions are always evaluated outside an expand context, so `ctx_stmt` is `None`.
#[cfg(feature = "wikidata")]
fn resolve_filter_operand(op: &ast::FilterOperand, entity: &WikidataEntity) -> Option<i64> {
    match op {
        ast::FilterOperand::Int(n) => Some(*n),
        ast::FilterOperand::Null => None,
        ast::FilterOperand::Claim(ce) => eval_claim_expr(ce, entity, None).map(|tp| tp.year),
    }
}

// ─── Helpers ────────────────────────────────────────────────

/// Merge template props with apply overrides.
/// Override props of the same variant replace the template props.
#[cfg(feature = "wikidata")]
pub(crate) fn merge_map_props(
    base: &[ast::MapProp],
    overrides: &[ast::MapProp],
) -> Vec<ast::MapProp> {
    let mut result = base.to_vec();
    for ov in overrides {
        let replaced = result.iter_mut().find(|p| props_same_variant(p, ov));
        if let Some(slot) = replaced {
            *slot = ov.clone();
        } else {
            result.push(ov.clone());
        }
    }
    result
}

#[cfg(feature = "wikidata")]
fn props_same_variant(a: &ast::MapProp, b: &ast::MapProp) -> bool {
    matches!(
        (a, b),
        (ast::MapProp::Lane(_), ast::MapProp::Lane(_))
            | (ast::MapProp::Start(_), ast::MapProp::Start(_))
            | (ast::MapProp::End(_), ast::MapProp::End(_))
            | (ast::MapProp::Time(_), ast::MapProp::Time(_))
            | (ast::MapProp::Label(_), ast::MapProp::Label(_))
            | (ast::MapProp::Tags(_), ast::MapProp::Tags(_))
            | (ast::MapProp::Expand(_), ast::MapProp::Expand(_))
    )
}

#[cfg(feature = "wikidata")]
pub(crate) fn item_id(item: &Item) -> &str {
    match item {
        Item::Span { id, .. } => id,
        Item::Event { id, .. } => id,
        Item::EventRange { id, .. } => id,
    }
}

#[cfg(feature = "wikidata")]
/// `policy field_priority` の下で同一 ID のアイテムをフィールド単位でマージする。
///
/// **型が食い違う場合はエラーにする。** 以前は incoming を黙って採用しており、
/// 手書きの `event` と Wikidata の `span` が ID で衝突すると手書き側が丸ごと
/// 消えていた（#762）。フィールド単位のマージは同じ型どうしでしか定義できない。
pub(crate) fn merge_items_by_field_priority(
    existing: Item,
    incoming: Item,
    config: &ast::FieldPriorityConfig,
) -> Result<Item, crate::error::LoweringError> {
    use crate::ir::TimeParts as Point;
    use ast::FieldStrategy;

    let pick_label = |ex: String, inc: String| match config.label {
        FieldStrategy::Manual => ex,
        FieldStrategy::Wikidata | FieldStrategy::Merge => inc,
    };
    // 時点は年から UTC オフセットまでをまとめて片側から選ぶ。フィールドごとに
    // 混ぜると、どちらの出典にも無い日付ができる（#1305）。
    let pick_time = |ex: Point, inc: Point| match config.time {
        FieldStrategy::Manual => ex,
        FieldStrategy::Wikidata | FieldStrategy::Merge => inc,
    };
    // 終端は `now`（end_open）も時点と同じ側から取る。取り込み側は `now` を持たない
    // （#550 は DSL 専用）。
    let pick_end = |ex: Point, ex_open: bool, inc: Point| match config.time {
        FieldStrategy::Manual => (ex, ex_open),
        FieldStrategy::Wikidata | FieldStrategy::Merge => (inc, false),
    };
    let merge_tags = |ex: Vec<String>, inc: Vec<String>| match config.tags {
        FieldStrategy::Manual => ex,
        FieldStrategy::Wikidata => inc,
        FieldStrategy::Merge => {
            let mut merged = ex;
            for t in inc {
                if !merged.contains(&t) {
                    merged.push(t);
                }
            }
            merged
        }
    };

    Ok(match (existing, incoming) {
        (
            Item::Span {
                id,
                lane,
                start: ex_start,
                end: ex_end,
                label: ex_label,
                tags: ex_tags,
                source,
                origin,
                note,
                link,
                color,
                start_month: ex_sm,
                start_day: ex_sd,
                start_hour: ex_sh,
                start_minute: ex_smin,
                start_second: ex_ssec,
                start_offset_minutes: ex_soff,
                end_month: ex_em,
                end_day: ex_ed,
                end_hour: ex_eh,
                end_minute: ex_emin,
                end_second: ex_esec,
                end_offset_minutes: ex_eoff,
                end_open: ex_end_open,
                source_span,
            },
            Item::Span {
                start: in_start,
                end: in_end,
                label: in_label,
                tags: in_tags,
                start_month: in_sm,
                start_day: in_sd,
                start_hour: in_sh,
                start_minute: in_smin,
                start_second: in_ssec,
                start_offset_minutes: in_soff,
                end_month: in_em,
                end_day: in_ed,
                end_hour: in_eh,
                end_minute: in_emin,
                end_second: in_esec,
                end_offset_minutes: in_eoff,
                ..
            },
        ) => {
            let start = pick_time(
                Point {
                    year: ex_start,
                    month: ex_sm,
                    day: ex_sd,
                    hour: ex_sh,
                    minute: ex_smin,
                    second: ex_ssec,
                    offset_minutes: ex_soff,
                },
                Point {
                    year: in_start,
                    month: in_sm,
                    day: in_sd,
                    hour: in_sh,
                    minute: in_smin,
                    second: in_ssec,
                    offset_minutes: in_soff,
                },
            );
            let (end, end_open) = pick_end(
                Point {
                    year: ex_end,
                    month: ex_em,
                    day: ex_ed,
                    hour: ex_eh,
                    minute: ex_emin,
                    second: ex_esec,
                    offset_minutes: ex_eoff,
                },
                ex_end_open,
                Point {
                    year: in_end,
                    month: in_em,
                    day: in_ed,
                    hour: in_eh,
                    minute: in_emin,
                    second: in_esec,
                    offset_minutes: in_eoff,
                },
            );
            Item::Span {
                id,
                lane,
                start: start.year,
                end: end.year,
                label: pick_label(ex_label, in_label),
                tags: merge_tags(ex_tags, in_tags),
                source,
                origin,
                note,
                link,
                color,
                start_month: start.month,
                start_day: start.day,
                start_hour: start.hour,
                start_minute: start.minute,
                start_second: start.second,
                start_offset_minutes: start.offset_minutes,
                end_month: end.month,
                end_day: end.day,
                end_hour: end.hour,
                end_minute: end.minute,
                end_second: end.second,
                end_offset_minutes: end.offset_minutes,
                end_open,
                source_span,
            }
        }
        (
            Item::Event {
                id,
                lane,
                time: ex_time,
                label: ex_label,
                tags: ex_tags,
                source,
                origin,
                note,
                link,
                color,
                time_month: ex_tm,
                time_day: ex_td,
                time_hour: ex_th,
                time_minute: ex_tmin,
                time_second: ex_tsec,
                time_offset_minutes: ex_toff,
                source_span,
            },
            Item::Event {
                time: in_time,
                label: in_label,
                tags: in_tags,
                time_month: in_tm,
                time_day: in_td,
                time_hour: in_th,
                time_minute: in_tmin,
                time_second: in_tsec,
                time_offset_minutes: in_toff,
                ..
            },
        ) => {
            let time = pick_time(
                Point {
                    year: ex_time,
                    month: ex_tm,
                    day: ex_td,
                    hour: ex_th,
                    minute: ex_tmin,
                    second: ex_tsec,
                    offset_minutes: ex_toff,
                },
                Point {
                    year: in_time,
                    month: in_tm,
                    day: in_td,
                    hour: in_th,
                    minute: in_tmin,
                    second: in_tsec,
                    offset_minutes: in_toff,
                },
            );
            Item::Event {
                id,
                lane,
                time: time.year,
                label: pick_label(ex_label, in_label),
                tags: merge_tags(ex_tags, in_tags),
                source,
                origin,
                note,
                link,
                color,
                time_month: time.month,
                time_day: time.day,
                time_hour: time.hour,
                time_minute: time.minute,
                time_second: time.second,
                time_offset_minutes: time.offset_minutes,
                source_span,
            }
        }
        (
            Item::EventRange {
                id,
                lane,
                start: ex_start,
                end: ex_end,
                label: ex_label,
                tags: ex_tags,
                source,
                origin,
                note,
                link,
                color,
                start_month: ex_sm,
                start_day: ex_sd,
                start_hour: ex_sh,
                start_minute: ex_smin,
                start_second: ex_ssec,
                start_offset_minutes: ex_soff,
                end_month: ex_em,
                end_day: ex_ed,
                end_hour: ex_eh,
                end_minute: ex_emin,
                end_second: ex_esec,
                end_offset_minutes: ex_eoff,
                end_open: ex_end_open,
                source_span,
            },
            Item::EventRange {
                start: in_start,
                end: in_end,
                label: in_label,
                tags: in_tags,
                start_month: in_sm,
                start_day: in_sd,
                start_hour: in_sh,
                start_minute: in_smin,
                start_second: in_ssec,
                start_offset_minutes: in_soff,
                end_month: in_em,
                end_day: in_ed,
                end_hour: in_eh,
                end_minute: in_emin,
                end_second: in_esec,
                end_offset_minutes: in_eoff,
                ..
            },
        ) => {
            let start = pick_time(
                Point {
                    year: ex_start,
                    month: ex_sm,
                    day: ex_sd,
                    hour: ex_sh,
                    minute: ex_smin,
                    second: ex_ssec,
                    offset_minutes: ex_soff,
                },
                Point {
                    year: in_start,
                    month: in_sm,
                    day: in_sd,
                    hour: in_sh,
                    minute: in_smin,
                    second: in_ssec,
                    offset_minutes: in_soff,
                },
            );
            let (end, end_open) = pick_end(
                Point {
                    year: ex_end,
                    month: ex_em,
                    day: ex_ed,
                    hour: ex_eh,
                    minute: ex_emin,
                    second: ex_esec,
                    offset_minutes: ex_eoff,
                },
                ex_end_open,
                Point {
                    year: in_end,
                    month: in_em,
                    day: in_ed,
                    hour: in_eh,
                    minute: in_emin,
                    second: in_esec,
                    offset_minutes: in_eoff,
                },
            );
            Item::EventRange {
                id,
                lane,
                start: start.year,
                end: end.year,
                label: pick_label(ex_label, in_label),
                tags: merge_tags(ex_tags, in_tags),
                source,
                origin,
                note,
                link,
                color,
                start_month: start.month,
                start_day: start.day,
                start_hour: start.hour,
                start_minute: start.minute,
                start_second: start.second,
                start_offset_minutes: start.offset_minutes,
                end_month: end.month,
                end_day: end.day,
                end_hour: end.hour,
                end_minute: end.minute,
                end_second: end.second,
                end_offset_minutes: end.offset_minutes,
                end_open,
                source_span,
            }
        }
        (existing, incoming) => {
            return Err(crate::error::LoweringError::FieldPriorityTypeMismatch {
                id: item_id(&existing).to_string(),
                existing: item_type_name(&existing),
                incoming: item_type_name(&incoming),
            });
        }
    })
}

/// エラーメッセージ用の item 型名。DSL の構文キーワードに合わせる。
///
/// `Item` の import 自体が wikidata feature 限定のため、同じ属性を付ける
/// （付け忘れると feature 無効時のビルド（WASM 等）で E0425 になる）。
#[cfg(feature = "wikidata")]
fn item_type_name(item: &Item) -> &'static str {
    match item {
        Item::Span { .. } => "span",
        Item::Event { .. } => "event",
        Item::EventRange { .. } => "event_range",
    }
}

#[cfg(all(test, feature = "wikidata"))]
mod field_priority_tests {
    use super::*;
    use crate::error::LoweringError;

    fn event(id: &str, label: &str, time: i64) -> Item {
        Item::Event {
            id: id.into(),
            lane: "l".into(),
            time,
            label: label.into(),
            tags: vec![],
            source: None,
            origin: None,
            note: None,
            link: None,
            color: None,
            time_month: None,
            time_day: None,
            time_hour: None,
            time_minute: None,
            time_second: None,
            time_offset_minutes: None,
            source_span: None,
        }
    }

    fn span(id: &str, label: &str) -> Item {
        Item::Span {
            id: id.into(),
            lane: "l".into(),
            start: 1900,
            end: 2000,
            label: label.into(),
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
        }
    }

    /// 手書き側。時刻の全フィールドを埋め、range は `now`（end_open）にする。
    fn manual_side() -> [Item; 3] {
        let mut span = span("s", "l");
        if let Item::Span {
            start_month,
            start_day,
            start_hour,
            start_minute,
            start_second,
            start_offset_minutes,
            end_month,
            end_day,
            end_hour,
            end_minute,
            end_second,
            end_offset_minutes,
            end_open,
            ..
        } = &mut span
        {
            (*start_month, *start_day) = (Some(5), Some(6));
            (*start_hour, *start_minute, *start_second) = (Some(7), Some(8), Some(9));
            *start_offset_minutes = Some(540);
            (*end_month, *end_day) = (Some(10), Some(11));
            (*end_hour, *end_minute, *end_second) = (Some(12), Some(13), Some(14));
            *end_offset_minutes = Some(540);
            *end_open = true;
        }

        let mut event = event("e", "l", 1900);
        if let Item::Event {
            time_month,
            time_day,
            time_hour,
            time_minute,
            time_second,
            time_offset_minutes,
            ..
        } = &mut event
        {
            (*time_month, *time_day) = (Some(5), Some(6));
            (*time_hour, *time_minute, *time_second) = (Some(7), Some(8), Some(9));
            *time_offset_minutes = Some(540);
        }

        let range = as_event_range(span.clone());
        [span, event, range]
    }

    /// 取り込み側。年（と終端の月）だけを持ち、他の精度は持たない。
    fn imported_side() -> [Item; 3] {
        let mut span = span("s", "l");
        if let Item::Span {
            start,
            end,
            end_month,
            ..
        } = &mut span
        {
            (*start, *end, *end_month) = (1868, 1912, Some(10));
        }
        let range = as_event_range(span.clone());
        [span, event("e", "l", 1868), range]
    }

    /// span の JSON 表現の種別タグだけを差し替えて event_range を作る。
    fn as_event_range(span: Item) -> Item {
        let mut value = serde_json::to_value(span).expect("serialize span");
        value["type"] = "event_range".into();
        serde_json::from_value(value).expect("deserialize event_range")
    }

    /// #1305: time の戦略は年だけでなく時点全体（月日時分秒・オフセット・`now`）に効く。
    /// 時刻以外は両側で同じ値なので、結果は選んだ側と完全に一致する。
    #[test]
    fn time_strategy_picks_the_whole_time_point_from_one_side() {
        use ast::FieldStrategy::{Manual, Merge, Wikidata};

        let json = |item: &Item| serde_json::to_value(item).expect("serialize item");
        for strategy in [Manual, Wikidata, Merge] {
            for (manual, imported) in manual_side().into_iter().zip(imported_side()) {
                let config = ast::FieldPriorityConfig {
                    time: strategy,
                    ..Default::default()
                };
                let expected = match strategy {
                    Manual => json(&manual),
                    Wikidata | Merge => json(&imported),
                };
                let merged = merge_items_by_field_priority(manual, imported, &config)
                    .expect("same-type merge must succeed");
                assert_eq!(json(&merged), expected, "strategy {strategy:?}");
            }
        }
    }

    /// #762: 型が一致していれば従来どおりフィールド単位でマージする。
    /// 既定の `label manual` により、手書きの label が保たれる。
    #[test]
    fn same_type_merges_field_by_field() {
        let config = ast::FieldPriorityConfig::default();
        let merged = merge_items_by_field_priority(
            event("e1", "手書きのラベル", 1950),
            event("e1", "Wikidata のラベル", 1951),
            &config,
        )
        .expect("same-type merge must succeed");

        match merged {
            Item::Event { label, time, .. } => {
                // label manual → 手書きが勝つ / time wikidata → incoming が勝つ
                assert_eq!(label, "手書きのラベル");
                assert_eq!(time, 1951);
            }
            other => panic!("unexpected item: {other:?}"),
        }
    }

    /// #762: 型が食い違う場合は既存を置換せずエラーにする。
    /// 以前は incoming が黙って勝ち、手書きアイテムが丸ごと消えていた。
    #[test]
    fn type_mismatch_is_an_error_not_a_silent_replace() {
        let config = ast::FieldPriorityConfig::default();
        let err = merge_items_by_field_priority(
            event("x1", "手書きのイベント", 1950),
            span("x1", "Wikidata の期間"),
            &config,
        )
        .expect_err("type mismatch must not silently replace the manual item");

        match err {
            LoweringError::FieldPriorityTypeMismatch {
                id,
                existing,
                incoming,
            } => {
                assert_eq!(id, "x1");
                assert_eq!(existing, "event");
                assert_eq!(incoming, "span");
            }
            other => panic!("unexpected error: {other:?}"),
        }
    }
}
