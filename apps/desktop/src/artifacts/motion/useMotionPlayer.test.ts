import { act, renderHook } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { MOTION_MESSAGE, type MotionInfo } from './motionMessages';
import { useMotionPlayer } from './useMotionPlayer';

const info: MotionInfo = {
  duration: 6,
  fps: 30,
  width: 1920,
  height: 1080,
  poster: 2,
  scenes: [
    { id: 'a', label: 'A', start: 0, duration: 3 },
    { id: 'b', label: 'B', start: 3, duration: 3 },
  ],
};

type Sent = { type: string; id?: number; t?: number };

function setup(reduceMotion = false) {
  const sent: Sent[] = [];
  const reload = vi.fn();
  const hook = renderHook(() => useMotionPlayer({ post: (m) => sent.push(m as Sent), reduceMotion, reload }));
  const seeks = () => sent.filter((m) => m.type === MOTION_MESSAGE.seek);
  const boot = () =>
    act(() => {
      hook.result.current.onFrameLoad();
      hook.result.current.onMessage({ kind: 'info', info });
    });
  const ready = (id: number, t: number, stateful = false) =>
    act(() => hook.result.current.onMessage({ kind: 'ready', id, t, stateful }));
  return { hook, sent, seeks, boot, ready, reload };
}

describe('useMotionPlayer', () => {
  beforeEach(() => {
    vi.spyOn(window, 'requestAnimationFrame').mockImplementation(() => 1);
    vi.spyOn(window, 'cancelAnimationFrame').mockImplementation(() => {});
  });
  afterEach(() => vi.restoreAllMocks());

  it('says hello on load, then plays from 0 when the frame reports in', () => {
    const { hook, sent, seeks, boot } = setup();
    boot();
    expect(sent[0]).toEqual({ type: MOTION_MESSAGE.hello });
    expect(seeks()[0]).toMatchObject({ t: 0 });
    expect(hook.result.current.playing).toBe(true);
    expect(hook.result.current.info).toEqual(info);
  });

  it('starts paused on the poster when motion is reduced', () => {
    const { hook, seeks, boot } = setup(true);
    boot();
    expect(seeks()).toEqual([{ type: MOTION_MESSAGE.seek, id: 1, t: 2 }]);
    expect(hook.result.current.playing).toBe(false);
  });

  it('keeps one seek in flight and sends only the newest wanted time after it', () => {
    const { hook, seeks, boot, ready } = setup(true);
    boot(); // seek #1 to the poster
    act(() => {
      hook.result.current.seek(1);
      hook.result.current.seek(4);
      hook.result.current.seek(5);
    });
    expect(seeks()).toHaveLength(1);
    ready(1, 2);
    expect(hook.result.current.time).toBe(2);
    expect(seeks()).toHaveLength(2);
    expect(seeks()[1]).toMatchObject({ id: 2, t: 5 });
  });

  it('ignores replies to seeks it did not send last', () => {
    const { hook, boot, ready } = setup(true);
    boot();
    ready(99, 4);
    expect(hook.result.current.time).toBe(0);
  });

  it('steps whole frames and clamps to the timeline', () => {
    const { hook, seeks, boot, ready } = setup(true);
    boot();
    ready(1, 2);
    act(() => hook.result.current.step(3));
    expect(seeks()[1]?.t).toBeCloseTo(2.1);
    ready(2, 2.1);
    act(() => hook.result.current.seek(99));
    expect(seeks()[2]?.t).toBe(6);
  });

  it('reloads a stateful page to go back, then seeks forward to the time', () => {
    const { hook, seeks, boot, ready, reload } = setup(true);
    boot();
    ready(1, 2, true);
    act(() => hook.result.current.seek(1));
    expect(reload).toHaveBeenCalledTimes(1);
    expect(seeks()).toHaveLength(1); // nothing sent to the old frame
    boot(); // the new frame loads and reports in
    expect(seeks().at(-1)).toMatchObject({ t: 1 });
    expect(hook.result.current.playing).toBe(false);
  });

  it('goes back in place for a page without timers', () => {
    const { hook, seeks, boot, ready, reload } = setup(true);
    boot();
    ready(1, 2, false);
    act(() => hook.result.current.seek(1));
    expect(reload).not.toHaveBeenCalled();
    expect(seeks().at(-1)).toMatchObject({ t: 1 });
  });

  it('sends nothing before the frame has reported in', () => {
    const { hook, seeks } = setup();
    act(() => hook.result.current.seek(3));
    expect(seeks()).toHaveLength(0);
  });

  it('toggles the loop', () => {
    const { hook } = setup();
    expect(hook.result.current.loop).toBe(true);
    act(() => hook.result.current.setLoop(false));
    expect(hook.result.current.loop).toBe(false);
  });
});
