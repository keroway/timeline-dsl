/// CLI integration tests for the `tdsl` binary.
///
/// These tests invoke the compiled binary via `std::process::Command` and verify
/// stdout/stderr/exit-code behaviour.  They must be run after `cargo build` so
/// that the binary exists at `target/debug/tdsl` (or the path returned by
/// `env!("CARGO_BIN_EXE_tdsl")`).
use std::path::{Path, PathBuf};
use std::process::Command;

fn tdsl_bin() -> Command {
    // CARGO_BIN_EXE_tdsl is set by Cargo when running integration tests for a
    // workspace member that declares a [[bin]] named "tdsl".
    Command::new(env!("CARGO_BIN_EXE_tdsl"))
}

/// Resolve a path relative to the workspace root, independent of the test's CWD.
///
/// `CARGO_MANIFEST_DIR` points at `crates/tdsl-cli`; the workspace root is two
/// levels up. Passing absolute paths to the binary makes these tests robust
/// regardless of the working directory the harness chooses.
fn repo_path(rel: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(rel)
}

/// Allocate a unique temp path (process- and call-unique) for output assertions.
fn unique_temp(name: &str) -> PathBuf {
    use std::sync::atomic::{AtomicU32, Ordering};
    static N: AtomicU32 = AtomicU32::new(0);
    let n = N.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("tdsl_it_{}_{}_{}", std::process::id(), n, name))
}

/// Count `lanes` entries in a build's JSON IR stdout.
fn lane_count(stdout: &str) -> usize {
    let value: serde_json::Value = serde_json::from_str(stdout).expect("stdout is not valid JSON");
    value
        .get("lanes")
        .and_then(|l| l.as_array())
        .map(|a| a.len())
        .unwrap_or(0)
}

/// `tdsl build --json-schema` outputs valid JSON with top-level IR keys.
#[test]
fn build_json_schema_outputs_valid_json() {
    let out = tdsl_bin()
        .args(["build", "--json-schema"])
        .output()
        .expect("failed to run tdsl");

    assert!(
        out.status.success(),
        "tdsl build --json-schema exited non-zero: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let stdout = String::from_utf8(out.stdout).expect("non-UTF-8 stdout");
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("stdout is not valid JSON");

    assert!(
        value.get("$schema").is_some(),
        "JSON Schema output should have a $schema key"
    );
}

/// `tdsl build --json-schema` schema contains meta / lanes / items definitions.
#[test]
fn build_json_schema_contains_ir_fields() {
    let out = tdsl_bin()
        .args(["build", "--json-schema"])
        .output()
        .expect("failed to run tdsl");

    assert!(out.status.success());

    let stdout = String::from_utf8(out.stdout).expect("non-UTF-8 stdout");
    assert!(stdout.contains("\"meta\""), "schema should mention 'meta'");
    assert!(
        stdout.contains("\"lanes\""),
        "schema should mention 'lanes'"
    );
    assert!(
        stdout.contains("\"items\""),
        "schema should mention 'items'"
    );
}

/// `tdsl build --json-schema --pretty` outputs indented JSON.
#[test]
fn build_json_schema_pretty_is_indented() {
    let out = tdsl_bin()
        .args(["build", "--json-schema", "--pretty"])
        .output()
        .expect("failed to run tdsl");

    assert!(out.status.success());

    let stdout = String::from_utf8(out.stdout).expect("non-UTF-8 stdout");
    // Pretty-printed JSON contains newlines and leading spaces.
    assert!(
        stdout.contains('\n') && stdout.contains("  "),
        "pretty output should be indented"
    );
}

/// `tdsl build` without a FILE argument and without `--json-schema` exits non-zero.
#[test]
fn build_without_file_and_without_json_schema_fails() {
    let out = tdsl_bin()
        .arg("build")
        .output()
        .expect("failed to run tdsl");

    assert!(!out.status.success(), "tdsl build with no args should fail");
}

/// `tdsl render --help` output contains the `--watch` flag.
#[test]
fn render_help_includes_watch_flag() {
    let out = tdsl_bin()
        .args(["render", "--help"])
        .output()
        .expect("failed to run tdsl");

    let stdout = String::from_utf8(out.stdout).expect("non-UTF-8 stdout");
    assert!(
        stdout.contains("--watch"),
        "--watch should appear in render --help output"
    );
    assert!(
        stdout.contains("--show-legend"),
        "--show-legend should appear in render --help output"
    );
}

/// A single `--color-map` entry still overrides the DSL `color_map` (#1230).
#[test]
fn render_color_map_overrides_dsl_color() {
    let out = tdsl_bin()
        .arg("render")
        .arg(repo_path("examples/fictional_empire.tdsl"))
        .args(["--offline", "--format", "svg", "--color-map", "war=#123456"])
        .output()
        .expect("failed to run tdsl");

    assert!(out.status.success());
    let stdout = String::from_utf8(out.stdout).expect("non-UTF-8 stdout");
    assert!(stdout.contains("#123456"), "override color should be used");
}

/// `tdsl render --watch` without `--output` exits non-zero.
#[test]
fn render_watch_without_output_fails() {
    let out = tdsl_bin()
        .args(["render", "examples/china_dynasties.tdsl", "--watch"])
        .output()
        .expect("failed to run tdsl");

    assert!(
        !out.status.success(),
        "--watch without --output should exit non-zero"
    );
}

/// `tdsl render --watch --format png` exits non-zero (png not supported in watch mode).
#[test]
fn render_watch_png_format_fails() {
    let out = tdsl_bin()
        .args([
            "render",
            "examples/china_dynasties.tdsl",
            "--watch",
            "--output",
            "/tmp/out.png",
            "--format",
            "png",
        ])
        .output()
        .expect("failed to run tdsl");

    assert!(
        !out.status.success(),
        "--watch --format png should exit non-zero"
    );
}

// ---------------------------------------------------------------------------
// render: --pdf-pagination (#619, ADR-0004)
// ---------------------------------------------------------------------------

/// `tdsl render --help` output contains the `--pdf-pagination` flag.
#[test]
fn render_help_includes_pdf_pagination_flag() {
    let out = tdsl_bin()
        .args(["render", "--help"])
        .output()
        .expect("failed to run tdsl");

    let stdout = String::from_utf8(out.stdout).expect("non-UTF-8 stdout");
    assert!(
        stdout.contains("--pdf-pagination"),
        "--pdf-pagination should appear in render --help output"
    );
}

/// ADR-0004 D3: `--pdf-pagination` without `--show-table` is an explicit CLI
/// error (nothing to paginate), not a silent no-op.
#[test]
fn render_pdf_pagination_without_show_table_fails() {
    let out_path = unique_temp("pagination_no_table.pdf");
    let out = tdsl_bin()
        .args([
            "render",
            repo_path("examples/china_dynasties.tdsl").to_str().unwrap(),
            "--format",
            "pdf",
            "--pdf-pagination",
            "--output",
            out_path.to_str().unwrap(),
        ])
        .output()
        .expect("failed to run tdsl");

    assert!(
        !out.status.success(),
        "--pdf-pagination without --show-table should exit non-zero"
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("--pdf-pagination requires --show-table"),
        "stderr must explain the missing --show-table requirement: {stderr}"
    );
    assert!(
        !out_path.exists(),
        "no output file should be written when validation fails"
    );
}

/// `--format pdf --show-table --pdf-pagination` succeeds and produces a
/// multi-page PDF (chart page + at least one table page).
#[test]
fn render_pdf_pagination_with_show_table_succeeds_and_is_multi_page() {
    let out_path = unique_temp("pagination_ok.pdf");
    let out = tdsl_bin()
        .args([
            "render",
            repo_path("examples/china_dynasties.tdsl").to_str().unwrap(),
            "--format",
            "pdf",
            "--show-table",
            "--pdf-pagination",
            "--output",
            out_path.to_str().unwrap(),
        ])
        .output()
        .expect("failed to run tdsl");

    assert!(
        out.status.success(),
        "render --format pdf --show-table --pdf-pagination should succeed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let bytes = std::fs::read(&out_path).expect("output PDF should exist");
    assert!(bytes.starts_with(b"%PDF-"), "output must be a valid PDF");
    let text = String::from_utf8_lossy(&bytes);
    let page_objects = text.matches("/Type/Page").count() + text.matches("/Type /Page").count();
    let page_trees = text.matches("/Type/Pages").count() + text.matches("/Type /Pages").count();
    assert!(
        page_objects - page_trees >= 2,
        "paginated PDF must have at least 2 pages (chart + table), got {}",
        page_objects - page_trees
    );
    let _ = std::fs::remove_file(&out_path);
}

/// `--format pdf --show-table` (without `--pdf-pagination`) still produces the
/// existing single-page PDF, confirming the #541 CLI fix (show_table is no
/// longer forced to false for non-HTML formats) preserves default behaviour.
#[test]
fn render_pdf_show_table_without_pagination_is_still_single_page() {
    let out_path = unique_temp("show_table_single_page.pdf");
    let out = tdsl_bin()
        .args([
            "render",
            repo_path("examples/china_dynasties.tdsl").to_str().unwrap(),
            "--format",
            "pdf",
            "--show-table",
            "--output",
            out_path.to_str().unwrap(),
        ])
        .output()
        .expect("failed to run tdsl");

    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let bytes = std::fs::read(&out_path).expect("output PDF should exist");
    let text = String::from_utf8_lossy(&bytes);
    let page_objects = text.matches("/Type/Page").count() + text.matches("/Type /Page").count();
    let page_trees = text.matches("/Type/Pages").count() + text.matches("/Type /Pages").count();
    assert_eq!(
        page_objects - page_trees,
        1,
        "show_table without pagination must remain a single page"
    );
    let _ = std::fs::remove_file(&out_path);
}

// ---------------------------------------------------------------------------
// render: --chart-pagination (#660, ADR-0005 D2)
// ---------------------------------------------------------------------------

/// `tdsl render --help` output contains the `--chart-pagination` flag.
#[test]
fn render_help_includes_chart_pagination_flag() {
    let out = tdsl_bin()
        .args(["render", "--help"])
        .output()
        .expect("failed to run tdsl");

    let stdout = String::from_utf8(out.stdout).expect("non-UTF-8 stdout");
    assert!(
        stdout.contains("--chart-pagination"),
        "--chart-pagination should appear in render --help output"
    );
}

/// `--chart-pagination 2` against a 4-lane example writes exactly 2 SVG page
/// files (`<stem>.page1.svg` / `<stem>.page2.svg`) and no extra files.
#[test]
fn render_chart_pagination_writes_one_file_per_page() {
    let out_path = unique_temp("chart_pagination.svg");
    let out = tdsl_bin()
        .args([
            "render",
            repo_path("examples/sci_tech_timeline.tdsl")
                .to_str()
                .unwrap(),
            "--format",
            "svg",
            "--chart-pagination",
            "2",
            "--output",
            out_path.to_str().unwrap(),
        ])
        .output()
        .expect("failed to run tdsl");

    assert!(
        out.status.success(),
        "render --chart-pagination 2 should succeed: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let stem = out_path.file_stem().unwrap().to_str().unwrap();
    let parent = out_path.parent().unwrap();
    let page1 = parent.join(format!("{stem}.page1.svg"));
    let page2 = parent.join(format!("{stem}.page2.svg"));
    let page3 = parent.join(format!("{stem}.page3.svg"));

    assert!(page1.exists(), "page1 should be written");
    assert!(page2.exists(), "page2 should be written");
    assert!(
        !page3.exists(),
        "no page3 should exist for a 4-lane/2-per-page split"
    );
    assert!(
        !out_path.exists(),
        "the un-suffixed base path should not be written"
    );

    let page1_svg = std::fs::read_to_string(&page1).expect("page1 should be readable");
    assert!(
        page1_svg.contains("<svg"),
        "page1 should contain an <svg> root"
    );

    let _ = std::fs::remove_file(&page1);
    let _ = std::fs::remove_file(&page2);
}

/// `--chart-pagination` without `--output` is an explicit error (stdout
/// cannot hold multiple pages), not a silent single-page fallback.
#[test]
fn render_chart_pagination_without_output_fails() {
    let out = tdsl_bin()
        .args([
            "render",
            repo_path("examples/sci_tech_timeline.tdsl")
                .to_str()
                .unwrap(),
            "--format",
            "svg",
            "--chart-pagination",
            "2",
        ])
        .output()
        .expect("failed to run tdsl");

    assert!(
        !out.status.success(),
        "--chart-pagination without --output should exit non-zero"
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("--chart-pagination requires --output"),
        "stderr must explain the missing --output requirement: {stderr}"
    );
}

/// `--chart-pagination` with a format that supports neither multi-file SVG
/// pages nor multi-page PDF (e.g. PNG) is an explicit error.
#[test]
fn render_chart_pagination_unsupported_format_fails() {
    let out_path = unique_temp("chart_pagination_png.png");
    let out = tdsl_bin()
        .args([
            "render",
            repo_path("examples/sci_tech_timeline.tdsl")
                .to_str()
                .unwrap(),
            "--format",
            "png",
            "--chart-pagination",
            "2",
            "--output",
            out_path.to_str().unwrap(),
        ])
        .output()
        .expect("failed to run tdsl");

    assert!(
        !out.status.success(),
        "--chart-pagination --format png should exit non-zero"
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("--chart-pagination only supports --format svg or --format pdf"),
        "stderr must explain the format restriction: {stderr}"
    );
    assert!(
        !out_path.exists(),
        "no output file should be written when validation fails"
    );
}

/// Regression: without `--chart-pagination`, `--format svg` output is
/// completely unchanged (single file at the given `--output` path).
#[test]
fn render_svg_without_chart_pagination_is_unchanged() {
    let out_path = unique_temp("no_chart_pagination.svg");
    let out = tdsl_bin()
        .args([
            "render",
            repo_path("examples/china_dynasties.tdsl").to_str().unwrap(),
            "--format",
            "svg",
            "--output",
            out_path.to_str().unwrap(),
        ])
        .output()
        .expect("failed to run tdsl");

    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out_path.exists(), "single SVG output file should exist");
    let svg = std::fs::read_to_string(&out_path).expect("output SVG should be readable");
    assert!(svg.starts_with("<svg"), "SVG output should start with <svg");

    let stem = out_path.file_stem().unwrap().to_str().unwrap();
    let parent = out_path.parent().unwrap();
    let page1 = parent.join(format!("{stem}.page1.svg"));
    assert!(
        !page1.exists(),
        "no paginated page files should be produced without --chart-pagination"
    );

    let _ = std::fs::remove_file(&out_path);
}

// ---------------------------------------------------------------------------
// render: --chart-pagination + --format pdf (#661)
// ---------------------------------------------------------------------------

/// `--format pdf --chart-pagination 2` against a 4-lane example produces a
/// single multi-page PDF at `--output` (not multiple `.pageN.pdf` files —
/// unlike SVG, PDF pagination stays within one file).
#[test]
fn render_pdf_chart_pagination_writes_single_multi_page_pdf() {
    let out_path = unique_temp("chart_pagination.pdf");
    let out = tdsl_bin()
        .args([
            "render",
            repo_path("examples/sci_tech_timeline.tdsl")
                .to_str()
                .unwrap(),
            "--format",
            "pdf",
            "--chart-pagination",
            "2",
            "--output",
            out_path.to_str().unwrap(),
        ])
        .output()
        .expect("failed to run tdsl");

    assert!(
        out.status.success(),
        "render --format pdf --chart-pagination 2 should succeed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let bytes = std::fs::read(&out_path).expect("output PDF should exist");
    assert!(bytes.starts_with(b"%PDF-"), "output must be a valid PDF");
    let text = String::from_utf8_lossy(&bytes);
    let page_objects = text.matches("/Type/Page").count() + text.matches("/Type /Page").count();
    let page_trees = text.matches("/Type/Pages").count() + text.matches("/Type /Pages").count();
    assert_eq!(
        page_objects - page_trees,
        2,
        "4 lanes / 2 per page = 2 chart pages, no table page since --show-table is not given"
    );

    let stem = out_path.file_stem().unwrap().to_str().unwrap();
    let parent = out_path.parent().unwrap();
    let page1 = parent.join(format!("{stem}.page1.pdf"));
    assert!(
        !page1.exists(),
        "PDF chart pagination must not write separate .pageN.pdf files (single PDF, multiple internal pages)"
    );

    let _ = std::fs::remove_file(&out_path);
}

/// `--format pdf --chart-pagination 2 --show-table` (no `--pdf-pagination`)
/// appends exactly one unsplit trailing table page after the chart pages.
#[test]
fn render_pdf_chart_pagination_with_show_table_appends_one_table_page() {
    let out_path = unique_temp("chart_pagination_table.pdf");
    let out = tdsl_bin()
        .args([
            "render",
            repo_path("examples/sci_tech_timeline.tdsl")
                .to_str()
                .unwrap(),
            "--format",
            "pdf",
            "--chart-pagination",
            "2",
            "--show-table",
            "--output",
            out_path.to_str().unwrap(),
        ])
        .output()
        .expect("failed to run tdsl");

    assert!(
        out.status.success(),
        "render --format pdf --chart-pagination 2 --show-table should succeed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let bytes = std::fs::read(&out_path).expect("output PDF should exist");
    let text = String::from_utf8_lossy(&bytes);
    let page_objects = text.matches("/Type/Page").count() + text.matches("/Type /Page").count();
    let page_trees = text.matches("/Type/Pages").count() + text.matches("/Type /Pages").count();
    assert_eq!(
        page_objects - page_trees,
        3,
        "2 chart pages + 1 unsplit table page"
    );
    let _ = std::fs::remove_file(&out_path);
}

/// `--format pdf --chart-pagination 2 --show-table --pdf-pagination` combines
/// both pagination axes: chart pages first, then row-chunked table pages.
#[test]
fn render_pdf_chart_pagination_combined_with_pdf_pagination_succeeds_and_is_multi_page() {
    let out_path = unique_temp("chart_and_table_pagination.pdf");
    let out = tdsl_bin()
        .args([
            "render",
            repo_path("examples/sci_tech_timeline.tdsl")
                .to_str()
                .unwrap(),
            "--format",
            "pdf",
            "--chart-pagination",
            "2",
            "--show-table",
            "--pdf-pagination",
            "--output",
            out_path.to_str().unwrap(),
        ])
        .output()
        .expect("failed to run tdsl");

    assert!(
        out.status.success(),
        "render --format pdf --chart-pagination 2 --show-table --pdf-pagination should succeed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let bytes = std::fs::read(&out_path).expect("output PDF should exist");
    let text = String::from_utf8_lossy(&bytes);
    let page_objects = text.matches("/Type/Page").count() + text.matches("/Type /Page").count();
    let page_trees = text.matches("/Type/Pages").count() + text.matches("/Type /Pages").count();
    assert!(
        page_objects - page_trees >= 3,
        "chart pages (>=2) plus at least one table page expected, got {}",
        page_objects - page_trees
    );
    let _ = std::fs::remove_file(&out_path);
}

// ---------------------------------------------------------------------------
// build: static (offline) compilation to IR JSON
// ---------------------------------------------------------------------------

/// `tdsl build <file> --offline` produces valid IR JSON with the core IR keys.
#[test]
fn build_single_file_offline_outputs_ir_json() {
    let out = tdsl_bin()
        .arg("build")
        .arg(repo_path("examples/china_dynasties.tdsl"))
        .arg("--offline")
        .output()
        .expect("failed to run tdsl");

    assert!(
        out.status.success(),
        "build --offline exited non-zero: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let stdout = String::from_utf8(out.stdout).expect("non-UTF-8 stdout");
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("stdout is not valid JSON");
    assert!(value.get("meta").is_some(), "IR should contain `meta`");
    assert!(
        value
            .get("lanes")
            .and_then(|l| l.as_array())
            .is_some_and(|a| !a.is_empty()),
        "IR should contain a non-empty `lanes` array"
    );
    assert!(value.get("items").is_some(), "IR should contain `items`");
}

/// `tdsl build f1 f2 --offline` merges multiple files (more lanes than either alone).
#[test]
fn build_multiple_files_merge_offline() {
    let single = tdsl_bin()
        .arg("build")
        .arg(repo_path("examples/china_dynasties.tdsl"))
        .arg("--offline")
        .output()
        .expect("failed to run tdsl");
    assert!(single.status.success());
    let single_lanes = lane_count(&String::from_utf8(single.stdout).expect("utf8"));

    let merged = tdsl_bin()
        .arg("build")
        .arg(repo_path("examples/china_dynasties.tdsl"))
        .arg(repo_path("examples/apollo_11.tdsl"))
        .arg("--offline")
        .output()
        .expect("failed to run tdsl");
    assert!(
        merged.status.success(),
        "merge build exited non-zero: {}",
        String::from_utf8_lossy(&merged.stderr)
    );
    let merged_lanes = lane_count(&String::from_utf8(merged.stdout).expect("utf8"));

    assert!(
        merged_lanes > single_lanes,
        "merged IR should have more lanes ({merged_lanes}) than the single file ({single_lanes})"
    );
}

/// #1214: a second file's lanes must not split a group of the first one.
#[test]
fn merge_keeps_grouped_lanes_contiguous() {
    let examples = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples");
    let out = tdsl_bin()
        .arg("merge")
        .arg(format!("{examples}/grouped_dynasties.tdsl"))
        .arg(format!("{examples}/japanese_history.tdsl"))
        .output()
        .expect("failed to run tdsl");

    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "merge exited non-zero: {stderr}");
    assert!(
        stderr.contains("would split group"),
        "expected the reorder warning: {stderr}"
    );
    let ir: serde_json::Value = serde_json::from_slice(&out.stdout).expect("valid JSON on stdout");
    let mut lanes: Vec<(i64, &str, &str)> = ir["lanes"]
        .as_array()
        .expect("lanes array")
        .iter()
        .map(|l| {
            (
                l["order"].as_i64().expect("order"),
                l["id"].as_str().expect("id"),
                l["group"].as_str().unwrap_or(""),
            )
        })
        .collect();
    lanes.sort_unstable();
    let ids: Vec<&str> = lanes
        .iter()
        .filter(|l| l.2 == "古代")
        .map(|l| l.1)
        .collect();
    let start = lanes
        .iter()
        .position(|l| l.2 == "古代")
        .expect("group 古代");
    let run: Vec<&str> = lanes[start..]
        .iter()
        .take_while(|l| l.2 == "古代")
        .map(|l| l.1)
        .collect();
    assert_eq!(run, ids, "group 古代 is split: {lanes:?}");
    assert_eq!(ids.len(), 3);
}

/// `tdsl merge f1 f2 --offline` goes through clap's `merge` dispatch, keeps the
/// static items of both files, and does not resolve `import` / `map` blocks.
#[test]
fn merge_subcommand_offline_outputs_static_items_only() {
    let first = unique_temp("merge_first.tdsl");
    let second = unique_temp("merge_second.tdsl");
    std::fs::write(
        &first,
        r#"timeline "first" { unit year; range -300..300; }
lane "A" as a { kind dynasty; order 1; }
span a 1..2 "static-a" { tags ["static"]; };
import wikidata as wd { entity Q7209 as han; }
map wd.han to span {
  lane a;
  start claim(P571).year;
  end claim(P576).year;
  label label@en;
}
"#,
    )
    .expect("write first fixture");
    std::fs::write(
        &second,
        r#"timeline "second" { unit year; range -300..300; }
lane "B" as b { kind dynasty; order 2; }
span b 3..4 "static-b" { tags ["static"]; };
"#,
    )
    .expect("write second fixture");

    let out = tdsl_bin()
        .arg("merge")
        .arg(&first)
        .arg(&second)
        .arg("--offline")
        .output()
        .expect("failed to run tdsl");
    let _ = std::fs::remove_file(&first);
    let _ = std::fs::remove_file(&second);

    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "merge --offline exited non-zero: {stderr}"
    );
    // Only offline lowering emits this, so it fails a miswired flag even when a
    // cached entity without claims would leave the item list unchanged.
    assert!(
        stderr.contains("were not resolved (offline lowering)"),
        "expected the offline lowering warning: {stderr}"
    );
    let ir: serde_json::Value = serde_json::from_slice(&out.stdout).expect("valid JSON on stdout");
    let field = |array: &str, key: &str| -> Vec<String> {
        ir[array]
            .as_array()
            .expect("IR array")
            .iter()
            .map(|v| v[key].as_str().expect("string field").to_string())
            .collect()
    };
    assert_eq!(ir["meta"]["title"], "first");
    assert_eq!(field("lanes", "id"), ["a", "b"]);
    assert_eq!(field("items", "label"), ["static-a", "static-b"]);
    assert_eq!(field("items", "lane"), ["a", "b"]);
}

/// `tdsl build <file> --offline --output <path>` writes valid JSON to a file.
#[test]
fn build_output_flag_writes_file() {
    let out_path = unique_temp("build_out.json");
    let out = tdsl_bin()
        .arg("build")
        .arg(repo_path("examples/china_dynasties.tdsl"))
        .arg("--offline")
        .arg("--output")
        .arg(&out_path)
        .output()
        .expect("failed to run tdsl");
    assert!(out.status.success(), "build --output exited non-zero");

    let written = std::fs::read_to_string(&out_path).expect("output file should exist");
    let _: serde_json::Value =
        serde_json::from_str(&written).expect("written file should be valid JSON");
    let _ = std::fs::remove_file(&out_path);
}

// ---------------------------------------------------------------------------
// check / lint: exit codes and strict validation
// ---------------------------------------------------------------------------

/// `tdsl check` on a valid file exits zero.
#[test]
fn check_valid_file_exits_zero() {
    let out = tdsl_bin()
        .arg("check")
        .arg(repo_path("examples/china_dynasties.tdsl"))
        .output()
        .expect("failed to run tdsl");
    assert!(
        out.status.success(),
        "check on a valid file should exit zero: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// #1269: omitting `timeline.range` is reported by `check` and `build`.
#[test]
fn omitted_range_is_reported_by_check_and_build() {
    let path = unique_temp("omitted_range.tdsl");
    std::fs::write(&path, "timeline \"test\" { unit year; }\n").expect("write fixture");
    for args in [&["check"][..], &["build", "--offline"][..]] {
        let out = tdsl_bin()
            .args(args)
            .arg(&path)
            .output()
            .expect("failed to run tdsl");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{args:?}: {stderr}");
        assert!(
            stderr.contains("Warning [W213] line 1:"),
            "{args:?}: {stderr}"
        );
    }
    let _ = std::fs::remove_file(&path);
}

/// #1299: an import source name other than `wikidata` is reported by `check` and `build`.
#[test]
fn unknown_import_source_name_is_reported_by_check_and_build() {
    for (source_name, warned) in [("wikidta", true), ("wikidata", false)] {
        let path = unique_temp(&format!("import_source_{source_name}.tdsl"));
        std::fs::write(
            &path,
            format!(
                "timeline \"a\" {{ unit year; range 0..2000; }}\n\
                 import {source_name} as bar {{ entity Q2 as z; }}\n"
            ),
        )
        .expect("write fixture");
        for args in [&["check"][..], &["build", "--offline"][..]] {
            let out = tdsl_bin()
                .args(args)
                .arg(&path)
                .output()
                .expect("failed to run tdsl");
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert!(out.status.success(), "{args:?}: {stderr}");
            assert_eq!(
                stderr.contains("Warning [W214] line 2: unknown import source name: wikidta"),
                warned,
                "{args:?}: {stderr}"
            );
            assert_eq!(stderr.contains("W214"), warned, "{args:?}: {stderr}");
        }
        // Online build: an import without entries never reaches the network.
        std::fs::write(
            &path,
            format!(
                "timeline \"a\" {{ unit year; range 0..2000; }}\n\
                 import {source_name} as bar {{ }}\n"
            ),
        )
        .expect("write fixture");
        {
            let args = &["build"][..];
            let out = tdsl_bin()
                .args(args)
                .arg(&path)
                .output()
                .expect("failed to run tdsl");
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert!(out.status.success(), "{args:?}: {stderr}");
            assert_eq!(
                stderr.contains("Warning [W214] line 2: unknown import source name: wikidta"),
                warned,
                "{args:?}: {stderr}"
            );
            assert_eq!(stderr.contains("W214"), warned, "{args:?}: {stderr}");
        }
        let _ = std::fs::remove_file(&path);
    }
}

/// `tdsl check` on a syntactically invalid file exits non-zero.
#[test]
fn check_invalid_syntax_exits_nonzero() {
    let out = tdsl_bin()
        .arg("check")
        .arg(repo_path("tests/fixtures/invalid_syntax.tdsl"))
        .output()
        .expect("failed to run tdsl");
    assert!(
        !out.status.success(),
        "check on invalid syntax should exit non-zero"
    );
}

/// `tdsl check` on an unknown-lane reference exits non-zero (no silent fallback).
#[test]
fn check_unknown_lane_reference_exits_nonzero() {
    let out = tdsl_bin()
        .arg("check")
        .arg(repo_path("tests/fixtures/invalid_semantics.tdsl"))
        .output()
        .expect("failed to run tdsl");
    assert!(
        !out.status.success(),
        "check on an unknown lane reference must fail (CLAUDE.md「No silent fallback」原則)"
    );
}

/// `tdsl check` reports a typo'd `map` import alias as a concrete E116
/// diagnostic in `--format json`, instead of only the generic W211
/// "unresolved block" warning (#910: offline lowering skips Pass 3/4,
/// so `validate_static_references` is the only path that catches this).
#[test]
fn check_undeclared_map_import_alias_reports_e116() {
    let out = tdsl_bin()
        .arg("check")
        .arg("--format")
        .arg("json")
        .arg(repo_path("tests/fixtures/undeclared_import_alias.tdsl"))
        .output()
        .expect("failed to run tdsl");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let report: serde_json::Value =
        serde_json::from_str(&stdout).expect("check --format json should print valid JSON");
    let codes: Vec<&str> = report["diagnostics"]
        .as_array()
        .expect("diagnostics should be an array")
        .iter()
        .map(|d| d["code"].as_str().unwrap())
        .collect();
    assert!(
        codes.contains(&"E116"),
        "expected E116 among diagnostics, got: {codes:?}"
    );
}

/// `tdsl check` exits non-zero on E116 even without `--deny-warnings`, and
/// does not print the OK line (#943).
#[test]
fn check_undeclared_map_import_alias_exits_nonzero_without_deny_warnings() {
    let out = tdsl_bin()
        .arg("check")
        .arg(repo_path("tests/fixtures/undeclared_import_alias.tdsl"))
        .output()
        .expect("failed to run tdsl");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "E116 must fail check: {stderr}");
    assert!(stderr.contains("E116"), "expected E116: {stderr}");
    assert!(
        !stderr.contains("OK:"),
        "must not print OK on error: {stderr}"
    );
}

/// E117 / E118 are errors too: JSON reports `ok=false`, `warning_count`
/// excludes errors, and the exit code is non-zero (#943).
#[test]
fn check_e117_e118_json_exits_nonzero_and_excludes_errors_from_warning_count() {
    let path = unique_temp("e117_e118.tdsl");
    std::fs::write(
        &path,
        "timeline \"test\" { unit year; range 0..2000; }\napply missing_template to missing_import {}\n",
    )
    .expect("write fixture");
    let out = tdsl_bin()
        .args(["check", "--format", "json"])
        .arg(&path)
        .output()
        .expect("failed to run tdsl");
    let _ = std::fs::remove_file(&path);
    assert!(!out.status.success(), "E117/E118 must fail check");
    let report: serde_json::Value =
        serde_json::from_slice(&out.stdout).expect("valid JSON on stdout");
    assert_eq!(report["ok"], false);
    let errors = report["diagnostics"]
        .as_array()
        .expect("diagnostics array")
        .iter()
        .filter(|d| d["severity"] == "error")
        .count();
    assert!(errors >= 2, "expected E117 and E118: {report}");
    let total = report["diagnostics"].as_array().expect("array").len();
    assert_eq!(
        report["warning_count"].as_u64(),
        Some((total - errors) as u64)
    );
}

/// `tdsl check --deny-warnings` fails on an E116 reference error, same as
/// other diagnostics (#910).
#[test]
fn check_undeclared_map_import_alias_deny_warnings_exits_nonzero() {
    let out = tdsl_bin()
        .arg("check")
        .arg("--deny-warnings")
        .arg(repo_path("tests/fixtures/undeclared_import_alias.tdsl"))
        .output()
        .expect("failed to run tdsl");
    assert!(
        !out.status.success(),
        "check --deny-warnings on an undeclared import alias reference must fail"
    );
}

/// `tdsl check` fails on undeclared lanes in `map` / `apply`, which offline
/// lowering (no Pass 4) never evaluates (#1301).
#[test]
fn check_undeclared_map_and_apply_lane_exits_nonzero() {
    let path = unique_temp("e108.tdsl");
    std::fs::write(
        &path,
        r#"timeline "a" { unit year; range 0..2000; } lane "A" as a { kind custom; } import wikidata as bar { entity Q2 as z; } map bar.z to span { lane ghost; start claim(P580).year; end claim(P582).year; label label@ja; } template "t" as t to span { lane nolane; } apply t to bar { lane zzz; } event a 10 "e" {};
"#,
    )
    .expect("write fixture");
    let out = tdsl_bin()
        .arg("check")
        .arg(&path)
        .output()
        .expect("failed to run tdsl");
    let _ = std::fs::remove_file(&path);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "E108 must fail check: {stderr}");
    assert!(stderr.contains("E108"), "expected E108: {stderr}");
    assert!(stderr.contains("'ghost'"), "{stderr}");
    assert!(stderr.contains("'zzz'"), "{stderr}");
    assert!(!stderr.contains("'nolane'"), "overridden lane: {stderr}");
    assert!(!stderr.contains("OK:"), "{stderr}");
}

/// `tdsl build --offline` also surfaces the E116 diagnostic (#910: previously
/// only the LSP reported this; CLI offline paths passed silently).
#[test]
fn build_offline_undeclared_map_import_alias_reports_e116() {
    let out = tdsl_bin()
        .arg("build")
        .arg("--offline")
        .arg(repo_path("tests/fixtures/undeclared_import_alias.tdsl"))
        .output()
        .expect("failed to run tdsl");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("E116"),
        "expected E116 warning on stderr, got: {stderr}"
    );
}

/// `tdsl lint` on a clean file exits zero and reports no issues.
#[test]
fn lint_clean_file_exits_zero() {
    let out = tdsl_bin()
        .arg("lint")
        .arg(repo_path("examples/china_dynasties.tdsl"))
        .output()
        .expect("failed to run tdsl");
    assert!(
        out.status.success(),
        "lint on a clean file should exit zero: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// `lint --fix` with nothing to fix must leave a non-canonical file untouched
/// (#1266).
#[test]
fn lint_fix_without_fixes_does_not_rewrite_unformatted_file() {
    let src = "timeline \"t\" { unit day; range 2000..2001; } lane \"A\" as a { kind custom; order 1; } event a 2000-06-15 \"june\" { id \"x\"; };\n";
    let path = std::env::temp_dir().join(format!("tdsl_lint_nofix_{}.tdsl", std::process::id()));
    std::fs::write(&path, src).expect("write fixture");
    let out = tdsl_bin()
        .arg("lint")
        .arg(&path)
        .arg("--fix")
        .output()
        .expect("failed to run tdsl");
    let after = std::fs::read_to_string(&path).expect("read back");
    let _ = std::fs::remove_file(&path);
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stdout).contains("Applied 0 fix(es)"));
    assert_eq!(after, src);
}

/// `lint --fix` がファイルを書き換えた後の指摘は、書き換え後の行番号を指す（#1277）。
#[test]
fn lint_fix_reports_line_numbers_of_rewritten_file() {
    let src = "timeline \"t\" { unit year; range 2024-02-30..2025; } lane \"A\" as a { kind custom; } event a 2024 \"e\" {};\n";
    let path = std::env::temp_dir().join(format!("tdsl_lint_fixline_{}.tdsl", std::process::id()));
    // `lane` の指摘を書き換え後の 2 行目以降に出すため、未使用 lane を足す。
    let src = format!("{src}lane \"B\" as b {{ kind custom; }}\n");
    std::fs::write(&path, &src).expect("write fixture");
    let out = tdsl_bin()
        .args(["lint", "--fix", "--format", "json"])
        .arg(&path)
        .output()
        .expect("failed to run tdsl");
    let after = std::fs::read_to_string(&path).expect("read back");
    let _ = std::fs::remove_file(&path);
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).expect("json report");
    let expected = after
        .lines()
        .position(|l| l.starts_with("lane \"B\""))
        .expect("lane B in rewritten file")
        + 1;
    let unused = report["issues"]
        .as_array()
        .expect("issues")
        .iter()
        .find(|i| i["code"] == "unused_lane")
        .expect("unused_lane issue");
    assert_eq!(unused["line"], expected, "rewritten:\n{after}");
}

/// A missing path among several inputs is reported as that file's failure; the
/// other inputs are still processed and the JSON array is emitted (#1208).
#[test]
fn check_and_lint_json_report_missing_path_among_multiple_inputs() {
    let valid = repo_path("examples/fictional_empire.tdsl");
    let missing = repo_path("tests/fixtures/nonexistent.tdsl");
    for (command, list_key) in [("check", "diagnostics"), ("lint", "issues")] {
        let out = tdsl_bin()
            .args([command, "--format", "json"])
            .arg(&valid)
            .arg(&missing)
            .output()
            .expect("failed to run tdsl");
        assert_eq!(out.status.code(), Some(1), "{command}: exit code");
        let report: serde_json::Value = serde_json::from_slice(&out.stdout)
            .unwrap_or_else(|e| panic!("{command}: stdout is not JSON: {e}"));
        let entries = report.as_array().expect("array of reports");
        assert_eq!(entries.len(), 2, "{command}: {report}");
        // パス順（examples/ < tests/）。
        assert_eq!(entries[0]["file"], valid.display().to_string(), "{command}");
        assert_eq!(entries[0]["ok"], true, "{command}: {report}");
        assert_eq!(entries[1]["file"], missing.display().to_string());
        assert_eq!(entries[1]["ok"], false, "{command}: {report}");
        assert!(
            entries[1]["error"]
                .as_str()
                .is_some_and(|e| e.contains("Failed to read")),
            "{command}: {report}"
        );
        assert_eq!(entries[1][list_key], serde_json::json!([]), "{command}");
    }
}

/// A single missing input keeps the previous behaviour: no JSON on stdout.
#[test]
fn check_and_lint_json_single_missing_path_prints_nothing() {
    let missing = repo_path("tests/fixtures/nonexistent.tdsl");
    for command in ["check", "lint"] {
        let out = tdsl_bin()
            .args([command, "--format", "json"])
            .arg(&missing)
            .output()
            .expect("failed to run tdsl");
        assert_eq!(out.status.code(), Some(1), "{command}: exit code");
        assert!(out.stdout.is_empty(), "{command}: stdout should be empty");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("no such file or directory"),
            "{command}: stderr"
        );
    }
}

// ---------------------------------------------------------------------------
// import-csv: stdout / --output / --append
// ---------------------------------------------------------------------------

/// #1224: the help must list every accepted time format and must not claim that
/// BCE dates are year-precision only.
#[test]
fn import_csv_help_lists_accepted_time_formats() {
    let help = |args: &[&str]| {
        let out = tdsl_bin().args(args).output().expect("failed to run tdsl");
        assert!(out.status.success(), "{args:?} exited non-zero");
        String::from_utf8(out.stdout).expect("non-UTF-8 stdout")
    };

    for args in [&["--help"][..], &["import-csv", "--help"][..]] {
        assert!(
            !help(args).contains("year-precision only"),
            "{args:?} still restricts BCE dates to year precision"
        );
    }

    let sub = help(&["import-csv", "--help"]);
    for expected in [
        // Backticks delimit each token so that a shorter form cannot be
        // satisfied by a longer one that contains it.
        "`YYYY`",
        "`YYYY-MM`",
        "`YYYY-MM-DD`",
        "`YYYY-MM-DDTHH:MM`",
        "`YYYY-MM-DDTHH:MM:SS`",
        "±HH:MM",
        "`-206`",
        "`-0206-01`",
        "`-0206-01-15`",
    ] {
        assert!(sub.contains(expected), "missing `{expected}` in:\n{sub}");
    }
}

/// `tdsl import-csv <csv>` emits span/event/event_range items to stdout.
#[test]
fn import_csv_stdout_contains_items() {
    let out = tdsl_bin()
        .arg("import-csv")
        .arg(repo_path("examples/fictional_empire_items.csv"))
        .output()
        .expect("failed to run tdsl");
    assert!(
        out.status.success(),
        "import-csv exited non-zero: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8(out.stdout).expect("non-UTF-8 stdout");
    assert!(stdout.contains("span kingdom"), "should emit a span item");
    assert!(
        stdout.contains("event_range incidents"),
        "should emit an event_range item"
    );
}

/// `tdsl import-csv <csv> --output <path>` writes the snippet to a file.
#[test]
fn import_csv_output_flag_writes_file() {
    let out_path = unique_temp("csv_out.tdsl");
    let out = tdsl_bin()
        .arg("import-csv")
        .arg(repo_path("examples/fictional_empire_items.csv"))
        .arg("--output")
        .arg(&out_path)
        .output()
        .expect("failed to run tdsl");
    assert!(out.status.success(), "import-csv --output exited non-zero");

    let written = std::fs::read_to_string(&out_path).expect("output file should exist");
    assert!(
        written.contains("span kingdom"),
        "written snippet should contain the imported span"
    );
    let _ = std::fs::remove_file(&out_path);
}

/// `tdsl import-csv <csv> --append <existing>` appends to an existing file.
#[test]
fn import_csv_append_grows_existing_file() {
    let target = unique_temp("csv_append.tdsl");
    let seed = "// existing content\n";
    std::fs::write(&target, seed).expect("seed write");
    let before = std::fs::metadata(&target).expect("meta").len();

    let out = tdsl_bin()
        .arg("import-csv")
        .arg(repo_path("examples/fictional_empire_items.csv"))
        .arg("--append")
        .arg(&target)
        .output()
        .expect("failed to run tdsl");
    assert!(
        out.status.success(),
        "import-csv --append exited non-zero: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let after_content = std::fs::read_to_string(&target).expect("target should exist");
    assert!(
        after_content.starts_with(seed),
        "append must preserve existing content"
    );
    assert!(
        after_content.contains("span kingdom"),
        "append must add imported items"
    );
    assert!(
        after_content.len() as u64 > before,
        "file should grow after append"
    );
    let _ = std::fs::remove_file(&target);
}

// ---------------------------------------------------------------------------
// export-csv: stdout / --output / .json input / import round-trip
// ---------------------------------------------------------------------------

/// `tdsl export-csv <tdsl> --offline` emits a CSV header and item rows to stdout.
#[test]
fn export_csv_stdout_contains_header_and_rows() {
    let out = tdsl_bin()
        .arg("export-csv")
        .arg(repo_path("examples/fictional_empire.tdsl"))
        .arg("--offline")
        .output()
        .expect("failed to run tdsl");
    assert!(
        out.status.success(),
        "export-csv exited non-zero: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8(out.stdout).expect("non-UTF-8 stdout");
    let mut lines = stdout.lines();
    assert_eq!(
        lines.next().unwrap(),
        "lane,type,start,end,time,label,tags,id,source,origin,note,link,color",
        "first line must be the CSV header"
    );
    assert!(
        lines.next().is_some_and(|l| l.starts_with("kingdom,span,")),
        "should emit the kingdom span row"
    );
}

/// `tdsl export-csv <tdsl> --output <path>` writes the CSV to a file.
#[test]
fn export_csv_output_flag_writes_file() {
    let out_path = unique_temp("export.csv");
    let out = tdsl_bin()
        .arg("export-csv")
        .arg(repo_path("examples/fictional_empire.tdsl"))
        .arg("--offline")
        .arg("--output")
        .arg(&out_path)
        .output()
        .expect("failed to run tdsl");
    assert!(out.status.success(), "export-csv --output exited non-zero");
    let written = std::fs::read_to_string(&out_path).expect("output file should exist");
    assert!(
        written.starts_with("lane,type,start,end,time,label,tags,id,source,origin,note,link,color")
    );
    let _ = std::fs::remove_file(&out_path);
}

/// `tdsl export-csv` accepts a `.json` IR file (build → export round-trip via IR).
#[test]
fn export_csv_accepts_json_ir_input() {
    let ir_path = unique_temp("ir.json");
    let built = tdsl_bin()
        .args(["build", "--offline", "--output"])
        .arg(&ir_path)
        .arg(repo_path("examples/fictional_empire.tdsl"))
        .output()
        .expect("failed to run tdsl build");
    assert!(built.status.success(), "build exited non-zero");

    let out = tdsl_bin()
        .arg("export-csv")
        .arg(&ir_path)
        .output()
        .expect("failed to run tdsl export-csv");
    assert!(out.status.success(), "export-csv (json) exited non-zero");
    let stdout = String::from_utf8(out.stdout).expect("non-UTF-8 stdout");
    assert!(
        stdout.starts_with("lane,type,start,end,time,label,tags,id,source,origin,note,link,color")
    );
    let _ = std::fs::remove_file(&ir_path);
}

/// `export-csv` → `import-csv` round-trips item lines (8 import columns are stable).
#[test]
fn export_csv_then_import_csv_round_trips() {
    let csv_path = unique_temp("roundtrip.csv");
    let exported = tdsl_bin()
        .arg("export-csv")
        .arg(repo_path("examples/fictional_empire.tdsl"))
        .arg("--offline")
        .arg("--output")
        .arg(&csv_path)
        .output()
        .expect("failed to run tdsl export-csv");
    assert!(exported.status.success(), "export-csv exited non-zero");

    let reimported = tdsl_bin()
        .arg("import-csv")
        .arg(&csv_path)
        .output()
        .expect("failed to run tdsl import-csv");
    assert!(
        reimported.status.success(),
        "import-csv exited non-zero: {}",
        String::from_utf8_lossy(&reimported.stderr)
    );
    let snippet = String::from_utf8(reimported.stdout).expect("non-UTF-8 stdout");
    assert!(
        snippet.contains("span kingdom 1001..1180"),
        "round-trip must preserve the span item: {snippet}"
    );
    assert!(
        snippet.contains("event_range incidents 1175..1180"),
        "round-trip must preserve the event_range item: {snippet}"
    );
    let _ = std::fs::remove_file(&csv_path);
}

/// #608: `export-csv` → `import-csv` → `build` の往復で `source`/`origin`（wd:Q… / wikidata）
/// が保持され、再度 IR 化できることを検証する。ネットワーク依存を避けるため Wikidata 連携は
/// 使わず、静的 `.tdsl` に手動で `source`/`origin` を付与した fixture を使う（CLAUDE.md「未実装 / 意図的に対応しない機能」、
/// implementation-strict.md §5）。
#[test]
fn export_csv_then_import_csv_preserves_provenance() {
    let tdsl_path = unique_temp("provenance_source.tdsl");
    std::fs::write(
        &tdsl_path,
        r#"timeline "Provenance Test" {
    title "Provenance Test";
    unit year;
    range 1900..2000;
    calendar proleptic_gregorian;
}

lane "Missions" as missions { kind custom; order 10; }

event missions 1969 "Apollo 11 landing" {
    id "event:apollo";
    source wd:Q43653;
    origin wikidata;
};

event missions 1901 "Hand-written record" {
    id "event:manual";
};
"#,
    )
    .unwrap();

    let csv_path = unique_temp("provenance.csv");
    let exported = tdsl_bin()
        .arg("export-csv")
        .arg(&tdsl_path)
        .arg("--offline")
        .arg("--output")
        .arg(&csv_path)
        .output()
        .expect("failed to run tdsl export-csv");
    assert!(
        exported.status.success(),
        "export-csv exited non-zero: {}",
        String::from_utf8_lossy(&exported.stderr)
    );
    let csv = std::fs::read_to_string(&csv_path).expect("csv output should exist");
    assert!(
        csv.contains("wd:Q43653") && csv.contains("wikidata"),
        "exported CSV must carry provenance: {csv}"
    );

    let reimported = tdsl_bin()
        .arg("import-csv")
        .arg(&csv_path)
        .output()
        .expect("failed to run tdsl import-csv");
    assert!(
        reimported.status.success(),
        "import-csv exited non-zero: {}",
        String::from_utf8_lossy(&reimported.stderr)
    );
    let snippet = String::from_utf8(reimported.stdout).expect("non-UTF-8 stdout");
    assert!(
        snippet.contains("source wd:Q43653;"),
        "round-trip must preserve source: {snippet}"
    );
    assert!(
        snippet.contains("origin wikidata;"),
        "round-trip must preserve origin: {snippet}"
    );

    // 再度ビルドして意味的に妥当な DSL/IR であることを確認する。
    let snippet_path = unique_temp("provenance_reimported.tdsl");
    std::fs::write(&snippet_path, format!(
        "timeline \"T\" {{\n    title \"T\";\n    unit year;\n    range 1900..2000;\n    calendar proleptic_gregorian;\n}}\n\nlane \"Missions\" as missions {{ kind custom; order 10; }}\n\n{snippet}"
    ))
    .unwrap();
    let rebuilt = tdsl_bin()
        .args(["build", "--offline"])
        .arg(&snippet_path)
        .output()
        .expect("failed to run tdsl build");
    assert!(
        rebuilt.status.success(),
        "rebuilding the re-imported snippet must succeed: {}",
        String::from_utf8_lossy(&rebuilt.stderr)
    );

    let _ = std::fs::remove_file(&tdsl_path);
    let _ = std::fs::remove_file(&csv_path);
    let _ = std::fs::remove_file(&snippet_path);
}

/// #608: 不正な provenance（`origin=wikidata` なのに `source` が `wd:Q<id>` 形式でない）を
/// 含む CSV は `import-csv` が非ゼロ終了・エラーメッセージで拒否する（silent に破棄しない）。
#[test]
fn import_csv_rejects_malformed_provenance() {
    let csv_path = unique_temp("malformed_provenance.csv");
    std::fs::write(
        &csv_path,
        "lane,type,start,end,time,label,tags,id,source,origin\n\
missions,event,,,1969,Apollo 11,,event:apollo,,wikidata\n",
    )
    .unwrap();

    let out = tdsl_bin()
        .arg("import-csv")
        .arg(&csv_path)
        .output()
        .expect("failed to run tdsl import-csv");
    assert!(
        !out.status.success(),
        "import-csv must fail on malformed provenance"
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("origin=wikidata requires"),
        "stderr must explain the provenance error: {stderr}"
    );
    let _ = std::fs::remove_file(&csv_path);
}

/// #1258: 構文列のコメントは切り捨てず、行番号と列名を付けて拒否する。
#[test]
fn import_csv_rejects_comments_in_syntax_columns() {
    let cases = [
        ("start", "span,2024//12/31,2025,,X,,,,"),
        ("end", "span,2024,2025/*x*/,,X,,,,"),
        ("time", "event,,,2024//12/31,X,,,,"),
        ("source", "event,,,2024,X,,,wd:Q42//7,"),
        ("origin", "event,,,2024,X,,,,manual//other"),
    ];
    for (column, row) in cases {
        let csv_path = unique_temp(&format!("comment_in_{column}.csv"));
        std::fs::write(
            &csv_path,
            format!("lane,type,start,end,time,label,tags,id,source,origin\na,{row}\n"),
        )
        .unwrap();

        let out = tdsl_bin()
            .arg("import-csv")
            .arg(&csv_path)
            .output()
            .expect("failed to run tdsl import-csv");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success(), "{column} comment must be rejected");
        assert!(out.stdout.is_empty(), "{column}: no DSL must be emitted");
        assert!(
            stderr.contains(&format!("CSV row 2: {column} must be")),
            "stderr must name the row and column: {stderr}"
        );
        let _ = std::fs::remove_file(&csv_path);
    }
}

/// #902: `export-csv` -> `import-csv` -> `build` の往復で `note` / `link` / `color`
/// （block_options）が無警告に欠落せず、元の IR と完全一致することを検証する。
/// `examples/feature_showcase.tdsl` は note/link/color を組み合わせて持つ item を含む。
#[test]
fn export_csv_then_import_csv_round_trips_note_link_color() {
    let original_ir_path = unique_temp("feature_showcase_original.json");
    let built = tdsl_bin()
        .args(["build", "--offline", "--output"])
        .arg(&original_ir_path)
        .arg(repo_path("examples/feature_showcase.tdsl"))
        .output()
        .expect("failed to run tdsl build");
    assert!(
        built.status.success(),
        "build exited non-zero: {}",
        String::from_utf8_lossy(&built.stderr)
    );
    let original_ir: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(&original_ir_path).expect("original IR should be readable"),
    )
    .expect("original IR must be valid JSON");

    let csv_path = unique_temp("feature_showcase.csv");
    let exported = tdsl_bin()
        .arg("export-csv")
        .arg(repo_path("examples/feature_showcase.tdsl"))
        .arg("--offline")
        .arg("--output")
        .arg(&csv_path)
        .output()
        .expect("failed to run tdsl export-csv");
    assert!(
        exported.status.success(),
        "export-csv exited non-zero: {}",
        String::from_utf8_lossy(&exported.stderr)
    );
    let csv = std::fs::read_to_string(&csv_path).expect("csv output should exist");
    assert!(
        csv.contains("社内ハッカソンから生まれた企画")
            && csv.contains("https://example.com/releases/v1.0")
            && csv.contains("#e07b39"),
        "exported CSV must carry note/link/color: {csv}"
    );

    let reimported = tdsl_bin()
        .arg("import-csv")
        .arg(&csv_path)
        .output()
        .expect("failed to run tdsl import-csv");
    assert!(
        reimported.status.success(),
        "import-csv exited non-zero: {}",
        String::from_utf8_lossy(&reimported.stderr)
    );
    let snippet = String::from_utf8(reimported.stdout).expect("non-UTF-8 stdout");

    let reconstructed_path = unique_temp("feature_showcase_reimported.tdsl");
    std::fs::write(
        &reconstructed_path,
        format!(
            r#"timeline "機能ショーケース" {{
  title "note / link / color / now の使用例";
  unit year;
  range 2000..2030;
  calendar proleptic_gregorian;
}}

lane "プロジェクト" as project {{ kind custom; order 1; }}
lane "組織" as org {{ kind custom; order 2; }}

{snippet}"#
        ),
    )
    .unwrap();

    let reimported_ir_path = unique_temp("feature_showcase_reimported.json");
    let rebuilt = tdsl_bin()
        .args(["build", "--offline", "--output"])
        .arg(&reimported_ir_path)
        .arg(&reconstructed_path)
        .output()
        .expect("failed to run tdsl build on re-imported snippet");
    assert!(
        rebuilt.status.success(),
        "rebuilding the re-imported snippet must succeed: {}",
        String::from_utf8_lossy(&rebuilt.stderr)
    );
    let reimported_ir: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(&reimported_ir_path).expect("re-imported IR should be readable"),
    )
    .expect("re-imported IR must be valid JSON");

    type NoteLinkColorById =
        std::collections::BTreeMap<String, (Option<String>, Option<String>, Option<String>)>;
    let extract_notes = |ir: &serde_json::Value| -> NoteLinkColorById {
        ir["items"]
            .as_array()
            .expect("items must be an array")
            .iter()
            .map(|item| {
                let get = |key: &str| item.get(key).and_then(|v| v.as_str()).map(str::to_string);
                let id = item["id"].as_str().expect("id must be present").to_string();
                (id, (get("note"), get("link"), get("color")))
            })
            .collect()
    };

    assert_eq!(
        extract_notes(&original_ir),
        extract_notes(&reimported_ir),
        "note/link/color must round-trip through export-csv -> import-csv -> build"
    );

    let _ = std::fs::remove_file(&original_ir_path);
    let _ = std::fs::remove_file(&csv_path);
    let _ = std::fs::remove_file(&reconstructed_path);
    let _ = std::fs::remove_file(&reimported_ir_path);
}

// ---------------------------------------------------------------------------
// cache: status / clear (#818)
// ---------------------------------------------------------------------------
//
// `tdsl cache` has no CLI flag or env var to override the cache directory
// (it always resolves via `tdsl_wikidata::default_cache_dir()`, i.e. the OS
// standard cache dir). These tests therefore run against whatever the real
// cache directory happens to contain rather than an isolated tempdir; they
// only assert the commands complete successfully and print the expected
// markers, without fetching from Wikidata or asserting on cache contents.
//
// All three invocations are driven from a single `#[test]` (rather than three
// separate tests) because `cargo test` runs tests in parallel by default: a
// concurrent `cache clear` can delete a file after `cache status` lists the
// directory but before it stats each entry, causing a spurious ENOENT. Since
// there is no way to give each test its own isolated cache directory, running
// them sequentially within one test avoids that race with itself (other
// integration tests never touch the cache directory).
#[test]
fn cache_status_and_clear_exit_zero() {
    let status = tdsl_bin()
        .args(["cache", "status"])
        .output()
        .expect("failed to run tdsl");
    assert!(
        status.status.success(),
        "cache status exited non-zero: {}",
        String::from_utf8_lossy(&status.stderr)
    );
    let status_stdout = String::from_utf8(status.stdout).expect("non-UTF-8 stdout");
    assert!(
        status_stdout.contains("Cache directory:"),
        "cache status output should mention the cache directory: {status_stdout}"
    );

    let clear = tdsl_bin()
        .args(["cache", "clear"])
        .output()
        .expect("failed to run tdsl");
    assert!(
        clear.status.success(),
        "cache clear exited non-zero: {}",
        String::from_utf8_lossy(&clear.stderr)
    );
    let clear_stdout = String::from_utf8(clear.stdout).expect("non-UTF-8 stdout");
    assert!(
        clear_stdout.contains("Deleted") && clear_stdout.contains("cache file"),
        "cache clear output should report the deleted file count: {clear_stdout}"
    );

    let clear_older = tdsl_bin()
        .args(["cache", "clear", "--older-than", "30"])
        .output()
        .expect("failed to run tdsl");
    assert!(
        clear_older.status.success(),
        "cache clear --older-than exited non-zero: {}",
        String::from_utf8_lossy(&clear_older.stderr)
    );
    let clear_older_stdout = String::from_utf8(clear_older.stdout).expect("non-UTF-8 stdout");
    assert!(
        clear_older_stdout.contains("older than 30 day(s)"),
        "cache clear --older-than output should mention the age filter: {clear_older_stdout}"
    );
}

/// Zigzag is unsupported for more than two lanes and must fail rather than
/// silently rendering the regular timeline layout.
#[test]
fn render_zigzag_with_too_many_lanes_fails() {
    let out_path = unique_temp("zigzag_too_many_lanes.svg");
    let out = tdsl_bin()
        .args([
            "render",
            repo_path("examples/sci_tech_timeline.tdsl")
                .to_str()
                .expect("example path must be UTF-8"),
            "--offline",
            "--layout-style",
            "zigzag",
            "--format",
            "svg",
            "--output",
            out_path.to_str().expect("output path must be UTF-8"),
        ])
        .output()
        .expect("failed to run tdsl render");

    assert!(
        !out.status.success(),
        "zigzag with more than two lanes must fail"
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("zigzag supports at most 2 lane(s)"),
        "stderr must explain the lane limit: {stderr}"
    );
    assert!(
        !out_path.exists(),
        "failed rendering must not create output"
    );
    assert!(
        !stderr.contains("Use --chart-pagination"),
        "error must not suggest an unusable workaround: {stderr}"
    );
}

/// #978: --chart-pagination does not lift the zigzag lane limit (the check
/// runs on the whole timeline), so the combination must still fail and the
/// message must not recommend it.
#[test]
fn render_zigzag_with_chart_pagination_still_fails() {
    let out_path = unique_temp("zigzag_pagination.svg");
    let out = tdsl_bin()
        .args([
            "render",
            repo_path("examples/sci_tech_timeline.tdsl")
                .to_str()
                .expect("example path must be UTF-8"),
            "--offline",
            "--layout-style",
            "zigzag",
            "--format",
            "svg",
            "--chart-pagination",
            "1",
            "--output",
            out_path.to_str().expect("output path must be UTF-8"),
        ])
        .output()
        .expect("failed to run tdsl render");

    assert!(!out.status.success(), "zigzag with >2 lanes must fail");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("zigzag supports at most 2 lane(s)"),
        "stderr must explain the lane limit: {stderr}"
    );
    assert!(
        stderr.contains("does not lift this limit"),
        "stderr must say pagination is not a workaround: {stderr}"
    );
    assert!(
        !out_path.exists(),
        "failed rendering must not create output"
    );
}

// ---------------------------------------------------------------------------
// decompile: lane.group round-trip (#887)
// ---------------------------------------------------------------------------

/// Count occurrences of the `tdsl-group-label` SVG class, used to assert
/// that grouped lanes survive a build -> decompile -> build -> render round
/// trip with the same number of visible group labels.
fn group_label_count(svg: &str) -> usize {
    svg.matches("tdsl-group-label").count()
}

/// #887: `tdsl decompile` silently dropped `lane.group`, so a
/// build -> decompile -> build round trip lost every lane's group
/// assignment and the rendered SVG stopped emitting `tdsl-group-label`
/// elements. Verify the round trip now preserves both the IR `group` field
/// and the rendered group-label count.
#[test]
fn decompile_roundtrip_preserves_lane_group_and_render_output() {
    let example = repo_path("examples/grouped_dynasties.tdsl");
    let decompiled_path = unique_temp("grouped_dynasties_roundtrip.tdsl");
    let original_svg_path = unique_temp("grouped_dynasties_original.svg");
    let roundtrip_svg_path = unique_temp("grouped_dynasties_roundtrip.svg");

    // 1. build the original .tdsl to JSON IR.
    let build_out = tdsl_bin()
        .args([
            "build",
            example.to_str().expect("example path must be UTF-8"),
        ])
        .output()
        .expect("failed to run tdsl build");
    assert!(
        build_out.status.success(),
        "initial build should succeed: {}",
        String::from_utf8_lossy(&build_out.stderr)
    );
    let original_json =
        String::from_utf8(build_out.stdout).expect("build stdout must be UTF-8 JSON");

    // 2. decompile the IR back to .tdsl source.
    let mut decompile_cmd = tdsl_bin();
    decompile_cmd.args([
        "decompile",
        "--output",
        decompiled_path.to_str().expect("temp path must be UTF-8"),
    ]);
    decompile_cmd.stdin(std::process::Stdio::piped());
    decompile_cmd.stdout(std::process::Stdio::piped());
    decompile_cmd.stderr(std::process::Stdio::piped());
    let mut child = decompile_cmd
        .spawn()
        .expect("failed to spawn tdsl decompile");
    {
        use std::io::Write;
        child
            .stdin
            .take()
            .expect("stdin must be piped")
            .write_all(original_json.as_bytes())
            .expect("failed to write JSON IR to tdsl decompile stdin");
    }
    let decompile_out = child
        .wait_with_output()
        .expect("failed to run tdsl decompile");
    assert!(
        decompile_out.status.success(),
        "decompile should succeed: {}",
        String::from_utf8_lossy(&decompile_out.stderr)
    );
    assert!(
        decompiled_path.exists(),
        "decompiled .tdsl file should exist"
    );
    let decompiled_src =
        std::fs::read_to_string(&decompiled_path).expect("decompiled .tdsl should be readable");
    assert!(
        decompiled_src.contains(r#"group "古代" {"#),
        "decompiled source must restore the 古代 group block: {decompiled_src}"
    );
    assert!(
        decompiled_src.contains(r#"group "中世" {"#),
        "decompiled source must restore the 中世 group block: {decompiled_src}"
    );

    // 3. re-build the decompiled .tdsl and confirm the lane `group` fields match.
    let rebuild_out = tdsl_bin()
        .args([
            "build",
            decompiled_path.to_str().expect("temp path must be UTF-8"),
        ])
        .output()
        .expect("failed to run tdsl build on decompiled source");
    assert!(
        rebuild_out.status.success(),
        "rebuild of decompiled source should succeed: {}",
        String::from_utf8_lossy(&rebuild_out.stderr)
    );
    let rebuilt_json =
        String::from_utf8(rebuild_out.stdout).expect("rebuild stdout must be UTF-8 JSON");

    let original_ir: serde_json::Value =
        serde_json::from_str(&original_json).expect("original build output must be valid JSON");
    let rebuilt_ir: serde_json::Value =
        serde_json::from_str(&rebuilt_json).expect("rebuilt output must be valid JSON");
    let lane_groups = |ir: &serde_json::Value| -> Vec<(String, Option<String>)> {
        ir["lanes"]
            .as_array()
            .expect("lanes must be an array")
            .iter()
            .map(|l| {
                let id = l["id"]
                    .as_str()
                    .expect("lane id must be a string")
                    .to_string();
                let group = l
                    .get("group")
                    .and_then(|g| g.as_str())
                    .map(|s| s.to_string());
                (id, group)
            })
            .collect()
    };
    assert_eq!(
        lane_groups(&original_ir),
        lane_groups(&rebuilt_ir),
        "lane group assignments (and ordering) must survive the round trip"
    );

    // 4. render both the original and the round-tripped source, and compare
    //    the tdsl-group-label element count.
    let render_original = tdsl_bin()
        .args([
            "render",
            example.to_str().expect("example path must be UTF-8"),
            "--format",
            "svg",
            "--output",
            original_svg_path.to_str().expect("temp path must be UTF-8"),
        ])
        .output()
        .expect("failed to run tdsl render on original source");
    assert!(
        render_original.status.success(),
        "render of original source should succeed: {}",
        String::from_utf8_lossy(&render_original.stderr)
    );
    let render_roundtrip = tdsl_bin()
        .args([
            "render",
            decompiled_path.to_str().expect("temp path must be UTF-8"),
            "--format",
            "svg",
            "--output",
            roundtrip_svg_path
                .to_str()
                .expect("temp path must be UTF-8"),
        ])
        .output()
        .expect("failed to run tdsl render on decompiled source");
    assert!(
        render_roundtrip.status.success(),
        "render of decompiled source should succeed: {}",
        String::from_utf8_lossy(render_roundtrip.stderr.as_slice())
    );

    let original_svg =
        std::fs::read_to_string(&original_svg_path).expect("original SVG should be readable");
    let roundtrip_svg =
        std::fs::read_to_string(&roundtrip_svg_path).expect("round-tripped SVG should be readable");
    let original_count = group_label_count(&original_svg);
    let roundtrip_count = group_label_count(&roundtrip_svg);
    assert!(
        original_count > 0,
        "original SVG should contain at least one tdsl-group-label element"
    );
    assert_eq!(
        original_count, roundtrip_count,
        "tdsl-group-label element count must be unchanged by the round trip"
    );

    let _ = std::fs::remove_file(&decompiled_path);
    let _ = std::fs::remove_file(&original_svg_path);
    let _ = std::fs::remove_file(&roundtrip_svg_path);
}

/// #954: `export-csv` → `import-csv` → `build` の往復で、空文字タグと Unicode 境界空白
/// （U+3000 / U+00A0）を含むタグ配列が完全一致する。空配列と `[""]` も区別される。
#[test]
fn export_csv_then_import_csv_round_trips_empty_and_unicode_whitespace_tags() {
    let header = "timeline \"T\" { unit year; range 0..100; }\nlane \"A\" as a { kind custom; }\n";
    let items = "\
event a 1 \"none\" { id \"e_none\"; };
event a 2 \"empty\" { id \"e_empty\"; tags [\"\"]; };
event a 3 \"empties\" { id \"e_empties\"; tags [\"\", \"x\", \"\"]; };
event a 4 \"ideographic\" { id \"e_ideo\"; tags [\"\u{3000}tag\u{3000}\"]; };
event a 5 \"nbsp\" { id \"e_nbsp\"; tags [\"\u{00A0}tag\u{00A0}\"]; };
event a 6 \"ascii\" { id \"e_ascii\"; tags [\" tag \", \"a|b\"]; };
";
    let build_tags = |path: &Path| -> std::collections::BTreeMap<String, serde_json::Value> {
        let out = tdsl_bin()
            .args(["build", "--offline"])
            .arg(path)
            .output()
            .expect("failed to run tdsl build");
        assert!(
            out.status.success(),
            "build exited non-zero: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let ir: serde_json::Value =
            serde_json::from_slice(&out.stdout).expect("build stdout must be JSON");
        ir["items"]
            .as_array()
            .expect("items must be an array")
            .iter()
            .map(|item| {
                let id = item["id"].as_str().expect("id").to_string();
                // tags が空のとき IR は `tags` を省略することがあるため、欠落は null として比較する。
                (
                    id,
                    item.get("tags").cloned().unwrap_or(serde_json::Value::Null),
                )
            })
            .collect()
    };

    let original_path = unique_temp("tags_original.tdsl");
    std::fs::write(&original_path, format!("{header}{items}")).unwrap();
    let original = build_tags(&original_path);

    let csv_path = unique_temp("tags_roundtrip.csv");
    let exported = tdsl_bin()
        .arg("export-csv")
        .arg(&original_path)
        .arg("--offline")
        .arg("--output")
        .arg(&csv_path)
        .output()
        .expect("failed to run tdsl export-csv");
    assert!(
        exported.status.success(),
        "export-csv exited non-zero: {}",
        String::from_utf8_lossy(&exported.stderr)
    );

    let reimported = tdsl_bin()
        .arg("import-csv")
        .arg(&csv_path)
        .output()
        .expect("failed to run tdsl import-csv");
    assert!(
        reimported.status.success(),
        "import-csv exited non-zero: {}",
        String::from_utf8_lossy(&reimported.stderr)
    );
    let snippet = String::from_utf8(reimported.stdout).expect("non-UTF-8 stdout");

    let rebuilt_path = unique_temp("tags_reimported.tdsl");
    std::fs::write(&rebuilt_path, format!("{header}{snippet}")).unwrap();
    let rebuilt = build_tags(&rebuilt_path);

    assert_eq!(
        original, rebuilt,
        "tags must round-trip exactly through export-csv -> import-csv -> build"
    );
    // 取りこぼしを検知できるよう、空文字タグが実際に元の IR に存在したことも確認する。
    assert_eq!(original["e_empty"], serde_json::json!([""]));
    assert_ne!(original["e_none"], original["e_empty"]);

    for p in [&original_path, &csv_path, &rebuilt_path] {
        let _ = std::fs::remove_file(p);
    }
}

/// #953: 未対応の `calendar`（`julian`・誤字）は黙って無視されず、`check` / `build` / `render`
/// のいずれでも E119 として非ゼロ終了する。`proleptic_gregorian` と省略は従来どおり成功する。
#[test]
fn unsupported_calendar_is_rejected_by_check_build_and_render() {
    let write_src = |name: &str, calendar_decl: &str| -> PathBuf {
        let path = unique_temp(name);
        let src = format!(
            "timeline \"T\" {{ unit day; range 1900-02-01..1900-03-01; {calendar_decl} }}\n\
             lane \"A\" as a {{ kind custom; }}\n\
             event a 1900-02-28 \"E\" {{}};\n"
        );
        std::fs::write(&path, src).expect("failed to write temp .tdsl");
        path
    };
    let run = |sub: &[&str], path: &Path| {
        let mut cmd = tdsl_bin();
        cmd.args(sub);
        cmd.arg(path.to_str().expect("temp path must be UTF-8"));
        if sub[0] != "check" {
            cmd.arg("--offline");
        }
        if sub[0] == "render" {
            cmd.args(["--format", "svg"]);
        }
        cmd.output().expect("failed to run tdsl")
    };

    for (calendar_decl, name) in [
        ("calendar julian;", "cal_julian.tdsl"),
        ("calendar typo;", "cal_typo.tdsl"),
    ] {
        let path = write_src(name, calendar_decl);
        for sub in [&["check"][..], &["build"][..], &["render"][..]] {
            let out = run(sub, &path);
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert!(
                !out.status.success(),
                "`{} {calendar_decl}` must fail, stderr: {stderr}",
                sub[0]
            );
            assert!(
                stderr.contains("Unsupported calendar"),
                "`{} {calendar_decl}`: expected E119 message, got: {stderr}",
                sub[0]
            );
        }
        let _ = std::fs::remove_file(&path);
    }

    for (calendar_decl, name) in [
        ("", "cal_none.tdsl"),
        ("calendar proleptic_gregorian;", "cal_ok.tdsl"),
    ] {
        let path = write_src(name, calendar_decl);
        let out = run(&["check"], &path);
        assert!(
            out.status.success(),
            "`check {calendar_decl}` must succeed, stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let _ = std::fs::remove_file(&path);
    }
}

/// #961: `tdsl decompile` は IR を検証せず変換するが、`ident` 文法を満たさない lane ID は
/// 出力が再パースできなくなるため、stdout/終了コードは変えずに stderr へ警告を出す。
#[test]
fn decompile_warns_on_invalid_lane_id_in_ir() {
    use std::io::Write;
    use std::process::Stdio;

    let example = repo_path("examples/apollo_11.tdsl");
    let build_out = tdsl_bin()
        .args([
            "build",
            example.to_str().expect("example path must be UTF-8"),
        ])
        .output()
        .expect("failed to run tdsl build");
    assert!(build_out.status.success(), "build should succeed");
    let mut ir: serde_json::Value =
        serde_json::from_slice(&build_out.stdout).expect("build stdout must be JSON");
    ir["lanes"][0]["id"] = serde_json::Value::String("123".to_string());

    let mut child = tdsl_bin()
        .arg("decompile")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("failed to spawn tdsl decompile");
    child
        .stdin
        .take()
        .expect("stdin must be piped")
        .write_all(ir.to_string().as_bytes())
        .expect("failed to write JSON IR to tdsl decompile stdin");
    let out = child
        .wait_with_output()
        .expect("failed to run tdsl decompile");

    assert!(out.status.success(), "decompile must still succeed");
    assert!(!out.stdout.is_empty(), "decompile must still emit DSL");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("Warning:") && stderr.contains("not a valid identifier"),
        "expected W212 warning on stderr, got: {stderr}"
    );
}

#[test]
fn render_rejects_out_of_range_numeric_options_without_writing_output() {
    let example = repo_path("examples/china_dynasties.tdsl");
    let cases = [
        ("png", "--png-scale=0"),
        ("png", "--png-scale=-1"),
        ("png", "--png-scale=NaN"),
        ("png", "--png-scale=inf"),
        ("png", "--dpi=0"),
        ("svg", "--scale=0"),
        ("svg", "--scale=-5"),
        ("svg", "--scale=NaN"),
        ("svg", "--lane-height=0"),
        ("svg", "--left-gutter=-1"),
        ("svg", "--top-margin=-1"),
        ("svg", "--top-margin=inf"),
    ];
    for (format, arg) in cases {
        let output = unique_temp(&format!("invalid_numeric.{format}"));
        let out = tdsl_bin()
            .arg("render")
            .arg(&example)
            .args(["--format", format, arg, "--output"])
            .arg(&output)
            .output()
            .expect("failed to run tdsl render");
        let flag = arg.split('=').next().unwrap_or(arg);
        let stderr = String::from_utf8_lossy(&out.stderr);

        assert!(!out.status.success(), "{arg} must fail");
        assert!(stderr.contains(flag), "{arg}: unexpected stderr: {stderr}");
        assert!(!output.exists(), "{arg} must not write an output file");
    }
}

/// #1113: options that the selected --format ignores must fail, not be dropped.
#[test]
fn render_rejects_options_not_applicable_to_format_without_writing_output() {
    let example = repo_path("examples/china_dynasties.tdsl");
    // The CSS file does not exist: the format check must run before reading it.
    let cases: [(&str, &[&str], &str); 15] = [
        ("svg", &["--theme", "dark"], "--theme"),
        ("png", &["--theme", "default"], "--theme"),
        ("pdf", &["--theme", "dark"], "--theme"),
        ("svg", &["--custom-css", "missing.css"], "--custom-css"),
        ("png", &["--custom-css", "missing.css"], "--custom-css"),
        ("pdf", &["--custom-css", "missing.css"], "--custom-css"),
        ("html", &["--pdf-pagination"], "--pdf-pagination"),
        ("svg", &["--pdf-pagination"], "--pdf-pagination"),
        ("svg", &["--pdf-size", "a3"], "--pdf-size"),
        ("svg", &["--pdf-landscape"], "--pdf-landscape"),
        ("png", &["--pdf-margin", "10"], "--pdf-margin"),
        ("html", &["--pdf-title", "x"], "--pdf-title"),
        ("svg", &["--dpi", "300"], "--dpi"),
        ("pdf", &["--png-scale", "2"], "--png-scale"),
        ("html", &["--dpi", "300"], "--dpi"),
    ];
    for (format, extra, flag) in cases {
        let output = unique_temp(&format!("inapplicable.{format}"));
        let out = tdsl_bin()
            .arg("render")
            .arg(&example)
            .args(["--format", format])
            .args(extra)
            .arg("--output")
            .arg(&output)
            .output()
            .expect("failed to run tdsl render");
        let stderr = String::from_utf8_lossy(&out.stderr);

        assert!(!out.status.success(), "{format} {extra:?} must fail");
        assert!(
            stderr.contains(flag),
            "{format} {extra:?}: unexpected stderr: {stderr}"
        );
        assert!(!output.exists(), "{format} {extra:?} must not write output");
    }
}

/// #1312: an axis too short to tell items apart warns but still renders.
#[test]
fn render_warns_when_time_axis_is_too_short() {
    let example = repo_path("examples/apollo_11.tdsl");
    for (extra, warns) in [
        (&[][..], true),
        (&["--orientation", "vertical"][..], true),
        (&["--scale", "30000"][..], false),
    ] {
        let output = unique_temp("short-axis.svg");
        let out = tdsl_bin()
            .arg("render")
            .arg(&example)
            .args(["--format", "svg"])
            .args(extra)
            .arg("--output")
            .arg(&output)
            .output()
            .expect("failed to run tdsl render");
        let stderr = String::from_utf8_lossy(&out.stderr);

        assert!(out.status.success(), "{extra:?}: {stderr}");
        assert!(output.exists(), "{extra:?} must write output");
        assert_eq!(
            stderr.contains("Warning: the time axis is only"),
            warns,
            "{extra:?}: unexpected stderr: {stderr}"
        );
    }
}

/// #1312: the suggested --scale is usable as is, even when it is below 1 or
/// the axis length underflows to 0px.
#[test]
fn render_short_axis_warning_suggests_a_usable_scale() {
    let source = unique_temp("long-range.tdsl");
    std::fs::write(
        &source,
        "timeline \"long\" { unit year; range 0..2000000000; }\nlane \"a\" as a {}\n",
    )
    .expect("write source");
    let render = |scale: &str| {
        let out = tdsl_bin()
            .arg("render")
            .arg(&source)
            .args(["--format", "svg", "--scale", scale])
            .output()
            .expect("failed to run tdsl render");
        let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        (out.status.success(), stderr)
    };

    for scale in ["1e-8", "1e-323"] {
        let (_, stderr) = render(scale);
        let suggested = stderr
            .split("at least ")
            .nth(1)
            .and_then(|rest| rest.split_whitespace().next())
            .unwrap_or_else(|| panic!("{scale}: no suggestion in: {stderr}"));

        let (success, stderr) = render(suggested);
        assert!(success, "{scale} -> {suggested}: {stderr}");
        assert!(
            !stderr.contains("Warning: the time axis"),
            "{scale} -> {suggested}: {stderr}"
        );
    }
}

#[test]
fn render_applies_theme_and_custom_css_to_html_and_keeps_svg_default() {
    let example = repo_path("examples/china_dynasties.tdsl");
    let css = unique_temp("custom.css");
    std::fs::write(&css, ".issue-1211-marker { fill: red; }").expect("write css");

    let html = unique_temp("themed.html");
    let status = tdsl_bin()
        .arg("render")
        .arg(&example)
        .args(["--theme", "dark", "--custom-css"])
        .arg(&css)
        .arg("--output")
        .arg(&html)
        .status()
        .expect("failed to run tdsl render");
    assert!(status.success());
    let body = std::fs::read_to_string(&html).expect("read html");
    assert!(body.contains(".issue-1211-marker"));

    let plain = unique_temp("plain.html");
    let status = tdsl_bin()
        .arg("render")
        .arg(&example)
        .arg("--custom-css")
        .arg(&css)
        .arg("--output")
        .arg(&plain)
        .status()
        .expect("failed to run tdsl render");
    assert!(status.success());
    // Same inputs except --theme, so any difference comes from the theme.
    let plain_body = std::fs::read_to_string(&plain).expect("read html");
    assert_ne!(body, plain_body);

    let svg = unique_temp("no-theme.svg");
    let status = tdsl_bin()
        .arg("render")
        .arg(&example)
        .args(["--format", "svg", "--output"])
        .arg(&svg)
        .status()
        .expect("failed to run tdsl render");
    assert!(status.success());
    assert!(svg.exists());

    for path in [css, html, plain, svg] {
        let _ = std::fs::remove_file(path);
    }
}

#[test]
fn search_limit_is_validated_before_searching() {
    // The empty query is rejected before any network access, so no case here
    // reaches Wikidata even if the range check regresses.
    let run = |limit: &str| {
        let out = tdsl_bin()
            .args(["search", "", "--limit", limit])
            .output()
            .expect("failed to run tdsl search");
        assert!(!out.status.success(), "--limit {limit} must fail");
        String::from_utf8_lossy(&out.stderr).into_owned()
    };
    for limit in ["0", "51"] {
        let stderr = run(limit);
        assert!(stderr.contains("1..=50"), "--limit {limit}: {stderr}");
    }
    // In range: parsing succeeds and only the empty query is reported.
    for limit in ["1", "50"] {
        let stderr = run(limit);
        assert!(
            stderr.contains("search query must not be empty"),
            "--limit {limit}: {stderr}"
        );
    }
}

/// #1197: the help must describe --dpi and --png-scale as exclusive, as they behave.
#[test]
fn render_dpi_and_png_scale_are_documented_and_enforced_as_exclusive() {
    let help = tdsl_bin()
        .args(["render", "--help"])
        .output()
        .expect("failed to run tdsl render --help");
    assert!(help.status.success());
    let help = String::from_utf8_lossy(&help.stdout);
    // clap may wrap help lines, so compare with whitespace collapsed.
    let help = help.split_whitespace().collect::<Vec<_>>().join(" ");
    for phrase in [
        "Cannot be used with --png-scale",
        "Cannot be used with --dpi",
    ] {
        assert!(help.contains(phrase), "missing {phrase:?}: {help}");
    }

    let output = unique_temp("dpi_and_png_scale.png");
    let out = tdsl_bin()
        .arg("render")
        .arg(repo_path("examples/china_dynasties.tdsl"))
        .args(["--format", "png", "--dpi", "300", "--png-scale", "2"])
        .arg("--output")
        .arg(&output)
        .output()
        .expect("failed to run tdsl render");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success());
    assert!(stderr.contains("cannot be used with"), "stderr: {stderr}");
    assert!(!output.exists(), "must not write an output file");
}

#[test]
fn render_watch_rejects_invalid_png_options() {
    let example = repo_path("examples/china_dynasties.tdsl");
    // Without --output, a regression fails on "--watch requires --output"
    // instead of hanging in the watch loop.
    for arg in ["--png-scale=0", "--dpi=0"] {
        let out = tdsl_bin()
            .arg("render")
            .arg(&example)
            .args(["--watch", "--format", "svg", arg])
            .output()
            .expect("failed to run tdsl render");
        let flag = arg.split('=').next().unwrap_or(arg);
        let stderr = String::from_utf8_lossy(&out.stderr);

        assert!(!out.status.success(), "{arg} must fail");
        assert!(stderr.contains(flag), "{arg}: unexpected stderr: {stderr}");
    }
}

/// `tdsl init` accepts space-separated negative (BCE) years for the range (#1215).
#[test]
fn init_accepts_space_separated_negative_range() {
    let out = tdsl_bin()
        .args(["init", "--range-start", "-500", "--range-end", "-100"])
        .output()
        .expect("failed to run tdsl");

    assert!(
        out.status.success(),
        "tdsl init exited non-zero: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("range -500..-100"), "stdout: {stdout}");
}

#[test]
fn render_accepts_zero_left_gutter_and_top_margin() {
    let example = repo_path("examples/china_dynasties.tdsl");
    let out = tdsl_bin()
        .arg("render")
        .arg(&example)
        .args(["--format", "svg", "--left-gutter=0", "--top-margin=0"])
        .output()
        .expect("failed to run tdsl render");

    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// #1290: 統合後の `range` にオフセット有無が混在する IR は `check` に通らないため、
/// `merge` と複数入力の `build` は出力せずに失敗する。
#[test]
fn merge_rejects_range_mixing_offset_and_naive_times() {
    let naive = repo_path("examples/china_dynasties.tdsl");
    let offset = repo_path("examples/iss_docking_second_precision.tdsl");

    for command in ["merge", "build"] {
        for inputs in [[&naive, &offset], [&offset, &naive]] {
            let output = unique_temp("mixed_offset.json");
            let out = tdsl_bin()
                .arg(command)
                .args(inputs)
                .arg("--output")
                .arg(&output)
                .output()
                .expect("failed to run tdsl");
            let stderr = String::from_utf8_lossy(&out.stderr);

            assert!(!out.status.success(), "{command} must fail: {stderr}");
            assert!(stderr.contains("[W209]"), "stderr: {stderr}");
            assert!(stderr.contains("UTC offset"), "stderr: {stderr}");
            assert!(!stderr.contains("TimeParts"), "stderr: {stderr}");
            assert!(!output.exists(), "{command} must not write output");
        }
    }
}
