import { describe, expect, it } from 'vitest';
import { enTranslate as t } from '../../test/enTranslate';
import { motionSampleTimes, type MotionCheckRun } from './motionCheck';
import { parseMotionMoment } from './motionCheckScript';
import { motionCheckDecision, motionProblems } from './motionCheckReport';
import type { MotionInfo } from './motionMessages';

const scene = (id: string, start: number, duration: number, label = id) => ({ id, label, start, duration });

const INFO: MotionInfo = {
  duration: 12,
  fps: 30,
  width: 1920,
  height: 1080,
  poster: 0,
  scenes: [scene('intro', 0, 4, 'Intro'), scene('chart', 4, 4, 'Chart'), scene('end', 8, 4, 'Takeaway')],
};

const ok = (sig = 'a') => ({ outside: [], visible: 3, sig });

describe('sample moments', () => {
  it('checks the middle of each scene', () => {
    expect(motionSampleTimes(INFO)).toEqual([2, 6, 10]);
  });

  it('spreads six moments over a long run of scenes, first and last included', () => {
    const scenes = Array.from({ length: 11 }, (_, i) => scene(`s${i}`, i * 2, 2));
    const times = motionSampleTimes({ ...INFO, duration: 22, scenes });
    expect(times).toHaveLength(6);
    expect(times[0]).toBe(1);
    expect(times[5]).toBe(21);
  });

  it('spaces six moments evenly over a page without scenes', () => {
    expect(motionSampleTimes({ ...INFO, scenes: [] })).toEqual([1, 3, 5, 7, 9, 11]);
  });
});

describe('problems', () => {
  it('names the moment and the scene, and quotes text past the edge once', () => {
    const run: MotionCheckRun = {
      info: INFO,
      samples: [
        { t: 2, moment: ok() },
        { t: 6, moment: { outside: ['Revenue grew 40% in a single year'], visible: 4, sig: 'b' } },
        { t: 10, moment: { outside: ['Revenue grew 40% in a single year'], visible: 4, sig: 'c' } },
      ],
      replay: null,
    };
    expect(motionProblems(run, t)).toEqual([
      {
        kind: 'outside',
        text: 'At 6 s (scene “Chart”), “Revenue grew 40% in a single year” runs past the edge of the 1920×1080 stage and is cut off. Make it smaller or shorter, or move it inside the stage.',
      },
    ]);
  });

  it('reports an empty stage', () => {
    const run: MotionCheckRun = {
      info: INFO,
      samples: [{ t: 10, moment: { outside: [], visible: 0, sig: 'x' } }],
      replay: null,
    };
    expect(motionProblems(run, t)).toEqual([
      {
        kind: 'blank',
        text: 'At 10 s (scene “Takeaway”), the stage is empty: nothing is visible on it. If the user asked for an empty moment here, leave it as it is.',
      },
    ]);
  });

  it('reports a moment that differs on a second play, at its first such moment', () => {
    const run: MotionCheckRun = {
      info: INFO,
      samples: [
        { t: 2, moment: ok('a') },
        { t: 6, moment: ok('b') },
        { t: 10, moment: ok('c') },
      ],
      replay: [
        { t: 10, moment: ok('C') },
        { t: 6, moment: ok('B') },
        { t: 2, moment: ok('a') },
      ],
    };
    const problems = motionProblems(run, t);
    expect(problems).toHaveLength(1);
    expect(problems[0].kind).toBe('unstable');
    expect(problems[0].text).toMatch(/^At 6 s \(scene “Chart”\), the animation looks different when it is played again\./);
  });

  it('finds nothing in a clean, repeatable run', () => {
    const samples = [
      { t: 2, moment: ok('a') },
      { t: 6, moment: ok('b') },
    ];
    expect(motionProblems({ info: INFO, samples, replay: [...samples].reverse() }, t)).toEqual([]);
  });
});

describe('what to do after the turn', () => {
  const problems = [{ kind: 'outside' as const, text: 'At 6 s, something.' }];
  const blank = { kind: 'blank' as const, text: 'At 2 s, empty.' };

  it('sends one check turn after a turn that completed', () => {
    const decision = motionCheckDecision({ phase: 'turn', turnEnd: 'completed', problems }, t);
    expect(decision).toEqual({
      action: 'send',
      text: 'Animation check (automatic): the app played the animation and found these problems. Fix only these; keep everything else as it is.\n- At 6 s, something.',
    });
  });

  it('never chains: after the check turn, it only tells the user', () => {
    expect(motionCheckDecision({ phase: 'check', turnEnd: 'completed', problems }, t)).toEqual({
      action: 'note',
      text: 'Animation check: At 6 s, something.',
    });
  });

  it('notes instead of sending after a failed turn, and stays quiet when stopped or clean', () => {
    expect(motionCheckDecision({ phase: 'turn', turnEnd: 'failed', problems }, t).action).toBe('note');
    expect(motionCheckDecision({ phase: 'turn', turnEnd: 'stopped', problems }, t).action).toBe('none');
    expect(motionCheckDecision({ phase: 'turn', turnEnd: 'completed', problems: [] }, t).action).toBe('none');
    expect(motionCheckDecision({ phase: 'turn', turnEnd: 'completed', problems: null }, t).action).toBe('none');
  });
});

describe('the frame’s reply', () => {
  it('is validated and bounded: a page can post the same shape', () => {
    expect(parseMotionMoment({ type: 'conduit:motion/seek', id: 1 })).toBeNull();
    expect(parseMotionMoment({ type: 'conduit:motion/checked', id: 'x' })).toBeNull();
    const parsed = parseMotionMoment({
      type: 'conduit:motion/checked',
      id: 3,
      moment: { outside: ['a'.repeat(500), 7], visible: 'many', sig: 's'.repeat(100) },
    });
    expect(parsed?.id).toBe(3);
    expect(parsed?.moment?.outside).toEqual(['a'.repeat(60)]);
    expect(parsed?.moment?.visible).toBe(0);
    expect(parsed?.moment?.sig).toHaveLength(40);
  });
});
