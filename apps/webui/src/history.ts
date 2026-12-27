export type SnapshotKind = 'auto' | 'manual'

export type Snapshot = {
  id: string
  kind: SnapshotKind
  source: string
  label: string
  createdAt: number
}

const HISTORY_AUTO_KEY = 'tdsl:editor:history'
const HISTORY_MANUAL_KEY = 'tdsl:editor:history:manual'
const AUTO_MAX = 5
const AUTO_INTERVAL_MS = 5 * 60 * 1000

function isSnapshot(v: unknown): v is Snapshot {
  if (typeof v !== 'object' || v === null) return false
  const o = v as Record<string, unknown>
  return (
    typeof o.id === 'string' &&
    (o.kind === 'auto' || o.kind === 'manual') &&
    typeof o.source === 'string' &&
    typeof o.label === 'string' &&
    typeof o.createdAt === 'number'
  )
}

// 不正なデータを見つけたら、上書きされる前に退避キーへ原文を残す（既にあれば保持）
function backupCorrupt(key: string, raw: string): void {
  try {
    const backupKey = `${key}:corrupt`
    if (localStorage.getItem(backupKey) === null) {
      localStorage.setItem(backupKey, raw)
    }
  } catch {
    // ignore
  }
}

function readSnapshots(key: string): Snapshot[] {
  let raw: string | null
  try {
    raw = localStorage.getItem(key)
  } catch {
    // ストレージ読み取り失敗は原文が得られないため退避不可
    return []
  }
  if (!raw) return []
  let parsed: unknown
  try {
    parsed = JSON.parse(raw)
  } catch {
    // 構文エラーの原文も上書きされる前に退避する
    backupCorrupt(key, raw)
    return []
  }
  if (!Array.isArray(parsed)) {
    backupCorrupt(key, raw)
    return []
  }
  const valid = parsed.filter(isSnapshot)
  if (valid.length !== parsed.length) backupCorrupt(key, raw)
  return valid
}

// 保存に成功したかを返す（quota 超過・プライベートブラウジングでは false）
function writeSnapshots(key: string, snaps: Snapshot[]): boolean {
  try {
    localStorage.setItem(key, JSON.stringify(snaps))
    return true
  } catch {
    return false
  }
}

function makeId(): string {
  return `${Date.now()}-${Math.random().toString(36).slice(2, 7)}`
}

function formatDate(ts: number): string {
  const d = new Date(ts)
  const pad = (n: number) => String(n).padStart(2, '0')
  return `${d.getFullYear()}/${pad(d.getMonth() + 1)}/${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`
}

export function readAutoSnapshots(): Snapshot[] {
  return readSnapshots(HISTORY_AUTO_KEY)
}

export function readManualSnapshots(): Snapshot[] {
  return readSnapshots(HISTORY_MANUAL_KEY)
}

export function pushAutoSnapshot(source: string, reason: string): void {
  const snaps = readSnapshots(HISTORY_AUTO_KEY)
  const snap: Snapshot = {
    id: makeId(),
    kind: 'auto',
    source,
    label: `${reason} — ${formatDate(Date.now())}`,
    createdAt: Date.now(),
  }
  const updated = [snap, ...snaps].slice(0, AUTO_MAX)
  writeSnapshots(HISTORY_AUTO_KEY, updated)
}

// 前回の自動保存から AUTO_INTERVAL_MS が経つまでの残り時間（経過済みなら 0）
export function autoSnapshotWaitMs(lastAutoMs: number): number {
  return Math.max(0, AUTO_INTERVAL_MS - (Date.now() - lastAutoMs))
}

export function shouldAutoSnapshot(
  source: string,
  lastAutoMs: number
): boolean {
  if (Date.now() - lastAutoMs < AUTO_INTERVAL_MS) return false
  const snaps = readSnapshots(HISTORY_AUTO_KEY)
  if (snaps.length === 0) return true
  return snaps[0].source !== source
}

export function pushManualSnapshot(
  source: string,
  label: string,
  fallbackPrefix: string
): Snapshot | null {
  const snaps = readSnapshots(HISTORY_MANUAL_KEY)
  const snap: Snapshot = {
    id: makeId(),
    kind: 'manual',
    source,
    label: label || `${fallbackPrefix} — ${formatDate(Date.now())}`,
    createdAt: Date.now(),
  }
  // 保存に失敗したら null を返し、呼び出し側が成功通知を出さないようにする
  return writeSnapshots(HISTORY_MANUAL_KEY, [snap, ...snaps]) ? snap : null
}

// 保存に成功したかを返す
export function renameManualSnapshot(id: string, label: string): boolean {
  const snaps = readSnapshots(HISTORY_MANUAL_KEY)
  return writeSnapshots(
    HISTORY_MANUAL_KEY,
    snaps.map((s) => (s.id === id ? { ...s, label } : s))
  )
}

// 保存に成功したかを返す
export function deleteManualSnapshot(id: string): boolean {
  const snaps = readSnapshots(HISTORY_MANUAL_KEY)
  return writeSnapshots(
    HISTORY_MANUAL_KEY,
    snaps.filter((s) => s.id !== id)
  )
}

// 両キーの削除を試み、すべて成功したかを返す（片方が失敗しても残りは試行する）
export function clearAllHistory(): boolean {
  let ok = true
  for (const key of [HISTORY_AUTO_KEY, HISTORY_MANUAL_KEY]) {
    try {
      localStorage.removeItem(key)
    } catch {
      ok = false
    }
  }
  return ok
}
