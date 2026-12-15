/// The player's scene editor: each scene's name and length, saved straight
/// into the page's `data-label` / `data-duration` (`motionScenes.ts`).
/// Anything beyond that (pace inside a scene, wording, colours) is a chat
/// request, which the hint under the list says.

import { useEffect, useMemo, useRef, useState, type FormEvent, type KeyboardEvent } from 'react';
import { useT } from '../../i18n';
import {
  clampSceneSeconds,
  formatSceneSeconds,
  MOTION_MAX_SCENE_S,
  MOTION_MIN_SCENE_S,
  totalAfterEdits,
  type SceneEdit,
} from './motionScenes';

export interface EditableScene {
  id: string;
  label: string;
  duration: number;
}

/** `changed`: the page no longer matches what the editor showed. */
export type SceneSaveResult = 'saved' | 'changed';

export interface MotionSceneEditorProps {
  scenes: readonly EditableScene[];
  onSave: (edits: Map<number, SceneEdit>) => Promise<SceneSaveResult>;
  onClose: () => void;
}

interface Row {
  label: string;
  seconds: string;
}

export function MotionSceneEditor({ scenes, onSave, onClose }: MotionSceneEditorProps) {
  const t = useT();
  const [rows, setRows] = useState<Row[]>(() =>
    scenes.map((s) => ({ label: s.label, seconds: formatSceneSeconds(s.duration) })),
  );
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const firstRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    firstRef.current?.focus();
  }, []);

  const edits = useMemo(() => {
    const out = new Map<number, SceneEdit>();
    rows.forEach((row, i) => {
      const scene = scenes[i];
      if (!scene) return;
      const edit: SceneEdit = {};
      if (row.label.trim() !== scene.label.trim()) edit.label = row.label;
      const n = Number.parseFloat(row.seconds.replace(',', '.'));
      if (Number.isFinite(n) && clampSceneSeconds(n) !== clampSceneSeconds(scene.duration)) {
        edit.duration = n;
      }
      if (edit.label != null || edit.duration != null) out.set(i, edit);
    });
    return out;
  }, [rows, scenes]);

  const total = totalAfterEdits(
    scenes.map((s) => s.duration),
    edits,
  );

  const update = (i: number, patch: Partial<Row>) =>
    setRows((current) => current.map((row, j) => (j === i ? { ...row, ...patch } : row)));

  const submit = (e: FormEvent) => {
    e.preventDefault();
    void save();
  };

  const save = async () => {
    if (busy || edits.size === 0) return;
    setBusy(true);
    setError('');
    try {
      const result = await onSave(edits);
      if (result === 'changed') {
        setError(t('artifacts.motion.scenes.changed'));
        setBusy(false);
        return;
      }
      onClose();
    } catch (err) {
      setError(t('artifacts.motion.scenes.saveFailed', { reason: err instanceof Error ? err.message : String(err) }));
      setBusy(false);
    }
  };

  // Escape closes the editor, not the document panel around it.
  const onKeyDown = (e: KeyboardEvent<HTMLFormElement>) => {
    if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      onClose();
    }
    // The player's own keys (Space, K, arrows) stay with the inputs here.
    e.stopPropagation();
  };

  return (
    <form
      className="motion-scenes"
      role="dialog"
      aria-label={t('artifacts.motion.scenes.title')}
      onSubmit={submit}
      onKeyDownCapture={(e) => {
        if (e.key === 'Escape') onKeyDown(e);
      }}
      onKeyDown={onKeyDown}
    >
      <div className="motion-scenes-title">{t('artifacts.motion.scenes.title')}</div>
      <ol className="motion-scenes-list">
        {rows.map((row, i) => (
          <li key={`${scenes[i]?.id ?? i}-${i}`} className="motion-scenes-row">
            <span className="motion-scenes-n" aria-hidden="true">
              {i + 1}
            </span>
            <input
              ref={i === 0 ? firstRef : undefined}
              className="motion-scenes-name"
              type="text"
              value={row.label}
              placeholder={scenes[i]?.id}
              aria-label={t('artifacts.motion.scenes.name', { n: i + 1 })}
              onChange={(e) => update(i, { label: e.currentTarget.value })}
              disabled={busy}
            />
            <input
              className="motion-scenes-seconds"
              type="number"
              inputMode="decimal"
              min={MOTION_MIN_SCENE_S}
              max={MOTION_MAX_SCENE_S}
              step={0.5}
              value={row.seconds}
              aria-label={t('artifacts.motion.scenes.length', { n: i + 1 })}
              onChange={(e) => update(i, { seconds: e.currentTarget.value })}
              disabled={busy}
            />
            <span className="motion-scenes-unit" aria-hidden="true">
              {t('artifacts.motion.scenes.unit')}
            </span>
          </li>
        ))}
      </ol>
      <p className="motion-scenes-hint">{t('artifacts.motion.scenes.hint')}</p>
      {error && (
        <p className="motion-scenes-error" role="alert">
          {error}
        </p>
      )}
      <div className="motion-scenes-footer">
        <span className="motion-scenes-total">
          {t('artifacts.motion.scenes.total', { seconds: formatSceneSeconds(total) })}
        </span>
        <button type="button" className="btn ghost" onClick={onClose} disabled={busy}>
          {t('artifacts.motion.scenes.cancel')}
        </button>
        <button type="button" className="btn primary" disabled={busy || edits.size === 0} onClick={() => void save()}>
          {t('artifacts.motion.scenes.save')}
        </button>
      </div>
    </form>
  );
}
