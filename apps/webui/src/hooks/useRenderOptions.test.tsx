import { act, createElement } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { DEBOUNCE_MS } from '../lib/constants'
import type { Translator } from '../lib/i18n'
import { SETTINGS_DEFAULTS, type Settings } from '../lib/settings'
import { useCompiler } from './useCompiler'
import { type ExportApi, useExport } from './useExport'
import type { FileHandleApi } from './useFileHandle'
import { useRenderOptions } from './useRenderOptions'

const renderSvgWithOptionsAsync = vi.fn(async () => '<svg/>')
const renderHtmlWithOptionsAsync = vi.fn(async () => '<html/>')

vi.mock('../wasmLoader', () => ({
  getWorkerClient: () => ({
    checkSourceAsync: async () => [],
    lintSourceAsync: async () => [],
    renderSvgWithOptionsAsync,
    renderHtmlWithOptionsAsync,
  }),
}))

vi.mock('../lib/svgExport', () => ({
  svgToPngBlob: vi.fn(),
  triggerDownload: vi.fn(),
}))

// React reads this flag to allow act() outside of a test renderer.
// Don't start this statement with `;(`: rolldown 1.6 moves that `;` behind the
// comment, and Vitest then hoists the vi.mock() above without it.
Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true })

const SOURCE = 'timeline "t"'
let exportApi: ExportApi

function Probe({ settings }: { settings: Settings }) {
  const renderOpts = useRenderOptions(settings)
  const { svgContent, isCurrent } = useCompiler(SOURCE, true, 1, renderOpts)
  exportApi = useExport(
    SOURCE,
    svgContent,
    true,
    renderOpts,
    vi.fn(),
    {} as FileHandleApi,
    ((key: string) => key) as Translator,
    async () => true,
    isCurrent
  )
  return null
}

describe('UI 言語の SVG / HTML 出力への反映（#1226）', () => {
  let root: Root

  const mount = async (settings: Settings) => {
    await act(async () => {
      root.render(createElement(Probe, { settings }))
    })
    await act(async () => {
      await vi.advanceTimersByTimeAsync(DEBOUNCE_MS)
    })
  }

  beforeEach(() => {
    vi.useFakeTimers()
    vi.clearAllMocks()
    root = createRoot(document.createElement('div'))
  })

  afterEach(async () => {
    await act(async () => root.unmount())
    vi.useRealTimers()
  })

  it('ソースを変えず言語を切り替えると、新しい locale で SVG を再描画し HTML を出力する', async () => {
    for (const locale of ['ja', 'en', 'ja'] as const) {
      renderSvgWithOptionsAsync.mockClear()
      renderHtmlWithOptionsAsync.mockClear()

      await mount({ ...SETTINGS_DEFAULTS, locale })
      await act(async () => {
        await exportApi.downloadHtml()
      })

      expect(renderSvgWithOptionsAsync).toHaveBeenLastCalledWith(
        SOURCE,
        1,
        expect.objectContaining({ locale })
      )
      expect(renderHtmlWithOptionsAsync).toHaveBeenLastCalledWith(
        SOURCE,
        expect.objectContaining({ locale })
      )
    }
  })

  it.each([
    ['svgShowTable', { svgShowTable: true }, { showTable: true }],
    ['svgLaneHeight', { svgLaneHeight: 100 }, { laneHeight: 100 }],
  ] as const)(
    '%s だけを変えると SVG を再描画し、HTML にも同じ値を渡す（#1227）',
    async (_name, patch, expected) => {
      await mount(SETTINGS_DEFAULTS)
      expect(renderSvgWithOptionsAsync).toHaveBeenLastCalledWith(
        SOURCE,
        1,
        expect.objectContaining({ showTable: false, laneHeight: 0 })
      )
      renderSvgWithOptionsAsync.mockClear()

      await mount({ ...SETTINGS_DEFAULTS, ...patch })
      await act(async () => {
        await exportApi.downloadHtml()
      })

      expect(renderSvgWithOptionsAsync).toHaveBeenLastCalledWith(
        SOURCE,
        1,
        expect.objectContaining(expected)
      )
      expect(renderHtmlWithOptionsAsync).toHaveBeenLastCalledWith(
        SOURCE,
        expect.objectContaining(expected)
      )
    }
  )
})
