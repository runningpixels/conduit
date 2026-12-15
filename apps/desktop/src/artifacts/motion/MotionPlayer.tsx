/// The bar under a motion artifact: play/pause, the time, a scrubber with a
/// mark at each scene's start, the current scene, a loop toggle and, where
/// export is available, "Save as video" with its progress. Where the page can
/// be changed by hand, the scene name opens the scene editor.
///
/// Keys while the bar has focus: Space or K plays/pauses, ←/→ move one frame,
/// Shift+←/→ one second, Home/End jump to the ends.

import { useCallback, useRef, useState, type KeyboardEvent } from 'react';
import { useT } from '../../i18n';
import { CloseIcon, DownloadIcon, LoopIcon, PauseIcon, PlayIcon } from '../../icons';
import { formatMotionTime } from './motionMeta';
import type { MotionPlayer as Player } from './useMotionPlayer';
import { exportFraction, type MotionExporter } from './useMotionExport';
import { Menu } from '../../workspace/Menu';
import { MotionSceneEditor, type SceneSaveResult } from './MotionSceneEditor';
import type { SceneEdit } from './motionScenes';

export interface MotionPlayerProps {
  player: Player;
  /** Absent where a video can't be saved (not Windows yet). */
  exporter?: MotionExporter | null;
  /**
   * Saves scene names and lengths into the page. Absent where the page can't
   * be changed by hand (the streaming preview, or while a turn edits it).
   */
  onEditScenes?: (edits: Map<number, SceneEdit>) => Promise<SceneSaveResult>;
}

export function MotionPlayer({ player, exporter, onEditScenes }: MotionPlayerProps) {
  const t = useT();
  const { info, time, playing, loop } = player;
  const duration = info?.duration ?? 0;
  const fps = info?.fps ?? 30;
  const scenes = info?.scenes ?? [];
  // Not findLast: the macOS 12 WebKit we still support doesn't have it.
  let current: (typeof scenes)[number] | undefined;
  for (const s of scenes) if (time >= s.start - 1e-6) current = s;
  const currentLabel = current ? current.label || current.id : '';

  const onKeyDown = useCallback(
    (e: KeyboardEvent<HTMLDivElement>) => {
      if (e.ctrlKey || e.metaKey || e.altKey) return;
      const key = e.key;
      if (key === ' ' || key.toLowerCase() === 'k') {
        // A focused button already toggles on Space by itself.
        if (key === ' ' && (e.target as HTMLElement).tagName === 'BUTTON') return;
        e.preventDefault();
        player.toggle();
      } else if (key === 'ArrowLeft' || key === 'ArrowRight') {
        e.preventDefault();
        const dir = key === 'ArrowLeft' ? -1 : 1;
        if (e.shiftKey) {
          player.pause();
          player.seek(time + dir);
        } else player.step(dir);
      } else if (key === 'Home' || key === 'End') {
        e.preventDefault();
        player.pause();
        player.seek(key === 'Home' ? 0 : duration);
      }
    },
    [player, time, duration],
  );

  const ready = info != null;
  const [scenesOpen, setScenesOpen] = useState(false);
  const scenesTriggerRef = useRef<HTMLButtonElement>(null);
  const canEditScenes = onEditScenes != null && ready && scenes.length > 0;
  const closeScenes = useCallback(() => {
    setScenesOpen(false);
    scenesTriggerRef.current?.focus();
  }, []);
  const [saveMenuOpen, setSaveMenuOpen] = useState(false);
  const saveTriggerRef = useRef<HTMLButtonElement>(null);
  const exportState = exporter?.state ?? { status: 'idle' as const };
  const saving = exportState.status === 'saving';
  const percent = saving ? Math.floor(exportFraction(exportState.progress) * 100) : 0;
  const notice =
    exportState.status === 'saving'
      ? exportState.progress && exportState.progress.phase !== 'preparing'
        ? t('artifacts.motion.saving', { percent })
        : t('artifacts.motion.preparing')
      : exportState.status === 'saved'
        ? t('artifacts.motion.saved', { name: exportState.name })
        : exportState.status === 'failed'
          ? t('artifacts.motion.saveFailed', { reason: exportState.reason })
          : '';
  return (
    <div className="motion-player" role="group" aria-label={t('artifacts.motion.player')} onKeyDown={onKeyDown}>
      <button
        type="button"
        className="icon-btn motion-player-play"
        aria-label={playing ? t('artifacts.motion.pause') : t('artifacts.motion.play')}
        title={playing ? t('artifacts.motion.pause') : t('artifacts.motion.play')}
        onClick={player.toggle}
        disabled={!ready}
      >
        {playing ? <PauseIcon /> : <PlayIcon />}
      </button>
      <span className="motion-player-time" aria-hidden="true">
        {formatMotionTime(time)} / {formatMotionTime(duration)}
      </span>
      <div className="motion-player-track">
        <input
          type="range"
          className="motion-player-scrub"
          min={0}
          max={duration || 1}
          step={1 / fps}
          value={Math.min(time, duration || 0)}
          disabled={!ready}
          aria-label={t('artifacts.motion.scrub')}
          aria-valuetext={t('artifacts.motion.timeOf', {
            time: formatMotionTime(time),
            duration: formatMotionTime(duration),
          })}
          onChange={(e) => {
            player.pause();
            player.seek(Number(e.currentTarget.value));
          }}
          // The bar's own keys win over the slider's default stepping.
          onKeyDown={(e) => {
            if (['ArrowLeft', 'ArrowRight', 'Home', 'End', ' ', 'k', 'K'].includes(e.key)) {
              e.preventDefault();
            }
          }}
        />
        {duration > 0 &&
          scenes.slice(1).map((scene) => (
            <button
              key={`${scene.id}-${scene.start}`}
              type="button"
              className="motion-player-mark"
              style={{ left: `${(scene.start / duration) * 100}%` }}
              title={scene.label || scene.id}
              aria-label={t('artifacts.motion.jumpToScene', { scene: scene.label || scene.id })}
              tabIndex={-1}
              onClick={() => {
                player.pause();
                player.seek(scene.start);
              }}
            />
          ))}
      </div>
      {notice ? (
        <span
          className={`motion-player-export${exportState.status === 'failed' ? ' is-error' : ''}`}
          role="status"
          title={notice}
        >
          {saving && (
            <span className="motion-player-export-bar" aria-hidden="true">
              <span style={{ width: `${percent}%` }} />
            </span>
          )}
          <span className="motion-player-export-text">{notice}</span>
        </span>
      ) : canEditScenes ? (
        <button
          ref={scenesTriggerRef}
          type="button"
          className="motion-player-scene motion-player-scene-btn"
          title={t('artifacts.motion.scenes.open')}
          aria-label={`${t('artifacts.motion.scenes.open')}: ${currentLabel}`}
          aria-haspopup="dialog"
          aria-expanded={scenesOpen}
          onClick={() => {
            player.pause();
            setScenesOpen((open) => !open);
          }}
        >
          {currentLabel || t('artifacts.motion.scenes.title')}
        </button>
      ) : (
        currentLabel && (
          <span className="motion-player-scene" title={currentLabel}>
            {currentLabel}
          </span>
        )
      )}
      {scenesOpen && canEditScenes && onEditScenes && (
        <MotionSceneEditor
          scenes={scenes.map((s) => ({ id: s.id, label: s.label, duration: s.duration }))}
          onSave={onEditScenes}
          onClose={closeScenes}
        />
      )}
      <button
        type="button"
        className="icon-btn motion-player-loop"
        aria-label={t('artifacts.motion.loop')}
        title={t('artifacts.motion.loop')}
        aria-pressed={loop}
        onClick={() => player.setLoop(!loop)}
      >
        <LoopIcon />
      </button>
      {exporter &&
        (saving ? (
          <button
            type="button"
            className="icon-btn motion-player-save"
            aria-label={t('artifacts.motion.cancelSave')}
            title={t('artifacts.motion.cancelSave')}
            onClick={exporter.cancel}
          >
            <CloseIcon />
          </button>
        ) : (
          <span className="motion-player-save-wrap">
            <button
              ref={saveTriggerRef}
              type="button"
              className="icon-btn motion-player-save"
              aria-label={t('artifacts.motion.saveVideo')}
              title={t('artifacts.motion.saveVideo')}
              aria-haspopup="menu"
              aria-expanded={saveMenuOpen}
              onClick={() => setSaveMenuOpen((open) => !open)}
              disabled={!ready}
            >
              <DownloadIcon />
            </button>
            <Menu
              open={saveMenuOpen}
              onClose={() => setSaveMenuOpen(false)}
              triggerRef={saveTriggerRef}
              className="menu motion-player-save-menu"
              label={t('artifacts.motion.saveVideo')}
              dismissOnOutsidePress
            >
              {(['mp4', 'gif'] as const).map((format) => (
                <button
                  key={format}
                  className="menu-item"
                  type="button"
                  role="menuitem"
                  onClick={() => {
                    setSaveMenuOpen(false);
                    exporter.save(format);
                  }}
                >
                  {t(format === 'gif' ? 'artifacts.motion.saveGif' : 'artifacts.motion.saveMp4')}
                </button>
              ))}
            </Menu>
          </span>
        ))}
    </div>
  );
}
