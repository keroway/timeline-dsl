import { beforeAll, describe, expect, it, vi } from 'vitest'

const renderSvg = vi.fn(
  (_source: string, _scale: number, _opts: { locale?: string }) => '<svg/>'
)
const renderHtml = vi.fn(
  (_source: string, _opts: { locale?: string }) => '<html/>'
)

vi.mock('@keroway/tdsl-wasm', () => ({
  default: async () => {},
  JsRenderOptions: class {},
  render_svg_from_source_with_options: renderSvg,
  render_html_from_source_with_options: renderHtml,
}))

const workerScope = {
  postMessage: vi.fn(),
  onmessage: null as ((event: { data: unknown }) => void) | null,
}

describe('tdsl.worker の描画オプション変換', () => {
  beforeAll(async () => {
    vi.stubGlobal('self', workerScope)
    await import('./tdsl.worker')
    await vi.waitFor(() => expect(workerScope.onmessage).not.toBeNull())
  })

  it.each(['ja', 'en'])(
    'locale=%s を SVG と HTML の両方の jsOpts へ渡す',
    (locale) => {
      workerScope.onmessage?.({
        data: {
          id: 1,
          op: 'renderSvgWithOptions',
          args: ['src', 1, { locale }],
        },
      })
      workerScope.onmessage?.({
        data: { id: 2, op: 'renderHtmlWithOptions', args: ['src', { locale }] },
      })

      expect(renderSvg.mock.lastCall?.[2].locale).toBe(locale)
      expect(renderHtml.mock.lastCall?.[1].locale).toBe(locale)
    }
  )
})
