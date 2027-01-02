use crate::{GridStyleArg, LayoutStyleArg, OrientationArg, RenderFormat, ThemeArg};

/// PDF-specific CLI options bundled together to reduce argument count.
pub(crate) struct PdfCliOptions {
    /// `None` = not given on the command line (default A4 applies for pdf).
    pub size: Option<tdsl_render::PdfPageSize>,
    pub landscape: bool,
    /// `None` = not given on the command line (default 10 mm applies for pdf).
    pub margin_mm: Option<f64>,
    pub title: Option<String>,
    /// ADR-0004 D3: opt-in table pagination. Requires `--show-table`; the CLI
    /// rejects `--pdf-pagination` without `--show-table` explicitly rather than
    /// silently no-op'ing (CLAUDE.md "No silent fallback").
    pub pagination: bool,
}

/// `render` コマンドの CLI 引数をまとめたもの。
///
/// 以前は `cmd_render` → `do_render` → `cmd_render_watch` の 3 関数が
/// 26 個の引数を**位置渡しでリレー**しており、`#[allow(clippy::too_many_arguments)]`
/// が 3 箇所付いていた（implementation-strict.md §2-6 は `#[allow(clippy::*)]` の
/// 安易な追加を NO-GO としている）。
///
/// とくに `scale` / `lane_height` / `left_gutter` / `top_margin` は
/// **同型の `f64` が 4 連続**で並んでおり、取り違えてもコンパイラは検出できない。
/// 名前付きフィールドにすることで、渡し間違いが型ではなく名前で防げる。
///
/// PDF 系は既に `PdfCliOptions` に畳まれていたので、同じパターンを残りにも広げた形。
pub(crate) struct RenderCliOptions<'a> {
    pub format: RenderFormat,
    pub scale: f64,
    pub lane_height: f64,
    pub left_gutter: f64,
    pub top_margin: f64,
    /// `None` = not given on the command line (default theme applies for html).
    pub theme: Option<ThemeArg>,
    pub custom_css_path: Option<&'a std::path::Path>,
    pub dpi: Option<u32>,
    pub png_scale: Option<f64>,
    pub interactive: bool,
    pub offline: bool,
    pub cache_opts: tdsl_wikidata::CacheOptions,
    pub color_map_raw: Option<&'a str>,
    pub orientation: OrientationArg,
    pub grid: GridStyleArg,
    pub layout_style: LayoutStyleArg,
    pub wikidata_timeout: std::time::Duration,
    pub show_table: bool,
    pub show_legend: bool,
    pub show_event_labels: bool,
    pub pdf_cli: PdfCliOptions,
    pub chart_pagination: Option<usize>,
    pub chart_pagination_range: Option<usize>,
}

pub(crate) fn cmd_render(
    input: &std::path::Path,
    output: Option<&std::path::Path>,
    watch: bool,
    opts: RenderCliOptions<'_>,
) -> Result<(), String> {
    // Before the watch branch: watch mode drops dpi / png_scale.
    validate_numeric_options(&opts)?;
    validate_format_specific_options(&opts)?;

    if watch {
        if opts.chart_pagination.is_some() {
            return Err("--chart-pagination is not supported with --watch".to_string());
        }
        if opts.chart_pagination_range.is_some() {
            return Err("--chart-pagination-range is not supported with --watch".to_string());
        }
        let out_path = output.ok_or(
            "--watch requires --output <file>; stdout is not supported in watch mode".to_string(),
        )?;
        match opts.format {
            RenderFormat::Png | RenderFormat::Pdf => {
                return Err("--watch supports --format html or svg only (not png/pdf)".to_string());
            }
            _ => {}
        }
        if !opts.offline {
            eprintln!(
                "Note: watch mode re-fetches Wikidata on every change. Consider --offline for faster iteration."
            );
        }
        // pdf_cli is not passed to watch mode as pdf is not supported there.
        return cmd_render_watch(input, out_path, opts);
    }

    do_render(input, output, opts)
}

/// #1089: reject out-of-range numbers up front. Left unchecked, they saturate
/// to a 1x1 PNG or yield a mirrored / negative-sized SVG with exit code 0.
fn validate_numeric_options(opts: &RenderCliOptions<'_>) -> Result<(), String> {
    require_positive("--scale", opts.scale)?;
    require_positive("--lane-height", opts.lane_height)?;
    require_non_negative("--left-gutter", opts.left_gutter)?;
    require_non_negative("--top-margin", opts.top_margin)?;
    if let Some(factor) = opts.png_scale {
        require_positive("--png-scale", factor)?;
    }
    if opts.dpi == Some(0) {
        return Err("--dpi must be >= 1".to_string());
    }
    Ok(())
}

/// #1113: reject options that the selected --format ignores, instead of
/// exiting 0 with the option silently dropped (No silent fallback).
fn validate_format_specific_options(opts: &RenderCliOptions<'_>) -> Result<(), String> {
    if !matches!(opts.format, RenderFormat::Pdf) {
        let pdf = &opts.pdf_cli;
        let given: [(&str, bool); 5] = [
            ("--pdf-size", pdf.size.is_some()),
            ("--pdf-landscape", pdf.landscape),
            ("--pdf-margin", pdf.margin_mm.is_some()),
            ("--pdf-title", pdf.title.is_some()),
            ("--pdf-pagination", pdf.pagination),
        ];
        if let Some((flag, _)) = given.iter().find(|(_, set)| *set) {
            return Err(format!("{flag} is only applied with --format pdf"));
        }
    }
    if !matches!(opts.format, RenderFormat::Png) {
        if opts.dpi.is_some() {
            return Err("--dpi is only applied with --format png".to_string());
        }
        if opts.png_scale.is_some() {
            return Err("--png-scale is only applied with --format png".to_string());
        }
    }
    // #1211: only the html renderer reads the theme and the custom CSS.
    if !matches!(opts.format, RenderFormat::Html) {
        if opts.theme.is_some() {
            return Err("--theme is only applied with --format html".to_string());
        }
        if opts.custom_css_path.is_some() {
            return Err("--custom-css is only applied with --format html".to_string());
        }
    }
    Ok(())
}

fn require_positive(flag: &str, value: f64) -> Result<(), String> {
    if value.is_finite() && value > 0.0 {
        Ok(())
    } else {
        Err(format!("{flag} must be a finite number > 0 (got {value})"))
    }
}

fn require_non_negative(flag: &str, value: f64) -> Result<(), String> {
    if value.is_finite() && value >= 0.0 {
        Ok(())
    } else {
        Err(format!("{flag} must be a finite number >= 0 (got {value})"))
    }
}

fn do_render(
    input: &std::path::Path,
    output: Option<&std::path::Path>,
    opts: RenderCliOptions<'_>,
) -> Result<(), String> {
    // 分割代入で従来どおりの名前を使う（本文の変更を最小にするため）。
    let RenderCliOptions {
        format,
        scale,
        lane_height,
        left_gutter,
        top_margin,
        theme,
        custom_css_path,
        dpi,
        png_scale,
        interactive,
        offline,
        cache_opts,
        color_map_raw,
        orientation,
        grid,
        layout_style,
        wikidata_timeout,
        show_table,
        show_legend,
        show_event_labels,
        pdf_cli,
        chart_pagination,
        chart_pagination_range,
    } = opts;

    // #660 (ADR-0005 D2): --chart-pagination is validated before any rendering
    // work happens, mirroring the --pdf-pagination "explicit error, not a
    // silent no-op" pattern (implementation-strict.md §1).
    if let Some(lanes_per_page) = chart_pagination {
        if lanes_per_page == 0 {
            return Err("--chart-pagination must be >= 1".to_string());
        }
        if !matches!(format, RenderFormat::Svg | RenderFormat::Pdf) {
            return Err(
                "--chart-pagination only supports --format svg or --format pdf".to_string(),
            );
        }
        if output.is_none() {
            return Err(
                "--chart-pagination requires --output <file> (stdout cannot hold multiple pages)"
                    .to_string(),
            );
        }
    }

    // #733/#736 (ADR-0005 D3): --chart-pagination-range mirrors
    // --chart-pagination's validation shape, plus mutual exclusivity with the
    // lane-group axis (the combined "両方" axis is out of scope, ADR-0005
    // 検討事項1). #736 added --format pdf support (previously svg-only).
    if let Some(page_count) = chart_pagination_range {
        if chart_pagination.is_some() {
            return Err(
                "--chart-pagination and --chart-pagination-range cannot be combined \
                 (lane-group axis and time-range axis pagination together is not supported)"
                    .to_string(),
            );
        }
        if page_count == 0 {
            return Err("--chart-pagination-range must be >= 1".to_string());
        }
        if !matches!(format, RenderFormat::Svg | RenderFormat::Pdf) {
            return Err(
                "--chart-pagination-range only supports --format svg or --format pdf".to_string(),
            );
        }
        if output.is_none() {
            return Err(
                "--chart-pagination-range requires --output <file> (stdout cannot hold multiple pages)"
                    .to_string(),
            );
        }
    }

    let ir = super::build::load_ir(input, offline, cache_opts, wikidata_timeout)?;

    let custom_css = match custom_css_path {
        Some(path) => {
            let css = std::fs::read_to_string(path)
                .map_err(|e| format!("Failed to read CSS file {}: {e}", path.display()))?;
            Some(css)
        }
        None => None,
    };

    let mut color_map: std::collections::HashMap<_, _> =
        ir.meta.color_map.clone().into_iter().collect();
    if let Some(raw) = color_map_raw {
        for (tag, color) in parse_color_map(raw)? {
            color_map.insert(tag, color);
        }
    }

    // #541: --show-table renders for every format (html/svg/png/pdf), each via
    // its own SVG-based rendering path in tdsl-render. There is no format for
    // which show_table must be forced off, so the CLI simply forwards it.
    let effective_show_table = show_table;

    // #565: --layout-style zigzag only supports up to ZIGZAG_MAX_LANES lanes.
    // Reject unsupported input before any renderer writes output; this mirrors
    // tdsl-render's typed error and preserves CLAUDE.md "No silent fallback".
    if matches!(layout_style, LayoutStyleArg::Zigzag)
        && ir.lanes.len() > tdsl_render::ZIGZAG_MAX_LANES
    {
        return Err(format!(
            "--layout-style zigzag supports at most {} lane(s); this timeline has {}. Reduce the timeline to at most {} lane(s) or choose a different layout style (--chart-pagination does not lift this limit).",
            tdsl_render::ZIGZAG_MAX_LANES,
            ir.lanes.len(),
            tdsl_render::ZIGZAG_MAX_LANES
        ));
    }

    let opts = tdsl_render::RenderOptions {
        scale,
        lane_height,
        left_gutter,
        top_margin,
        theme: theme.unwrap_or(ThemeArg::Default).into_theme(),
        custom_css,
        color_map,
        interactive,
        orientation: orientation.into_orientation(),
        grid: grid.into_grid_style(),
        layout_style: layout_style.into_layout_style(),
        show_table: effective_show_table,
        show_legend,
        show_event_labels,
        ..Default::default()
    };

    warn_short_time_axis(&ir, &opts);

    match format {
        RenderFormat::Html => {
            let html = tdsl_render::render_html(&ir, opts)
                .map_err(|e| format!("HTML rendering failed: {e}"))?;
            write_render_text(&html, output)
        }
        RenderFormat::Svg => {
            if let Some(lanes_per_page) = chart_pagination {
                // Validated above: chart_pagination.is_some() implies output.is_some().
                let out_path = output
                    .ok_or_else(|| "--chart-pagination requires --output <file>".to_string())?;
                let pagination =
                    tdsl_render::paginate_svg_by_lane_groups(&ir, &opts, lanes_per_page)
                        .map_err(|e| format!("Chart pagination failed: {e}"))?;
                warn_group_bands_split_across_pages(&pagination.group_bands_split_across_pages);
                write_render_pages(&pagination.pages, out_path)
            } else if let Some(page_count) = chart_pagination_range {
                // Validated above: chart_pagination_range.is_some() implies output.is_some().
                let out_path = output.ok_or_else(|| {
                    "--chart-pagination-range requires --output <file>".to_string()
                })?;
                let pagination = tdsl_render::paginate_svg_by_time_range(&ir, &opts, page_count)
                    .map_err(|e| format!("Chart pagination failed: {e}"))?;
                warn_items_crossing_boundaries(&pagination.items_crossing_boundaries);
                write_render_pages(&pagination.pages, out_path)
            } else {
                let svg = tdsl_render::render_svg_only(&ir, opts)
                    .map_err(|e| format!("SVG rendering failed: {e}"))?;
                write_render_text(&svg, output)
            }
        }
        RenderFormat::Png => {
            let png_opts = tdsl_render::PngOptions {
                dpi: dpi.unwrap_or(96),
                scale_factor: png_scale,
            };
            let bytes = tdsl_render::render_png(&ir, opts, png_opts)
                .map_err(|e| format!("PNG rendering failed: {e}"))?;
            write_render_binary(&bytes, output)
        }
        RenderFormat::Pdf => {
            // ADR-0004 D3: --pdf-pagination without --show-table is an explicit
            // error, not a silent no-op (CLAUDE.md "No silent fallback"). This mirrors the
            // PdfError::PaginationRequiresTable check inside tdsl-render, but is
            // surfaced here as a plain CLI error message before any rendering work
            // happens.
            if pdf_cli.pagination && !effective_show_table {
                return Err(
                    "--pdf-pagination requires --show-table (nothing to paginate otherwise)"
                        .to_string(),
                );
            }
            let pdf_opts = tdsl_render::PdfOptions {
                page_size: pdf_cli.size.unwrap_or(tdsl_render::PdfPageSize::A4),
                landscape: pdf_cli.landscape,
                margin_mm: pdf_cli.margin_mm.unwrap_or(10.0),
                // When --pdf-title is not given, render_pdf fills in ir.meta.title.
                title: pdf_cli.title,
                creation_date: today_pdf_date(),
                pagination: pdf_cli.pagination,
                chart_pagination,
                chart_pagination_range,
            };
            // #661/#736: render_pdf_with_warnings surfaces the same
            // diagnostics as the --format svg path (implementation-strict.md
            // §1: explicit warning, never a silent drop). Empty unless the
            // corresponding chart-pagination axis is set.
            let (bytes, warnings) = tdsl_render::render_pdf_with_warnings(&ir, opts, pdf_opts)
                .map_err(|e| format!("PDF rendering failed: {e}"))?;
            warn_group_bands_split_across_pages(&warnings.group_bands_split_across_pages);
            warn_items_crossing_boundaries(&warnings.items_crossing_boundaries);
            write_render_binary(&bytes, output)
        }
    }
}

/// Below this axis length, items pile up on each other (#1312).
const MIN_READABLE_AXIS_PX: f64 = 50.0;

/// Warn, without changing the output, when the time axis is too short to read.
fn warn_short_time_axis(ir: &tdsl_core::ir::TimelineIr, opts: &tdsl_render::RenderOptions) {
    // An error here is reported by the renderer itself right after.
    let Ok(years) = tdsl_render::time_axis_length_years(ir) else {
        return;
    };
    let pixels = years * opts.scale;
    if pixels < MIN_READABLE_AXIS_PX {
        // Derived from the years, not from `pixels`, which can underflow to 0.
        let exact = MIN_READABLE_AXIS_PX / years;
        // Rounding a sub-1 scale up to 1 could exceed the axis length limit;
        // the 1% margin keeps float error from landing below the threshold.
        let min_scale = if exact >= 1.0 {
            exact.ceil()
        } else {
            exact * 1.01
        };
        eprintln!(
            "Warning: the time axis is only {pixels:.2}px long at --scale {}, so items may overlap and be indistinguishable. Pass a larger --scale (pixels per year): at least {min_scale} makes the axis {MIN_READABLE_AXIS_PX}px, and several times that is usually needed to read it.",
            opts.scale
        );
    }
}

/// Derive today's date (UTC) as a [`tdsl_render::PdfDate`] for use in PDF
/// CreationDate metadata. Falls back to 1970-01-01 if the system clock is
/// unavailable rather than panicking.
fn today_pdf_date() -> Option<tdsl_render::PdfDate> {
    use std::time::{SystemTime, UNIX_EPOCH};

    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);

    // Civil date from Unix timestamp (Howard Hinnant algorithm).
    // Reference: https://howardhinnant.github.io/date_algorithms.html#civil_from_days
    let days = secs / 86400;
    let z = days + 719_468;
    let era = (if z >= 0 { z } else { z - 146_096 }) / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if mo <= 2 { y + 1 } else { y };

    Some(tdsl_render::PdfDate {
        year: (y as u16).min(9999),
        month: mo as u8,
        day: d as u8,
    })
}

/// watch モードは PDF / チャート分割を扱わないため、`opts` の該当フィールドは
/// 使わない（呼び出し側 `cmd_render` が事前に拒否している）。
fn cmd_render_watch(
    input: &std::path::Path,
    output: &std::path::Path,
    opts: RenderCliOptions<'_>,
) -> Result<(), String> {
    let RenderCliOptions {
        format,
        scale,
        lane_height,
        left_gutter,
        top_margin,
        theme,
        custom_css_path,
        interactive,
        offline,
        cache_opts,
        color_map_raw,
        orientation,
        grid,
        layout_style,
        wikidata_timeout,
        show_table,
        show_legend,
        show_event_labels,
        ..
    } = opts;
    let render_once = |cache_opts: tdsl_wikidata::CacheOptions| {
        do_render(
            input,
            Some(output),
            RenderCliOptions {
                format,
                scale,
                lane_height,
                left_gutter,
                top_margin,
                theme,
                custom_css_path,
                dpi: None,
                png_scale: None,
                interactive,
                offline,
                cache_opts,
                color_map_raw,
                orientation,
                grid,
                layout_style,
                wikidata_timeout,
                show_table,
                show_legend,
                show_event_labels,
                // watch モードは PDF を扱わない（cmd_render が事前に拒否する）。
                // 値は使われないが、構造体なので既定値を明示して渡す。
                pdf_cli: PdfCliOptions {
                    size: None,
                    landscape: false,
                    margin_mm: None,
                    title: None,
                    pagination: false,
                },
                // --chart-pagination / --chart-pagination-range は --watch と
                // 併用できず、cmd_render が呼び出し前に拒否している。
                chart_pagination: None,
                chart_pagination_range: None,
            },
        )
    };

    render_once(cache_opts.clone())?;
    eprintln!(
        "Watching {} for changes. Press Ctrl+C to stop.",
        input.display()
    );

    let (tx, rx) = std::sync::mpsc::channel();
    let mut watcher = notify::recommended_watcher(move |res| {
        // channel error means receiver is gone; ignore
        let _ = tx.send(res);
    })
    .map_err(|e| format!("Failed to create file watcher: {e}"))?;

    use notify::Watcher;
    watcher
        .watch(input, notify::RecursiveMode::NonRecursive)
        .map_err(|e| format!("Failed to watch {}: {e}", input.display()))?;

    for event_result in rx {
        match event_result {
            Ok(event) => {
                use notify::EventKind;
                match event.kind {
                    EventKind::Modify(_) | EventKind::Create(_) => {
                        eprintln!("Change detected, re-rendering...");
                        match render_once(cache_opts.clone()) {
                            Ok(()) => eprintln!("Updated {}", output.display()),
                            Err(e) => eprintln!("Render error: {e}"),
                        }
                    }
                    _ => {}
                }
            }
            Err(e) => eprintln!("Watch error: {e}"),
        }
    }

    Ok(())
}

/// Print the "group band split across chart pages" warning shared by the
/// `--chart-pagination` (lane-group axis) SVG and PDF paths (issue #660/#661)
/// — kept in one place so the wording can only be changed in one place.
fn warn_group_bands_split_across_pages(group_bands_split_across_pages: &[String]) {
    for group in group_bands_split_across_pages {
        eprintln!(
            "Warning: group band {group:?} is split across chart pages; each page redraws a truncated band. Increase --chart-pagination or reorder lanes to keep the group on one page."
        );
    }
}

/// Print the "item clipped at chart page boundary" warning shared by the
/// `--chart-pagination-range` (time-range axis) SVG and PDF paths (issue
/// #733/#736) — kept in one place so the wording can only be changed in one
/// place.
fn warn_items_crossing_boundaries(items_crossing_boundaries: &[tdsl_render::BoundaryCrossingItem]) {
    for item in items_crossing_boundaries {
        eprintln!(
            "Warning: item {:?} ({}..{}) is clipped at chart page boundary year(s) {:?}; each page it crosses shows a continuation-marker glyph at the clipped edge (#734). Adjust --chart-pagination-range if a different page count would move the boundary outside this item's range, or accept the clipping.",
            item.id, item.start, item.end, item.crossed_boundaries
        );
    }
}

fn parse_color_map(raw: &str) -> Result<std::collections::HashMap<String, String>, String> {
    let mut map = std::collections::HashMap::new();
    for pair in raw.split(',') {
        let pair = pair.trim();
        if pair.is_empty() {
            continue;
        }
        let (tag, color) = pair
            .split_once('=')
            .ok_or_else(|| format!("Invalid color-map entry (expected tag=color): {pair}"))?;
        let tag = tag.trim().to_string();
        let color = color.trim().to_string();
        if !tdsl_core::lower::is_safe_color_value(&color) {
            return Err(format!(
                "Invalid color '{color}' for tag '{tag}' in --color-map (expected #RGB, #RGBA, #RRGGBB, #RRGGBBAA or a CSS color keyword)"
            ));
        }
        if map.insert(tag.clone(), color).is_some() {
            return Err(format!("Duplicate tag '{tag}' in --color-map"));
        }
    }
    Ok(map)
}

pub(crate) fn write_render_text(
    body: &str,
    output: Option<&std::path::Path>,
) -> Result<(), String> {
    if let Some(out_path) = output {
        std::fs::write(out_path, body)
            .map_err(|e| format!("Failed to write {}: {e}", out_path.display()))?;
        eprintln!("Written to {}", out_path.display());
    } else {
        println!("{body}");
    }
    Ok(())
}

/// Write each paginated chart/table page to `<output stem>.pageN<ext>`, where
/// `N` is 1-based and zero-padded to the digit width of the total page count
/// (e.g. `page01`..`page10` for 10 pages). Mirrors `write_render_text`'s
/// stdout-vs-file split, except `--chart-pagination` always requires an
/// `output` path (validated by the caller before this is reached).
pub(crate) fn write_render_pages(
    pages: &[tdsl_render::ChartPage],
    output: &std::path::Path,
) -> Result<(), String> {
    let stem = output
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("output");
    let ext = output.extension().and_then(|s| s.to_str()).unwrap_or("svg");
    let parent = output.parent().unwrap_or_else(|| std::path::Path::new(""));

    let digits = pages.len().to_string().len();
    for (index, page) in pages.iter().enumerate() {
        let page_number = index + 1;
        let file_name = format!("{stem}.page{page_number:0digits$}.{ext}");
        let page_path = parent.join(file_name);
        std::fs::write(&page_path, &page.svg)
            .map_err(|e| format!("Failed to write {}: {e}", page_path.display()))?;
        eprintln!("Written to {}", page_path.display());
    }
    Ok(())
}

pub(crate) fn write_render_binary(
    bytes: &[u8],
    output: Option<&std::path::Path>,
) -> Result<(), String> {
    use std::io::Write;
    if let Some(out_path) = output {
        std::fs::write(out_path, bytes)
            .map_err(|e| format!("Failed to write {}: {e}", out_path.display()))?;
        eprintln!("Written to {}", out_path.display());
    } else {
        std::io::stdout()
            .write_all(bytes)
            .map_err(|e| format!("Failed to write to stdout: {e}"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::parse_color_map;

    #[test]
    fn color_map_accepts_every_documented_form() {
        for color in ["#abc", "#abcd", "#aabbcc", "#aabbccdd", "rebeccapurple"] {
            let map = parse_color_map(&format!("war={color}")).expect(color);
            assert_eq!(map.get("war").map(String::as_str), Some(color));
        }
    }

    #[test]
    fn color_map_rejects_duplicate_tag() {
        for raw in ["war=red,war=blue", "war=red, war =blue", "war=red,war=red"] {
            let err = parse_color_map(raw).expect_err(raw);
            assert!(err.contains("Duplicate tag 'war'"), "{err}");
        }
    }

    #[test]
    fn color_map_rejects_invalid_color() {
        for color in ["#zzz", "#12345", "", "url(x)"] {
            let err = parse_color_map(&format!("war={color}")).expect_err(color);
            assert!(err.contains("war"), "{err}");
        }
    }
}
