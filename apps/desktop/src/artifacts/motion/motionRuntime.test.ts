/// Runs the real runtime in a fresh jsdom document of its own (it replaces
/// the clock, timers and `Math.random`, which must not leak into the test
/// runner). jsdom has no Web Animations, fonts or layout, so pinning CSS
/// animations is covered by the Playwright spec; this covers the clock,
/// timers, scenes, helpers and the seek protocol.

import { describe, expect, it } from 'vitest';
// @ts-expect-error -- jsdom ships no type declarations
import { JSDOM } from 'jsdom';
import { parseMotionContent } from './motionMeta';
import { buildMotionRuntimeScript } from './motionRuntime';

interface MotionWindow {
  __conduitMotion: { seek: (t: number) => Promise<number>; info: () => { duration: number; scenes: unknown[] }; stateful: boolean };
  motion: {
    interpolate: (t: number, i: number[], o: number[], opts?: { ease?: string; clamp?: boolean }) => number;
    random: (i: number) => number;
    scene: (id: string) => { start: number; end: number; progress: (t?: number) => number } | null;
    stagger: (i: number, step?: number, start?: number) => number;
  };
  document: Document;
  Date: DateConstructor;
  performance: Performance;
  Math: Math;
  log?: string[];
}

function load(body: string, content = 'size=16:9; fps=25', head = ''): MotionWindow {
  const script = buildMotionRuntimeScript(parseMotionContent(content));
  const dom = new JSDOM(`<!doctype html><html><head><script>${script}</script>${head}</head><body>${body}</body></html>`, {
    runScripts: 'dangerously',
    pretendToBeVisual: true,
  });
  return dom.window as unknown as MotionWindow;
}

const scenes =
  '<section data-scene="intro" data-label="Intro" data-duration="2"><h1 id="h">Hi</h1></section>' +
  '<section data-scene="chart" data-duration="3" data-transition="fade" data-transition-duration="1"><p id="n">0</p></section>' +
  '<section data-scene="outro" data-duration="1"></section>';

describe('motion runtime', () => {
  it('reads scenes into a timeline', async () => {
    const w = load(scenes);
    await w.__conduitMotion.seek(0);
    const info = w.__conduitMotion.info();
    expect(info.duration).toBe(6);
    expect(info.scenes).toEqual([
      { id: 'intro', label: 'Intro', start: 0, duration: 2 },
      { id: 'chart', label: '', start: 2, duration: 3 },
      { id: 'outro', label: '', start: 5, duration: 1 },
    ]);
  });

  it('shows the scene at t with its time variables, crossfading in', async () => {
    const w = load(scenes);
    const [intro, chart, outro] = Array.from(w.document.querySelectorAll<HTMLElement>('[data-scene]'));
    await w.__conduitMotion.seek(1);
    expect(intro?.hasAttribute('data-active')).toBe(true);
    expect(chart?.hasAttribute('data-active')).toBe(false);
    expect(intro?.style.getPropertyValue('--t')).toBe('1');
    expect(intro?.style.getPropertyValue('--p')).toBe('0.5');

    // Half way through chart's 1 s fade: intro still shows underneath.
    await w.__conduitMotion.seek(2.5);
    expect(chart?.hasAttribute('data-active')).toBe(true);
    expect(intro?.hasAttribute('data-active')).toBe(true);
    expect(chart?.style.opacity).toBe('0.5');
    expect(chart?.style.zIndex).toBe('2');

    await w.__conduitMotion.seek(5.5);
    expect(outro?.hasAttribute('data-active')).toBe(true);
    expect(intro?.hasAttribute('data-active')).toBe(false);
    expect(chart?.hasAttribute('data-active')).toBe(false);
    expect(w.document.documentElement.style.getPropertyValue('--time')).toBe('5.5');
  });

  it('clamps seeks to the timeline', async () => {
    const w = load(scenes);
    expect(await w.__conduitMotion.seek(-3)).toBe(0);
    expect(await w.__conduitMotion.seek(99)).toBe(6);
  });

  it('puts the clock under the seek', async () => {
    const w = load('<div></div>');
    const start = w.Date.now();
    await w.__conduitMotion.seek(2.5);
    expect(w.performance.now()).toBe(2500);
    expect(w.Date.now() - start).toBe(2500);
    expect(new w.Date().getTime() - start).toBe(2500);
    expect(new w.Date(0).getTime()).toBe(0);
    expect(typeof w.Date()).toBe('string');
  });

  it('fires timers as the clock passes them, and only then', async () => {
    const w = load(
      '<script>window.log=[];setTimeout(function(){log.push("t1")},1000);' +
        'var n=0;var id=setInterval(function(){log.push("i"+(++n));if(n===3)clearInterval(id)},500);</script>',
    );
    await w.__conduitMotion.seek(0.4);
    expect(w.log).toEqual([]);
    await w.__conduitMotion.seek(1.2);
    expect(w.log).toEqual(['i1', 't1', 'i2']);
    await w.__conduitMotion.seek(5);
    expect(w.log).toEqual(['i1', 't1', 'i2', 'i3']);
    expect(w.__conduitMotion.stateful).toBe(true);
  });

  it('steps frame callbacks one frame at a time going forward', async () => {
    const w = load(
      '<script>window.log=[];function f(ts){log.push(ts);if(log.length<100)requestAnimationFrame(f)}requestAnimationFrame(f);</script>',
      'size=16:9; fps=25; duration=10',
    );
    await w.__conduitMotion.seek(0.2);
    // 25 fps: frames at exactly 40, 80, … 200 ms.
    expect(w.log).toEqual([40, 80, 120, 160, 200]);
    // 0.3 s is between frames: the last step lands on the time asked for.
    await w.__conduitMotion.seek(0.3);
    expect(w.log?.slice(5)).toEqual([240, 280, 300]);
  });

  it('falls back to 30 fps for a rate it does not offer', async () => {
    const w = load('<div></div>', 'fps=10');
    expect((w.__conduitMotion.info() as unknown as { fps: number }).fps).toBe(30);
  });

  it('is not stateful for a page without timers', async () => {
    const w = load(scenes);
    await w.__conduitMotion.seek(3);
    expect(w.__conduitMotion.stateful).toBe(false);
  });

  it('seeds Math.random so every load draws the same numbers', () => {
    const a = load('<script>window.log=[Math.random(),Math.random()]</script>', 'seed=42');
    const b = load('<script>window.log=[Math.random(),Math.random()]</script>', 'seed=42');
    const c = load('<script>window.log=[Math.random(),Math.random()]</script>', 'seed=43');
    expect(a.log).toEqual(b.log);
    expect(a.log).not.toEqual(c.log);
    expect(a.motion.random(5)).toBe(b.motion.random(5));
  });

  it('interpolates with easing, clamping and several stops', () => {
    const { motion } = load('<div></div>');
    expect(motion.interpolate(0.5, [0, 1], [0, 100])).toBe(50);
    expect(motion.interpolate(2, [0, 1], [0, 100])).toBe(100);
    expect(motion.interpolate(2, [0, 1], [0, 100], { clamp: false })).toBe(200);
    expect(motion.interpolate(1.5, [0, 1, 2], [0, 10, 30])).toBe(20);
    expect(motion.interpolate(0.5, [0, 1], [0, 100], { ease: 'inOut' })).toBe(50);
    expect(motion.interpolate(0.25, [0, 1], [0, 100], { ease: 'out' })).toBeGreaterThan(25);
    expect(motion.stagger(3, 0.2, 1)).toBeCloseTo(1.6);
  });

  it('runs motion.on renderers and countUp on every seek', async () => {
    const w = load(
      scenes +
        '<script>motion.countUp("#n",0,4200,"chart");motion.on(function(t){document.getElementById("h").textContent="t="+t});</script>',
      'size=16:9; fps=25',
      '',
    );
    await w.__conduitMotion.seek(0.5);
    expect(w.document.getElementById('h')?.textContent).toBe('t=0.5');
    expect(w.document.getElementById('n')?.textContent).toBe('0');
    await w.__conduitMotion.seek(5);
    expect(w.document.getElementById('n')?.textContent?.replace(/\D/g, '')).toBe('4200');
    expect(w.motion.scene('chart')).toMatchObject({ start: 2, end: 5 });
    expect(w.motion.scene('chart')?.progress(3.5)).toBe(0.5);
  });

  it('fixes the stage size against the page’s own body rules', () => {
    const w = load('<div></div>', 'size=9:16');
    const css = Array.from(w.document.querySelectorAll('style'))
      .map((s) => s.textContent)
      .join('');
    expect(css).toContain('width:1080px!important;height:1920px!important');
  });
});
