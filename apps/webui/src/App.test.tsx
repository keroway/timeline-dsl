import { act, createElement, type ReactNode } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import App from './App'
import { ToastProvider } from './components/Toast'
import type { ExportApi } from './hooks/useExport'

const OPENED = 'timeline "opened"'
const TEMPLATE = 'timeline "template"'

vi.mock('./components/InitialSourceGate', () => ({
  InitialSourceGate: ({
    children,
  }: {
    children: (source: string) => ReactNode
  }) => children('timeline "initial"'),
}))
vi.mock('./hooks/useWasm', () => ({
  useWasm: () => ({ wasmReady: false, wasmError: null }),
}))
vi.mock('./hooks/useCompiler', () => ({
  useCompiler: () => ({
    svgContent: '',
    diagnostics: [],
    diagnosticsRef: { current: [] },
    isStalePreview: false,
    phase: 'idle',
    canExport: false,
    isCurrent: () => false,
  }),
}))
vi.mock('./hooks/usePwaLifecycle', () => ({
  usePwaLifecycle: () => ({ needRefresh: false }),
}))
vi.mock('./components/EditorPane', () => ({ EditorPane: () => null }))
vi.mock('./components/PreviewPanel', () => ({ PreviewPanel: () => null }))
vi.mock('./components/DiagnosticsPanel', () => ({
  DiagnosticsPanel: () => null,
}))
vi.mock('./components/Toolbar', () => ({
  Toolbar: (props: {
    onOpenFile: () => void
    onShowGallery: () => void
    onShowHistory: () => void
    exportApi: ExportApi
    currentFileName: string | null
  }) => (
    <div>
      <button type="button" id="open" onClick={props.onOpenFile} />
      <button type="button" id="gallery" onClick={props.onShowGallery} />
      <button type="button" id="history" onClick={props.onShowHistory} />
      <button
        type="button"
        id="save"
        onClick={() => props.exportApi.downloadTdsl()}
      />
      <output>{props.currentFileName}</output>
    </div>
  ),
}))
vi.mock('./components/GalleryModal', () => ({
  GalleryModal: (props: { onSelect: (source: string) => void }) => (
    <button
      type="button"
      id="template"
      onClick={() => props.onSelect(TEMPLATE)}
    />
  ),
}))
vi.mock('./components/HistoryModal', () => ({
  HistoryModal: (props: { onRestore: (source: string) => void }) => (
    <div>
      <button
        type="button"
        id="restore"
        onClick={() => props.onRestore(TEMPLATE)}
      />
      {/* 現在の内容と同じスナップショット（source が変化しない復元） */}
      <button
        type="button"
        id="restore-same"
        onClick={() => props.onRestore(OPENED)}
      />
    </div>
  ),
}))

// Don't start this statement with `;(` (see useCompiler.test.tsx).
Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true })

function makeHandle(name: string) {
  const write = vi.fn(async () => {})
  return {
    write,
    handle: {
      name,
      getFile: async () => ({ name, text: async () => OPENED }),
      createWritable: async () => ({ write, close: async () => {} }),
    },
  }
}

describe('App: ファイル以外から読み込んだ後の保存', () => {
  let container: HTMLDivElement
  let root: Root
  let opened: ReturnType<typeof makeHandle>
  let savedAs: ReturnType<typeof makeHandle>
  const showSaveFilePicker = vi.fn()

  const click = async (id: string) => {
    const button = container.querySelector<HTMLButtonElement>(`#${id}`)
    if (!button) throw new Error(`button not found: ${id}`)
    await act(async () => button.click())
  }

  const pressCtrlS = async () => {
    await act(async () => {
      document.dispatchEvent(
        new KeyboardEvent('keydown', { key: 's', ctrlKey: true })
      )
    })
  }

  beforeEach(async () => {
    localStorage.clear()
    opened = makeHandle('a.tdsl')
    savedAs = makeHandle('b.tdsl')
    showSaveFilePicker.mockReset()
    showSaveFilePicker.mockResolvedValue(savedAs.handle)
    vi.stubGlobal('showOpenFilePicker', async () => [opened.handle])
    vi.stubGlobal('showSaveFilePicker', showSaveFilePicker)
    container = document.createElement('div')
    document.body.append(container)
    root = createRoot(container)
    await act(async () => {
      root.render(createElement(ToastProvider, null, createElement(App)))
    })
    await click('open')
  })

  afterEach(async () => {
    await act(async () => root.unmount())
    container.remove()
    vi.unstubAllGlobals()
  })

  it('開いたファイルは保存で上書きする', async () => {
    await click('save')

    expect(opened.write).toHaveBeenCalledWith(OPENED)
    expect(showSaveFilePicker).not.toHaveBeenCalled()
  })

  const loaders = [
    ['テンプレート読み込み', ['gallery', 'template'], TEMPLATE],
    ['履歴の復元', ['history', 'restore'], TEMPLATE],
    ['内容が同じ履歴の復元', ['history', 'restore-same'], OPENED],
  ] as const
  const savers = [
    ['ツールバー保存', () => click('save')],
    ['Ctrl+S', pressCtrlS],
  ] as const

  for (const [loaderName, clicks, expected] of loaders) {
    for (const [saverName, save] of savers) {
      it(`${loaderName}の後の${saverName}は開いたファイルに書き込まない`, async () => {
        for (const id of clicks) await click(id)
        const shownName = container.querySelector('output')?.textContent

        await save()

        expect(opened.write).not.toHaveBeenCalled()
        expect(shownName).toBe('')
        expect(showSaveFilePicker).toHaveBeenCalledWith(
          expect.objectContaining({ suggestedName: 'timeline.tdsl' })
        )
        expect(savedAs.write).toHaveBeenCalledWith(expected)
      })
    }
  }
})
