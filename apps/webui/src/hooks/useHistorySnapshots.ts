import {
  type Dispatch,
  type RefObject,
  type SetStateAction,
  useEffect,
  useRef,
  useState,
} from 'react'
import type { ToastVariant } from '../components/Toast'
import {
  autoSnapshotWaitMs,
  clearAllHistory,
  deleteManualSnapshot,
  pushAutoSnapshot,
  pushManualSnapshot,
  readAutoSnapshots,
  readManualSnapshots,
  renameManualSnapshot,
  type Snapshot,
  shouldAutoSnapshot,
} from '../history'
import { DEBOUNCE_MS } from '../lib/constants'
import type { Translator } from '../lib/i18n'

type Params = {
  source: string
  historyEnabled: boolean
  showToast: (message: string, variant?: ToastVariant) => void
  setSource: Dispatch<SetStateAction<string>>
  setShowHistory: Dispatch<SetStateAction<boolean>>
  skipAutoSaveRef: RefObject<boolean>
  t: Translator
}

export type HistoryApi = {
  autoSnaps: Snapshot[]
  manualSnaps: Snapshot[]
  renamingId: string | null
  renameValue: string
  setRenameValue: Dispatch<SetStateAction<string>>
  // テンプレート/ファイル読み込み直前に自動スナップショットを取る
  snapshotBeforeLoad: (label: string) => void
  handleSaveToHistory: () => void
  handleRestoreSnapshot: (src: string) => void
  handleRenameStart: (snap: Snapshot) => void
  handleRenameCommit: () => void
  cancelRename: () => void
  handleDeleteManual: (id: string) => void
  handleClearAllHistory: () => void
}

// 履歴スナップショット（自動 + 手動）の state とすべての操作を所有する。
export function useHistorySnapshots(params: Params): HistoryApi {
  const {
    source,
    historyEnabled,
    showToast,
    setSource,
    setShowHistory,
    skipAutoSaveRef,
    t,
  } = params

  const [autoSnaps, setAutoSnaps] = useState<Snapshot[]>(() =>
    readAutoSnapshots()
  )
  const [manualSnaps, setManualSnaps] = useState<Snapshot[]>(() =>
    readManualSnapshots()
  )
  const [renamingId, setRenamingId] = useState<string | null>(null)
  const [renameValue, setRenameValue] = useState('')
  const lastAutoSnapRef = useRef<number>(0)

  // Auto-snapshot on timed interval (5 min + diff present)
  useEffect(() => {
    if (!historyEnabled) return
    let timer: ReturnType<typeof setTimeout>
    // 5分未満で見送った場合は、残り時間後に最新ソースで再判定する
    const attempt = () => {
      const wait = autoSnapshotWaitMs(lastAutoSnapRef.current)
      if (wait > 0) {
        timer = setTimeout(attempt, wait)
        return
      }
      if (shouldAutoSnapshot(source, lastAutoSnapRef.current)) {
        pushAutoSnapshot(source, t('historyAutoSnapshotLabel'))
        lastAutoSnapRef.current = Date.now()
        setAutoSnaps(readAutoSnapshots())
      }
    }
    timer = setTimeout(attempt, DEBOUNCE_MS)
    return () => clearTimeout(timer)
  }, [source, historyEnabled, t])

  function snapshotBeforeLoad(label: string) {
    if (historyEnabled && source.trim()) {
      pushAutoSnapshot(source, label)
      lastAutoSnapRef.current = Date.now()
      setAutoSnaps(readAutoSnapshots())
    }
  }

  function handleSaveToHistory() {
    const datetime = new Date().toLocaleString()
    const snap = pushManualSnapshot(
      source,
      t.fmt('historyManualSnapshotLabel', { datetime }),
      t('historyManualSnapshotPrefix')
    )
    if (!snap) {
      showToast(t('historySaveFailed'), 'error')
      return
    }
    setManualSnaps(readManualSnapshots())
    showToast(t.fmt('historySavedToHistory', { label: snap.label }), 'success')
  }

  function handleRestoreSnapshot(src: string) {
    skipAutoSaveRef.current = true
    setSource(src)
    setShowHistory(false)
  }

  function handleRenameStart(snap: Snapshot) {
    setRenamingId(snap.id)
    setRenameValue(snap.label)
  }

  function handleRenameCommit() {
    if (renamingId && renameValue.trim()) {
      if (!renameManualSnapshot(renamingId, renameValue.trim())) {
        showToast(t('historyRenameFailed'), 'error')
      }
      setManualSnaps(readManualSnapshots())
    }
    setRenamingId(null)
    setRenameValue('')
  }

  function cancelRename() {
    setRenamingId(null)
    setRenameValue('')
  }

  function handleDeleteManual(id: string) {
    if (!deleteManualSnapshot(id)) {
      showToast(t('historyDeleteFailed'), 'error')
    }
    setManualSnaps(readManualSnapshots())
  }

  function handleClearAllHistory() {
    const ok = clearAllHistory()
    // 失敗・部分削除でも画面は実際の保存状態に合わせる
    setAutoSnaps(readAutoSnapshots())
    setManualSnaps(readManualSnapshots())
    if (!ok) {
      showToast(t('historyClearFailed'), 'error')
      return
    }
    showToast(t('historyClearedAll'), 'success')
  }

  return {
    autoSnaps,
    manualSnaps,
    renamingId,
    renameValue,
    setRenameValue,
    snapshotBeforeLoad,
    handleSaveToHistory,
    handleRestoreSnapshot,
    handleRenameStart,
    handleRenameCommit,
    cancelRename,
    handleDeleteManual,
    handleClearAllHistory,
  }
}
