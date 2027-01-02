# Timeline DSL Language Specification

## Overview

Timeline DSL (`.tdsl`) is a domain-specific language for declaratively describing timeline data. It uses a C-style brace + semicolon syntax, prioritizing readability and ease of Git diff management.

> For detailed design of month/day precision (`YYYY-MM` / `YYYY-MM-DD` format), see [spec-date-precision.md](spec-date-precision.md).

## Grammar (EBNF)

A keyword followed by an identifier or value must be separated from it by whitespace, a newline, or a comment. When the next character is a letter, digit, `_`, or `-` (`eventa`, `asa`, `unitday`, `order-1`), it is a syntax error. No separator is needed before quotes or punctuation (`title"T"`, `tags["t"]`).

```ebnf
<document>     ::= { <statement> }

<statement>    ::= <timeline>
                 | <lane>
                 | <group>
                 | <span>
                 | <event>
                 | <event_range>
                 | <import_block>
                 | <map_block>
                 | <template_block>
                 | <apply_block>

<timeline>     ::= "timeline" <string> "{" { <timeline_setting> } "}"
<timeline_setting>
               ::= "title" <string> ";"
                 | "unit" <identifier> ";"
                 | "range" <time_value> ".." <time_value> ";"
                 | "calendar" <identifier> ";"
                 | "color_map" "{" { <identifier> ":" <string> ";" } "}"

<lane>         ::= "lane" <string> ["as" <identifier>] "{" { <lane_prop> } "}"
<lane_prop>    ::= "kind" <identifier> ";"
                 | "order" <number> ";"

<group>        ::= "group" <string> "{" <lane> { <lane> } "}"

<span>         ::= "span" <identifier> <time_value> ".." <time_value> <string>
                   <block_options> ";"
<event>        ::= "event" <identifier> <time_value> <string>
                   <block_options> ";"
<event_range>  ::= "event_range" <identifier> <time_value> ".." <time_value> <string>
                   <block_options> ";"

<block_options> ::= "{" { <option> } "}"
<option>       ::= "tags" "[" <string_list> "]" ";"
                 | "source" <source_ref> ";"
                 | "origin" <identifier> ";"
                 | "id" <string> ";"

<import_block> ::= "import" <source_name> ["as" <identifier>]
                   "{" { <import_stmt> } "}"
<import_stmt>  ::= "entity" <qid> ["as" <identifier>] ";"
                 | "query" <string> ["as" <identifier>] ";"
                 | "policy" <policy_name> ";"
                 | "policy" "field_priority" "{" { <field_strategy> } "}"
<field_strategy> ::= ("label" | "time" | "tags") ":" ("manual" | "wikidata" | "merge") ";"
(* The only supported <source_name> is wikidata. Any other name reports warning W214 and is still fetched from Wikidata. *)

<map_block>    ::= "map" <import_ref> "to" <mapping_target>
                   "{" { <mapping_rule> } "}"
<mapping_target> ::= "span" | "event" | "event_range"
<mapping_rule> ::= "lane" <identifier> ";"
                 | "start" <map_expr> ";"
                 | "end" <map_expr> ";"
                 | "time" <map_expr> ";"
                 | "label" <lang_expr> ";"
                 | "tags" "[" <string_list> "]" ";"
                 | "filter" <filter_expr> ";"
                 | "expand" "claim(" <property_id> ")" ";"
<filter_expr>  ::= <filter_or>
<filter_or>    ::= <filter_and> { "||" <filter_and> }
<filter_and>   ::= <filter_not> { "&&" <filter_not> }
<filter_not>   ::= ["!"] <filter_atom>
<filter_atom>  ::= "(" <filter_expr> ")"
                 | <label_ref> <string_match_op> <string>
                 | <filter_operand> <compare_op> <filter_operand>
<string_match_op> ::= "contains" | "startswith"
<compare_op>   ::= ">=" | "<=" | "==" | "!=" | ">" | "<"
<filter_operand> ::= "null" | <claim_expr> | <number>

<template_block> ::= "template" <string> ["as" <identifier>]
                   "to" <mapping_target> "{" { <mapping_rule> } "}"

<apply_block>  ::= "apply" <identifier> "to" <identifier>
                   "{" { <apply_override> } "}"
<apply_override> ::= "lane" <identifier> ";"

<claim_expr>   ::= "claim(" <property_id> ")" ["." "qualifier(" <property_id> ")"] ["." <function>] [<claim_offset>]
<map_expr>     ::= (<claim_expr> | <number>) { "??" (<claim_expr> | <number>) }
<lang_expr>    ::= <label_ref> { "??" <label_ref> }
<label_ref>    ::= "label@" <lang_code>

<source_ref>   ::= <identifier> ":" <qid>
<string_list>  ::= <string> { "," <string> }
<qid>          ::= "Q" <digits>
<property_id>  ::= "P" <digits>
<identifier>   ::= /[A-Za-z_][A-Za-z0-9_-]*/
<number>       ::= /"-"? [0-9]+/
<time_value>   ::= <date_time> | <date> | <year_month> | <year>
<year>         ::= /"-"? [0-9]+/
<year_month>   ::= /"-"? [0-9]{1,4} "-" [0-9]{2}/
<date>         ::= /"-"? [0-9]{1,4} "-" [0-9]{2} "-" [0-9]{2}/
<date_time>    ::= /"-"? [0-9]{1,4} "-" [0-9]{2} "-" [0-9]{2} "T" [0-9]{2} ":" [0-9]{2}/
```

## Syntax Element Details

### timeline

Defines the global metadata for the timeline. One per file.

```
timeline "Chinese Dynasties" {
    title "Chinese Dynasties";
    unit year;
    range -500..2000;
    calendar proleptic_gregorian;
    color_map {
        dynasty: "#3366cc";
        war:     "#cc0000";
    }
}
```

| Property | Required | Description |
|---|---|---|
| `title` | Optional | Display title of the timeline |
| `unit` | Optional | Time unit (`year`, `month`, `day`, `hour`, `minute`, `second`). Defaults to `year` when omitted. Any other value is a lowering error |
| `range` | Optional | Display range in `start..end` format. Negative values are BCE. Defaults to `0..2000` when omitted, and warning W213 is reported |
| `calendar` | Optional | Calendar system. Only `proleptic_gregorian` (the default) is supported; any other value is rejected with E119 |
| `color_map` | Optional | Tag-to-color mapping. Define multiple entries as `tag_name: "#hex_color_code";` |

Colors defined in `color_map` are automatically applied during `tdsl render`. `color_map` accepts hex colors (`#RGB`, `#RGBA`, `#RRGGBB`, `#RRGGBBAA`) and simple CSS named color keywords. More complex CSS values are intentionally ignored by the renderer (the static legend omits that tag's row, and the interactive legend keeps the tag filter toggle without a color swatch); use CLI `--custom-css` for advanced styling. Unsupported values are reported by `tdsl check` (warning W215) and `tdsl lint` (`unsupported_color`). Values can be overridden with the `--color-map "war=#cc0000"` CLI flag.

### lane

Defines a vertical category (lane) for the timeline. Used to represent dynasties, people, nations, organizations, and so on.

```
lane "Han" as han { kind dynasty; order 20; }
```

| Property | Required | Description |
|---|---|---|
| `as <id>` | Optional | Internal identifier. Auto-generated as a slug from the label if omitted |
| `kind` | Optional | Classification (`dynasty`, `person`, `nation`, etc.) |
| `order` | Optional | Initial display order (integer) |

### group

Defines a group that bundles multiple lanes into a visual hierarchy. When rendered, a group label and group boundary lines are displayed.

```
group "Ancient" {
    lane "Qin" as qin { kind dynasty; order 10; }
    lane "Han" as han { kind dynasty; order 20; }
}
```

- A group must contain one or more `lane` declarations
- Lanes inside a group carry a `group` field (the group name) in the IR. The field is omitted for lanes that do not use `group`
- Existing `.tdsl` files that do not use `group` keep working as before (backward compatible)

### span

Represents a period of existence, such as a dynasty's reign or a person's lifespan.

```
span han -206..220 "Han" { tags ["dynasty"]; source wd:Q7209; id "span:han"; };

// Month/day precision example
span ww2 1939-09-01..1945-09-02 "World War II" { tags ["war"]; };
```

- 1st argument: lane ID
- 2nd argument: `start..end` (time value range; month/day precision is also accepted, e.g. `1939-09-01..1945-09-02`)
- 3rd argument: label (string)

### event

Represents an event at a specific point in time.

```
event han -209 "Dazexiang Uprising" {};
```

- 1st argument: lane ID
- 2nd argument: point in time (time value; month/day precision is also accepted, e.g. `1969-07-20`)
- 3rd argument: label (string)

### event_range

Represents an event spanning a period of time, such as a war, disaster, or project.

```
event_range han 184..204 "Yellow Turban Rebellion" { tags ["war"]; };
```

- 1st argument: lane ID
- 2nd argument: `start..end` (time value range)
- 3rd argument: label (string)

### block_options (common options)

Options that can be attached to `span`, `event`, and `event_range`.

| Option | Description | Example |
|---|---|---|
| `tags` | List of tags | `tags ["war", "major"];` |
| `source` | Data source (Wikidata, etc.) | `source wd:Q7209;` |
| `id` | Stable element identifier | `id "span:han";` |
| `origin` | Origin identifier | `origin imported;` |

> **Specifying a property twice is a parse error.** The `timeline` settings (`title` / `unit` / `range` / `calendar`), the `lane` settings (`kind` / `order` / `color`), the options above, the `import` `policy` (including alongside `policy field_priority { ... }`) and its `label` / `time` / `tags`, the `lane` / `start` / `end` / `time` / `label` / `tags` / `expand` rules of `map` / `template`, and the `lane` override of `apply` may each appear only once per block. The same `color_map` key may appear only once per `timeline`. `filter` rules in `map` / `template` may be repeated and are combined with AND. The second occurrence is rejected as `Duplicate property '<name>'` at its position.

### import

Declares an import of data from an external source.

```
import wikidata as wd {
    entity Q7183 as qin_dynasty;
    entity Q7209 as han_dynasty;
    query "SELECT ?item WHERE { ... }" as samurai;
    // specify only one policy (simple form: policy merge_by_source;)
    policy field_priority {
        label: manual;    // prefer manually defined labels
        time:  wikidata;  // prefer Wikidata for time values
        tags:  merge;     // merge tags from both sources
    }
}
```

| Element | Description |
|---|---|
| `entity <QID>` | Specify a particular Wikidata entity |
| `query <SPARQL>` | Retrieve multiple entities via a SPARQL query |
| `policy <name>` | Merge strategy on re-import |
| `policy field_priority { ... }` | Per-field merge strategy |
| `as <alias>` | Alias for the import block or entity |

**Reference name uniqueness**: Within one `import` block, a reference name (the `as` alias; otherwise the lowercase QID for `entity`, `query_0`, `query_1`, ... for `query`, and the lowercase QID of each `query` result) cannot point to two different targets. A collision is an error ([E120](./error-catalog.md#e120-import-ブロック内の参照名の重複)). Different blocks may reuse the same name.

**`query` result variable**: Name the entity to import `?item` (`SELECT ?item WHERE { ... }`). A row without `?item` imports the only entity it contains. It is an error if such a row contains several different entities, or if the result has rows but no entity can be extracted from any of them.

**`query` result limit**: Each `query` imports at most 50 entities. If it returns more than 50 unique QIDs, a warning is emitted and only the first 50 in **QID string order** are imported (for example, `Q1000` comes before `Q2`). A SPARQL `ORDER BY` does not affect which 50 are kept. To control the selection, narrow the query to 50 or fewer results with conditions or `LIMIT`.

#### Re-import policies

| Policy | Behavior |
|---|---|
| `merge_by_source` | Treats ID conflicts as errors (default) |
| `overwrite_imported` | Overwrites only existing imported items; conflicts with manually defined items are errors |
| `keep_manual` | Skips the incoming import item and keeps the existing item on ID conflict |

#### Field priority policy (field_priority)

Provides finer control than whole-block policies like `merge_by_source` — lets you specify a merge strategy per field.

| Field | Value | Behavior |
|---|---|---|
| `label` / `time` / `tags` | `manual` | Keep the existing manually defined value (ignore Wikidata) |
| `label` / `time` / `tags` | `wikidata` | Prefer the Wikidata value (overwrite the manual value) |
| `label` / `time` / `tags` | `merge` | Keep both (union for `tags`; Wikidata value adopted for `label`/`time`) |

**`time` selects whole points in time.** Year, month, day, hour, minute, second and UTC offset all
come from the same side; missing precision is never filled from the other side. A `now` (ongoing)
end follows the same side, so with `time: wikidata` / `merge` the imported end replaces `now`.

### map

Defines rules for converting imported entities into timeline items.

```
map wd.han_dynasty to span {
    lane han;
    start claim(P571).year;
    end claim(P576).year;
    label label@en ?? label@ja;
    tags ["dynasty", "imported"];
}
```

The `<target_type>` in `map <alias> to <target_type> { ... }` must be **one of `span` / `event` / `event_range`**. Any other value (e.g., `timeline` or `item`) causes the parse error `Unknown map target type '<value>' (expected one of: span, event, event_range)` (see [E004 in the error catalog](./error-catalog.md#e004-不明な-map-ターゲット型)).

| target_type | Generated item kind | Required time properties |
|---|---|---|
| `span` | Period (start to end) | `start` / `end` |
| `event` | Point event | `time` |
| `event_range` | Range event | `start` / `end` |

Writing a time property that the `target_type` does not use (`time` for `span` / `event_range`, `start` / `end` for `event`) is a parse error (see [E010 in the error catalog](./error-catalog.md#e010-target_type-が使わない-map-プロパティ)). The same rule applies to `template`.

> `source` is automatically assigned to imported items as `wd:<entity_id>`. Explicit specification inside a `map` block is deprecated.

| Property | Description |
|---|---|
| `lane` | ID of the target lane |
| `start` | Expression to compute the start time |
| `end` | Expression to compute the end time |
| `time` | Expression to compute the point in time (for `event`) |
| `label` | Expression to compute the label |
| `tags` | List of tags |
| `filter` | Condition expression to filter entities (multiple `filter` rules are all evaluated as AND) |

#### filter expressions

Use `filter` rules to narrow down entities. Multiple `filter` rules are all evaluated as AND.

**Numeric comparison** (`>=`, `<=`, `==`, `!=`, `>`, `<`):

```
filter claim(P580).year > 1000;
filter claim(P576).year != null;
```

**String matching** (`contains` / `startswith`):

```
filter label@en contains "dynasty";       // only entities whose label contains "dynasty"
filter label@en startswith "Han";         // only entities whose label starts with "Han"
filter !(label@en contains "candidate");  // only entities whose label does not contain "candidate"
```

`label@<lang>` accepts any language code. A string match against an entity that has no label in the specified language is "unknown" — there is no silent fallback. It stays unknown under `!`, and an entity whose whole `filter` expression is unknown is excluded. With `&&` / `||`, the result is determined only when the other operand alone decides it (unknown `||` true is true, unknown `&&` false is false, otherwise unknown).

**Logical operators** (`&&`, `||`, `!`, parentheses):

```
filter label@en contains "dynasty" && claim(P580).year > 0;
filter claim(P580).year > 500 || claim(P571).year > 500;
```

### template / apply

Define a reusable mapping pattern with `template`, and apply it to multiple imports with `apply`.

```
// Template definition
template "Dynasty span" as dynasty_span
    to span {
        start claim(P571).year;
        end claim(P576).year;
        label label@en ?? label@ja;
    }

// Apply the template (only `lane` can be overridden on the apply side)
apply dynasty_span to dynasties {
    lane dynasty;
}
```

| Element | Description |
|---|---|
| `template <name> [as <id>] to <target_type> { ... }` | Defines mapping rules (uses the same properties as `map`) |
| `apply <template_id> to <import_id> { ... }` | Applies a defined template to the specified import |
| `lane <id>;` (inside `apply`) | Overrides the template's `lane` on the apply side |

The properties available in a template are the same as in a `map` block (`lane`, `start`, `end`, `time`, `label`, `tags`, `filter`). Inside `apply`, only `lane` can be overridden.

`apply` generates items in the string order of import keys (the `entity` alias, or the lowercase QID when omitted and for `query` results), not in declaration order.

Complete sample: [`examples/template_apply_example.tdsl`](../examples/template_apply_example.tdsl)

### Expressions

#### claim expression

Retrieves a property value from Wikidata.

```
claim(P571).year    // Convert the time value of P571 (inception) to a year integer
claim(P569).year    // Convert the time value of P569 (date of birth) to a year integer
```

The `??` operator supports claim chains and literal fallbacks (short-circuit evaluation: the right-hand side is only evaluated when the left-hand side cannot be resolved).

```
// claim fallback: use P571 if P580 is missing
start claim(P580).year ?? claim(P571).year;

// literal fallback: use 9999 if P570 is missing
end claim(P570).year ?? 9999;

// chain + literal: try P580, then P571, then 0
time claim(P580).year ?? claim(P571).year ?? 0;
```

#### Qualifier access

Accesses the qualifier properties of a statement.

```
claim(P39).qualifier(P580).year   // Year of qualifier P580 (start time) on the P39 statement
claim(P39).qualifier(P582).year   // Year of qualifier P582 (end time) on the P39 statement
```

If the qualifier does not exist, the expression yields no value (no silent fallback).

#### expand — generate multiple items from multiple statements

Adding `expand claim(P)` inside a `map` block loops over all non-deprecated statements of property P on the entity and generates one item per statement. Without `expand`, a single statement is consulted: the first `preferred`-rank one if present, otherwise the first non-deprecated one (same as Wikidata truthy values).

```tdsl
import wikidata as w {
    entity Q9682 as elizabeth_ii;  // example: Elizabeth II
}

// Example: expand all positions held (P39) into spans
map w.elizabeth_ii to span {
    lane offices;
    expand claim(P39);
    start claim(P39).qualifier(P580).year;
    end   claim(P39).qualifier(P582).year ?? 9999;
    label label@en;
}
```

If there are multiple P39 statements, multiple spans are generated.
Statements missing the qualifiers (P580/P582) skip that item (because `start`/`end` cannot be resolved).

#### label expression

Retrieves the label of a Wikidata entity with language fallback.

```
label@en             // English label
label@en ?? label@ja // Fall back to Japanese if no English label exists
```

When resolving an import, labels are fetched in `ja` / `en` plus every language referenced by `label` and `filter` in the file's `map` / `template` blocks.

## Comments

Both line comments and block comments are supported.

```
// This is a line comment

/* This is
   a block comment */
```

> **How comments are handled**: Comments are skipped during parsing and are not retained in the AST or IR. Therefore they are removed when you reformat with `tdsl fmt`, and cannot be restored by `tdsl decompile` (which starts from the IR). This is a design constraint of treating the IR as the single source of truth (comment preservation is tracked in #362).

## Wikidata Property Reference

### People

| Property | Meaning | Usage |
|---|---|---|
| P569 | date of birth | Birth year: `claim(P569).year` |
| P570 | date of death | Death year: `claim(P570).year` |
| P39 | position held | Office held; use P580/P582 for duration |

### Organizations, Nations, and Dynasties

| Property | Meaning | Usage |
|---|---|---|
| P571 | inception | Founding year: `claim(P571).year` |
| P576 | dissolved/abolished | Dissolution year: `claim(P576).year` |

### Time

| Property | Meaning | Usage |
|---|---|---|
| P580 | start time | Start of a period |
| P582 | end time | End of a period |
| P585 | point in time | A specific point-in-time event |

## Representing Time

| Format | Example | Precision |
|---|---|---|
| `YYYY` | `1969`, `-206` | Year |
| `YYYY-MM` | `1969-07` | Month |
| `YYYY-MM-DD` | `1969-07-20` | Day |
| `YYYY-MM-DDTHH:MM` | `1969-07-20T20:17` | Minute |
| `YYYY-MM-DDTHH:MM:SS` | `1969-07-20T20:17:40` | Second |
| `YYYY-MM-DDTHH:MM[:SS]Z` | `1969-07-20T20:17:40Z` | Minute/second + UTC offset |
| `YYYY-MM-DDTHH:MM[:SS]±HH:MM` | `1969-07-20T20:17:40+09:00` | Minute/second + UTC offset |

- Range: `start..end` (e.g., `-0206-01-15..-0206-02-20`, `1939-09-01..1945-09-02`, `1969-07-20T20:17..1969-07-20T21:00`)
- BCE dates with month/day or time-of-day precision use a signed 4-digit year (e.g., `-0206-01-15`)
- Wikidata time values can be accessed using `.year`, `.month`, `.day`, `.hour`, `.minute`, or `.second`. For example, `claim(P585).second` resolves only values with Wikidata precision 14 and preserves the second. A finer source value is truncated to the requested precision (`.month` keeps year and month, `.day` up to the day, `.hour` up to the hour, `.minute` up to the minute; `.year` or no accessor keeps only the year). If the source value lacks the requested precision, the expression is unresolved and the next `??` fallback is evaluated. If a required field remains unresolved, the item is omitted and a warning is reported; no silent fallback is applied.
- When a Wikidata time value is coarser than precision 9 (year) — 8 is a decade, 7 a century, 6 or lower a millennium or coarser — the item is still generated from the year in the time string, and a warning names the entity QID, the property, and the precision. This applies to values adopted for `start` / `end` / `time` (including through `expand` and `qualifier`); with `??`, only the candidate actually adopted is checked. Values used only in `filter` comparisons are not checked.
- Offset-bearing values are normalized to UTC for comparison. Comparing an offset-bearing value with an offset-free value in the same comparison context is an explicit `MixedOffsetComparison` error. Wikidata imports remain offset-free.

## CLI

### Subcommand Reference

| Command | Purpose |
|---|---|
| `tdsl build <file>` | Convert `.tdsl` to JSON IR |
| `tdsl check <file>` | Syntax and semantic check |
| `tdsl ast <file>` | Dump the AST |
| `tdsl render <file>` | Generate HTML / SVG / PDF / PNG (`--format html\|svg\|pdf\|png`, `--interactive`) |
| `tdsl decompile <json>` | Convert JSON IR back to `.tdsl` source |
| `tdsl fetch <QID>` | Inspect a Wikidata entity |
| `tdsl search <query>` | Search Wikidata for candidates |
| `tdsl inspect <QID>` | Diagnose timeline suitability |
| `tdsl resolve <wikipedia-url>` | Resolve a Wikipedia URL to a QID |
| `tdsl scaffold wikidata ...` | Generate a `.tdsl` scaffold from a set of QIDs |
| `tdsl init ...` | Generate a `.tdsl` template for manual authoring |
| `tdsl import-csv <csv>` | Generate `span/event/event_range` from CSV |
| `tdsl lint <file> [--fix]` | Quality check with safe auto-correction |
| `tdsl cache status` | Show local cache status |
| `tdsl cache clear [--older-than <days>]` | Delete cache entries |

### Quickstart flow (Wikidata-based)

```bash
tdsl search "Han dynasty" --lang en -n 5
tdsl resolve "https://en.wikipedia.org/wiki/Han_dynasty"
tdsl inspect Q7209 --lang en,ja
tdsl scaffold wikidata --qids Q7183,Q7209 --timeline "Chinese Dynasties (generated)" --lang en,ja --target auto --lane-mode per-entity --output /tmp/china_scaffold.tdsl
tdsl render /tmp/china_scaffold.tdsl --output /tmp/china_scaffold.html
```

> `search / inspect / resolve / scaffold wikidata` require a network connection.

### Quickstart flow (manual authoring)

```bash
tdsl init --output /tmp/manual.tdsl --timeline "Fictional World Timeline" --range-start 1000 --range-end 1300 --lanes "Kingdoms:kingdom,Events:incidents"
tdsl import-csv examples/fictional_empire_items.csv --append /tmp/manual.tdsl
tdsl lint /tmp/manual.tdsl --fix
tdsl render /tmp/manual.tdsl --output /tmp/manual.html
```

### `tdsl render`

`tdsl render` outputs the timeline as HTML / SVG / PDF / PNG.

```bash
tdsl render input.tdsl --output timeline.html [--format html|svg|pdf|png] [--interactive] [--scale N] [--offline]
```

| Option | Description |
|---|---|
| `--output` | Output path; defaults to stdout if omitted |
| `--format` | Output format: `html` (default) / `svg` / `pdf` / `png` |
| `--interactive` | Interactive mode with zoom, pan, search, legend, and detail panel (uses JavaScript). Only valid with `--format html` |
| `--show-legend` | Show a static legend panel of lane colors and tag colors (`color_map`) |
| `--scale` | Pixel width per year (default: 2) |
| `--lane-height` | Height of each lane in px (default: 60). Controls vertical density; bar thickness follows it |
| `--layout-style` | High-level visual layout: `timeline` (default) / `group-bands` (background bands for contiguous lane groups) |
| `--dpi` | DPI for PNG output (default: 96). Only valid with `--format png` |
| `--offline` | Skip Wikidata fetch |
| `--pdf-pagination` | Split the `--show-table` item table across multiple pages sized to fit the paper size and margins (ADR-0004). Disabled by default (existing single-page scaled rendering is unchanged). Requires `--show-table`; an error otherwise. Only valid with `--format pdf`. See below for page layout when combined with `--chart-pagination` |
| `--chart-pagination <N>` | Split the timeline body (chart) into multiple pages by lane group, `N` lanes per page (issue #660/#661, ADR-0005 D2). Requires `--output`. Valid with both `--format svg` (multiple `<stem>.pageN.<ext>` files) and `--format pdf` (multiple pages within a single PDF file) |

### Output specification

- **Formats**:
  - `html`: Single HTML file with inline SVG + CSS. JavaScript-free by default (`--interactive` enables JS)
  - `svg`: Standalone SVG file
  - `pdf`: PDF file (via `svg2pdf` / `usvg`, CJK fonts supported)
  - `png`: PNG raster image (resolution adjustable with `--dpi`)
- **Interactive mode** (`--interactive`): Adds zoom, pan, label search (case-insensitive substring match on item labels), legend, and detail panel. Colors defined in `color_map` are automatically applied
- **Static legend** (`--show-legend`, #544): Renders a legend panel listing each lane's palette color and any `color_map` tag color overrides, independent of `--interactive`. Defaults to `false` (no legend), leaving existing output unchanged.
- **Layout**:
  - Horizontal axis: time (uses `timeline.range`)
  - Each axis edge (top and bottom in `vertical`) is the `range` endpoint itself when that endpoint has month or finer precision (same rule as item endpoints). A year-precision endpoint stays on the year boundary (#1311).
    - Items wholly beyond an endpoint with month or finer precision are not drawn.
    - When an item written in a UTC offset other than the one of `range` is inside the range in UTC but past an edge by wall-clock time, the axis widens to show that part.
    - `--chart-pagination-range` splits on whole years, so each page has a year-precision axis.
  - Vertical axis: lanes stacked top-to-bottom in ascending `order`
  - Axis tick intervals are chosen automatically based on the range (10 / 20 / 50 / 100 years, etc.)
  - `--layout-style group-bands` draws background bands for contiguous lanes sharing the same `lane.group` (#543). This is a render-only option orthogonal to `Orientation`; it does not add IR/DSL fields.
- **Element rendering**:
  - `span` → rounded rectangle (centered in the lane band)
  - `event_range` → narrower rectangle (lower part of the lane band)
  - `event` → vertical line + small circle marker
- **Colors**: Tag colors defined in `timeline { color_map { tag_name: "#hex"; } }` are applied
- **Tooltips**: Hovering over each element shows a `<title>` element with the label, duration, tags, source, and ID
- **Item table pagination** (`--pdf-pagination`): with `--format pdf` and `--show-table`, splits the output into a timeline page (page 1, as before) followed by table pages sized to fit the paper size and margins (ADR-0004). Each table page repeats the column headers and shows an `i / N` page footer, where `N` counts table pages only. Splitting the timeline body itself is out of scope for `--pdf-pagination` alone (ADR-0004 D1); see `--chart-pagination` below for combining both
- **Chart pagination** (`--chart-pagination <N>`): splits the timeline body into multiple pages by lane group, `N` lanes per page (issue #660/#661, ADR-0005 D2). The time axis (`meta.range`) is shared across pages, so span/event_range items are never clipped at a page boundary. `--show-legend` is drawn per chart page. A `lane.group` that is split across page boundaries prints a warning to stderr (never a silent no-op). `--output` is required
  - `--format svg`: written as separate `<stem>.pageN.<ext>` files (stdout is not supported). With `--show-table`, a single table page listing all items in the IR is appended after the chart pages (always `1 / 1`; multi-page tables are not supported in SVG)
  - `--format pdf` (issue #661): output as multiple pages within a single PDF file, ordered as chart pages (by lane group) followed by table pages. Without `--show-table` there are no table pages. `--show-table` alone (without `--pdf-pagination`) appends one unpaginated table page listing the full IR; combined with `--pdf-pagination`, table pages are generated by the existing row-splitting logic and their `i / N` footer counts table pages only. Existing `--format pdf` output without `--chart-pagination` is completely unchanged (ADR-0004 D3)
  - Combining with `--format html` or `--format png` is an error

## License and Data Usage

- **Wikidata structured data**: CC0 license. Free to use without attribution.
- **Wikipedia text and figures**: CC BY-SA 4.0. Attribution and same-license application required when quoting.
