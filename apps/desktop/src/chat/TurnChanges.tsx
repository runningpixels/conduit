/// "Changed N files" under a turn that changed files in the chat's folder:
/// the list with a diff per file, and Undo / Redo (see Rust `checkpoints`).

import { useEffect, useState } from 'react';
import type { ChangedFile, FileChangeKind, UndoUnavailable } from '@conduit/config-schema';
import { getTurnChanges, getTurnFileDiff, undoTurnChanges } from '../ipc/client';
import type { TurnFileSides, UndoReport } from '../ipc/contracts';
import { FileDiff } from '../workflows/FileDiff';
import { useT } from '../i18n';

interface TurnChangesProps {
  conversationId: string;
  requestId: string;
  files: ChangedFile[];
  total: number;
  unavailable?: UndoUnavailable;
}

const KIND_KEY: Record<FileChangeKind, string> = {
  added: 'chat.changes.kind.added',
  modified: 'chat.changes.kind.modified',
  deleted: 'chat.changes.kind.deleted',
};

const UNAVAILABLE_KEY: Record<UndoUnavailable, string> = {
  tooManyFiles: 'chat.changes.unavailable.tooManyFiles',
  tooLarge: 'chat.changes.unavailable.tooLarge',
  failed: 'chat.changes.unavailable.failed',
};

export function TurnChanges({ conversationId, requestId, files, total, unavailable }: TurnChangesProps) {
  const t = useT();
  const [open, setOpen] = useState(false);
  /** null: not saved (any more), so no Undo. undefined: still loading. */
  const [undone, setUndone] = useState<boolean | null | undefined>(unavailable ? null : undefined);
  const [busy, setBusy] = useState(false);
  const [report, setReport] = useState<UndoReport | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (unavailable) return;
    let live = true;
    getTurnChanges(conversationId, requestId)
      .then((state) => live && setUndone(state ? state.undone : null))
      .catch(() => live && setUndone(null));
    return () => {
      live = false;
    };
  }, [conversationId, requestId, unavailable]);

  const toggle = async () => {
    if (busy || typeof undone !== 'boolean') return;
    setBusy(true);
    setError(null);
    try {
      const next = await undoTurnChanges(conversationId, requestId, !undone);
      setUndone(next.undone);
      setReport(next);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  if (total === 0 && unavailable) {
    return (
      <div className="turn-changes" data-testid="turn-changes">
        <p className="turn-changes-note">{t(UNAVAILABLE_KEY[unavailable])}</p>
      </div>
    );
  }

  return (
    <div className={`turn-changes${undone ? ' undone' : ''}`} data-testid="turn-changes">
      <div className="turn-changes-row">
        <button
          type="button"
          className="turn-changes-summary"
          aria-expanded={open}
          onClick={() => setOpen((v) => !v)}
        >
          <span className="turn-changes-caret" aria-hidden="true">
            {open ? '▾' : '▸'}
          </span>
          {t('chat.changes.summary', { count: total })}
        </button>
        {undone ? <span className="turn-changes-badge">{t('chat.changes.undone')}</span> : null}
        {typeof undone === 'boolean' ? (
          <button type="button" className="act turn-changes-undo" disabled={busy} onClick={() => void toggle()}>
            {undone ? t('chat.changes.redo') : t('chat.changes.undo')}
          </button>
        ) : null}
      </div>
      {report && report.kept.length > 0 ? (
        <p className="turn-changes-note warn" role="status">
          {t('chat.changes.kept', { files: report.kept.join(', ') })}
        </p>
      ) : null}
      {report && report.failed.length > 0 ? (
        <p className="turn-changes-note err" role="status">
          {t('chat.changes.failed', { files: report.failed.map(([p, why]) => `${p} (${why})`).join(', ') })}
        </p>
      ) : null}
      {error ? (
        <p className="turn-changes-note err" role="alert">
          {t('chat.changes.undoFailed', { error })}
        </p>
      ) : null}
      {open ? (
        <div className="turn-changes-body">
          <ul className="turn-changes-list" aria-label={t('chat.changes.listLabel')}>
            {files.map((file) => (
              <ChangedFileRow key={file.path} conversationId={conversationId} requestId={requestId} file={file} />
            ))}
          </ul>
          {total > files.length ? (
            <p className="turn-changes-note">{t('chat.changes.more', { count: total - files.length })}</p>
          ) : null}
          <p className="turn-changes-note">{t('chat.changes.limits')}</p>
        </div>
      ) : null}
    </div>
  );
}

function ChangedFileRow({
  conversationId,
  requestId,
  file,
}: {
  conversationId: string;
  requestId: string;
  file: ChangedFile;
}) {
  const t = useT();
  const [open, setOpen] = useState(false);
  const [sides, setSides] = useState<TurnFileSides | null | 'error'>(null);

  const toggle = () => {
    const next = !open;
    setOpen(next);
    if (next && sides === null) {
      getTurnFileDiff(conversationId, requestId, file.path)
        .then(setSides)
        .catch(() => setSides('error'));
    }
  };

  return (
    <li className="turn-changes-file">
      <button type="button" className="turn-changes-file-head" aria-expanded={open} onClick={toggle}>
        <span className={`turn-changes-kind ${file.change}`}>{t(KIND_KEY[file.change])}</span>
        <code>{file.path}</code>
      </button>
      {open ? (
        sides === 'error' ? (
          <p className="turn-changes-note err">{t('chat.changes.diffFailed')}</p>
        ) : sides === null ? null : sides.binary ? (
          <p className="turn-changes-note">{t('chat.changes.binary')}</p>
        ) : (
          <FileDiff previous={sides.before ?? undefined} content={sides.after ?? ''} />
        )
      ) : null}
    </li>
  );
}
