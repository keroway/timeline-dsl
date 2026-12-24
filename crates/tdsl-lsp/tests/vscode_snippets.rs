//! VS Code 拡張の snippets が現行文法でパースできることを検証する（#1134）。

use std::collections::BTreeMap;

/// snippet 本文のプレースホルダを展開する。choice は `choice` 番目（範囲外は末尾）を使う。
/// `\$` エスケープと既定値の参照（定義済み tabstop の `$N` 再掲）は未対応。
fn expand(body: &str, choice: usize) -> String {
    let mut out = String::new();
    let mut rest = body;
    while let Some(pos) = rest.find('$') {
        out.push_str(&rest[..pos]);
        let after = &rest[pos + 1..];
        if let Some(inner) = after.strip_prefix('{') {
            let end = closing_brace(inner);
            let spec = inner[..end].trim_start_matches(|c: char| c.is_ascii_digit());
            if let Some(default) = spec.strip_prefix(':') {
                out.push_str(&expand(default, choice));
            } else if let Some(list) = spec.strip_prefix('|') {
                let options: Vec<&str> = list.trim_end_matches('|').split(',').collect();
                out.push_str(options[choice.min(options.len() - 1)]);
            }
            rest = &inner[end + 1..];
        } else {
            rest = after.trim_start_matches(|c: char| c.is_ascii_digit());
        }
    }
    out.push_str(rest);
    out
}

fn closing_brace(s: &str) -> usize {
    let mut depth = 0;
    for (i, c) in s.char_indices() {
        match c {
            '{' => depth += 1,
            '}' if depth == 0 => return i,
            '}' => depth -= 1,
            _ => {}
        }
    }
    panic!("プレースホルダが閉じていない: {s}");
}

#[test]
fn vscode_snippets_parse_with_current_grammar() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../editors/vscode/snippets/tdsl.json");
    let json = std::fs::read_to_string(&path).expect("tdsl.json を読み込めない");
    let snippets: BTreeMap<String, serde_json::Value> =
        serde_json::from_str(&json).expect("tdsl.json をパースできない");
    assert!(!snippets.is_empty());

    let mut failures = Vec::new();
    for (name, snippet) in &snippets {
        let body = snippet["body"]
            .as_array()
            .expect("body は配列")
            .iter()
            .map(|line| line.as_str().expect("body の行は文字列"))
            .collect::<Vec<_>>()
            .join("\n");
        // choice の全候補を検証する。範囲外は末尾に丸めるので、展開結果が変わらなくなれば終わり。
        let mut previous = None;
        for choice in 0.. {
            let source = expand(&body, choice);
            if previous.as_ref() == Some(&source) {
                break;
            }
            if let Err(e) = tdsl_parser::parse(&source) {
                failures.push(format!("{name} (choice {choice}): {e}\n{source}"));
                break;
            }
            previous = Some(source);
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}
