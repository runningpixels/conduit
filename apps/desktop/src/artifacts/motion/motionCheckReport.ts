/// Turns an animation check run (`motionCheck.ts`) into problems, and decides
/// what to do with them after a turn, the way the deck layout check does
/// (`slides/layoutReport.ts`): one automatic fix-up turn, never a second.

import type { Translate } from '../../i18n';
import type { DeckTurnEnd } from '../../slides/buildContinuation';
import type { MotionCheckRun } from './motionCheck';
import type { MotionInfo } from './motionMessages';

export type MotionCheckPhase = 'turn' | 'check';

export type MotionCheckDecision =
  | { action: 'none' }
  | { action: 'send'; text: string }
  | { action: 'note'; text: string };

function sceneAt(info: MotionInfo, t: number): string | null {
  const scene = info.scenes.find((s) => t >= s.start && t < s.start + s.duration);
  if (!scene) return null;
  return scene.label || scene.id || null;
}

function when(info: MotionInfo, t: number, translate: Translate): string {
  const time = Number.isInteger(t) ? String(t) : t.toFixed(1);
  const scene = sceneAt(info, t);
  return scene
    ? translate('artifacts.motion.check.whenScene', { time, scene })
    : translate('artifacts.motion.check.when', { time });
}

/** The problems a reader would see, one sentence each, in time order. */
export function motionProblems(run: MotionCheckRun, t: Translate): string[] {
  const { info } = run;
  const problems: string[] = [];
  const reported = new Set<string>();
  for (const { t: time, moment } of run.samples) {
    const at = when(info, time, t);
    if (moment.visible === 0) {
      problems.push(t('artifacts.motion.check.blank', { when: at }));
      continue;
    }
    const cut = moment.outside.filter((text) => !reported.has(text));
    for (const text of cut) reported.add(text);
    if (cut.length > 0) {
      problems.push(
        t('artifacts.motion.check.outside', {
          when: at,
          text: cut
            .slice(0, 3)
            .map((x) => `“${x}”`)
            .join(', '),
          width: info.width,
          height: info.height,
        }),
      );
    }
  }
  if (run.replay) {
    const first = new Map(run.samples.map((s) => [s.t, s.moment.sig]));
    const changed = run.replay
      .filter((s) => first.has(s.t) && first.get(s.t) !== s.moment.sig)
      .map((s) => s.t)
      .sort((a, b) => a - b);
    if (changed.length > 0) {
      problems.push(t('artifacts.motion.check.unstable', { when: when(info, changed[0], t) }));
    }
  }
  return problems;
}

/**
 * After a turn that wrote a motion page:
 * - nothing when the user stopped the turn, the check didn't run, or it found
 *   nothing;
 * - after an ordinary turn that completed (or hit its time limit), send one
 *   check turn listing the problems;
 * - after that check turn, or a turn that failed, show the problems to the
 *   user as a note instead. Never a second automatic turn.
 */
export function motionCheckDecision(
  input: { phase: MotionCheckPhase; turnEnd: DeckTurnEnd; problems: readonly string[] | null },
  t: Translate,
): MotionCheckDecision {
  if (input.turnEnd === 'stopped' || !input.problems || input.problems.length === 0) return { action: 'none' };
  const sendable = input.phase === 'turn' && (input.turnEnd === 'completed' || input.turnEnd === 'time-limit');
  if (sendable) {
    return {
      action: 'send',
      text: t('artifacts.motion.check.prompt', { lines: input.problems.map((p) => `- ${p}`).join('\n') }),
    };
  }
  return { action: 'note', text: t('artifacts.motion.check.note', { items: input.problems.join(' ') }) };
}
