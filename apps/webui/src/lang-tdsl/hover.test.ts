import { describe, expect, it } from 'vitest'
import { keywordDoc } from './hover.ts'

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
