# エラーコードカタログ

`tdsl check` / `tdsl build` / `tdsl lint` が出力する診断メッセージの一覧です。
各エラーの原因と修正方法を記載しています。

---

## パースエラー（tdsl-parser）

ファイルの構文解析中に発生するエラーです。`.tdsl` ファイルの記法が誤っている場合に報告されます。

**補足（機械可読な `code` 未提供）**: E001〜E010 は本カタログ上の分類番号であり、
`ParseError` は `code()` を実装していません。そのため `tdsl check --format json` の
`code` フィールドには現れません（意味エラーの E101 系のように
`crates/tdsl-core/src/error.rs` の `code()` を経由する仕組みが `tdsl-parser` 側には
無いため）。機械的に判別したい場合はメッセージ文字列で照合してください。

### E001: 構文エラー

**メッセージ**: `Syntax error: ...`

**原因**: DSLの文法に違反した記述があります。トークンの欠落、括弧の不一致、未知のキーワードなどが該当します。

**修正方法**: `tdsl check` / `tdsl build` はエラー行とその下にキャレット（`^`）でエラー箇所を強調表示します。表示位置を確認し、その記述を `docs/dsl-spec.md` の文法仕様と照合してください。

**表示例（v1.14.0 以降: miette キャレット表示）**

before（v1.13.0 以前）:

```
Error: Syntax error:  --> 1:1
  |
1 | xyzzy "bad" {
  | ^---
  |
  = expected file
```

after（v1.14.0 以降）:

```
tdsl::parse_error

  × 構文エラー: expected EOI, timeline_block, lane_decl, ...
   ╭─[myfile.tdsl:1:1]
 1 │ xyzzy "bad" {
   · ┬
   · ╰── ここに問題があります
 2 │   title "T";
   ╰────
  help: DSL 仕様書 docs/dsl-spec.md を確認してください
```

```
// 誤り例
span dynasty { ... }   // laneキーワードより前にlane参照を置けない

// 正しい例
lane "王朝" as dynasty { kind custom; order 1; }
span dynasty -206..-9 "秦" {};
```

---

### E002: 整数変換エラー

**メッセージ**: `Invalid integer at {location}: {value}`

**原因**: 年数として解釈できない値が記述されています。`map` ブロックの claim offset（`claim(P571).year+30` の `+30`）が **i32 の範囲（-2147483648 〜 2147483647）を超えている**場合も同じエラーになります。

**修正方法**: 年数は整数で記述してください。紀元前は負数（例: `-206`）で表します。小数・文字列は使用できません。claim offset は i32 に収まる値にしてください。

```tdsl
// 誤り（i32 を超える）
map wd.dynasty to span {
    lane han;
    start claim(P571).year+99999999999;
}

// 正しい
map wd.dynasty to span {
    lane han;
    start claim(P571).year+30;
}
```

**補足（v1.29.0 以降）**: claim offset のパース失敗は以前 `.ok()` で握りつぶされ、**offset だけが黙って消えて**いました（年シフトが無かったことになるが、エラーも警告も出ない）。あわせて、`.year-30` のような**負の offset が accessor に飲み込まれて消える**問題も直しています（accessor の字句が `-` を含んでいたため）。

```
// 誤り
span dynasty 200bc..0 "秦" {};

// 正しい
span dynasty -206..-9 "秦" {};
```

---

### E003: 不明な再インポートポリシー

**メッセージ**: `Unknown re-import policy: {value}`

**原因**: `import` ブロックの `policy` に指定したポリシー名が不正です。

**修正方法**: 使用できるポリシーは以下の3つです。

| 値 | 説明 |
|---|---|
| `merge_by_source` | ID 衝突をエラーとして扱う（デフォルト） |
| `overwrite_imported` | 既存のインポート済み項目のみ上書き。手動定義との衝突はエラー |
| `keep_manual` | ID 衝突時はインポート側をスキップして既存項目を保持 |

---

### E004: 不明な map ターゲット型

**メッセージ**: `Unknown map target type '{value}' (expected one of: span, event, event_range)`

**原因**: `map <alias> to <target_type> { ... }` の `<target_type>` に `span` / `event` / `event_range` 以外の値が指定されています。

**修正方法**: `<target_type>` は `span`・`event`・`event_range` のいずれかを指定してください（`to` の直後に置きます）。

```tdsl
// 誤り（timeline は target_type として無効）
map wd.han_dynasty to timeline {
    lane han;
}

// 正しい
map wd.han_dynasty to span {
    lane han;
    start claim(P571).year;
    end claim(P576).year;
}
```

> `target_type` ごとの生成アイテム種別・必須プロパティは [dsl-spec の map セクション](./dsl-spec.md#map) を参照してください。

---

### E005: 予期しないルール

**メッセージ**: `Unexpected rule {rule} at {location}`

**原因**: パーサ内部でAST変換中に予期しない構文ルールが検出されました。通常は発生しません。

**修正方法**: `.tdsl` ファイルを単純化して再現箇所を特定し、[Issue](https://github.com/keroway/timeline-dsl/issues) に報告してください。

---

### E006: 不正な月/日

**メッセージ**: `Invalid month at {location}: {value} (expected 1-12)` / `Invalid day at {location}: {value} (expected 1-31)`

**原因**: 時刻リテラル（`YYYY-MM-DD` / `YYYY-MM-DDTHH:MM[:SS][±HH:MM]`）の月が 1〜12、または日が 1〜31 の範囲外です。

**修正方法**: 月は 1〜12、日は 1〜31 の範囲で指定してください。カレンダーの対応日数チェック（うるう年等）は行わず、単純な範囲チェックのみです。

```
// 誤り
 event a 2024-13-01 "E" {};

// 正しい
event a 2024-12-01 "E" {};
```

---

### E007: 不正な秒

**メッセージ**: `Invalid second at {location}: {value} (expected 0-59)`

**原因**: 時刻リテラルの秒部分（`HH:MM:SS`の`SS`）が 0〜59 の範囲外です（ADR 0003 D4）。うるう秒（leap second）はサポートしていないため `60` は常に拒否されます。

**修正方法**: 秒は 0〜59 の範囲で指定してください。

```
// 誤り
event a 2024-01-01T10:00:60 "E" {};

// 正しい
event a 2024-01-01T10:00:59 "E" {};
```

---

### E008: 不正な UTC オフセット

**メッセージ**: `Invalid UTC offset at {location}: {value} (expected Z or -14:00 through +14:00)`

**原因**: 時刻リテラルのオフセット部分（`Z` または `±HH:MM`）が不正です（ADR 0003 D4）。具体的には以下のいずれかです：

- 許容範囲 `-14:00`〜`+14:00`（実在する UTC オフセットの範囲）を超えている（例: `+25:00`）
- 書式不正（例: `+09:3`, `+9:00`）

**修正方法**: `Z`（UTC）または `[+-]HH:MM` 形式（例: `+09:00`, `-05:00`, `+05:45`）で、`-14:00`〜`+14:00` の範囲内で指定してください。silent fallback（クランプや無視）は行わず、常にパースエラーとして拒否されます。

```
// 誤り（範囲外）
event a 2024-01-01T10:00+15:00 "E" {};

// 誤り（書式不正）
event a 2024-01-01T10:00+9:00 "E" {};

// 正しい
event a 2024-01-01T10:00+09:00 "E" {};
event a 2024-01-01T10:00Z "E" {};
```

---

### E009: 不明な claim accessor

**メッセージ**: `Unknown claim accessor '{value}' (expected one of: year, month, day, hour, minute, second)`

**原因**: `map` ブロックの `claim(...)` に続く accessor が、有効な 6 つのいずれでもありません。典型的には `.year` の打ち間違いです。

**修正方法**: `year` / `month` / `day` / `hour` / `minute` / `second` のいずれかを指定してください。

```tdsl
// 誤り（"year" の typo）
map wd.dynasty to span {
    lane han;
    start claim(P571).yaer;
}

// 正しい
map wd.dynasty to span {
    lane han;
    start claim(P571).year;
}
```

**なぜエラーにするか（v1.29.0 以降）**: 以前は文法が任意の識別子を受理し、未知の accessor は lowering が黙って解決失敗にしていました。その結果 typo はパースを通り、「required `start`/`end` could not be resolved」という**原因を誤誘導する汎用 warning** とともにアイテムが生成されないだけでした。打ち間違いは打ち間違いとして、その位置を指して報告します。

### E010: target_type が使わない map プロパティ

**メッセージ**: `Property '{name}' is not used by map target type '{target_type}' at {location} ('{target_type}' takes {expected})`

**原因**: `map` / `template` に、その `target_type` が読まない時間プロパティが書かれています。`span` / `event_range` は `start` / `end` だけを、`event` は `time` だけを読みます。

**修正方法**: 使われないプロパティを削除するか、`target_type` を意図した種別に直してください。

```tdsl
// 誤り（event は end を読まない）
map wd.battle to event {
    lane events;
    time claim(P580).year;
    end claim(P582).year;
}

// 正しい（期間を表したいなら event_range）
map wd.battle to event_range {
    lane events;
    start claim(P580).year;
    end claim(P582).year;
}
```

**なぜエラーにするか**: 以前は文法が `target_type` に関係なく受理し、lowering が読まない側を黙って捨てていました。上の誤りの例は点イベントになり、エラーも警告も出ませんでした（#1099）。

---

## 意味エラー（tdsl-core: lowering）

AST→IR変換（lowering）フェーズで発生するエラーです。構文は正しくても意味的に矛盾がある場合に報告されます。

**表示（v1.29.0 以降: miette キャレット表示）**

`tdsl check` / `tdsl build` は、構文エラー（E001）と同じくエラー箇所をキャレットで指します。以前はメッセージ文字列だけで、大きいファイルでは該当行を自分で探す必要がありました。

```text
Error: tdsl::lowering_error

  × Unknown lane reference: 'nosuchlane' — 利用可能なlane: l
    ╭─[timeline.tdsl:14:1]
 13 │
 14 │ event nosuchlane 2005 "unknown lane" { id "e1"; };
    · ─────────────────────────┬────────────────────────
    ·                          ╰── ここに問題があります
 15 │
    ╰────
  help: エラーカタログ docs/error-catalog.md を確認してください
```

**位置を特定できないエラーはスニペットを出しません。** `E104: timelineブロックなし` のようにファイル全体に対するエラーは、指すべき statement が存在しないため、メッセージと help だけを表示します（位置不明を先頭行と偽らないため）。

### E101: 未定義のlane参照

**メッセージ**: `Unknown lane reference: {id}`

**原因**: `span` / `event` / `event_range` で参照しているlane IDが、`lane` 宣言で定義されていません。

**修正方法**: lane宣言の `as` エイリアスと、アイテムのlane参照が一致しているか確認してください。

**検出タイミング**: Wikidata フェッチ（`import` ブロックの解決）より前の lowering Pass 2 で検出されます。`--offline` フラグ不要でネットワーク接触前にエラーが報告されます。

```
// 誤り（"dynasty" が未定義）
span dynasty -206..-9 "秦" {};

// 正しい
lane "王朝" as dynasty { kind custom; order 1; }
span dynasty -206..-9 "秦" {};
```

---

### E102: laneエイリアスの重複

**メッセージ**: `Duplicate lane alias: {id}`

**原因**: 同じ `as` エイリアスを持つ `lane` 宣言が複数あります。

**修正方法**: 各laneに一意のエイリアスを付けてください。

---

### E103: アイテムIDの重複

**メッセージ**: `Duplicate item id: {id}`

**原因**: 同じ `id` を持つアイテムが複数定義されています。

**修正方法**: `id` はファイル内で一意にしてください。

```
// 誤り（id "qin" が重複）
span dynasty -206..-9 "秦" { id "qin"; };
span dynasty -206..-9 "秦（再掲）" { id "qin"; };

// 正しい
span dynasty -206..-9 "秦" { id "qin"; };
span dynasty -206..-9 "秦（再掲）" { id "qin_2"; };
```

---

### E104: timelineブロックなし

**メッセージ**: `No timeline block found`

**原因**: ファイルに `timeline` ブロックがありません。

**修正方法**: ファイルの先頭に `timeline` ブロックを追加してください。

```tdsl
// 誤り（timeline に名前が無く、`:` を使い `;` も無い）
timeline {
  title: "私の年表"
  unit: year
  range: -500..2000
}

// 正しい
timeline "私の年表" {
  title "私の年表";
  unit year;
  range -500..2000;
}
```

---

### E105: timeline ブロックの重複

**メッセージ**: `Multiple timeline blocks found`

**原因**: `timeline` ブロックが2つ以上あります。

**修正方法**: `timeline` ブロックはファイルに1つだけ記述してください。

---

### E106: 未解決のimport参照

**メッセージ**: `Unresolved import reference: {key}`

**原因**: `map` ブロック内で参照している `wd.key` が、対応する `import` ブロックで定義されていません。

**修正方法**: `import` ブロックのエイリアス名と `map` の参照名が一致しているか確認してください。

```
// 誤り（import のエイリアスが "emperors" なのに "emperor" を参照）
import wikidata as wd { entity Q7209 as emperors; }
map wd.emperor { ... }   // "emperor" は未定義

// 正しい
map wd.emperors { ... }
```

---

### E107: 未解決のエンティティキー

**メッセージ**: `Unresolved entity key: {key}`

**原因**: `map` ブロック内で参照しているエンティティキーが、Wikidataから取得した結果に存在しません。

**修正方法**: `tdsl fetch {QID}` でエンティティの内容を確認し、存在するプロパティを使用してください。

---

### E108: map / applyが参照するlaneが未定義

**メッセージ**: `Map references unknown lane: {id}` / `Apply references unknown lane: {id}`（`apply` は `tdsl check` などの静的検出の場合）

**原因**: `map` ブロックの `lane`、または `apply` の実効 lane（`apply` 側で指定があればそれ、無ければ `template` の `lane`）に指定したlane IDが定義されていません。`apply` で上書きされる `template` の `lane` は指摘しません。

**検出タイミング**: `tdsl check` と LSP では Wikidata を取得せずに AST だけで検出します。`tdsl build --offline` では警告として出力します。

**修正方法**: E101と同様にlane宣言を追加するか、正しいlane IDを指定してください。

---

### E109: テンプレートエイリアスの重複

**メッセージ**: `Duplicate template alias: {id}`

**原因**: 同じエイリアスの `template` 宣言が複数あります。

---

### E110: 未定義のテンプレート参照

**メッセージ**: `Unknown template reference: {id}`

**原因**: `apply` で参照しているテンプレートが定義されていません。

---

### E111: 不正なアイテム link URL

**メッセージ**: `Invalid item link URL: {url} (expected http:// or https:// URL)`

**原因**: `link` オプションに `http://` / `https://` 以外の URL（例: `javascript:`、`data:`、相対 URL）が指定されています。

**修正方法**: 参照URLは絶対 URL で、スキームを `http://` または `https://` にしてください。

---

### E112: 不正なアイテム color 値

**メッセージ**: `Invalid item color value: {value}`

**原因**: `color` オプションに安全な色値として扱えない文字列が指定されています。

**修正方法**: hex 色（`#RGB`, `#RGBA`, `#RRGGBB`, `#RRGGBBAA`）または単純な CSS 色キーワードを指定してください。

---

### E113: UTCオフセット付き値となし値の比較

**メッセージ**: `Cannot compare a UTC-offset time value with a value that has no offset (author must make both sides consistent): {0} vs {1}`

**原因**: 同一の比較コンテキスト（例: 同一 `span`/`event_range` の `start..end`、同一 lane 内の並べ換え等）で、オフセット付きの時刻値（`DateTimeOffset` / `DateTimeSecondOffset`）とオフセットなしの時刻値（`Year`〜`DateTimeSecond`）を直接比較しようとしました（ADR 0003 D2）。

オフセットなしの値は「タイムゾーン不明」ではなく「タイムゾーンという概念を持たない裸の暦時刻」として扱われるため、暗黙に UTC とみなして正規化比較することはしません（CLAUDE.md「No silent fallback」原則）。Wikidata インポートは常にオフセットなし（`DateTime` / `DateTimeSecond`）で格納されるため、静的データにオフセットを付けた場合は Wikidata データと同一比較コンテキストで混在させるとこのエラーになり得ます（意図した挙動）。

**修正方法**: 同一比較コンテキスト内の値は、全てにオフセットを付与するか、全てからオフセットを取り除くかで統一してください。Wikidata インポートと静的定義を同一 `span`/`event_range` で混在させたい場合は、静的側のオフセットを削除することでどちらもオフセットなしに揃えてください（docs/migration-second-precision.md の「Wikidataと静的offset付きデータの混在」節を参照）。

```
// 誤り（オフセット付きとなしが同一 span に混在）
span a 2024-01-01T10:00:00+09:00..2024-01-02T10:00 "S" {};

// 正しい（両方にオフセットを付与）
span a 2024-01-01T10:00:00+09:00..2024-01-02T10:00+09:00 "S" {};

// 正しい（両方からオフセットを除く）
span a 2024-01-01T10:00:00..2024-01-02T10:00 "S" {};
```

---

### E114: field_priority でのアイテム種別不一致

**メッセージ**: `Item id {id} has conflicting types under policy field_priority: existing is {existing}, incoming is {incoming} (field-level merge is only defined between items of the same type)`

（実際の出力では `{id}` / `{existing}` / `{incoming}` はバッククォートで囲まれます）

**原因**: `policy field_priority` の下で ID が衝突したアイテムの**種別が食い違って**います
（例: 手書きの `event` と Wikidata インポートの `span`）。
フィールド単位のマージは同じ種別どうしでのみ定義されます。

**修正方法**: どちらかの `id` を変えるか、種別を揃えてください。
手動定義を常に優先してよい場合は `policy keep_manual` を使います。

**`policy overwrite_imported` はこの状況では使えません。** 同ポリシーが置換するのは
**既存アイテムもインポート由来である場合だけ**で、既存が手動定義なら
`E103: アイテムIDの重複` になります（`crates/tdsl-core/src/lower/context.rs` の
`ReimportPolicy::OverwriteImported` 分岐）。E114 が問題になるのは手書きと
インポートが衝突する場面なので、この案内は当てはまりません。

```
// 誤り（同じ id "x1" で種別が違う）
event lane 1950 "手書きのイベント" { id "x1"; };
// → Wikidata インポートが span として同じ id を生成するとエラー

// 正しい（id を分ける、または種別を揃える）
event lane 1950 "手書きのイベント" { id "x1_manual"; };
```

**補足**: このエラーは以前は発生せず、取り込み側が既存アイテムを**黙って丸ごと置換**していました。
`label manual` を指定していても手書きの内容が失われるため、明示エラーに変更されています。

---

### E115: import エイリアスの重複

**メッセージ**: `Duplicate import alias: {alias} (use \`import <QID> as <alias>\` to give each import block a distinct alias)`

**原因**: 同じエイリアスの `import` ブロックが 2 つ以上あります。`as` を省略した場合のエイリアスは **import の提供元名そのもの**（`import wikidata { ... }` なら `wikidata`）なので、`as` を省略した `import wikidata` ブロックを 2 つ書くと衝突します。

**修正方法**: `import wikidata as <alias>` で各ブロックに別々のエイリアスを付けるか、1 ブロックにまとめてください。

```tdsl
// 誤り（どちらも alias が "wikidata" になる）
import wikidata { entity Q7209 as han; }
import wikidata { entity Q8686 as tang; }

// 正しい（1 ブロックにまとめる）
import wikidata { entity Q7209 as han; entity Q8686 as tang; }
```

```tdsl
// 誤り（明示した alias が重複）
import wikidata as wd { entity Q7209 as han; }
import wikidata as wd { entity Q8686 as tang; }

// 正しい
import wikidata as han_src { entity Q7209 as han; }
import wikidata as tang_src { entity Q8686 as tang; }
```

**補足（v1.29.0 以降）**: 以前は 2 つ目の import ブロックが 1 つ目のエンティティ群を**黙って置換**していました。lane（E102）・template（E109）は同条件をエラーにしており、import だけが silent fallback になっていたのを揃えたものです。

---

### E120: import ブロック内の参照名の重複

**メッセージ**: `Duplicate reference name in import '{import}': '{name}' (\`{import}.{name}\` would be ambiguous; give each entity/query a distinct \`as\` alias)`

**原因**: 1 つの `import` ブロックの中で、同じ参照名が別々の対象を指しています。参照名は `as` で付けた alias、または省略時の自動名です（`entity` は小文字の QID、`query` は `query_0` から順の連番）。`query` の結果も小文字の QID で参照できるため、その QID と同じ alias を別の `entity` や `query` に付けた場合も衝突します。

**修正方法**: 衝突している `entity` / `query` に別々の alias を付けてください。

```tdsl
// 誤り（wd.x がどちらか決まらない）
import wikidata as wd { entity Q7209 as x; entity Q9903 as x; }

// 正しい
import wikidata as wd { entity Q7209 as han; entity Q9903 as ming; }
```

別の `import` ブロックどうしで同じ名前を使うのはエラーになりません。同じ QID を `entity`（alias 省略）と `query` の両方で取り込むのも、同じ対象を指すためエラーになりません。

**補足**: 以前は後の宣言で黙って上書きされるか、`entity` が `query` より優先され、`map` の参照先が変わっていました。

---

### E119: 未対応または未知の calendar

**メッセージ**: `Unsupported calendar: julian (only proleptic_gregorian is supported; julian calendar dates are not implemented)` / `Unsupported calendar: {value} (unknown calendar; supported: proleptic_gregorian)`

**原因**: `timeline` の `calendar` に、日付計算が対応していない暦法、または誤字が指定されています。日付の計算は常にプロレプティック・グレゴリオ暦で行われるため、以前は `julian` や誤字も黙って受理され、`proleptic_gregorian` と同一の結果になっていました（#953）。`julian` は意図的に未実装（誤字ではなく未対応）です。

**修正方法**: `calendar proleptic_gregorian;` にするか、`calendar` の行を省略してください（省略時は `proleptic_gregorian`）。

```tdsl
// 誤り
timeline "T" { title "T"; unit year; range 0..100; calendar julian; }
// 正しい
timeline "T" { title "T"; unit year; range 0..100; calendar proleptic_gregorian; }
```

---

### E116: mapが参照する未宣言import alias（offline静的検出）

**メッセージ**: `Map references undeclared import alias: {alias}`

**原因**: `map <alias>.<key>` の `alias` に対応する `import ... as <alias>` ブロックが宣言されていません。E106（未解決のimport参照）と同種のミスですが、Wikidata取得（lowering Pass 3/4）を経由せず、AST だけで判定できるため `tdsl check` / `tdsl build --offline`（Pass 3/4 が走らない経路）でも検出されます。

**修正方法**: `import` ブロックのエイリアス名と `map` の参照名が一致しているか確認してください。

---

### E117: applyが参照する未宣言import alias（offline静的検出）

**メッセージ**: `Apply references undeclared import alias: {alias}`

**原因**: `apply <template> to <import>` の `<import>` に対応する `import ... as <alias>` ブロックが宣言されていません。E116 と同様、offline でも検出されます。

---

### E118: applyが参照する未宣言テンプレート（offline静的検出）

**メッセージ**: `Apply references undeclared template: {name}`

**原因**: `apply <template> to <import>` の `<template>` に対応する `template ... as <alias>` ブロックが宣言されていません。E110（未定義のテンプレート参照）と同種のミスですが、offline でも検出されます。

---

## バリデーション警告（tdsl-core: validate）

IR生成後の整合性チェックで発生する警告です。ビルドは続行されますが、出力が意図と異なる可能性があります。

### W201: アイテムが未定義laneを参照

**メッセージ**: `Item references unknown lane: {lane}`

**原因**: バリデーション段階でlaneが見つかりません（通常はloweringで検出されます）。

---

### W202: spanの開始が終了より後

**メッセージ**: `Span "{id}" has start ({start}) > end ({end})`

**原因**: `span` の開始年が終了年より大きい値になっています。

**修正方法**: `start..end` の順に記述してください。`tdsl lint --fix` で自動修正できます。

```
// 誤り
span dynasty 9..-206 "秦" {};

// 正しい
span dynasty -206..9 "秦" {};
```

---

### W203: timelineのrangeが不正

**メッセージ**: `Timeline range is invalid: {start}..{end}`

**原因**: `timeline` ブロックの `range` で開始が終了以上になっています。

**修正方法**: `range: start..end` の形式で `start < end` となるよう修正してください。

---

### W204: laneのkindが未知の値

**メッセージ**: `Lane "{id}" uses unknown kind: {kind} (known kinds: {known}; use custom for user-defined categories)`

**原因**: `lane` の `kind` が既知値（`custom` / `dynasty` / `person` / `country` / `event`）のいずれにも一致しません。`kind` は自由分類の意図を持つためエラーにはしません。

**修正方法**: タイプミスでなければ無視して構いません。独自分類であることを明示したい場合は `kind custom;` を使ってください。

---

### W205: Eventが timeline.range 外

**メッセージ**: `Event "{id}" at {time} is outside timeline.range and will not be rendered`

**原因**: `event` の時刻が `timeline.range` の外にあります。Renderer は範囲外の Event を描画しません（以前は警告なしで無言 drop されていました）。

**修正方法**: `timeline.range` を拡大するか、意図的に表示範囲を絞っている場合は警告を無視して構いません。

---

### W206: Span / EventRange が timeline.range に完全に含まれない

**メッセージ**: `{Span|EventRange} "{id}" is entirely outside timeline.range and will not be rendered`

**原因**: `span` / `event_range` の期間が `timeline.range` と一切重なっていません。

**修正方法**: `timeline.range` を拡大するか、アイテムの日付を見直してください。

---

### W207: Span / EventRange が timeline.range を一部はみ出し（clipped）

**メッセージ**: `{Span|EventRange} "{id}" is partially outside timeline.range and will be clipped`

**原因**: `span` / `event_range` の一部のみが `timeline.range` 外にはみ出しています。意図的な表示範囲の絞り込みであれば無視して構いません。

**修正方法**: 意図した上であれば対応不要。タイプミスであれば `timeline.range` またはアイテムの日付を修正してください。

---

## Lowering 警告（tdsl-core: map / apply）

`map` / `apply` で宣言した Wikidata エンティティが、必須フィールドを解決できず
アイテムを 1 件も生成しなかった場合の警告です。エラーではないためビルドは続行
しますが、「インポートしたのに何も出力されない」サイレントな取りこぼしを検知
するために報告されます（CLAUDE.md「No silent fallback」原則）。`tdsl build` /
`tdsl check` が `Warning:` として stderr に出力します。

### W208: アイテムの時刻でオフセット付き値となし値が混在

**メッセージ**: `{Span|EventRange|Event} "{id}" mixes a UTC-offset time value with a value that has no offset; cannot determine start/end order (ADR 0003 D2, make both sides consistent)`

**原因**: 1 つのアイテムの中で、UTC オフセット付きの時刻とオフセットなしの時刻が混ざっています。オフセットなしをどのタイムゾーンとみなすかは決まっていない（暗黙に UTC とはみなさない）ため、前後関係や範囲内かどうかを判定できません。

**修正方法**: 両方にオフセットを付けるか、両方から外して表記を揃えてください。lowering 側の同種エラーは E113 です。

---

### W209: timeline.range でオフセット付き値となし値が混在

**メッセージ**: `Timeline range mixes a UTC-offset time value with a value that has no offset; cannot determine range coherence (ADR 0003 D2, make both sides consistent)`

**原因**: `timeline` の `range` の始点と終点で、UTC オフセットの有無が食い違っています。

**修正方法**: W208 と同じく、両端の表記を揃えてください。

---

### W210: マッピング対象が必須フィールド未解決でアイテム未生成

**メッセージ**:

- `Mapped entity {id} produced no item: required`lane`is unresolved/empty`
- `Mapped entity {id} produced no item: required`label`could not be resolved`
- `Mapped entity {id} produced no item: required`label`resolved to an empty string`
- `Mapped entity {id} produced no`span`:`start`/`end`could not be resolved`
- `Mapped entity {id} produced no`event`:`time`could not be resolved`
- `Mapped entity {id} produced no`event_range`:`start`/`end`could not be resolved`

`expand` 使用時は `{id}` に `(プロパティ#インデックス)` が付与され、どの
statement が解決できなかったかを示します（例: `Q7209 (P39#2)`）。

**原因**: 指定した `claim(...)` がエンティティに存在しない、対象言語の `label`
が無い、`lane` プロパティが未指定、などにより必須値が `None` になっています。
`label` については 2 パターンが区別されます（#826）:

- `could not be resolved` -- 指定した `label@xx ?? ...` のどの言語コードでも
  エンティティにラベル自体が存在しない（`label_with_fallback` が `None`）。
- `resolved to an empty string` -- 指定した言語のラベルは存在するが、その値が
  空文字列だった（`label_with_fallback` が `Some("")`）。

いずれの場合も item はスキップされる後方互換の挙動は変わりません
（メッセージ文言のみで区別します）。

**修正方法**: マッピング式（`claim(P...).year` 等）のプロパティ番号を確認し、
`??` でフォールバックを与えるか、`label@en` 等の取得言語を追加してください。
対象エンティティが本当にその情報を持たない場合は `map` 対象から除外します。

**補足（機械可読な `code` 未提供）**: W201〜W209 / W211 は `ValidationDiagnostic` /
`LoweringError::code()` を経由して `tdsl check --format json` の `code: "W2xx"` として
取得できますが（#748）、**W210 だけは例外です**。W210 の警告文は
`crates/tdsl-core/src/lower/mapping.rs` が `code` を持たない素の `String` として
`lower_warnings` に積むだけで、これを JSON 化しているのは `check.rs` のみです。
一方 `check` は常にオフライン（Pass 1/2 のみ）で動き、`map` を適用する Pass 4
（`mapping.rs`）を実行しないため、W210 の警告文自体が `check` 経路に流れてきません。
`build` はオンラインで Pass 4 を通るため W210 を出力できますが、`build` に
`--format json` 診断出力が無く `Warning: ...` として stderr に出すだけです。
つまり現状、W210 を `code: "W210"` として機械的に取得する手段はありません。CI で
W210 だけを許可リストに載せたい場合は、この stderr のメッセージ文字列（`Mapped
entity ... produced no ...`）を照合するしかありません（#840）。

### W211: offline lowering で import / map / apply が未解決

**メッセージ**: `{N} import block(s) and {M} map block(s) were not resolved (offline lowering); run 'tdsl build' without --offline to fetch Wikidata and validate imported items`

**原因**: `tdsl check`（および `tdsl build --offline`）は lowering の Pass 1/2 のみを実行し、**import 解決（Pass 3）と map 適用（Pass 4）を行いません**。そのため `import` / `map` / `apply` ブロックから生成されるはずのアイテムは 0 件になります。

**修正方法**: エラーではありません。Wikidata 由来のアイテムまで検証したい場合は `--offline` を付けずに `tdsl build` を実行してください。

```tdsl
// 正しい（この書き方自体に問題は無い。offline では item が生成されないだけ）
timeline "T" { title "T"; unit year; range 0..3000; }
lane "L" as l { kind custom; order 1; }
import wikidata as wd { entity Q7209 as han; }
map wd.han to span { lane l; start claim(P571).year; end claim(P576).year; }
```

**補足（v1.29.0 以降）**: 以前はこの状況で警告が一切出ず、`OK: 1 lanes, 0 items` と表示して exit 0 していました。「アイテムが 0 件なのは書き方が悪いのか offline だからなのか」を利用者が区別できず、LSP が同じ状況を Information 診断で出していたため **CLI が LSP より寛容**という逆転が起きていました。完了行にも `(N block(s) unresolved: ...)` を付けています。

### W212: lane ID が識別子として無効

**メッセージ**: `Lane "{id}" has an id that is not a valid identifier (must start with an ASCII letter or '_' and contain only ASCII letters, digits, '_' or '-'); it cannot be referenced from DSL and 'tdsl decompile' output will not parse`

**原因**: JSON IR の lane `id` が DSL の `ident` 文法（先頭は ASCII 英字か `_`、以降は英数字・`_`・`-`）を満たしていません。`123` のような ID は DSL から参照できず、`tdsl decompile` が出力する `as 123` も構文エラーになります。DSL から `tdsl build` した IR では、alias 省略時の自動 ID が `lane_<slug>` になる（#950）ため通常は発生せず、過去に生成された IR JSON や手書き・外部生成の IR で起こります。

**修正方法**: IR の lane `id`（と、それを参照するアイテムの `lane`）を、先頭が英字か `_` の ID に直してください。`tdsl decompile` は IR を検証せずに変換するため、このコードは stderr の `Warning:` として表示されます。

```tdsl
// 正しい（alias を明示すれば数字だけのラベルでも有効な ID にできる）
timeline "T" { title "T"; unit year; range 0..100; }
lane "123" as lane_123 { kind custom; order 1; }
```

---

### W213: timeline.range の省略

**メッセージ**: `timeline.range is omitted; the default range 0..2000 is used and items outside it are not rendered in full`

**原因**: `timeline` ブロックに `range` がありません。表示範囲は `0..2000` になり、範囲外の項目は描画されないか、端で切られます（該当する項目には W205〜W207 も出ます）。

**修正方法**: 項目を含む `range` を指定してください。

```tdsl
// 正しい（紀元前や 2001 年以降の項目も範囲に含める）
timeline "T" { title "T"; unit year; range -500..2030; }
```

---

### W214: 未対応の import 提供元名

**メッセージ**: `unknown import source name: {name} (only 'wikidata' is supported; it is fetched from Wikidata anyway)`

**原因**: `import` の直後の提供元名が `wikidata` ではありません。対応する提供元は Wikidata だけで、別の名前を書いても Wikidata から取得します。`wikidta` のような綴り誤りが主な原因です。

**修正方法**: 提供元名を `wikidata` にしてください。別名を付けたい場合は `as` を使います。`as` を省略した import では提供元名が `map` / `apply` の参照名にもなるため、提供元名だけを直すと既存の参照が未解決（E116 / E117）になります。`import wikidata as wikidta` として参照名を保つか、参照も `wikidata` に変えてください。

```tdsl
// 正しい
import wikidata as wd { entity Q7209 as han; }
```

---

### W215: 非対応の color_map の色

**メッセージ**: `color_map key '{key}' has an unsupported color '{color}'; it is ignored when rendering (use #RGB, #RGBA, #RRGGBB, #RRGGBBAA or a simple color keyword)`

**原因**: `color_map` の値が、hex 色（3・4・6・8 桁）でも単純な CSS 色キーワードでもありません。桁数の打ち間違いや `rgb()` などの関数形式が該当します。描画ではその色を使いません。`tdsl lint` では同じ内容を `unsupported_color` として報告します。

**修正方法**: 対応する形式で指定してください。

```tdsl
// 正しい
timeline "T" { unit year; range 0..2000; color_map { war: "#cc0000"; } }
```

---

## Wikidataエラー（tdsl-wikidata）

Wikidata APIとの通信・データ解析で発生するエラーです。

**補足（機械可読な `code` 未提供）**: E301〜E307 も E001〜E010 と同様に本カタログ上の
分類番号であり、`WikidataError` は `code()` を実装していないため
`tdsl check --format json` の `code` フィールドには現れません。機械的に判別したい場合は
メッセージ文字列で照合してください。

### E301: HTTP通信エラー

**メッセージ**: `HTTP error: ...`

**原因**: Wikidata APIへのHTTPリクエストが失敗しました。ネットワーク障害・DNS解決失敗などが原因として考えられます。

**修正方法**: ネットワーク接続を確認してください。開発中は `--offline` フラグでWikidataアクセスをスキップできます。

```bash
tdsl build examples/china_with_import.tdsl --offline
```

---

### E302: 不正な入力

**メッセージ**: `Invalid input: {detail}`

**原因**: QIDやプロパティIDの形式が不正です。

**修正方法**: QIDは `Q123` 形式、プロパティIDは `P569` 形式で記述してください。

---

### E303: エンティティが見つからない

**メッセージ**: `Entity not found: {id}`

**原因**: 指定したQIDのエンティティがWikidataに存在しません。

**修正方法**: `tdsl fetch {QID}` またはWikidata（wikidata.org）でQIDを確認してください。

---

### E304: 時間値のパースエラー

**メッセージ**: `Failed to parse time value: {value}`

**原因**: WikidataのAPI応答に含まれる時間値を年数に変換できませんでした。

**修正方法**: `tdsl fetch {QID}` でそのエンティティのプロパティを確認し、時間値が存在するか確認してください。非常に古い年代（数万年前以前）は変換できない場合があります。

---

### E305: クレームが存在しない

**メッセージ**: `Missing claim {property} on entity {entity}`

**原因**: `map` ブロックで参照したプロパティ（`claim(P569).year` など）がエンティティに存在しません。

**修正方法**: `tdsl fetch {QID}` でエンティティの利用可能なプロパティを確認してください。

```bash
tdsl fetch Q7209 --lang ja
```

---

### E306: タイムアウト

**メッセージ**: `Wikidata API request timed out. Try running with the --offline flag.`

**原因**: Wikidata APIへのリクエストが時間内に完了しませんでした。

**修正方法**: しばらく待ってから再実行してください。開発中は `--offline` フラグを使用してください。

---

### E307: レート制限

**メッセージ**: `Wikidata API rate limit exceeded (HTTP 429). Please wait a moment and retry.`

**原因**: 短時間に大量のリクエストを送信したため、Wikidata APIにレート制限されました。

**修正方法**: 数分待ってから再実行してください。多数のエンティティをインポートする場合は、`--offline` でまず静的アイテムを確認し、最終確認時のみオンラインビルドをすることを推奨します。

---

## Lintコード（tdsl lint）

`tdsl lint` が検出する品質上の問題です。`--fix` で自動修正できるものには ✅ マークがあります。

### ERROR: unknown_lane — 未定義のlane参照

**メッセージ**: `unknown lane reference '{id}'`

**原因**: アイテムが存在しないlane IDを参照しています。

**修正方法**: E101と同様の対処をしてください。

---

### ERROR: empty_label — 空ラベル

**メッセージ**: `label must not be empty`

**原因**: アイテムのラベルが空文字列です。

**修正方法**: アイテムに意味のあるラベルを付けてください。

---

### ERROR: invalid_tags ✅ — 不正なタグ

**メッセージ**: `tags contain empty elements` / `tags contain duplicated elements` / `tags contain empty and duplicated elements`

**原因**: タグリストに空文字列または重複したタグが含まれています。

**修正方法**: `tdsl lint --fix` で自動修正されます。手動修正する場合は空タグ・重複タグを削除してください。

---

### ERROR: duplicate_id — IDの重複

**メッセージ**: `id '{id}' duplicates line {line}`

**原因**: 同じIDが複数のアイテムに使われています。

**修正方法**: E103と同様にIDをユニークにしてください。

---

### ERROR: start_gt_end ✅ — 開始・終了が逆転

**メッセージ**: `span range is reversed: {start}..{end}` / `event_range is reversed: {start}..{end}`

**原因**: 開始と終了が逆になっています。

順序判定は lowering / validate と同じ規則（ADR 0003 D2）で行います。**年月日だけでなく時分秒まで見て、UTC オフセット付きの値は UTC に正規化してから比較します**。したがって次のどちらも正しく扱われます。

```tdsl
// 正しい（UTC に直すと 2024-01-01T23:00Z .. 2024-01-02T01:00Z で正順。
// 暦の日付だけを見ると逆転して見えるが、これは逆転ではない）
span a 2024-01-02T08:00+09:00..2024-01-01T20:00-05:00 "S" { id "s1"; };
```

```tdsl
// 誤り（同一日内で時刻だけ逆転している。日付だけを見ると検出できない）
span a 2024-01-01T20:00..2024-01-01T08:00 "S" { id "s2"; };

// 正しい
span a 2024-01-01T08:00..2024-01-01T20:00 "S" { id "s2"; };
```

**修正方法**: `tdsl lint --fix` で自動修正されます（start と end を入れ替えます）。

---

### ERROR: mixed_offset_range — 片側だけ UTC オフセット付きで順序が決まらない

**メッセージ**: `span range mixes a UTC-offset time value with one that has no offset; start/end order cannot be determined (ADR 0003 D2, make both sides consistent): {start}..{end}`

**原因**: range の片側だけに UTC オフセットが付いています。オフセットなしの値をどのタイムゾーンとみなすかは決まっていないため（暗黙に UTC とはみなしません）、開始と終了の前後関係を判定できません。

**修正方法**: **`tdsl lint --fix` では直せません**（`fixable: false`）。順序が決まらないものを入れ替えても正しくはならないため、書き手が両側の表記を揃える必要があります。

```tdsl
// 誤り（片側だけ +09:00）
span a 2024-01-02T08:00+09:00..2024-01-01T20:00 "S" { id "s3"; };

// 正しい（両側にオフセットを付ける）
span a 2024-01-02T08:00+09:00..2024-01-01T20:00-05:00 "S" { id "s3"; };
```

同じ状況を `tdsl check`（validate）は `Span "..." mixes a UTC-offset time value with a value that has no offset` として報告します。

---

### WARN: missing_id ✅ — IDなし

**メッセージ**: `id is missing`

**原因**: アイテムに `id` プロパティが設定されていません。IDがないとWikidata連携（map ブロック）やプログラム的な参照ができません。

**修正方法**: `tdsl lint --fix` が `build` の自動 ID と同じ値（例: `event:a:2000-06-15`）を付けます。意味のあるIDを付けたい場合は手動で設定してください。同じ自動 ID になる項目が複数ある場合、2 件目以降には付けません（`build` も重複エラーになるため、手動で `id` を指定してください）。

```tdsl
span dynasty -206..-9 "秦" {
  id: qin
}
```

---

### WARN: unused_lane — 宣言されているが参照されていない lane

**メッセージ**: `lane \`{id}\` is declared but never referenced (it renders as an empty band)`

**原因**: `lane` を宣言したものの、`span` / `event` / `event_range` からも `map` / `template` / `apply` の `lane` プロパティからも参照されていません。この lane はアイテムが 1 つも乗らない**空帯**として描画され続けます。

典型的には `tdsl scaffold wikidata --lane-mode per-entity` で lane を大量生成したあと、対応する `map` を削った場合に出ます。

**修正方法**: 不要なら lane 宣言を削除し、必要なら参照を追加してください。

**`tdsl lint --fix` では自動修正しません**（`fixable: false`）。「これから item を足すために先に宣言した」ケースを機械的に壊さないためです。

```tdsl
// 誤り（orphan にアイテムが乗らない）
timeline "T" { title "T"; unit year; range 0..3000; }
lane "使う" as used { kind custom; order 1; }
lane "使わない" as orphan { kind custom; order 2; }
span used 2001..2005 "A" { id "a1"; };

// 正しい（使わない lane を削除する）
timeline "T" { title "T"; unit year; range 0..3000; }
lane "使う" as used { kind custom; order 1; }
span used 2001..2005 "A" { id "a1"; };
```

**`map` 経由の参照も数えます。** item を直接書かず import + map から生成するファイルでも偽陽性は出ません。

---

### WARN: invalid_calendar_date — 無効なカレンダー日付

**メッセージ**: `Invalid calendar date: YYYY-MM-DD`

**原因**: 日付、または日時（`2024-02-30T12:00` など。秒・UTC オフセット付きも含む）の日付部分が実在しません。典型的なケースとして以下があります。

- 2月30日・2月31日（2月は28日または29日まで）
- 4月・6月・9月・11月の31日（これらの月は30日まで）
- 閏年でない年の2月29日（例: `1900-02-29`、`2021-02-29`）

**修正方法**: 正しいカレンダー日付に修正してください。閏年は「4で割り切れる かつ（100で割り切れない または 400で割り切れる）」年です。`2000-02-29` は有効、`1900-02-29` は無効です。

```tdsl
// 誤り（2月は最大29日まで。2024年は閏年だが30日は存在しない）
event events 2024-02-30 "存在しない日付" {};

// 正しい
event events 2024-02-29 "2024年は閏年" {};
event events 2024-03-01 "3月1日" {};
```

**備考**: パーサは日付の値域（月は 1〜12、日は 1〜31）のみを検証します。カレンダー上の実在確認（うるう年判定・月末日確認）は lint の責務です。月精度のみの指定（例: `2024-02`）は検証対象外です。

---

## 関連ドキュメント

- [DSL仕様書](./dsl-spec.md) — 文法の詳細
- [チュートリアル](./tutorial.md) — 基本的な使い方
- [Wikidataプロパティ一覧](./dsl-spec.md#wikidata連携) — よく使うプロパティ
