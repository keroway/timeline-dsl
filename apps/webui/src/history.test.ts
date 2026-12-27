import { beforeEach, describe, expect, it, vi } from 'vitest'
import {
  clearAllHistory,
  deleteManualSnapshot,
  pushAutoSnapshot,
  pushManualSnapshot,
  readAutoSnapshots,
  readManualSnapshots,
  renameManualSnapshot,
  type Snapshot,
  shouldAutoSnapshot,
} from './history'

function pushManual(source: string, label: string): Snapshot {
  const snap = pushManualSnapshot(source, label, '手動保存')
  if (!snap) throw new Error('pushManualSnapshot が null を返した')
  return snap
}

beforeEach(() => {
  localStorage.clear()
})

describe('pushAutoSnapshot', () => {
  it('スナップショットを保存できる', () => {
    pushAutoSnapshot('src1', 'load')
    const snaps = readAutoSnapshots()
    expect(snaps).toHaveLength(1)
    expect(snaps[0].source).toBe('src1')
    expect(snaps[0].kind).toBe('auto')
  })

  it('新しいスナップショットが先頭に挿入される', () => {
    pushAutoSnapshot('src1', 'load')
    pushAutoSnapshot('src2', 'load')
    const snaps = readAutoSnapshots()
    expect(snaps[0].source).toBe('src2')
    expect(snaps[1].source).toBe('src1')
  })

  it('上限 5 件を超えると古いものが切り詰められる', () => {
    for (let i = 0; i < 7; i++) {
      pushAutoSnapshot(`src${i}`, 'load')
    }
    const snaps = readAutoSnapshots()
    expect(snaps).toHaveLength(5)
    expect(snaps[0].source).toBe('src6')
  })
})

describe('shouldAutoSnapshot', () => {
  it('前回から interval 未満なら false', () => {
    const now = Date.now()
    expect(shouldAutoSnapshot('src', now - 1000)).toBe(false)
  })

  it('スナップショットが空なら true', () => {
    const old = Date.now() - 10 * 60 * 1000
    expect(shouldAutoSnapshot('src', old)).toBe(true)
  })

  it('最新スナップショットと同じソースなら false', () => {
    const old = Date.now() - 10 * 60 * 1000
    pushAutoSnapshot('src', 'load')
    expect(shouldAutoSnapshot('src', old)).toBe(false)
  })

  it('最新スナップショットと異なるソースなら true', () => {
    const old = Date.now() - 10 * 60 * 1000
    pushAutoSnapshot('src-old', 'load')
    expect(shouldAutoSnapshot('src-new', old)).toBe(true)
  })
})

describe('pushManualSnapshot', () => {
  it('スナップショットを保存して返す', () => {
    const snap = pushManual('src', 'ラベル')
    expect(snap.source).toBe('src')
    expect(snap.label).toBe('ラベル')
    expect(snap.kind).toBe('manual')
    expect(readManualSnapshots()).toHaveLength(1)
  })

  it('空ラベルはデフォルトラベルになる', () => {
    const snap = pushManual('src', '')
    expect(snap.label).toContain('手動保存')
  })

  it('setItem が QuotaExceededError なら null を返し既存履歴を保つ', () => {
    pushManual('keep', 'keep')
    vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {
      throw new DOMException('quota', 'QuotaExceededError')
    })
    expect(pushManualSnapshot('src', 'x', '手動保存')).toBeNull()
    vi.restoreAllMocks()
    expect(readManualSnapshots()).toHaveLength(1)
    expect(readManualSnapshots()[0].source).toBe('keep')
  })
})

describe('renameManualSnapshot', () => {
  it('指定 ID のラベルを変更できる', () => {
    const snap = pushManual('src', 'old')
    expect(renameManualSnapshot(snap.id, 'new')).toBe(true)
    const snaps = readManualSnapshots()
    expect(snaps[0].label).toBe('new')
  })

  it('setItem が失敗したら false を返し元の履歴を保つ', () => {
    const snap = pushManual('src', 'old')
    vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {
      throw new DOMException('quota', 'QuotaExceededError')
    })
    expect(renameManualSnapshot(snap.id, 'new')).toBe(false)
    vi.restoreAllMocks()
    expect(readManualSnapshots()).toEqual([snap])
  })
})

describe('deleteManualSnapshot', () => {
  it('指定 ID のスナップショットを削除できる', () => {
    const s1 = pushManual('src1', 'a')
    const s2 = pushManual('src2', 'b')
    expect(deleteManualSnapshot(s1.id)).toBe(true)
    const snaps = readManualSnapshots()
    expect(snaps).toHaveLength(1)
    expect(snaps[0].id).toBe(s2.id)
  })

  it('setItem が失敗したら false を返し元の履歴を保つ', () => {
    const snap = pushManual('src', 'a')
    vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {
      throw new DOMException('quota', 'QuotaExceededError')
    })
    expect(deleteManualSnapshot(snap.id)).toBe(false)
    vi.restoreAllMocks()
    expect(readManualSnapshots()).toEqual([snap])
  })
})

describe('clearAllHistory', () => {
  it('auto / manual 両方をクリアする', () => {
    pushAutoSnapshot('src', 'load')
    pushManual('src', 'a')
    expect(clearAllHistory()).toBe(true)
    expect(readAutoSnapshots()).toHaveLength(0)
    expect(readManualSnapshots()).toHaveLength(0)
  })

  it('最初の removeItem が失敗したら false を返し、データは残る', () => {
    pushAutoSnapshot('src', 'load')
    pushManual('src', 'a')
    vi.spyOn(Storage.prototype, 'removeItem').mockImplementationOnce(() => {
      throw new DOMException('denied', 'SecurityError')
    })
    expect(clearAllHistory()).toBe(false)
    expect(readAutoSnapshots()).toHaveLength(1)
    // 残りのキーは削除を試行する
    expect(readManualSnapshots()).toHaveLength(0)
    vi.restoreAllMocks()
  })

  it('片方の削除後に失敗したら false を返す', () => {
    pushAutoSnapshot('src', 'load')
    pushManual('src', 'a')
    const orig = Storage.prototype.removeItem
    vi.spyOn(Storage.prototype, 'removeItem').mockImplementation(function (
      this: Storage,
      key: string
    ) {
      if (key.endsWith(':manual')) throw new Error('denied')
      orig.call(this, key)
    })
    expect(clearAllHistory()).toBe(false)
    expect(readAutoSnapshots()).toHaveLength(0)
    expect(readManualSnapshots()).toHaveLength(1)
    vi.restoreAllMocks()
  })
})

describe('localStorage 障害耐性', () => {
  it('getItem が throw しても空配列を返す', () => {
    vi.spyOn(Storage.prototype, 'getItem').mockImplementation(() => {
      throw new Error('storage error')
    })
    expect(readAutoSnapshots()).toEqual([])
    vi.restoreAllMocks()
  })

  it('setItem が throw してもエラーを伝播しない', () => {
    vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {
      throw new Error('quota exceeded')
    })
    expect(() => pushAutoSnapshot('src', 'load')).not.toThrow()
    vi.restoreAllMocks()
  })
})

describe('不正な保存データ', () => {
  const KEY = 'tdsl:editor:history'

  it.each([
    ['null', 'null'],
    ['オブジェクト', '{}'],
    ['null 要素のみ', '[null]'],
    [
      'フィールド不正',
      '[{"id":1,"kind":"auto","source":"s","label":"l","createdAt":1}]',
    ],
  ])('%s は空配列として扱い TypeError にならない', (_name, raw) => {
    localStorage.setItem(KEY, raw)
    expect(readAutoSnapshots()).toEqual([])
    expect(() => pushAutoSnapshot('s', 'r')).not.toThrow()
    localStorage.setItem(KEY, raw)
    expect(() => shouldAutoSnapshot('s', 0)).not.toThrow()
  })

  it('不正データは上書き前に退避キーへ残る', () => {
    localStorage.setItem(KEY, '{}')
    pushAutoSnapshot('s', 'r')
    expect(localStorage.getItem(`${KEY}:corrupt`)).toBe('{}')
    expect(readAutoSnapshots()).toHaveLength(1)
  })

  it('JSON 構文エラーの原文も保存前に退避キーへ残る（auto）', () => {
    localStorage.setItem(KEY, '{broken-json')
    expect(readAutoSnapshots()).toEqual([])
    pushAutoSnapshot('s', 'r')
    expect(localStorage.getItem(`${KEY}:corrupt`)).toBe('{broken-json')
    expect(readAutoSnapshots()).toHaveLength(1)
  })

  it('JSON 構文エラーの原文も保存前に退避キーへ残る（manual）', () => {
    const manualKey = 'tdsl:editor:history:manual'
    localStorage.setItem(manualKey, '{broken-json')
    expect(readManualSnapshots()).toEqual([])
    pushManual('s', 'l')
    expect(localStorage.getItem(`${manualKey}:corrupt`)).toBe('{broken-json')
    expect(readManualSnapshots()).toHaveLength(1)
  })

  it('既存の退避値は構文エラー時も上書きしない', () => {
    localStorage.setItem(`${KEY}:corrupt`, 'old')
    localStorage.setItem(KEY, '{broken-json')
    pushAutoSnapshot('s', 'r')
    expect(localStorage.getItem(`${KEY}:corrupt`)).toBe('old')
  })

  it('正常要素は残し、不正要素だけ除外する', () => {
    const good = {
      id: 'a',
      kind: 'auto',
      source: 's',
      label: 'l',
      createdAt: 1,
    }
    localStorage.setItem(KEY, JSON.stringify([good, null]))
    expect(readAutoSnapshots()).toEqual([good])
  })
})
