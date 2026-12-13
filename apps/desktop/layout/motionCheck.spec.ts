/// The animation check's in-frame measurement (`MOTION_CHECK_SCRIPT`) in a real
/// browser: jsdom has no layout, so cut-off text and an empty stage can only
/// be seen here. Runs on its own page, no app needed:
///   pnpm exec playwright test layout/motionCheck.spec.ts

import { expect, test, type Page } from '@playwright/test';
import { parseMotionContent } from '../src/artifacts/motion/motionMeta';
import { buildMotionRuntimeScript } from '../src/artifacts/motion/motionRuntime';
import { MOTION_CHECK_SCRIPT, type MotionMoment } from '../src/artifacts/motion/motionCheckScript';

const STAGE = 'size=640x360; fps=30';

const BODY = `
<style>
  body { background: #101322; color: #fff; font: 32px sans-serif; }
  section { position: absolute; inset: 0; }
  h1 { position: absolute; left: 40px; top: 40px; margin: 0; }
  .wide { position: absolute; left: 420px; top: 200px; margin: 0; white-space: nowrap; }
  .waiting { position: absolute; left: 40px; top: 120px; margin: 0; transform: translateX(-2000px); }
  .bleed { position: absolute; inset: 0; background: #223; }
</style>
<section data-scene="ok" data-duration="2" data-label="Fine">
  <h1>Hello there</h1>
  <p class="waiting">Not on stage yet</p>
</section>
<section data-scene="cut" data-duration="2" data-label="Too wide">
  <h1>Title</h1>
  <p class="wide">This line runs far past the edge</p>
</section>
<section data-scene="empty" data-duration="2" data-label="Nothing"><div class="bleed"></div></section>
<section data-scene="drift" data-duration="2" data-label="Counter"><p id="n">start</p></section>
<script>
  var frames = 0;
  motion.on(function (t) { if (t >= 6) document.getElementById('n').textContent = 'frame ' + (++frames); });
</script>`;

async function open(page: Page, viewport = { width: 640, height: 360 }) {
  await page.setViewportSize(viewport);
  const runtime = buildMotionRuntimeScript(parseMotionContent(STAGE));
  await page.setContent(
    `<!doctype html><html><head><script>${runtime}</script><script>${MOTION_CHECK_SCRIPT}</script></head><body>${BODY}</body></html>`,
  );
  await page.waitForFunction(() => '__conduitMotion' in window);
}

/** Seeks, then asks the check script about the moment (top-level page: its
 *  own parent, so the script hears and answers on the same window). */
function momentAt(page: Page, t: number): Promise<MotionMoment> {
  return page.evaluate(async (time) => {
    const w = window as unknown as { __conduitMotion: { seek: (t: number) => Promise<number> } };
    await w.__conduitMotion.seek(time);
    return new Promise<MotionMoment>((resolve) => {
      const id = Math.floor(Math.random() * 1e9);
      const on = (e: MessageEvent) => {
        if (e.data?.type === 'conduit:motion/checked' && e.data.id === id) {
          window.removeEventListener('message', on);
          resolve(e.data.moment);
        }
      };
      window.addEventListener('message', on);
      window.postMessage({ type: 'conduit:motion/check', id }, '*');
    });
  }, t);
}

test('a clean moment has things on stage and nothing cut off', async ({ page }) => {
  await open(page);
  const moment = await momentAt(page, 1);
  expect(moment.visible).toBeGreaterThan(0);
  // Text waiting off stage (an entrance not yet played) is not "cut off".
  expect(moment.outside).toEqual([]);
});

test('text running past the edge of the stage is reported', async ({ page }) => {
  await open(page);
  const moment = await momentAt(page, 3);
  expect(moment.outside).toEqual(['This line runs far past the edge']);
});

test('measures in stage pixels whatever the frame is scaled to', async ({ page }) => {
  // The check's hidden frame is not the stage's size: the runtime scales it.
  await open(page, { width: 1280, height: 800 });
  expect((await momentAt(page, 3)).outside).toEqual(['This line runs far past the edge']);
  expect((await momentAt(page, 1)).outside).toEqual([]);
});

test('a scene with only a full-bleed background is empty', async ({ page }) => {
  await open(page);
  expect((await momentAt(page, 5)).visible).toBe(0);
});

test('the same moment hashes the same, unless the page adds up frames', async ({ page }) => {
  await open(page);
  const a = await momentAt(page, 1);
  await momentAt(page, 3);
  expect((await momentAt(page, 1)).sig).toBe(a.sig);
  const first = await momentAt(page, 7);
  await momentAt(page, 1);
  expect((await momentAt(page, 7)).sig).not.toBe(first.sig);
});
