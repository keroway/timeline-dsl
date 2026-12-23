#[cfg(feature = "wikidata")]
use std::collections::{BTreeMap, HashMap};

#[cfg(feature = "wikidata")]
use tdsl_parser::ast;
#[cfg(feature = "wikidata")]
use tdsl_wikidata::WikidataClient;

#[cfg(feature = "wikidata")]
use crate::error::LoweringError;

#[cfg(feature = "wikidata")]
use super::context::LoweringContext;
#[cfg(feature = "wikidata")]
use super::declarations::import_item_names;

#[cfg(feature = "wikidata")]
const MAX_IMPORT_QUERY_RESULTS: usize = 50;

#[cfg(feature = "wikidata")]
impl LoweringContext {
    /// Pass 3: Resolve import blocks by fetching entities from Wikidata.
    pub(crate) async fn pass3_resolve_imports(
        &mut self,
        file: &ast::File,
        client: &dyn WikidataClient,
    ) {
        for stmt in &file.statements {
            // エラーに添える位置。push_error() がこれを読む（#760）。
            self.current_span = Some(stmt.span);
            if let ast::Statement::Import(imp) = &stmt.node {
                let import_alias = imp.alias.clone().unwrap_or_else(|| imp.source_type.clone());
                self.import_sources
                    .insert(import_alias.clone(), imp.source_type.clone());
                self.import_policies.insert(
                    import_alias.clone(),
                    imp.policy.unwrap_or(ast::ReimportPolicy::MergeBySource),
                );

                let mut entities = BTreeMap::new();
                let mut groups: HashMap<String, Vec<String>> = HashMap::new();
                let names = import_item_names(&imp.items);
                // 参照名 → その名前を宣言した entity の小文字 QID（query は None）。
                // query 結果のキー（小文字 QID）が別の宣言を奪わないかの検査に使う。
                let declared: HashMap<&str, Option<String>> = imp
                    .items
                    .iter()
                    .zip(&names)
                    .map(|(item, name)| {
                        let qid = match item {
                            ast::ImportItem::Entity { qid, .. } => Some(qid.to_lowercase()),
                            ast::ImportItem::Query { .. } => None,
                        };
                        (name.as_str(), qid)
                    })
                    .collect();

                for (item, name) in imp.items.iter().zip(&names) {
                    match item {
                        ast::ImportItem::Entity { qid, .. } => {
                            match client.get_entity(qid, &["ja", "en"]).await {
                                Ok(entity) => {
                                    entities.insert(name.clone(), entity);
                                }
                                Err(e) => {
                                    self.push_error(LoweringError::Wikidata(e));
                                }
                            }
                        }
                        ast::ImportItem::Query { query, alias } => {
                            match client.sparql_query(query).await {
                                Ok(mut qids) => {
                                    qids.sort();
                                    qids.dedup();
                                    // 黙って欠落させない（#1085）。残すのは QID 文字列順の先頭。
                                    if qids.len() > MAX_IMPORT_QUERY_RESULTS {
                                        let query_name = alias
                                            .as_deref()
                                            .map(|a| format!(" '{a}'"))
                                            .unwrap_or_default();
                                        self.warnings.push(format!(
                                            "import '{import_alias}': query{query_name} returned {} entities, exceeding the limit of {MAX_IMPORT_QUERY_RESULTS}; only the first {MAX_IMPORT_QUERY_RESULTS} in QID string order are imported",
                                            qids.len()
                                        ));
                                        qids.truncate(MAX_IMPORT_QUERY_RESULTS);
                                    }

                                    let mut group_keys = Vec::new();
                                    for qid in qids {
                                        let key = qid.to_lowercase();
                                        // 同じ QID の entity 宣言と重なるのは同じ実体なので許す。
                                        if declared
                                            .get(key.as_str())
                                            .is_some_and(|q| q.as_deref() != Some(key.as_str()))
                                        {
                                            self.push_error(
                                                LoweringError::DuplicateImportItemName {
                                                    import: import_alias.clone(),
                                                    name: key,
                                                },
                                            );
                                            continue;
                                        }
                                        match client.get_entity(&qid, &["ja", "en"]).await {
                                            Ok(entity) => {
                                                group_keys.push(key.clone());
                                                entities.insert(key, entity);
                                            }
                                            Err(e) => {
                                                self.push_error(LoweringError::Wikidata(e));
                                            }
                                        }
                                    }

                                    groups.insert(name.clone(), group_keys);
                                }
                                Err(e) => {
                                    self.push_error(LoweringError::Wikidata(e));
                                }
                            }
                        }
                    }
                }

                self.import_entities.insert(import_alias.clone(), entities);
                self.import_groups.insert(import_alias, groups);
            }
        }
        // ループを抜けたら位置を捨てる。以降のエラー（NoTimeline 等、
        // ファイル全体に対するもの）に直前 statement の位置を
        // 添えてしまわないため（#760）。
        self.current_span = None;
    }
}
