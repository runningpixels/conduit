import { describe, expect, it } from 'vitest';
import { MOTION_MESSAGE, parseMotionFrameMessage } from './motionMessages';

const info = { duration: 6, fps: 30, width: 1920, height: 1080, poster: 1, scenes: [{ id: 'a', label: 'A', start: 0, duration: 6 }] };

describe('parseMotionFrameMessage', () => {
  it('accepts info and ready', () => {
    expect(parseMotionFrameMessage({ type: MOTION_MESSAGE.info, info })).toEqual({ kind: 'info', info });
    expect(parseMotionFrameMessage({ type: MOTION_MESSAGE.ready, id: 3, t: 1.5, stateful: true })).toEqual({
      kind: 'ready',
      id: 3,
      t: 1.5,
      stateful: true,
    });
  });

  it('ignores other messages and broken shapes', () => {
    expect(parseMotionFrameMessage(null)).toBeNull();
    expect(parseMotionFrameMessage({ type: 'conduit:artifact-shortcut' })).toBeNull();
    expect(parseMotionFrameMessage({ type: MOTION_MESSAGE.ready, id: '3', t: 1 })).toBeNull();
    expect(parseMotionFrameMessage({ type: MOTION_MESSAGE.ready, id: 1.5, t: 1 })).toBeNull();
    expect(parseMotionFrameMessage({ type: MOTION_MESSAGE.ready, id: 1, t: Number.NaN })).toBeNull();
    expect(parseMotionFrameMessage({ type: MOTION_MESSAGE.info, info: { ...info, fps: 0 } })).toBeNull();
    expect(parseMotionFrameMessage({ type: MOTION_MESSAGE.info, info: { ...info, duration: -1 } })).toBeNull();
  });

  it('drops bad scenes, trims long labels and keeps the poster inside the duration', () => {
    const parsed = parseMotionFrameMessage({
      type: MOTION_MESSAGE.info,
      info: {
        ...info,
        poster: 99,
        scenes: [{ id: 'x'.repeat(500), label: 7, start: 0, duration: 2 }, { id: 'bad', start: 'no', duration: 1 }, 'junk'],
      },
    });
    expect(parsed?.kind).toBe('info');
    if (parsed?.kind !== 'info') return;
    expect(parsed.info.poster).toBe(6);
    expect(parsed.info.scenes).toHaveLength(1);
    expect(parsed.info.scenes[0]?.id).toHaveLength(120);
    expect(parsed.info.scenes[0]?.label).toBe('');
  });
});
