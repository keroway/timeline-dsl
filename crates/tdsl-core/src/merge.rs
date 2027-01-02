use std::collections::btree_map::Entry;
use std::collections::{BTreeSet, HashMap, HashSet};

use crate::ir::{ImportRecord, Item, Lane, Meta, SourceRecord, TimeParts, TimelineIr};
use crate::validate::{compare_ir_time, format_time};

/// Merge warnings reported during IR merging.
pub type MergeWarnings = Vec<String>;

/// Merge multiple `TimelineIr` values into one.
///
/// Strategy:
/// - `meta`: first IR wins; `range` expands to cover all files. A later file with
///   a different `unit` emits a warning.
/// - `meta.color_map`: union by key, first occurrence wins; a different color for
///   the same key emits a warning.
/// - `lanes`: lanes with the same ID and label are unified (first wins); the same
///   ID with a different label is suffixed with `_<n>` and that file's items
///   follow the new ID. Both cases emit a warning. Ordering: see `arrange_lanes`.
/// - `items`: all items concatenated; duplicate IDs are suffixed with `_<n>`.
/// - `imports`/`sources`: union by `qid`/`id`, first occurrence wins.
pub fn merge_irs(irs: Vec<TimelineIr>) -> (TimelineIr, MergeWarnings) {
    assert!(!irs.is_empty(), "merge_irs requires at least one IR");

    let mut warnings = Vec::new();
    let mut iter = irs.into_iter();
    // 直前の assert! で空でないことを保証済みなので next() は必ず Some
    // （implementation-strict.md §4.1: 例外的に使う場合は理由を 1 行）。
    let first = iter.next().unwrap();

    let mut meta = first.meta;
    let mut lanes: Vec<Lane> = first.lanes;
    let mut items: Vec<Item> = first.items;
    let mut imports: Vec<ImportRecord> = first.imports;
    let mut sources: Vec<SourceRecord> = first.sources;

    let mut seen_lane_ids: HashSet<String> = lanes.iter().map(|l| l.id.clone()).collect();
    // (ID as declared in its file, label) -> ID in the merged result.
    let mut lane_origins: HashMap<(String, String), String> = lanes
        .iter()
        .map(|l| ((l.id.clone(), l.label.clone()), l.id.clone()))
        .collect();
    let mut seen_item_ids: HashSet<String> = items.iter().map(|i| item_id(i).to_owned()).collect();
    let mut seen_qids: HashSet<String> = imports.iter().map(|r| r.qid.clone()).collect();
    let mut seen_source_ids: HashSet<String> = sources.iter().map(|s| s.id.clone()).collect();
    let mut split_in_files = split_groups(&lanes);
    let mut file_ends = vec![lanes.len()];

    for other in iter {
        split_in_files.extend(split_groups(&other.lanes));
        // Expand range to cover this file's range, keeping month/day/... precision
        // consistent with whichever boundary (start/end) is actually chosen
        // (#896: previously only the `i64` year was min/max'd, leaving precision
        // fields stuck at the first IR's values).
        let cur_start_parts = range_start_parts(&meta);
        let other_start_parts = range_start_parts(&other.meta);
        let cur_end_parts = range_end_parts(&meta);
        let other_end_parts = range_end_parts(&other.meta);

        let start_from_other = match compare_ir_time(cur_start_parts, other_start_parts) {
            Some(ordering) => ordering == std::cmp::Ordering::Greater,
            None => {
                warnings.push(format!(
                    "range start comparison between offset-aware and offset-naive times is ambiguous ({} vs {}); falling back to year-only comparison",
                    format_time(cur_start_parts),
                    format_time(other_start_parts)
                ));
                other_start_parts.year < cur_start_parts.year
            }
        };
        let end_from_other = match compare_ir_time(cur_end_parts, other_end_parts) {
            Some(ordering) => ordering == std::cmp::Ordering::Less,
            None => {
                warnings.push(format!(
                    "range end comparison between offset-aware and offset-naive times is ambiguous ({} vs {}); falling back to year-only comparison",
                    format_time(cur_end_parts),
                    format_time(other_end_parts)
                ));
                other_end_parts.year > cur_end_parts.year
            }
        };

        if start_from_other {
            apply_range_start(&mut meta, other_start_parts);
        }
        if end_from_other {
            apply_range_end(&mut meta, other_end_parts);
        }

        // `unit` drives the rendered ticks, so a discarded one must be reported (#1291).
        if other.meta.unit != meta.unit {
            warnings.push(format!(
                "unit already defined as '{}'; discarding '{}' from merged file",
                meta.unit, other.meta.unit
            ));
        }

        // Merge color_map (first occurrence per key wins).
        for (k, v) in other.meta.color_map {
            match meta.color_map.entry(k) {
                Entry::Vacant(slot) => {
                    slot.insert(v);
                }
                Entry::Occupied(slot) => {
                    if *slot.get() != v {
                        warnings.push(format!(
                            "color_map key '{}' already defined as '{}'; discarding '{v}' from merged file",
                            slot.key(),
                            slot.get()
                        ));
                    }
                }
            }
        }

        // Merge lanes. Lanes are the same only when both ID and label match;
        // auto IDs (`lane_N`) restart per file, so an ID alone is not identity.
        let file_lane_ids: HashSet<String> = other.lanes.iter().map(|l| l.id.clone()).collect();
        let mut lane_renames: HashMap<String, String> = HashMap::new();
        for mut lane in other.lanes {
            if !seen_lane_ids.contains(&lane.id) {
                seen_lane_ids.insert(lane.id.clone());
                lane_origins.insert((lane.id.clone(), lane.label.clone()), lane.id.clone());
                lanes.push(lane);
                continue;
            }

            let key = (lane.id.clone(), lane.label.clone());
            if let Some(existing) = lane_origins.get(&key) {
                warnings.push(format!(
                    "lane '{}' already defined; skipping duplicate from merged file",
                    lane.id
                ));
                if *existing != lane.id {
                    lane_renames.insert(lane.id, existing.clone());
                }
                continue;
            }

            // Also avoid IDs this file declares itself, so a later lane keeps its ID.
            let mut n = 2u32;
            let new_id = loop {
                let candidate = format!("{}_{n}", lane.id);
                if !seen_lane_ids.contains(&candidate) && !file_lane_ids.contains(&candidate) {
                    break candidate;
                }
                n += 1;
            };
            warnings.push(format!(
                "lane id '{}' already exists with a different label; renamed lane '{}' to '{new_id}' during merge",
                lane.id, lane.label
            ));
            lane_renames.insert(lane.id.clone(), new_id.clone());
            lane_origins.insert(key, new_id.clone());
            // A later file may declare the generated ID itself with this label.
            lane_origins.insert((new_id.clone(), lane.label.clone()), new_id.clone());
            seen_lane_ids.insert(new_id.clone());
            lane.id = new_id;
            lanes.push(lane);
        }
        file_ends.push(lanes.len());

        // Merge items (deduplicate IDs by appending a counter suffix).
        for mut item in other.items {
            let lane_ref = item_lane_mut(&mut item);
            if let Some(new_lane) = lane_renames.get(lane_ref) {
                lane_ref.clone_from(new_lane);
            }
            let base_id = item_id(&item).to_owned();
            let unique_id = if seen_item_ids.contains(&base_id) {
                let mut n = 2u32;
                loop {
                    let candidate = format!("{base_id}_{n}");
                    if !seen_item_ids.contains(&candidate) {
                        break candidate;
                    }
                    n += 1;
                }
            } else {
                base_id.clone()
            };

            if unique_id != base_id {
                warnings.push(format!(
                    "item id '{base_id}' already exists; renamed to '{unique_id}' during merge"
                ));
            }

            seen_item_ids.insert(unique_id.clone());
            items.push(set_item_id(item, unique_id));
        }

        // Merge imports (by QID, first occurrence wins).
        for record in other.imports {
            if seen_qids.insert(record.qid.clone()) {
                imports.push(record);
            }
        }

        // Merge sources (by ID, first occurrence wins).
        for record in other.sources {
            if seen_source_ids.insert(record.id.clone()) {
                sources.push(record);
            }
        }
    }

    let lanes = arrange_lanes(lanes, &file_ends, &split_in_files, &mut warnings);

    let merged = TimelineIr {
        meta,
        lanes,
        items,
        imports,
        sources,
    };
    (merged, warnings)
}

/// Render order of lanes: `order`, ties broken by lane ID.
fn render_order(a: &Lane, b: &Lane) -> std::cmp::Ordering {
    (a.order, &a.id).cmp(&(b.order, &b.id))
}

/// Names of the groups whose lanes are not adjacent in render order.
fn split_groups(lanes: &[Lane]) -> BTreeSet<String> {
    let mut sorted: Vec<&Lane> = lanes.iter().collect();
    sorted.sort_by(|a, b| render_order(a, b));

    let mut seen = HashSet::new();
    let mut split = BTreeSet::new();
    let mut previous: Option<&str> = None;
    for lane in sorted {
        let group = lane.group.as_deref();
        if let Some(name) = group
            && group != previous
            && !seen.insert(name)
        {
            split.insert(name.to_owned());
        }
        previous = group;
    }
    split
}

/// Order the merged lanes.
///
/// Lanes are sorted in render order, so files may interleave. When that would split a
/// group which every input keeps together, lanes are instead laid out file by
/// file, lanes of one group are gathered, and `order` is raised where needed.
/// `file_ends` holds the end index in `lanes` of each input's lanes.
fn arrange_lanes(
    mut lanes: Vec<Lane>,
    file_ends: &[usize],
    split_in_files: &BTreeSet<String>,
    warnings: &mut MergeWarnings,
) -> Vec<Lane> {
    let broken: Vec<String> = split_groups(&lanes)
        .difference(split_in_files)
        .map(|name| format!("'{name}'"))
        .collect();
    if broken.is_empty() {
        lanes.sort_by(render_order);
        return lanes;
    }
    warnings.push(format!(
        "lane order across files would split group {}; arranged lanes file by file and renumbered `order`",
        broken.join(", ")
    ));

    let mut start = 0;
    for &end in file_ends {
        lanes[start..end].sort_by(render_order);
        start = end;
    }

    let mut arranged: Vec<Lane> = Vec::with_capacity(lanes.len());
    for lane in lanes {
        let group_end = lane
            .group
            .as_ref()
            .filter(|name| !split_in_files.contains(*name))
            .and_then(|name| {
                arranged
                    .iter()
                    .rposition(|l| l.group.as_ref() == Some(name))
            });
        match group_end {
            Some(i) => arranged.insert(i + 1, lane),
            None => arranged.push(lane),
        }
    }

    // Strictly increasing, because renderers break `order` ties by lane ID.
    let mut previous: Option<i64> = None;
    let mut overflowed = false;
    for lane in &mut arranged {
        if let Some(p) = previous {
            let Some(next) = p.checked_add(1) else {
                overflowed = true;
                break;
            };
            lane.order = lane.order.max(next);
        }
        previous = Some(lane.order);
    }
    // No `order` is left above `i64::MAX`, so number every lane again.
    if overflowed {
        for (order, lane) in (0..).zip(arranged.iter_mut()) {
            lane.order = order;
        }
    }
    arranged
}

/// `meta.range.0` とその精度フィールドをまとめて `TimeParts` にする。
fn range_start_parts(meta: &Meta) -> TimeParts {
    TimeParts {
        year: meta.range.0,
        month: meta.range_start_month,
        day: meta.range_start_day,
        hour: meta.range_start_hour,
        minute: meta.range_start_minute,
        second: meta.range_start_second,
        offset_minutes: meta.range_start_offset_minutes,
    }
}

/// `meta.range.1` とその精度フィールドをまとめて `TimeParts` にする。
fn range_end_parts(meta: &Meta) -> TimeParts {
    TimeParts {
        year: meta.range.1,
        month: meta.range_end_month,
        day: meta.range_end_day,
        hour: meta.range_end_hour,
        minute: meta.range_end_minute,
        second: meta.range_end_second,
        offset_minutes: meta.range_end_offset_minutes,
    }
}

/// 採用した `TimeParts` を `meta` の start 側フィールド一式に一貫してコピーする
/// （年だけ・精度だけの部分的な混在を避けるため、6 フィールドまとめて上書きする）。
fn apply_range_start(meta: &mut Meta, parts: TimeParts) {
    meta.range.0 = parts.year;
    meta.range_start_month = parts.month;
    meta.range_start_day = parts.day;
    meta.range_start_hour = parts.hour;
    meta.range_start_minute = parts.minute;
    meta.range_start_second = parts.second;
    meta.range_start_offset_minutes = parts.offset_minutes;
}

/// 採用した `TimeParts` を `meta` の end 側フィールド一式に一貫してコピーする。
fn apply_range_end(meta: &mut Meta, parts: TimeParts) {
    meta.range.1 = parts.year;
    meta.range_end_month = parts.month;
    meta.range_end_day = parts.day;
    meta.range_end_hour = parts.hour;
    meta.range_end_minute = parts.minute;
    meta.range_end_second = parts.second;
    meta.range_end_offset_minutes = parts.offset_minutes;
}

fn item_id(item: &Item) -> &str {
    match item {
        Item::Span { id, .. } | Item::Event { id, .. } | Item::EventRange { id, .. } => id,
    }
}

fn item_lane_mut(item: &mut Item) -> &mut String {
    match item {
        Item::Span { lane, .. } | Item::Event { lane, .. } | Item::EventRange { lane, .. } => lane,
    }
}

fn set_item_id(item: Item, new_id: String) -> Item {
    match item {
        Item::Span {
            lane,
            start,
            end,
            label,
            tags,
            source,
            origin,
            note,
            link,
            color,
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
            source_span,
            ..
        } => Item::Span {
            id: new_id,
            lane,
            start,
            end,
            label,
            tags,
            source,
            origin,
            note,
            link,
            color,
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
            source_span,
        },
        Item::Event {
            lane,
            time,
            label,
            tags,
            source,
            origin,
            note,
            link,
            color,
            time_month,
            time_day,
            time_hour,
            time_minute,
            time_second,
            time_offset_minutes,
            source_span,
            ..
        } => Item::Event {
            id: new_id,
            lane,
            time,
            label,
            tags,
            source,
            origin,
            note,
            link,
            color,
            time_month,
            time_day,
            time_hour,
            time_minute,
            time_second,
            time_offset_minutes,
            source_span,
        },
        Item::EventRange {
            lane,
            start,
            end,
            label,
            tags,
            source,
            origin,
            note,
            link,
            color,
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
            source_span,
            ..
        } => Item::EventRange {
            id: new_id,
            lane,
            start,
            end,
            label,
            tags,
            source,
            origin,
            note,
            link,
            color,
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
            source_span,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::TimelineIr;

    fn make_ir(title: &str, range: (i64, i64), lanes: Vec<Lane>, items: Vec<Item>) -> TimelineIr {
        use crate::ir::Meta;
        TimelineIr {
            meta: Meta {
                title: title.to_string(),
                unit: "year".to_string(),
                range,
                calendar: "proleptic_gregorian".to_string(),
                color_map: Default::default(),
                ..Default::default()
            },
            lanes,
            items,
            imports: vec![],
            sources: vec![],
        }
    }

    fn lane(id: &str, label: &str, order: i64) -> Lane {
        Lane {
            id: id.to_string(),
            label: label.to_string(),
            kind: "custom".to_string(),
            order,
            group: None,
            color: None,
            source_span: None,
        }
    }

    fn span(id: &str, lane: &str, start: i64, end: i64) -> Item {
        Item::Span {
            id: id.to_string(),
            lane: lane.to_string(),
            start,
            end,
            label: id.to_string(),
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

    #[test]
    fn merge_single_ir_is_identity() {
        let ir = make_ir(
            "A",
            (0, 100),
            vec![lane("a", "A", 1)],
            vec![span("s1", "a", 10, 20)],
        );
        let (merged, warnings) = merge_irs(vec![ir.clone()]);
        assert!(warnings.is_empty());
        assert_eq!(merged.meta.title, "A");
        assert_eq!(merged.lanes.len(), 1);
        assert_eq!(merged.items.len(), 1);
    }

    fn grouped(id: &str, group: Option<&str>, order: i64) -> Lane {
        Lane {
            group: group.map(str::to_owned),
            ..lane(id, id, order)
        }
    }

    fn lane_orders(ir: &TimelineIr) -> Vec<(&str, i64)> {
        ir.lanes.iter().map(|l| (l.id.as_str(), l.order)).collect()
    }

    fn file(lanes: Vec<Lane>) -> TimelineIr {
        make_ir("A", (0, 100), lanes, vec![])
    }

    #[test]
    fn merge_keeps_groups_contiguous_across_files() {
        let (merged, warnings) = merge_irs(vec![
            file(vec![
                grouped("a", Some("G"), 10),
                grouped("b", Some("G"), 20),
                grouped("c", Some("H"), 30),
            ]),
            file(vec![grouped("e", Some("G"), 40), grouped("d", None, 10)]),
        ]);

        assert_eq!(
            lane_orders(&merged),
            [("a", 10), ("b", 20), ("e", 40), ("c", 41), ("d", 42)]
        );
        assert_eq!(
            warnings,
            [
                "lane order across files would split group 'G'; arranged lanes file by file and renumbered `order`"
            ]
        );
    }

    #[test]
    fn merge_renumbers_all_lanes_when_raising_order_would_overflow() {
        let max = i64::MAX;
        let (merged, warnings) = merge_irs(vec![
            file(vec![
                grouped("a", Some("G"), max - 1),
                grouped("c", Some("G"), max),
            ]),
            file(vec![grouped("b", None, max)]),
        ]);

        assert_eq!(lane_orders(&merged), [("a", 0), ("c", 1), ("b", 2)]);
        assert!(split_groups(&merged.lanes).is_empty());
        assert_eq!(warnings.len(), 1);
    }

    #[test]
    fn merge_interleaves_by_order_when_no_group_is_split() {
        let (merged, warnings) = merge_irs(vec![
            file(vec![grouped("a", None, 10), grouped("c", None, 30)]),
            file(vec![grouped("b", Some("G"), 20)]),
        ]);

        assert_eq!(lane_orders(&merged), [("a", 10), ("b", 20), ("c", 30)]);
        assert!(warnings.is_empty());
    }

    #[test]
    fn merge_breaks_order_ties_by_lane_id_so_groups_stay_contiguous() {
        let (merged, warnings) = merge_irs(vec![
            file(vec![grouped("z", None, 20)]),
            file(vec![
                grouped("a", Some("G"), 10),
                grouped("c", Some("G"), 20),
            ]),
        ]);

        assert_eq!(lane_orders(&merged), [("a", 10), ("c", 20), ("z", 20)]);
        assert!(warnings.is_empty());
        let source = crate::decompile::decompile(&merged);
        assert_eq!(source.matches(r#"group "G""#).count(), 1, "{source}");
    }

    #[test]
    fn merge_leaves_a_group_already_split_in_one_file() {
        let (merged, warnings) = merge_irs(vec![
            file(vec![
                grouped("a", Some("G"), 10),
                grouped("b", None, 20),
                grouped("c", Some("G"), 30),
            ]),
            file(vec![grouped("d", None, 15)]),
        ]);

        assert_eq!(
            lane_orders(&merged),
            [("a", 10), ("d", 15), ("b", 20), ("c", 30)]
        );
        assert!(warnings.is_empty());
    }

    #[test]
    fn merge_two_irs_combines_lanes_and_items() {
        let ir1 = make_ir(
            "A",
            (0, 100),
            vec![lane("a", "A", 1)],
            vec![span("s1", "a", 10, 20)],
        );
        let ir2 = make_ir(
            "B",
            (50, 200),
            vec![lane("b", "B", 2)],
            vec![span("s2", "b", 60, 90)],
        );
        let (merged, warnings) = merge_irs(vec![ir1, ir2]);
        assert!(warnings.is_empty());
        assert_eq!(merged.meta.title, "A"); // first wins
        assert_eq!(merged.meta.range, (0, 200)); // expanded
        assert_eq!(merged.lanes.len(), 2);
        assert_eq!(merged.items.len(), 2);
    }

    #[test]
    fn merge_duplicate_lane_emits_warning() {
        let ir1 = make_ir("A", (0, 100), vec![lane("a", "A", 1)], vec![]);
        let ir2 = make_ir("B", (0, 100), vec![lane("a", "A", 2)], vec![]);
        let (merged, warnings) = merge_irs(vec![ir1, ir2]);
        assert_eq!(merged.lanes.len(), 1); // duplicate skipped
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains("lane 'a'"));
    }

    fn item_lanes(ir: &TimelineIr) -> Vec<(String, String)> {
        ir.items
            .iter()
            .cloned()
            .map(|mut i| (item_id(&i).to_owned(), item_lane_mut(&mut i).clone()))
            .collect()
    }

    /// #1149: same ID, different label must stay two lanes, and a later file
    /// repeating the renamed label must join it rather than add a third.
    #[test]
    fn merge_lane_id_collision_with_different_label_renames_lane() {
        let file = |label: &str, item: &str| {
            make_ir(
                label,
                (0, 100),
                vec![lane("lane_0", label, 1)],
                vec![span(item, "lane_0", 10, 20)],
            )
        };
        let (merged, warnings) = merge_irs(vec![
            file("中国", "c"),
            file("日本", "j1"),
            file("日本", "j2"),
        ]);

        let lanes: Vec<(&str, &str)> = merged
            .lanes
            .iter()
            .map(|l| (l.id.as_str(), l.label.as_str()))
            .collect();
        assert_eq!(lanes, [("lane_0", "中国"), ("lane_0_2", "日本")]);
        let expected = [("c", "lane_0"), ("j1", "lane_0_2"), ("j2", "lane_0_2")]
            .map(|(i, l)| (i.to_owned(), l.to_owned()));
        assert_eq!(item_lanes(&merged), expected);
        assert_eq!(warnings.len(), 2);
        assert!(warnings[0].contains("renamed lane '日本' to 'lane_0_2'"));
    }

    #[test]
    fn merge_lane_declaring_a_generated_id_with_same_label_is_unified() {
        let file =
            |id: &str, label: &str| make_ir(label, (0, 100), vec![lane(id, label, 1)], vec![]);
        let (merged, warnings) = merge_irs(vec![
            file("a", "中国"),
            file("a", "日本"),
            file("a_2", "日本"),
        ]);

        assert_eq!(merged.lanes.len(), 2);
        assert_eq!(
            warnings[1],
            "lane 'a_2' already defined; skipping duplicate from merged file"
        );
    }

    #[test]
    fn merge_lane_rename_skips_ids_declared_by_the_same_file() {
        let ir1 = make_ir("A", (0, 100), vec![lane("a", "A", 1)], vec![]);
        let ir2 = make_ir(
            "B",
            (0, 100),
            vec![lane("a", "B", 2), lane("a_2", "C", 3)],
            vec![span("s1", "a", 10, 20), span("s2", "a_2", 30, 40)],
        );
        let (merged, _) = merge_irs(vec![ir1, ir2]);

        let ids: Vec<&str> = merged.lanes.iter().map(|l| l.id.as_str()).collect();
        assert_eq!(ids, ["a", "a_3", "a_2"]);
        let expected = [("s1", "a_3"), ("s2", "a_2")].map(|(i, l)| (i.to_owned(), l.to_owned()));
        assert_eq!(item_lanes(&merged), expected);
    }

    fn make_ir_with_colors(colors: &[(&str, &str)]) -> TimelineIr {
        let mut ir = make_ir("A", (0, 100), vec![], vec![]);
        ir.meta.color_map = colors
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        ir
    }

    #[test]
    fn merge_conflicting_color_map_key_emits_warning() {
        let ir1 = make_ir_with_colors(&[("war", "#ff0000")]);
        let ir2 = make_ir_with_colors(&[("war", "#0000ff")]);
        let (merged, warnings) = merge_irs(vec![ir1, ir2]);
        assert_eq!(merged.meta.color_map["war"], "#ff0000"); // first wins
        assert_eq!(
            warnings,
            vec![
                "color_map key 'war' already defined as '#ff0000'; discarding '#0000ff' from merged file"
            ]
        );
    }

    #[test]
    fn merge_same_or_distinct_color_map_keys_emit_no_warning() {
        let ir1 = make_ir_with_colors(&[("war", "#ff0000")]);
        let ir2 = make_ir_with_colors(&[("war", "#ff0000"), ("peace", "#00ff00")]);
        let (merged, warnings) = merge_irs(vec![ir1, ir2]);
        assert!(warnings.is_empty());
        assert_eq!(merged.meta.color_map.len(), 2);
    }

    #[test]
    fn merge_conflicting_unit_emits_warning() {
        let file_with_unit = |unit: &str| {
            let mut ir = file(vec![]);
            ir.meta.unit = unit.to_string();
            ir
        };
        let (merged, warnings) = merge_irs(vec![file_with_unit("year"), file_with_unit("second")]);
        assert_eq!(merged.meta.unit, "year"); // first wins
        assert_eq!(
            warnings,
            ["unit already defined as 'year'; discarding 'second' from merged file"]
        );

        let (_, warnings) = merge_irs(vec![file_with_unit("second"), file_with_unit("second")]);
        assert!(warnings.is_empty());
    }

    #[test]
    fn merge_duplicate_item_id_is_renamed() {
        let ir1 = make_ir(
            "A",
            (0, 100),
            vec![lane("a", "A", 1)],
            vec![span("s1", "a", 10, 20)],
        );
        let ir2 = make_ir(
            "B",
            (0, 100),
            vec![lane("b", "B", 2)],
            vec![span("s1", "b", 30, 40)],
        );
        let (merged, warnings) = merge_irs(vec![ir1, ir2]);
        assert_eq!(merged.items.len(), 2);
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains("renamed to 's1_2'"));
        let ids: Vec<&str> = merged.items.iter().map(item_id).collect();
        assert!(ids.contains(&"s1"));
        assert!(ids.contains(&"s1_2"));
    }

    #[test]
    fn merge_range_expands_to_union() {
        let ir1 = make_ir("A", (-100, 500), vec![], vec![]);
        let ir2 = make_ir("B", (-200, 300), vec![], vec![]);
        let ir3 = make_ir("C", (0, 1000), vec![], vec![]);
        let (merged, _) = merge_irs(vec![ir1, ir2, ir3]);
        assert_eq!(merged.meta.range, (-200, 1000));
    }

    /// `meta.range` の年だけでなく month/day 精度も採用した境界からまとめてコピーする
    /// （#896: 部分的な混在の回帰防止）。
    fn make_ir_with_range_parts(
        title: &str,
        start: TimeParts,
        end: TimeParts,
        lanes: Vec<Lane>,
        items: Vec<Item>,
    ) -> TimelineIr {
        let mut ir = make_ir(title, (start.year, end.year), lanes, items);
        apply_range_start(&mut ir.meta, start);
        apply_range_end(&mut ir.meta, end);
        ir
    }

    fn ymd(year: i64, month: u8, day: u8) -> TimeParts {
        TimeParts {
            year,
            month: Some(month),
            day: Some(day),
            ..Default::default()
        }
    }

    #[test]
    fn merge_range_union_preserves_month_day_precision() {
        // Reproduces #896: a's range is fully inside June 2024, b's range spans
        // the whole year. The union should be 2024-01-01..2024-12-31, not just
        // the year union with a's month/day left over.
        let ir_a = make_ir_with_range_parts("a", ymd(2024, 6, 1), ymd(2024, 6, 30), vec![], vec![]);
        let ir_b =
            make_ir_with_range_parts("b", ymd(2024, 1, 1), ymd(2024, 12, 31), vec![], vec![]);

        for irs in [vec![ir_a.clone(), ir_b.clone()], vec![ir_b, ir_a]] {
            let (merged, _) = merge_irs(irs);
            assert_eq!(merged.meta.range, (2024, 2024));
            assert_eq!(merged.meta.range_start_month, Some(1));
            assert_eq!(merged.meta.range_start_day, Some(1));
            assert_eq!(merged.meta.range_end_month, Some(12));
            assert_eq!(merged.meta.range_end_day, Some(31));
        }
    }

    #[test]
    fn merge_range_union_crosses_year_boundary() {
        let ir_a =
            make_ir_with_range_parts("a", ymd(2023, 12, 25), ymd(2024, 1, 5), vec![], vec![]);
        let ir_b =
            make_ir_with_range_parts("b", ymd(2023, 12, 28), ymd(2024, 1, 2), vec![], vec![]);

        for irs in [vec![ir_a.clone(), ir_b.clone()], vec![ir_b, ir_a]] {
            let (merged, warnings) = merge_irs(irs);
            assert!(warnings.is_empty());
            assert_eq!(merged.meta.range, (2023, 2024));
            assert_eq!(merged.meta.range_start_month, Some(12));
            assert_eq!(merged.meta.range_start_day, Some(25));
            assert_eq!(merged.meta.range_end_month, Some(1));
            assert_eq!(merged.meta.range_end_day, Some(5));
        }
    }

    #[test]
    fn merge_range_union_with_seconds_and_offsets() {
        let start_a = TimeParts {
            year: 2024,
            month: Some(6),
            day: Some(1),
            hour: Some(9),
            minute: Some(0),
            second: Some(0),
            offset_minutes: Some(540), // +09:00
        };
        let end_a = TimeParts {
            year: 2024,
            month: Some(6),
            day: Some(1),
            hour: Some(10),
            minute: Some(0),
            second: Some(0),
            offset_minutes: Some(540),
        };
        // Same instants expressed in UTC (offset 0); start_b is later in wall
        // clock terms but equal after UTC normalization, end_b is later.
        let start_b = TimeParts {
            year: 2024,
            month: Some(6),
            day: Some(1),
            hour: Some(0),
            minute: Some(30),
            second: Some(0),
            offset_minutes: Some(0),
        };
        let end_b = TimeParts {
            year: 2024,
            month: Some(6),
            day: Some(1),
            hour: Some(2),
            minute: Some(0),
            second: Some(0),
            offset_minutes: Some(0),
        };

        let ir_a = make_ir_with_range_parts("a", start_a, end_a, vec![], vec![]);
        let ir_b = make_ir_with_range_parts("b", start_b, end_b, vec![], vec![]);

        let (merged, warnings) = merge_irs(vec![ir_a, ir_b]);
        assert!(warnings.is_empty());
        // start_b (00:30 UTC) is earlier than start_a (09:00+09:00 == 00:00 UTC)? Let's
        // recompute: start_a normalized = 2024-06-01T00:00 UTC, start_b = 2024-06-01T00:30 UTC.
        // So start_a is earlier -> start stays start_a.
        assert_eq!(merged.meta.range_start_hour, Some(9));
        assert_eq!(merged.meta.range_start_offset_minutes, Some(540));
        // end_a normalized = 2024-06-01T01:00 UTC, end_b = 2024-06-01T02:00 UTC.
        // end_b is later -> end becomes end_b.
        assert_eq!(merged.meta.range_end_hour, Some(2));
        assert_eq!(merged.meta.range_end_offset_minutes, Some(0));
    }

    #[test]
    fn merge_range_ambiguous_offset_mix_emits_warning() {
        // start_a has no offset (naive), start_b has an offset -> comparison is
        // ambiguous per ADR 0003 D2; merge must warn rather than silently pick one.
        let start_a = TimeParts {
            year: 2024,
            month: Some(6),
            day: Some(1),
            hour: Some(9),
            minute: Some(0),
            second: Some(0),
            offset_minutes: None,
        };
        let end_a = ymd(2024, 6, 30);
        let start_b = TimeParts {
            year: 2024,
            month: Some(1),
            day: Some(1),
            hour: Some(0),
            minute: Some(0),
            second: Some(0),
            offset_minutes: Some(0),
        };
        let end_b = ymd(2024, 12, 31);

        let ir_a = make_ir_with_range_parts("a", start_a, end_a, vec![], vec![]);
        let ir_b = make_ir_with_range_parts("b", start_b, end_b, vec![], vec![]);

        let (merged, warnings) = merge_irs(vec![ir_a, ir_b]);
        assert!(!warnings.is_empty());
        // #1290: 時刻は `TimeParts` の Debug 表記ではなく DSL と同じ表記で出す。
        assert!(
            warnings
                .iter()
                .any(|w| w.contains("ambiguous (2024-06-01T09:00:00 vs 2024-01-01T00:00:00Z)")),
            "{warnings:?}"
        );
        // Deterministic year-only fallback: both starts are year 2024, so the
        // fallback (`other.year < cur.year`) keeps the first IR's start.
        assert_eq!(merged.meta.range.0, 2024);
    }
}
