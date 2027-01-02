# Changelog

## [Unreleased]

### Fixed

- snippets が現行文法でパースできない旧構文を挿入していたのを修正（`lane` 定義を除く全 snippet）（#1134）
- `timelineDsl.serverPath` を変更しても古いバイナリが使われ続けるのを修正。変更時と Restart Language Server の実行時に再解決する。起動時に解決できなくてもコマンドは登録し、実行時に理由を表示する（#1221）
- SVG プレビューが描画成功時の `tdsl` の警告を捨てていたのを修正。警告は図の上に一覧表示する（#1315）

## [3.0.1] - 2026-11-28

- timeline-dsl v3.0.1 と版を同期（拡張自体の機能変更はなし）。

## [3.0.0] - 2026-11-15

- timeline-dsl v3.0.0と版を同期。LSP品質警告、複数行の診断範囲、UTF-16補完位置、参照・renameの修正とキーワード補完を含む。
- CSV tagsとRust APIの互換性変更は本体CHANGELOG・移行資料を参照。

## [2.1.0] - 2026-09-02

### Changed

- timeline-dsl v2.1.0 リリースに合わせてバージョンを同期（拡張自体の機能変更はなし）

### Internal

- CI に `npm run typecheck` ジョブを追加（#845）

## [2.0.0] - 2026-08-12

### Added

- `Timeline DSL: Open Preview to the Side` コマンド（#754）: 現在の `.tdsl` を `tdsl render --format svg` でレンダリングし、エディタの横の Webview に表示する。保存時に再描画（debounce 300ms）。`tdsl render --watch` を常駐させず**保存ごとに単発実行**する — 常駐プロセスはウィンドウを閉じたとき・ワークスペースを切り替えたとき・拡張が再読み込みされたときに確実に止める必要があり、取りこぼすとプロセスが残るため。Webview はスクリプトを許可しない（`default-src 'none'`）
- `Timeline DSL: Restart Language Server` コマンド（#754）: ウィンドウを再読み込みせずに LSP を再起動する
- `timelineDsl.trace.server` 設定（#754）: LSP 通信のトレース（不具合報告時のログ取得用）

## [1.28.0] - 2026-07-26

### Changed

- **BREAKING: `engines.vscode` の最低対応バージョンを `^1.82.0` から `^1.125.0` に引き上げ**（#685）: `vscode-languageclient` を 9.0.1 → 10.1.0（major）に更新した際（#676）、`engines.vscode` の宣言が実依存要件（`vscode-languageclient@10.1.0` は VS Code 1.91+ を要求）に追随していなかった。当初 `^1.91.0` へ修正したが、`@types/vscode` が既に `^1.125.0` に更新されていた（#672）ため、Marketplace publish 時に `vsce` の検証（`engines.vscode` は `@types/vscode` 以上でなければならない）に失敗した（v1.28.0 タグの初回 publish 失敗）。`@types/vscode` の実要求に合わせて `^1.125.0` に修正した
- **`tsconfig.json` に `types: ["node"]` を明示指定**: TypeScript 7.0.2 で TS2591 エラーが発生していたのを修正 (#684)

## [1.27.0] - 2026-07-19

### Added

- Add `second` syntax highlighting in sync with timeline-dsl v1.27.0

### Changed

- Sync extension version with timeline-dsl v1.27.0 release

## [1.26.0] - 2026-07-15

### Changed

- Sync extension version with timeline-dsl v1.26.0 release

## [1.25.0] - 2026-07-13

### Changed

- Sync extension version with timeline-dsl v1.25.0 release

## [1.24.0] - 2026-07-05

### Changed

- Sync extension version with timeline-dsl v1.24.0 release

## [1.23.0] - 2026-07-03

### Changed

- Sync extension version with timeline-dsl v1.23.0 release

## [1.22.0] - 2026-06-26

### Changed

- Sync extension version with timeline-dsl v1.22.0 release

## [1.21.0] - 2026-06-24

### Changed

- Sync extension version with timeline-dsl v1.21.0 release

## [1.20.0] - 2026-06-22

### Changed

- Sync extension version with timeline-dsl v1.20.0 release

## [1.19.0] - 2026-06-17

### Added

- LSP クライアント統合 (#388 / #470): `tdsl lsp` を spawn して VS Code に LanguageClient 接続
  - 診断（エラー・警告）、補完、hover、定義ジャンプ、コードアクション、ドキュメントシンボル、参照検索、リネーム、フォーマットが VS Code 上で動作する
  - PATH 優先 + `timelineDsl.serverPath` 設定でバイナリの上書き解決が可能
  - バイナリ解決に失敗した場合にインストール手順を案内するエラー通知を表示する

## [1.18.0] - 2026-06-16

### Changed

- Sync extension version with timeline-dsl v1.18.0 release

## [1.17.0] - 2026-06-10

### Changed

- Sync extension version with timeline-dsl v1.17.0 release

## [1.16.0] - 2026-06-07

### Changed

- Sync extension version with timeline-dsl v1.16.0 release

## [1.15.0] - 2026-06-03

### Changed

- Sync extension version with timeline-dsl v1.15.0 release

## [1.14.0] - 2026-06-02

### Changed

- Sync extension version with timeline-dsl v1.14.0 release

## [1.13.0] - 2026-05-30

### Changed

- Sync extension version with timeline-dsl v1.13.0 release

## [1.12.0] - 2026-05-27

### Changed

- Sync extension version with timeline-dsl v1.12.0 release

## [1.11.0] - 2026-05-24

### Changed

- Sync extension version with timeline-dsl v1.11.0 release

## [1.10.1] - 2026-05-23

### Changed

- Sync extension version with timeline-dsl v1.10.1 release

## [1.10.0] - 2026-05-20

### Added

- Snippets for day-precision (`YYYY-MM-DD`) and month-precision (`YYYY-MM`) literals ([#259](https://github.com/keroway/timeline-dsl/issues/259))
  - `span-day`, `span-month`, `event-day`, `event_range`, `tl-day`
- `event_range` snippet (previously missing)

### Notes

- Syntax highlighting for date literals (`YYYY-MM-DD` / `YYYY-MM`) is already supported via the `number` pattern in `tdsl.tmLanguage.json` since the v1.9.0 month/day precision release ([#243](https://github.com/keroway/timeline-dsl/issues/243))
- Sync extension version with timeline-dsl v1.10.0 release

## [1.5.0] - 2026-05-13

### Added

- Sync extension version with timeline-dsl v1.5.0 release
- Add VS Code snippets for `timeline`, `lane`, and `span` blocks

## [1.2.2] - 2026-05-06

### Changed

- Add extension README with feature description, example, and links

## [1.2.1] - 2026-05-06

### Changed

- Update GitHub Actions workflow to Node.js 24 / setup-node@v5

## [1.2.0] - 2026-05-06

### Added

- Initial release on VS Code Marketplace
- Syntax highlighting for Timeline DSL (`.tdsl`) files
- Highlights: keywords, strings, comments, Wikidata IDs, claim/label expressions, numeric literals
