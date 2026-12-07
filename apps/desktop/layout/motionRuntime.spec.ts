/// The motion runtime in a real browser: what jsdom can't show — CSS
/// animations pinned to the seek, scene-relative keyframes, the stage fit, and
/// the same time painting the same pixels however you got there.
///
/// Runs the runtime on its own page (`setContent`), no app needed:
///   pnpm exec playwright test layout/motionRuntime.spec.ts

import { expect, test, type Page } from '@playwright/test';
import { parseMotionContent } from '../src/artifacts/motion/motionMeta';
import { buildMotionRuntimeScript } from '../src/artifacts/motion/motionRuntime';

const STAGE = 'size=640x360; fps=30';

const BODY = `
<style>
  body { background: #101322; color: #fff; font: 24px sans-serif; }
  @keyframes slide { from { transform: translateX(0) } to { transform: translateX(400px) } }
  @keyframes fadeup { from { opacity: 0 } to { opacity: 1 } }
  .box { position: absolute; top: 40px; left: 20px; width: 80px; height: 80px; background: #ff6b5b;
         animation: slide 4s linear both; }
  .late { animation: fadeup 1s linear both; }
  .later { animation: fadeup 2s linear 0.5s both; }
</style>
<section data-scene="one" data-duration="2"><div class="box" id="box"></div></section>
<section data-scene="two" data-duration="4">
  <div class="box" id="box2"></div>
  <p class="late" id="late">Scene two</p>
  <p class="later" id="later">Delayed</p>
  <p id="count">0</p>
  <svg width="300" height="40"><path id="line" d="M0 20 H300" stroke="#fff" stroke-width="4"/></svg>
</section>
<script>
  motion.countUp('#count', 0, 1000, 'two');
  motion.draw('#line', 'two');
</script>`;

async function open(page: Page, viewport = { width: 640, height: 360 }) {
  await page.setViewportSize(viewport);
  const runtime = buildMotionRuntimeScript(parseMotionContent(STAGE));
  await page.setContent(`<!doctype html><html><head><script>${runtime}</script></head><body>${BODY}</body></html>`);
  await page.waitForFunction(() => 'motion' in window);
}

function seek(page: Page, t: number) {
  return page.evaluate((time) => (window as unknown as { __conduitMotion: { seek: (t: number) => Promise<number> } }).__conduitMotion.seek(time), t);
}

function style(page: Page, id: string, prop: 'transform' | 'opacity') {
  return page.evaluate(([el, p]) => getComputedStyle(document.getElementById(el as string)!)[p as 'opacity'], [id, prop]);
}

test('pins CSS keyframes to the seek', async ({ page }) => {
  await open(page);
  await seek(page, 1);
  // scene one starts at 0: 1 s of a 4 s slide over 400 px.
  expect(await style(page, 'box', 'transform')).toBe('matrix(1, 0, 0, 1, 100, 0)');
  await seek(page, 0.5);
  expect(await style(page, 'box', 'transform')).toBe('matrix(1, 0, 0, 1, 50, 0)');
});

test('counts a scene’s animations from the scene’s start', async ({ page }) => {
  await open(page);
  await seek(page, 3); // one second into scene two
  expect(await style(page, 'box2', 'transform')).toBe('matrix(1, 0, 0, 1, 100, 0)');
  expect(Number(await style(page, 'late', 'opacity'))).toBe(1);
  // 0.5 s delay, then a 2 s fade: at 1 s in, a quarter of the way.
  expect(Number(await style(page, 'later', 'opacity'))).toBeCloseTo(0.25, 2);
  await seek(page, 2.5);
  expect(Number(await style(page, 'late', 'opacity'))).toBeCloseTo(0.5, 2);
  expect(Number(await style(page, 'later', 'opacity'))).toBe(0);
});

test('runs helpers on real layout', async ({ page }) => {
  await open(page);
  await seek(page, 6);
  expect(await page.textContent('#count')).toBe('1,000');
  const offset = await page.evaluate(() => getComputedStyle(document.getElementById('line')!).strokeDashoffset);
  expect(parseFloat(offset)).toBeCloseTo(0, 1);
  await seek(page, 2);
  expect(await page.textContent('#count')).toBe('0');
});

test('the same time paints the same pixels, whichever way you got there', async ({ page }) => {
  await open(page);
  await seek(page, 3.4);
  const first = await page.screenshot();
  await seek(page, 5.9);
  await seek(page, 0.2);
  await seek(page, 3.4);
  const again = await page.screenshot();
  expect(again.equals(first)).toBe(true);

  await open(page); // a fresh load straight to the same time
  await seek(page, 3.4);
  expect((await page.screenshot()).equals(first)).toBe(true);
});

test('fits the stage to the frame, letterboxed', async ({ page }) => {
  await open(page, { width: 1280, height: 900 });
  await seek(page, 0);
  const transform = await page.evaluate(() => document.body.style.transform);
  // 640x360 into 1280x900: scale 2, centred vertically ((900 - 720) / 2).
  expect(transform).toBe('translate(0px, 90px) scale(2)');
  const box = await page.evaluate(() => document.body.getBoundingClientRect().toJSON());
  expect(box).toMatchObject({ x: 0, y: 90, width: 1280, height: 720 });
});

test('keeps the stage size against the page’s own body rules', async ({ page }) => {
  await page.setViewportSize({ width: 640, height: 360 });
  const runtime = buildMotionRuntimeScript(parseMotionContent(STAGE));
  await page.setContent(
    `<!doctype html><html><head><script>${runtime}</script>` +
      '<style>body{width:100vw;height:100vh;margin:20px}</style></head><body><p>x</p></body></html>',
  );
  await seek(page, 0);
  const size = await page.evaluate(() => {
    const r = document.body.getBoundingClientRect();
    return [r.width, r.height, getComputedStyle(document.body).marginTop];
  });
  expect(size).toEqual([640, 360, '0px']);
});
