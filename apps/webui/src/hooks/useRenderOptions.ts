import { useMemo } from 'react'
import type { Settings } from '../lib/settings'
import type { RenderOptions } from '../wasmLoader'

export function useRenderOptions(settings: Settings): RenderOptions {
  return useMemo(
    () => ({
      orientation: settings.svgOrientation,
      grid: settings.svgGrid,
      theme: settings.svgTheme,
      showEventLabels: settings.svgShowEventLabels,
      layoutStyle: settings.svgLayoutStyle,
      showLegend: settings.svgShowLegend,
      showTable: settings.svgShowTable,
      // 0 は WASM 側でレンダラの既定値になる。
      laneHeight: settings.svgLaneHeight,
      // SVG の aria-label の接頭辞を UI の言語に合わせる（#1226）。
      locale: settings.locale,
    }),
    [
      settings.svgOrientation,
      settings.svgGrid,
      settings.svgTheme,
      settings.svgShowEventLabels,
      // 依存配列に入れ忘れると、設定を変えても再レンダリングされない（#752）。
      settings.svgLayoutStyle,
      settings.svgShowLegend,
      settings.svgShowTable,
      settings.svgLaneHeight,
      settings.locale,
    ]
  )
}
