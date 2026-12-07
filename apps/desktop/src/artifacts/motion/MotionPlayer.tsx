/// The bar under a motion artifact: play/pause, the time, a scrubber with a
/// mark at each scene's start, the current scene and a loop toggle.
///
/// Keys while the bar has focus: Space or K plays/pauses, ←/→ move one frame,
/// Shift+←/→ one second, Home/End jump to the ends.

import { useCallback, type KeyboardEvent } from 'react';
import { useT } from '../../i18n';
import { LoopIcon, PauseIcon, PlayIcon } from '../../icons';
import { formatMotionTime } from './motionMeta';
import type { MotionPlayer as Player } from './useMotionPlayer';

export interface MotionPlayerProps {
  player: Player;
}

export function MotionPlayer({ player }: MotionPlayerProps) {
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
      {currentLabel && (
        <span className="motion-player-scene" title={currentLabel}>
          {currentLabel}
        </span>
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
    </div>
  );
}
