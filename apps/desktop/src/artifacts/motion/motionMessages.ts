/// Messages between a motion frame (`motionRuntime.ts`) and the host player.
///
/// The frame's origin is opaque, so these are taken only from the frame's own
/// window (the renderer's `message` handler checks `event.source`) and every
/// field is validated: an artifact script can post the same shapes, and the
/// worst it can do with them is move its own player.

export const MOTION_MESSAGE = {
  hello: 'conduit:motion/hello',
  seek: 'conduit:motion/seek',
  info: 'conduit:motion/info',
  ready: 'conduit:motion/ready',
} as const;

export interface MotionScene {
  id: string;
  label: string;
  start: number;
  duration: number;
}

export interface MotionInfo {
  duration: number;
  fps: number;
  width: number;
  height: number;
  poster: number;
  scenes: MotionScene[];
}

export type MotionFrameMessage =
  | { kind: 'info'; info: MotionInfo }
  | { kind: 'ready'; id: number; t: number; stateful: boolean };

const MAX_SCENES = 200;
const MAX_TEXT = 120;

function finiteNonNeg(v: unknown, max: number): number | null {
  return typeof v === 'number' && Number.isFinite(v) && v >= 0 ? Math.min(v, max) : null;
}

function parseInfo(raw: unknown): MotionInfo | null {
  if (raw == null || typeof raw !== 'object') return null;
  const r = raw as Record<string, unknown>;
  const duration = finiteNonNeg(r.duration, 3600);
  const fps = finiteNonNeg(r.fps, 240);
  const width = finiteNonNeg(r.width, 10000);
  const height = finiteNonNeg(r.height, 10000);
  if (duration == null || !fps || !width || !height) return null;
  const poster = Math.min(finiteNonNeg(r.poster, 3600) ?? 0, duration);
  const scenes: MotionScene[] = [];
  if (Array.isArray(r.scenes)) {
    for (const s of r.scenes.slice(0, MAX_SCENES)) {
      if (s == null || typeof s !== 'object') continue;
      const sc = s as Record<string, unknown>;
      const start = finiteNonNeg(sc.start, 3600);
      const dur = finiteNonNeg(sc.duration, 3600);
      if (start == null || dur == null) continue;
      scenes.push({
        id: typeof sc.id === 'string' ? sc.id.slice(0, MAX_TEXT) : '',
        label: typeof sc.label === 'string' ? sc.label.slice(0, MAX_TEXT) : '',
        start,
        duration: dur,
      });
    }
  }
  return { duration, fps, width, height, poster, scenes };
}

/** Validates a message from a motion frame; null for anything else. */
export function parseMotionFrameMessage(data: unknown): MotionFrameMessage | null {
  if (data == null || typeof data !== 'object') return null;
  const d = data as Record<string, unknown>;
  if (d.type === MOTION_MESSAGE.info) {
    const info = parseInfo(d.info);
    return info ? { kind: 'info', info } : null;
  }
  if (d.type === MOTION_MESSAGE.ready) {
    const t = finiteNonNeg(d.t, 3600);
    if (typeof d.id !== 'number' || !Number.isInteger(d.id) || t == null) return null;
    return { kind: 'ready', id: d.id, t, stateful: d.stateful === true };
  }
  return null;
}
