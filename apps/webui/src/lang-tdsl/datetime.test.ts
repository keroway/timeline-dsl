import { describe, expect, it } from 'vitest'
import grammar from '../../../../editors/vscode/syntaxes/tdsl.tmLanguage.json'
import { tdsl } from './index.ts'

// grammar.pest の date_time_lit が受理する形（秒・オフセットは任意）
const LITERALS = [
  '1969-07-20T20:17',
  '1969-07-20T20:17:40',
  '1969-07-20T20:17Z',
  '1969-07-20T20:17:40Z',
  '1969-07-20T20:17:40+09:00',
  '2024-06-10T10:00+09:00',
  '2024-06-10T10:00-05:00',
  '-0206-01-01T00:00:00Z',
]

function webuiNumbers(source: string): string[] {
  const numbers: string[] = []
  tdsl()
    .language.parser.parse(source)
    .iterate({
      enter: (node) => {
        if (node.name === 'number')
          numbers.push(source.slice(node.from, node.to))
      },
    })
  return numbers
}

function vscodeNumbers(source: string): string[] {
  const pattern = new RegExp(grammar.repository.number.match, 'g')
  return Array.from(source.matchAll(pattern), (match) => match[0])
}

describe.each([
  ['WebUI', webuiNumbers],
  ['VS Code', vscodeNumbers],
])('%s の日時ハイライト', (_name, numbers) => {
  it.each(LITERALS)('%s を単一トークンにする', (literal) => {
    expect(numbers(literal)).toEqual([literal])
  })

  it.each(LITERALS)('%s は範囲区切り .. を消費しない', (literal) => {
    expect(numbers(`${literal}..${literal};`)).toEqual([literal, literal])
  })
})
