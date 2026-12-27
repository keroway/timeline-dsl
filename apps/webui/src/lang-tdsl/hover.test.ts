import { describe, expect, it } from 'vitest'
import { analyzeSource, keywordDoc } from './hover.ts'

describe('ホバー用のソース解析', () => {
  it('コメントアウトした lane は定義として扱わない', () => {
    const { lanes } = analyzeSource(
      [
        'lane "Active" as a {}',
        '// lane "Old" as a {}',
        '/* lane "Draft" as b {} */',
      ].join('\n')
    )
    expect(lanes.get('a')?.label).toBe('Active')
    expect(lanes.has('b')).toBe(false)
  })

  // 走査が入力長の二乗になると、この大きさではテストのタイムアウトを超える。
  it.each(['/*a', '\\"'])(
    '閉じていない %s が大量に続いても解析が終わる',
    (unit) => {
      const src = `lane "Active" as a {}\n"${unit.repeat(200_000)}`
      expect(analyzeSource(src).lanes.get('a')?.label).toBe('Active')
      const bare = `lane "Active" as a {}\n${unit.repeat(200_000)}`
      expect(analyzeSource(bare).lanes.get('a')?.label).toBe('Active')
    }
  )

  it('文字列内のコメント記号は保持する', () => {
    const { lanes } = analyzeSource(
      [
        'lane "http://example.com" as a {}',
        'lane "x /* y" as b {}',
        'lane "say \\"//\\"" as c {}',
        'lane "z */" as d {}',
      ].join('\n')
    )
    expect(lanes.get('a')?.label).toBe('http://example.com')
    expect(lanes.get('b')?.label).toBe('x /* y')
    expect(lanes.get('d')?.label).toBe('z */')
  })
})

describe('キーワードのホバー説明', () => {
  it('timeline はメタ情報をブロック内、アイテムをブロック外に書くと説明する', () => {
    const doc = keywordDoc('timeline')
    expect(doc).toContain(
      'ブロック内に書くのは title / unit / range / calendar / color_map のみ'
    )
    expect(doc).toContain(
      'lane と span / event / event_range はブロックの外（トップレベル）に書く'
    )
  })

  it('merge_by_source は既定で ID 衝突をエラーにすると説明する', () => {
    const doc = keywordDoc('merge_by_source')
    expect(doc).toContain('既定')
    expect(doc).toContain('ID が衝突した場合はエラー')
  })

  it('overwrite_imported は上書きとエラーの条件を説明する', () => {
    const doc = keywordDoc('overwrite_imported')
    expect(doc).toContain('インポート済みのアイテムなら上書き')
    expect(doc).toContain('手動定義との衝突はエラー')
  })

  it('keep_manual は ID 衝突時に既存を保持すると説明する', () => {
    expect(keywordDoc('keep_manual')).toContain('既存のアイテムを保持')
  })

  it('unit は 6 種の単位をすべて列挙する', () => {
    expect(keywordDoc('unit')).toContain(
      'year / month / day / hour / minute / second'
    )
  })

  it('説明の無い語とプロトタイプ由来の名前には何も返さない', () => {
    expect(keywordDoc('unknown_word')).toBeUndefined()
    expect(keywordDoc('constructor')).toBeUndefined()
  })
})
