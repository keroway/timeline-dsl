#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

TMP_DIR="$(mktemp -d)"
trap 'rm -rf "$TMP_DIR"' EXIT

# helper: assert that a command exits with non-zero status
assert_fails() {
  if "$@" 2>/dev/null; then
    echo "FAIL: expected failure but succeeded: $*"
    exit 1
  fi
}

echo "[e2e] verify CLI help includes all 19 documented commands"
cargo run -q -p tdsl-cli -- --help >"$TMP_DIR/help.txt"
for cmd in build merge check ast fetch search inspect resolve scaffold render init import-csv export-csv fmt lint cache decompile completions lsp; do
  grep -Eq "[[:space:]]${cmd}[[:space:]]" "$TMP_DIR/help.txt"
done

# ---- tdsl ast ---------------------------------------------------------------
echo "[e2e] ast: dump parsed AST for static file"
cargo run -q -p tdsl-cli -- ast examples/china_dynasties.tdsl >"$TMP_DIR/ast.txt"
grep -Fq "Timeline" "$TMP_DIR/ast.txt"

# ---- tdsl build (static) ----------------------------------------------------
echo "[e2e] build: static file with --pretty"
cargo run -q -p tdsl-cli -- build examples/china_dynasties.tdsl --pretty --output "$TMP_DIR/static.json"
test -s "$TMP_DIR/static.json"
grep -Fq '"title"' "$TMP_DIR/static.json"

# ---- tdsl check (normal) ----------------------------------------------------
echo "[e2e] check: valid static file"
cargo run -q -p tdsl-cli -- check examples/china_dynasties.tdsl

# ---- 診断コード / --format json / --deny-warnings (#748) ---------------------
# 警告に安定したコードが付き、機械可読に取得できること。
WARN_FILE="${TMP_DIR}/warnings.tdsl"
cat > "${WARN_FILE}" <<'TDSL'
timeline "T" { title "T"; unit year; range 2000..2010; }
lane "A" as a { kind unknown_kind; order 1; }
span a 2005..2001 "reversed" { id "s1"; };
event a 1900 "outside" { id "e1"; };
TDSL

echo "[e2e] check: 警告に診断コードが付く (#748)"
# 診断は stderr に出る。`cargo run -q` 自身の出力と混ざらないよう
# stderr だけを取り出して検査する。
cargo run -q -p tdsl-cli -- check "${WARN_FILE}" 2>"${TMP_DIR}/warn.err" || true
grep -q 'Warning \[W20' "${TMP_DIR}/warn.err" \
  || { echo "診断コードが出ていない:"; cat "${TMP_DIR}/warn.err"; exit 1; }

echo "[e2e] check --format json: code/line を機械可読で返す (#748)"
cargo run -q -p tdsl-cli -- check --format json "${WARN_FILE}" \
  | python3 -c "import sys,json; d=json.load(sys.stdin); assert not d['ok']; assert d['warning_count'] >= 3, d; codes={x['code'] for x in d['diagnostics']}; assert 'W202' in codes, codes; assert all(x.get('line') for x in d['diagnostics']), d"

echo "[e2e] check --deny-warnings: 警告があれば非ゼロ終了 (#748)"
assert_fails cargo run -q -p tdsl-cli -- check --deny-warnings "${WARN_FILE}"

echo "[e2e] check: 既定では警告のみなら成功 (#748)"
cargo run -q -p tdsl-cli -- check "${WARN_FILE}"

# ---- 複数ファイル / ディレクトリ入力 (#750) ----------------------------------
# ディレクトリを渡すと配下の *.tdsl を再帰的に処理する。1 件でも失敗すれば
# 非ゼロ終了するが、最初の失敗で打ち切らず全件処理する。
echo "[e2e] check: ディレクトリを再帰的に処理する (#750)"
MULTI_DIR="${TMP_DIR}/multi/sub"
mkdir -p "${MULTI_DIR}"
cp examples/china_dynasties.tdsl "${TMP_DIR}/multi/one.tdsl"
cp examples/world_wars.tdsl "${MULTI_DIR}/two.tdsl"
cargo run -q -p tdsl-cli -- check "${TMP_DIR}/multi"

echo "[e2e] check: 複数ファイルを個別に指定できる (#750)"
cargo run -q -p tdsl-cli -- check "${TMP_DIR}/multi/one.tdsl" "${MULTI_DIR}/two.tdsl"

echo "[e2e] check: 1 件でも失敗すれば非ゼロ終了する (#750)"
cp tests/fixtures/invalid_syntax.tdsl "${TMP_DIR}/multi/bad.tdsl"
assert_fails cargo run -q -p tdsl-cli -- check "${TMP_DIR}/multi"
rm "${TMP_DIR}/multi/bad.tdsl"

echo "[e2e] check: .tdsl が 1 件も無いディレクトリは非ゼロ終了する (#750)"
mkdir -p "${TMP_DIR}/no-tdsl"
assert_fails cargo run -q -p tdsl-cli -- check "${TMP_DIR}/no-tdsl"

echo "[e2e] lint --format json: 複数入力は単一の JSON 配列になる (#750)"
cargo run -q -p tdsl-cli -- lint --format json "${TMP_DIR}/multi" \
  | python3 -c "import sys,json; d=json.load(sys.stdin); assert isinstance(d, list), type(d); assert len(d) == 2, len(d)"

echo "[e2e] lint --format json: 単一入力は従来どおりオブジェクト (#750)"
cargo run -q -p tdsl-cli -- lint --format json "${TMP_DIR}/multi/one.tdsl" \
  | python3 -c "import sys,json; d=json.load(sys.stdin); assert isinstance(d, dict), type(d)"

echo "[e2e] lint --format json: パースエラー単体でも panic しない (#750)"
assert_fails cargo run -q -p tdsl-cli -- lint --format json tests/fixtures/invalid_syntax.tdsl

echo "[e2e] check/lint --format json: 失敗ファイルも入力順に配列へ残る (#1156)"
# 引数: サブコマンド、期待する要素ごとの ok（パス名順）、入力ファイル...
assert_json_failures() {
  local sub="$1" want="$2"
  shift 2
  local status=0
  cargo run -q -p tdsl-cli -- "$sub" --format json "$@" \
    >"${TMP_DIR}/failures.json" 2>/dev/null || status=$?
  test "$status" -eq 1 || { echo "expected exit 1, got ${status}"; exit 1; }
  python3 - "${TMP_DIR}/failures.json" "$sub" "$want" <<'PY'
import json, sys
d = json.load(open(sys.argv[1], encoding="utf-8"))  # Windows の既定は cp1252
key ="diagnostics" if sys.argv[2] == "check" else "issues"
got = ",".join("ok" if x["ok"] else "ng" for x in d)
assert got == sys.argv[3], (got, d)
assert all(x["file"] and isinstance(x[key], list) for x in d), d
assert all(x.get("error") or x[key] for x in d if not x["ok"]), d
PY
}
assert_json_failures check ok,ng examples/fictional_empire.tdsl tests/fixtures/invalid_semantics.tdsl
assert_json_failures lint ok,ng examples/fictional_empire.tdsl tests/fixtures/invalid_syntax.tdsl
assert_json_failures check ng,ng tests/fixtures/invalid_semantics.tdsl tests/fixtures/invalid_syntax.tdsl

echo "[e2e] fmt/lint: ディレクトリ入力を受け付ける (#750)"
cargo run -q -p tdsl-cli -- fmt --check "${TMP_DIR}/multi"
cargo run -q -p tdsl-cli -- lint "${TMP_DIR}/multi"

# ---- tdsl check (abnormal) --------------------------------------------------
echo "[e2e] check: syntax error file exits non-zero"
assert_fails cargo run -q -p tdsl-cli -- check tests/fixtures/invalid_syntax.tdsl

echo "[e2e] check: semantic error file exits non-zero"
assert_fails cargo run -q -p tdsl-cli -- check tests/fixtures/invalid_semantics.tdsl

# ---- tdsl build (abnormal) --------------------------------------------------
echo "[e2e] build: missing file exits non-zero"
assert_fails cargo run -q -p tdsl-cli -- build tests/fixtures/nonexistent.tdsl

echo "[e2e] build: syntax error file exits non-zero"
assert_fails cargo run -q -p tdsl-cli -- build tests/fixtures/invalid_syntax.tdsl

# ---- tdsl build / render (offline, Wikidata import) -------------------------
echo "[e2e] build+render: Wikidata-origin flow (offline)"
cargo run -q -p tdsl-cli -- check examples/china_with_import.tdsl
cargo run -q -p tdsl-cli -- build examples/china_with_import.tdsl --offline --pretty --output "$TMP_DIR/wikidata_fixture.json"
test -s "$TMP_DIR/wikidata_fixture.json"
cargo run -q -p tdsl-cli -- render examples/china_with_import.tdsl --offline --output "$TMP_DIR/wikidata_fixture.html"
test -s "$TMP_DIR/wikidata_fixture.html"

# ---- tdsl check/build (offline, other Wikidata-import examples) -------------
# filter句(#142)・template/apply構文・expand claim/qualifierを使うexamplesが
# 破壊されてもここ以外に検知経路が無いため、check + build --offline で回帰を検知する(#911)。
for wd_example in samurai_wikidata officeholder_wikidata template_apply_example china_dynasties_filtered; do
  echo "[e2e] build+check: examples/${wd_example}.tdsl (offline)"
  cargo run -q -p tdsl-cli -- check "examples/${wd_example}.tdsl" --offline
  cargo run -q -p tdsl-cli -- build "examples/${wd_example}.tdsl" --offline --pretty --output "$TMP_DIR/${wd_example}.json"
  test -s "$TMP_DIR/${wd_example}.json"
done

# ---- tdsl render (theme options) --------------------------------------------
echo "[e2e] render: --theme dark outputs HTML"
cargo run -q -p tdsl-cli -- render examples/china_dynasties.tdsl --theme dark --output "$TMP_DIR/dark.html"
test -s "$TMP_DIR/dark.html"
grep -Fq "background" "$TMP_DIR/dark.html"

echo "[e2e] render: --theme pastel outputs HTML"
cargo run -q -p tdsl-cli -- render examples/china_dynasties.tdsl --theme pastel --output "$TMP_DIR/pastel.html"
test -s "$TMP_DIR/pastel.html"

echo "[e2e] render: stdout output contains SVG"
cargo run -q -p tdsl-cli -- render examples/china_dynasties.tdsl >"$TMP_DIR/render_stdout.html"
grep -Fq "<svg" "$TMP_DIR/render_stdout.html"

# ---- tdsl render --format png (resvg rasterization) -------------------------
echo "[e2e] render: --format png outputs a valid PNG file"
cargo run -q -p tdsl-cli -- render examples/china_dynasties.tdsl --format png --output "$TMP_DIR/china.png"
test -s "$TMP_DIR/china.png"
# Verify PNG file signature: 89 50 4E 47 0D 0A 1A 0A
head -c 8 "$TMP_DIR/china.png" | od -A n -t x1 | tr -d ' \n' | grep -Eq "^89504e470d0a1a0a$" \
  || { echo "FAIL: PNG signature mismatch in $TMP_DIR/china.png"; exit 1; }

echo "[e2e] render: --format png --dpi 300 produces larger PNG than default 96 DPI"
cargo run -q -p tdsl-cli -- render examples/china_dynasties.tdsl --format png --dpi 300 --output "$TMP_DIR/china_300dpi.png"
test -s "$TMP_DIR/china_300dpi.png"
head -c 8 "$TMP_DIR/china_300dpi.png" | od -A n -t x1 | tr -d ' \n' | grep -Eq "^89504e470d0a1a0a$" \
  || { echo "FAIL: PNG signature mismatch in $TMP_DIR/china_300dpi.png"; exit 1; }
SIZE_96=$(wc -c < "$TMP_DIR/china.png")
SIZE_300=$(wc -c < "$TMP_DIR/china_300dpi.png")
[ "$SIZE_300" -gt "$SIZE_96" ] \
  || { echo "FAIL: 300 DPI PNG ($SIZE_300 bytes) should be larger than 96 DPI PNG ($SIZE_96 bytes)"; exit 1; }

echo "[e2e] render: --format png --png-scale 2.0 produces larger PNG than default"
cargo run -q -p tdsl-cli -- render examples/china_dynasties.tdsl --format png --png-scale 2.0 --output "$TMP_DIR/china_2x.png"
test -s "$TMP_DIR/china_2x.png"
head -c 8 "$TMP_DIR/china_2x.png" | od -A n -t x1 | tr -d ' \n' | grep -Eq "^89504e470d0a1a0a$" \
  || { echo "FAIL: PNG signature mismatch in $TMP_DIR/china_2x.png"; exit 1; }
SIZE_2X=$(wc -c < "$TMP_DIR/china_2x.png")
[ "$SIZE_2X" -gt "$SIZE_96" ] \
  || { echo "FAIL: 2x scale PNG ($SIZE_2X bytes) should be larger than default PNG ($SIZE_96 bytes)"; exit 1; }

# ---- tdsl render --color-map (#1091) -----------------------------------------
echo "[e2e] render: --color-map applies a CSS color keyword"
cargo run -q -p tdsl-cli -- render examples/china_dynasties.tdsl --format svg --color-map "dynasty=rebeccapurple" --show-legend --output "$TMP_DIR/color_map.svg"
grep -Fq "rebeccapurple" "$TMP_DIR/color_map.svg"

echo "[e2e] render: --color-map rejects an invalid color"
if cargo run -q -p tdsl-cli -- render examples/china_dynasties.tdsl --format svg --color-map "dynasty=#zzz" --output "$TMP_DIR/color_map_bad.svg" 2>"$TMP_DIR/color_map_bad.err"; then
  echo "FAIL: invalid --color-map color should be rejected"
  exit 1
fi
grep -Fq "Invalid color '#zzz'" "$TMP_DIR/color_map_bad.err"
test ! -e "$TMP_DIR/color_map_bad.svg"

# ---- tdsl render --format pdf (svg2pdf vector PDF) ---------------------------
echo "[e2e] render: --format pdf outputs a valid vector PDF file"
cargo run -q -p tdsl-cli -- render examples/china_dynasties.tdsl --format pdf --output "$TMP_DIR/china.pdf"
test -s "$TMP_DIR/china.pdf"
# Verify PDF file signature: %PDF-  (25 50 44 46 2D)
head -c 5 "$TMP_DIR/china.pdf" | grep -Fq '%PDF-' \
  || { echo "FAIL: PDF signature %%PDF- not found in $TMP_DIR/china.pdf"; exit 1; }

echo "[e2e] render: --format pdf --pdf-size a3 --pdf-landscape --pdf-margin 15 outputs a valid PDF"
cargo run -q -p tdsl-cli -- render examples/china_dynasties.tdsl --format pdf --pdf-size a3 --pdf-landscape --pdf-margin 15 --output "$TMP_DIR/china_a3_landscape.pdf"
test -s "$TMP_DIR/china_a3_landscape.pdf"
head -c 5 "$TMP_DIR/china_a3_landscape.pdf" | grep -Fq '%PDF-' \
  || { echo "FAIL: PDF signature %%PDF- not found in $TMP_DIR/china_a3_landscape.pdf"; exit 1; }

# ---- tdsl render --watch (NOT smoke-tested) ----------------------------------
# NOTE: `tdsl render --watch` はファイル監視の常駐プロセスで自発的に終了しないため、
# 終了コードベースの本スモークテストでは対象外とする（タイムアウト頼みの検証は
# flaky になる）。挙動はユニットテスト / 手動確認でカバーする。

# ---- tdsl render --grid (auxiliary grid lines) -------------------------------
echo "[e2e] render: --grid decade outputs SVG with grid lines"
cargo run -q -p tdsl-cli -- render examples/world_wars.tdsl --format svg --grid decade --output "$TMP_DIR/grid_decade.svg"
test -s "$TMP_DIR/grid_decade.svg"
grep -Fq "tdsl-grid-line" "$TMP_DIR/grid_decade.svg"

echo "[e2e] render: --grid year outputs more grid lines than --grid decade"
cargo run -q -p tdsl-cli -- render examples/world_wars.tdsl --format svg --grid year --output "$TMP_DIR/grid_year.svg"
test -s "$TMP_DIR/grid_year.svg"
GRID_DECADE=$(grep -o "tdsl-grid-line" "$TMP_DIR/grid_decade.svg" | wc -l)
GRID_YEAR=$(grep -o "tdsl-grid-line" "$TMP_DIR/grid_year.svg" | wc -l)
[ "$GRID_YEAR" -gt "$GRID_DECADE" ] \
  || { echo "FAIL: year grid ($GRID_YEAR lines) should have more lines than decade grid ($GRID_DECADE lines)"; exit 1; }

echo "[e2e] render: --grid month outputs more grid lines than --grid year"
cargo run -q -p tdsl-cli -- render examples/world_wars.tdsl --format svg --grid month --output "$TMP_DIR/grid_month.svg"
test -s "$TMP_DIR/grid_month.svg"
GRID_MONTH=$(grep -o "tdsl-grid-line" "$TMP_DIR/grid_month.svg" | wc -l)
[ "$GRID_MONTH" -gt "$GRID_YEAR" ] \
  || { echo "FAIL: month grid ($GRID_MONTH lines) should have more lines than year grid ($GRID_YEAR lines)"; exit 1; }

# ---- tdsl render --orientation vertical --------------------------------------
echo "[e2e] render: --orientation vertical outputs SVG taller than wide"
cargo run -q -p tdsl-cli -- render examples/china_dynasties.tdsl --format svg --orientation vertical --output "$TMP_DIR/vertical.svg"
test -s "$TMP_DIR/vertical.svg"
grep -Fq "<svg" "$TMP_DIR/vertical.svg"
V_WIDTH=$(sed -nE 's/.*<svg[^>]* width="([0-9]+)".*/\1/p' "$TMP_DIR/vertical.svg" | head -n 1)
V_HEIGHT=$(sed -nE 's/.*<svg[^>]*height="([0-9]+)".*/\1/p' "$TMP_DIR/vertical.svg" | head -n 1)
[ "$V_HEIGHT" -gt "$V_WIDTH" ] \
  || { echo "FAIL: vertical SVG should be taller (h=$V_HEIGHT) than wide (w=$V_WIDTH)"; exit 1; }

# ---- tdsl render --show-table -------------------------------------------------
echo "[e2e] render: --show-table appends an item table to HTML"
cargo run -q -p tdsl-cli -- render examples/china_dynasties.tdsl --show-table --output "$TMP_DIR/with_table.html"
test -s "$TMP_DIR/with_table.html"
grep -Fq '<div class="tdsl-table-wrap">' "$TMP_DIR/with_table.html"
grep -Fq "<table" "$TMP_DIR/with_table.html"

echo "[e2e] render: without --show-table HTML has no item table"
cargo run -q -p tdsl-cli -- render examples/china_dynasties.tdsl --output "$TMP_DIR/no_table.html"
test -s "$TMP_DIR/no_table.html"
! grep -Fq "<table" "$TMP_DIR/no_table.html" \
  || { echo "FAIL: HTML without --show-table must not contain an item table"; exit 1; }

# ---- tdsl render --chart-pagination (lane group chart pagination, #660) ----
echo "[e2e] render: --chart-pagination 2 splits a 4-lane chart into 2 SVG page files"
cargo run -q -p tdsl-cli -- render examples/sci_tech_timeline.tdsl --format svg --chart-pagination 2 --output "$TMP_DIR/sci_tech.svg"
test -s "$TMP_DIR/sci_tech.page1.svg"
test -s "$TMP_DIR/sci_tech.page2.svg"
grep -Fq "<svg" "$TMP_DIR/sci_tech.page1.svg"
grep -Fq "<svg" "$TMP_DIR/sci_tech.page2.svg"

# ---- tdsl render --chart-pagination-range (time-range chart pagination, #733) ----
echo "[e2e] render: --chart-pagination-range 3 splits a chart into 3 SVG page files by time segment"
cargo run -q -p tdsl-cli -- render examples/china_dynasties.tdsl --format svg --chart-pagination-range 3 --output "$TMP_DIR/china_range.svg"
test -s "$TMP_DIR/china_range.page1.svg"
test -s "$TMP_DIR/china_range.page2.svg"
test -s "$TMP_DIR/china_range.page3.svg"
for f in china_range.page1.svg china_range.page2.svg china_range.page3.svg; do
  grep -Fq "<svg" "$TMP_DIR/$f"
  grep -Fq "</svg>" "$TMP_DIR/$f"
done

! test -e "$TMP_DIR/china_range.page4.svg" \
  || { echo "FAIL: --chart-pagination-range 3 must not produce a 4th page file"; exit 1; }

echo "[e2e] render: boundary-crossing item draws a continuation-marker glyph (#734)"
# china_dynasties.tdsl's span:han (-206..220) doesn't cross any interior
# boundary at N=3 (-500..2000 split into -500/333/1167/2000); N=4 puts an
# interior boundary at 125, inside span:han's range, so it actually crosses.
cargo run -q -p tdsl-cli -- render examples/china_dynasties.tdsl --format svg --chart-pagination-range 4 --output "$TMP_DIR/china_range4.svg"
grep -Fq "tdsl-continuation-marker" "$TMP_DIR/china_range4.page2.svg"
grep -Fq 'aria-label="Continues' "$TMP_DIR/china_range4.page2.svg"

echo "[e2e] render: --chart-pagination-range 0 exits non-zero"
! cargo run -q -p tdsl-cli -- render examples/china_dynasties.tdsl --format svg --chart-pagination-range 0 --output "$TMP_DIR/china_range_zero.svg" 2>/dev/null \
  || { echo "FAIL: --chart-pagination-range 0 must exit non-zero"; exit 1; }

echo "[e2e] render: --chart-pagination and --chart-pagination-range together exits non-zero"
! cargo run -q -p tdsl-cli -- render examples/china_dynasties.tdsl --format svg --chart-pagination 2 --chart-pagination-range 2 --output "$TMP_DIR/china_both.svg" 2>/dev/null \
  || { echo "FAIL: combining --chart-pagination and --chart-pagination-range must exit non-zero"; exit 1; }

# ---- tdsl render --chart-pagination-range --format pdf (PDF integration, #736) ----
echo "[e2e] render: --chart-pagination-range 3 --format pdf writes a single multi-page PDF"
cargo run -q -p tdsl-cli -- render examples/china_dynasties.tdsl --format pdf --chart-pagination-range 3 --output "$TMP_DIR/china_range.pdf"
test -s "$TMP_DIR/china_range.pdf"
head -c 5 "$TMP_DIR/china_range.pdf" | grep -Fq "%PDF-"

echo "[e2e] render: --chart-pagination-range --show-table --pdf-pagination combined PDF renders"
cargo run -q -p tdsl-cli -- render examples/china_dynasties.tdsl --format pdf --chart-pagination-range 3 --show-table --pdf-pagination --output "$TMP_DIR/china_range_full.pdf"
test -s "$TMP_DIR/china_range_full.pdf"
head -c 5 "$TMP_DIR/china_range_full.pdf" | grep -Fq "%PDF-"

echo "[e2e] render: --chart-pagination with --chart-pagination-range (--format pdf) exits non-zero"
! cargo run -q -p tdsl-cli -- render examples/china_dynasties.tdsl --format pdf --chart-pagination 2 --chart-pagination-range 3 --output "$TMP_DIR/china_both.pdf" 2>/dev/null \
  || { echo "FAIL: combining both chart-pagination axes with --format pdf must exit non-zero"; exit 1; }

echo "[e2e] render: --format pdf without --chart-pagination-range is unchanged (single page)"
cargo run -q -p tdsl-cli -- render examples/china_dynasties.tdsl --format pdf --output "$TMP_DIR/china_plain.pdf"
test -s "$TMP_DIR/china_plain.pdf"

# ---- tdsl build --json-schema -------------------------------------------------
echo "[e2e] build: --json-schema outputs TimelineIr JSON Schema without input file"
cargo run -q -p tdsl-cli -- build --json-schema >"$TMP_DIR/schema.json"
test -s "$TMP_DIR/schema.json"
# shellcheck disable=SC2016 # JSON Schema の "$schema" キーをリテラル検索（展開は不要）
grep -Fq '"$schema"' "$TMP_DIR/schema.json"
grep -Fq '"TimelineIr"' "$TMP_DIR/schema.json"

# ---- tdsl init -> import-csv -> lint -> build -> render (full manual flow) --
echo "[e2e] manual flow: init -> import-csv -> lint --fix -> check -> build -> render"
cargo run -q -p tdsl-cli -- init \
  --output "$TMP_DIR/manual.tdsl" \
  --timeline "架空世界年表" \
  --range-start 1000 \
  --range-end 1300 \
  --lanes "王国:kingdom,事件:incidents"
test -s "$TMP_DIR/manual.tdsl"

cargo run -q -p tdsl-cli -- import-csv examples/fictional_empire_items.csv --append "$TMP_DIR/manual.tdsl"

cargo run -q -p tdsl-cli -- lint "$TMP_DIR/manual.tdsl" --fix --format json >"$TMP_DIR/manual_lint.json"
grep -Fq '"ok": true' "$TMP_DIR/manual_lint.json"

cargo run -q -p tdsl-cli -- check "$TMP_DIR/manual.tdsl"
cargo run -q -p tdsl-cli -- build "$TMP_DIR/manual.tdsl" --pretty --output "$TMP_DIR/manual.json"
test -s "$TMP_DIR/manual.json"
cargo run -q -p tdsl-cli -- render "$TMP_DIR/manual.tdsl" --output "$TMP_DIR/manual.html"
test -s "$TMP_DIR/manual.html"

# ---- ドキュメントのコード例 --------------------------------------------------
# error-catalog.md の「正しい」例が現行文法でパースできること (#764)。
# ドキュメントドリフトは CI で検知しないと必ず放置される。
echo "[e2e] docs: error-catalog.md の「正しい」例がパースできる (#764)"
cargo build -q -p tdsl-cli
python3 scripts/check-doc-examples.py --bin ./target/debug/tdsl docs/error-catalog.md

# dsl-spec.md / dsl-spec.en.md のコード例（誤り例を含まないため marker 不要、フェンス全体を検証）
# (#844, #879)。両言語同時更新ルールでも英語版だけ検証対象外だと文法変更を検知できない。
echo "[e2e] docs: dsl-spec.md のコード例がパースできる (#844)"
python3 scripts/check-doc-examples.py --bin ./target/debug/tdsl --mode simple docs/dsl-spec.md
echo "[e2e] docs: dsl-spec.en.md のコード例がパースできる (#879)"
python3 scripts/check-doc-examples.py --bin ./target/debug/tdsl --mode simple docs/dsl-spec.en.md

# migration-second-precision.md（誤り例を含むため marker モード。「正しい」行以降のみ検証）
# / spec-date-precision.md（誤り例を含まないため simple モード）(#886)
echo "[e2e] docs: migration-second-precision.md の「正しい」例がパースできる (#886)"
python3 scripts/check-doc-examples.py --bin ./target/debug/tdsl docs/migration-second-precision.md
echo "[e2e] docs: spec-date-precision.md のコード例がパースできる (#886)"
python3 scripts/check-doc-examples.py --bin ./target/debug/tdsl --mode simple docs/spec-date-precision.md

# migration-v0-to-v1.md（廃止済み `map` 内 `source` の NG 例を含むため marker モード）(#913)
echo "[e2e] docs: migration-v0-to-v1.md の「正しい」例がパースできる (#913)"
python3 scripts/check-doc-examples.py --bin ./target/debug/tdsl docs/migration-v0-to-v1.md

# tutorial.md / tutorial.en.md のコード例（誤り例を含まないため simple モード）(#848)。
# 断片例は checker の PREAMBLE が補う lane 名で解決する（足りなければ check-doc-examples.py の _LANES に追加）。
echo "[e2e] docs: tutorial.md のコード例がパースできる (#848)"
python3 scripts/check-doc-examples.py --bin ./target/debug/tdsl --mode simple docs/tutorial.md
echo "[e2e] docs: tutorial.en.md のコード例がパースできる (#848)"
python3 scripts/check-doc-examples.py --bin ./target/debug/tdsl --mode simple docs/tutorial.en.md

# ---- tdsl lint 終了コード ----------------------------------------------------
# ERROR が残っている場合に非ゼロを返すこと (#766)。ここが 0 のままだと
# JSON をパースしない限り CI で lint をゲートにできない。
echo "[e2e] lint: ERROR が残る入力では非ゼロ終了する (#766)"
sed '18s/span mission/span nosuchlane/' examples/apollo_11.tdsl >"$TMP_DIR/lint_error.tdsl"
grep -Fq "span nosuchlane" "$TMP_DIR/lint_error.tdsl"
if cargo run -q -p tdsl-cli -- lint "$TMP_DIR/lint_error.tdsl" >"$TMP_DIR/lint_error.out" 2>&1; then
  echo "expected non-zero exit for lint errors" >&2
  cat "$TMP_DIR/lint_error.out" >&2
  exit 1
fi
grep -Fq "unknown_lane" "$TMP_DIR/lint_error.out"

echo "[e2e] lint: --format json でも ERROR なら非ゼロ終了する (#766)"
if cargo run -q -p tdsl-cli -- lint "$TMP_DIR/lint_error.tdsl" --format json \
  >"$TMP_DIR/lint_error.json" 2>/dev/null; then
  echo "expected non-zero exit for lint errors (json)" >&2
  exit 1
fi
grep -Fq '"ok": false' "$TMP_DIR/lint_error.json"

echo "[e2e] lint: issue の無い入力は 0 で返る"
cargo run -q -p tdsl-cli -- lint examples/apollo_11.tdsl

echo "[e2e] lint: 正常入力を --format json でも 0 で返る (#766)"
cargo run -q -p tdsl-cli -- lint examples/apollo_11.tdsl --format json \
  >"$TMP_DIR/lint_ok.json"
grep -Fq '"ok": true' "$TMP_DIR/lint_ok.json"

echo "[e2e] lint: WARN のみなら 0 で返る (#766)"
# id 行を落として missing_id (WARN) だけが出る入力を作る。
sed '20d' examples/apollo_11.tdsl >"$TMP_DIR/lint_warn.tdsl"
cargo run -q -p tdsl-cli -- lint "$TMP_DIR/lint_warn.tdsl" >"$TMP_DIR/lint_warn.out"
grep -Fq "WARN" "$TMP_DIR/lint_warn.out"

echo "[e2e] lint --fix: ERROR が解消されなければ非ゼロのまま (#766)"
# unknown_lane は fixable ではないため --fix でも残る。
if cargo run -q -p tdsl-cli -- lint "$TMP_DIR/lint_error.tdsl" --fix \
  >"$TMP_DIR/lint_fix_error.out" 2>&1; then
  echo "expected non-zero exit when --fix leaves errors" >&2
  cat "$TMP_DIR/lint_fix_error.out" >&2
  exit 1
fi
grep -Fq "unknown_lane" "$TMP_DIR/lint_fix_error.out"

echo "[e2e] lint --fix: WARN が解消されれば 0 で返る (#766)"
cp "$TMP_DIR/lint_warn.tdsl" "$TMP_DIR/lint_fix_warn.tdsl"
cargo run -q -p tdsl-cli -- lint "$TMP_DIR/lint_fix_warn.tdsl" --fix \
  >"$TMP_DIR/lint_fix_warn.out"
cargo run -q -p tdsl-cli -- lint "$TMP_DIR/lint_fix_warn.tdsl" --format json \
  >"$TMP_DIR/lint_fix_warn.json"
grep -Fq '"ok": true' "$TMP_DIR/lint_fix_warn.json"

# ---- tdsl fmt ---------------------------------------------------------------
echo "[e2e] fmt: format static example to stdout"
cargo run -q -p tdsl-cli -- fmt examples/china_dynasties.tdsl >"$TMP_DIR/fmt_out.tdsl"
test -s "$TMP_DIR/fmt_out.tdsl"
grep -Eq "timeline|lane|span" "$TMP_DIR/fmt_out.tdsl"

echo "[e2e] fmt --check: already-formatted file exits 0"
# フォーマット済みファイルに対して --check は成功するはず
cargo run -q -p tdsl-cli -- fmt "$TMP_DIR/fmt_out.tdsl" --check

echo "[e2e] fmt --check: unformatted file exits non-zero"
# インデントを崩した入力を作成
cat > "$TMP_DIR/unformatted.tdsl" <<'TDSL'
timeline "T" {title "T";unit year;range 1900..2000;}
lane "A" as a {kind custom;order 1;}
TDSL
assert_fails cargo run -q -p tdsl-cli -- fmt "$TMP_DIR/unformatted.tdsl" --check

echo "[e2e] fmt --write: rewrites file in-place"
cp "$TMP_DIR/unformatted.tdsl" "$TMP_DIR/to_write.tdsl"
cargo run -q -p tdsl-cli -- fmt "$TMP_DIR/to_write.tdsl" --write
cargo run -q -p tdsl-cli -- fmt "$TMP_DIR/to_write.tdsl" --check

echo "[e2e] fmt: idempotent (fmt output re-formatted equals itself)"
cargo run -q -p tdsl-cli -- fmt "$TMP_DIR/fmt_out.tdsl" >"$TMP_DIR/fmt_out2.tdsl"
diff "$TMP_DIR/fmt_out.tdsl" "$TMP_DIR/fmt_out2.tdsl"

echo "[e2e] fmt: parse error exits non-zero"
assert_fails cargo run -q -p tdsl-cli -- fmt tests/fixtures/invalid_syntax.tdsl

# ---- tdsl lint (no --fix) ---------------------------------------------------
echo "[e2e] lint: plain lint on examples"
cargo run -q -p tdsl-cli -- lint examples/china_dynasties.tdsl --format json >"$TMP_DIR/lint.json"
grep -Fq '"ok"' "$TMP_DIR/lint.json"

# ---- tdsl import-csv (output to new file) -----------------------------------
echo "[e2e] import-csv: write snippet to stdout"
cargo run -q -p tdsl-cli -- import-csv examples/fictional_empire_items.csv >"$TMP_DIR/csv_snippet.tdsl"
test -s "$TMP_DIR/csv_snippet.tdsl"
grep -Eq "span|event" "$TMP_DIR/csv_snippet.tdsl"

echo "[e2e] import-csv: write snippet to output file"
cargo run -q -p tdsl-cli -- import-csv examples/fictional_empire_items.csv --output "$TMP_DIR/csv_out.tdsl"
test -s "$TMP_DIR/csv_out.tdsl"

echo "[e2e] import-csv: unknown header warns on stderr"
printf 'lane,type,start,end,time,label,tags,id,colour\na,event,,,2020,E,,,#ff0000\n' >"$TMP_DIR/unknown_header.csv"
cargo run -q -p tdsl-cli -- import-csv "$TMP_DIR/unknown_header.csv" >/dev/null 2>"$TMP_DIR/unknown_header.err"
grep -Fq "CSV header \`colour\` is unknown" "$TMP_DIR/unknown_header.err"

# ---- tdsl export-csv (IR -> CSV, symmetric with import-csv) ------------------
echo "[e2e] export-csv: .tdsl source to stdout with header"
cargo run -q -p tdsl-cli -- export-csv examples/fictional_empire.tdsl --offline >"$TMP_DIR/export.csv"
test -s "$TMP_DIR/export.csv"
head -n1 "$TMP_DIR/export.csv" | grep -Fxq "lane,type,start,end,time,label,tags,id,source,origin,note,link,color"

echo "[e2e] export-csv: accepts .json IR input (build -> export)"
cargo run -q -p tdsl-cli -- build examples/fictional_empire.tdsl --offline --output "$TMP_DIR/export_ir.json"
cargo run -q -p tdsl-cli -- export-csv "$TMP_DIR/export_ir.json" >"$TMP_DIR/export_from_json.csv"
diff "$TMP_DIR/export.csv" "$TMP_DIR/export_from_json.csv"

echo "[e2e] export-csv -> import-csv round-trip preserves items"
cargo run -q -p tdsl-cli -- import-csv "$TMP_DIR/export.csv" >"$TMP_DIR/export_roundtrip.tdsl"
grep -Fq "span kingdom 1001..1180" "$TMP_DIR/export_roundtrip.tdsl"
grep -Fq "event_range incidents 1175..1180" "$TMP_DIR/export_roundtrip.tdsl"

# ---- online-required commands: verify --help exits cleanly ------------------
echo "[e2e] fetch/search/inspect/resolve/scaffold: --help exits 0"
cargo run -q -p tdsl-cli -- fetch --help >/dev/null
cargo run -q -p tdsl-cli -- search --help >/dev/null
cargo run -q -p tdsl-cli -- inspect --help >/dev/null
cargo run -q -p tdsl-cli -- resolve --help >/dev/null
cargo run -q -p tdsl-cli -- scaffold --help >/dev/null

# ---- tdsl merge (IR merge, symmetric with build's multi-file merge) ---------
echo "[e2e] merge: two static files merge into a single IR JSON"
cargo run -q -p tdsl-cli -- merge examples/china_dynasties.tdsl examples/apollo_11.tdsl --offline --pretty --output "$TMP_DIR/merged.json"
test -s "$TMP_DIR/merged.json"
grep -Fq '"lanes"' "$TMP_DIR/merged.json"

# ---- tdsl decompile (JSON IR -> .tdsl, symmetric with build) ----------------
echo "[e2e] decompile: JSON IR round-trips back to a parseable .tdsl"
cargo run -q -p tdsl-cli -- build examples/china_dynasties.tdsl --offline --output "$TMP_DIR/decompile_in.json"
cargo run -q -p tdsl-cli -- decompile "$TMP_DIR/decompile_in.json" --output "$TMP_DIR/decompiled.tdsl"
test -s "$TMP_DIR/decompiled.tdsl"
cargo run -q -p tdsl-cli -- check "$TMP_DIR/decompiled.tdsl"

# ---- tdsl completions (shell completion script generation, #818) ------------
echo "[e2e] completions: bash/zsh/fish scripts are generated and non-empty"
for shell in bash zsh fish; do
  cargo run -q -p tdsl-cli -- completions "$shell" >"$TMP_DIR/completions_${shell}.txt"
  test -s "$TMP_DIR/completions_${shell}.txt"
done
grep -Fq "tdsl" "$TMP_DIR/completions_bash.txt"

# ---- tdsl cache (status / clear, #818) ---------------------------------------
# NOTE: `tdsl cache` has no CLI flag to override the cache directory (it always
# resolves via the OS standard cache dir), so this only checks exit codes /
# output markers against whatever the real cache directory holds. No Wikidata
# fetch is performed (CI stays offline).
echo "[e2e] cache: status exits 0 and reports the cache directory"
cargo run -q -p tdsl-cli -- cache status >"$TMP_DIR/cache_status.txt"
grep -Fq "Cache directory:" "$TMP_DIR/cache_status.txt"

echo "[e2e] cache: clear exits 0 and reports the deleted file count"
cargo run -q -p tdsl-cli -- cache clear >"$TMP_DIR/cache_clear.txt"
grep -Fq "Deleted" "$TMP_DIR/cache_clear.txt"

# ---- tdsl lsp (server startup, --help only) ----------------------------------
# NOTE: `tdsl lsp` starts a long-running stdio server that doesn't exit on its
# own, so this smoke test only verifies the CLI wires up its --help output
# rather than driving the LSP protocol (covered by tdsl-lsp's own tests).
echo "[e2e] lsp: --help exits 0"
cargo run -q -p tdsl-cli -- lsp --help >/dev/null

echo "[e2e] smoke completed"
