/// The animation check (`check_motion`, plan M4b): after a turn writes a
/// motion page, the app plays it in a hidden frame at a few moments and looks
/// for what a reader would see as broken: an empty stage, text cut off at the
/// stage's edge, and a moment that looks different when played again.
///
/// It runs in the app's own WebView, not the export window, so it works on
/// every platform. Text is measured in the DOM, not in pixels: the runtime
/// clips the stage, so text past its edge never reaches a screenshot.

import { convertFileSrc, isTauri } from '@tauri-apps/api/core';
import { invokeCommand } from '../../ipc/errors';
import { ARTIFACT_FRAME_SCHEME } from '../artifactFrameSource';
import { MOTION_MESSAGE, parseMotionFrameMessage, type MotionInfo } from './motionMessages';
import { MOTION_CHECK_MESSAGE, parseMotionMoment, type MotionMoment } from './motionCheckScript';

export { MOTION_CHECK_SCRIPT, type MotionMoment } from './motionCheckScript';

/** The moments to check: the middle of each scene (at most 6, spread out),
 *  or 6 evenly spaced moments for a page without scenes. Mid-scene, so a
 *  transition or an entrance still on its way in isn't caught half-done. */
export function motionSampleTimes(info: MotionInfo, count = 6): number[] {
  const scenes = info.scenes.filter((scene) => scene.duration > 0);
  if (scenes.length > 0) {
    const picked =
      scenes.length <= count
        ? scenes
        : Array.from({ length: count }, (_, i) => scenes[Math.round((i * (scenes.length - 1)) / (count - 1))]);
    return [...new Set(picked.map((scene) => round(scene.start + scene.duration / 2)))];
  }
  if (!(info.duration > 0)) return [0];
  return Array.from({ length: count }, (_, i) => round(((i + 0.5) / count) * info.duration));
}

function round(t: number): number {
  return Math.round(t * 100) / 100;
}

export interface MotionCheckSample {
  t: number;
  moment: MotionMoment;
}

export interface MotionCheckRun {
  info: MotionInfo;
  samples: MotionCheckSample[];
  /** The same moments from a second, fresh frame (null if it didn't answer). */
  replay: MotionCheckSample[] | null;
}

const STEP_TIMEOUT_MS = 5_000;

/** Serves a document the way the artifact frame does: from the
 *  `conduit-artifact` scheme in the app (srcdoc would inherit the app's CSP
 *  in release builds), `srcdoc` outside it. */
async function serve(doc: string): Promise<{ src?: string; srcDoc?: string; release: () => void }> {
  if (!isTauri()) return { srcDoc: doc, release: () => {} };
  try {
    const served = await invokeCommand<{ token: string }>('put_artifact_frame', { html: doc });
    return {
      src: convertFileSrc(served.token, ARTIFACT_FRAME_SCHEME),
      release: () => void invokeCommand('drop_artifact_frame', { token: served.token }).catch(() => {}),
    };
  } catch {
    return { srcDoc: doc, release: () => {} };
  }
}

/** One hidden frame playing the document, answering seeks and checks. */
async function openFrame(doc: string): Promise<{
  info: MotionInfo;
  stateful: () => boolean;
  at: (t: number) => Promise<MotionMoment | null>;
  close: () => void;
}> {
  const source = await serve(doc);
  const frame = document.createElement('iframe');
  frame.setAttribute('sandbox', 'allow-scripts');
  frame.setAttribute('aria-hidden', 'true');
  frame.tabIndex = -1;
  frame.style.cssText =
    'position:fixed;left:-20000px;top:0;width:1280px;height:720px;border:0;visibility:hidden;pointer-events:none;';
  const waiters = new Map<string, (data: unknown) => void>();
  let latestInfo: MotionInfo | null = null;
  let isStateful = false;
  const onMessage = (event: MessageEvent) => {
    if (event.source !== frame.contentWindow) return;
    const motion = parseMotionFrameMessage(event.data);
    if (motion?.kind === 'info') {
      latestInfo = motion.info;
      waiters.get('info')?.(motion.info);
      return;
    }
    if (motion?.kind === 'ready') {
      isStateful = motion.stateful;
      waiters.get(`ready:${motion.id}`)?.(motion);
      return;
    }
    const checked = parseMotionMoment(event.data);
    if (checked) waiters.get(`checked:${checked.id}`)?.(checked.moment);
  };
  const wait = <T,>(key: string): Promise<T> =>
    new Promise<T>((resolve, reject) => {
      const timer = window.setTimeout(() => {
        waiters.delete(key);
        reject(new Error(`motion check: no ${key}`));
      }, STEP_TIMEOUT_MS);
      waiters.set(key, (data) => {
        window.clearTimeout(timer);
        waiters.delete(key);
        resolve(data as T);
      });
    });
  const close = () => {
    window.removeEventListener('message', onMessage);
    frame.remove();
    source.release();
  };
  window.addEventListener('message', onMessage);
  const firstInfo = wait<MotionInfo>('info');
  if (source.src) frame.src = source.src;
  else frame.srcdoc = source.srcDoc ?? '';
  document.body.appendChild(frame);
  frame.addEventListener('load', () => frame.contentWindow?.postMessage({ type: MOTION_MESSAGE.hello }, '*'));
  let info: MotionInfo;
  try {
    info = latestInfo ?? (await firstInfo);
  } catch (error) {
    close();
    throw error;
  }
  let nextId = 1;
  const at = async (t: number): Promise<MotionMoment | null> => {
    const id = nextId++;
    const ready = wait(`ready:${id}`);
    frame.contentWindow?.postMessage({ type: MOTION_MESSAGE.seek, id, t }, '*');
    await ready;
    const checked = wait<MotionMoment | null>(`checked:${id}`);
    frame.contentWindow?.postMessage({ type: MOTION_CHECK_MESSAGE.check, id }, '*');
    return checked;
  };
  return { info: latestInfo ?? info, stateful: () => isStateful, at, close };
}

/** Plays `doc` (an assembled motion page with `MOTION_CHECK_SCRIPT` in it) in
 *  a hidden frame: each sample moment once, then again in a fresh frame
 *  (backwards, unless the page keeps state and can only go forwards). Null
 *  when the page never answered: the check then says nothing. */
export async function runMotionCheck(doc: string): Promise<MotionCheckRun | null> {
  let first: Awaited<ReturnType<typeof openFrame>>;
  try {
    first = await openFrame(doc);
  } catch {
    return null;
  }
  const info = first.info;
  const times = motionSampleTimes(info);
  const samples: MotionCheckSample[] = [];
  let stateful = false;
  try {
    for (const t of times) {
      const moment = await first.at(t);
      if (moment) samples.push({ t, moment });
    }
    stateful = first.stateful();
  } catch {
    return samples.length > 0 ? { info, samples, replay: null } : null;
  } finally {
    first.close();
  }
  let replay: MotionCheckSample[] | null = null;
  try {
    const second = await openFrame(doc);
    try {
      const order = stateful ? times : [...times].reverse();
      const out: MotionCheckSample[] = [];
      for (const t of order) {
        const moment = await second.at(t);
        if (moment) out.push({ t, moment });
      }
      replay = out;
    } finally {
      second.close();
    }
  } catch {
    replay = null;
  }
  return { info, samples, replay };
}
