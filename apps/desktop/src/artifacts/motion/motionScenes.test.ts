import { describe, expect, it } from 'vitest';
import { applySceneEdits, findSceneTags, formatSceneSeconds, totalAfterEdits } from './motionScenes';

const PAGE = `<!doctype html><html><head>
<meta name="conduit-motion" content="size=16:9">
<style>/* <section data-scene="fake"> */ section { color: red }</style>
</head><body>
<!-- <section data-scene="commented" data-duration="9"> -->
<section data-scene="intro" data-duration="3" data-label="Intro">
  <h1 class="t">Hello</h1>
</section>
<section class="x" data-scene='chart' data-duration=4 data-transition="fade">
  <svg></svg>
</section>
<div data-scene data-duration="2"></div>
<script>const html = '<section data-scene="in-script">';</script>
</body></html>`;

const IDS = ['intro', 'chart', 'scene-3'];

describe('findSceneTags', () => {
  it('finds scene tags in page order, skipping comments, styles and scripts', () => {
    expect(findSceneTags(PAGE).map((t) => t.id)).toEqual(['intro', 'chart', '']);
  });
});

describe('applySceneEdits', () => {
  it('changes only the edited attributes and keeps the rest of the page', () => {
    const out = applySceneEdits(PAGE, IDS, new Map([[1, { duration: 6.04, label: 'Sales "2025"' }]]));
    expect(out).not.toBeNull();
    expect(out).toContain(`<section class="x" data-scene='chart' data-duration="6" data-transition="fade" data-label="Sales &quot;2025&quot;">`);
    // Everything outside the edited tag is untouched.
    const before = PAGE.split(`<section class="x"`);
    const after = out!.split(`<section class="x"`);
    expect(after[0]).toBe(before[0]);
    expect(after[1].slice(after[1].indexOf('>'))).toBe(before[1].slice(before[1].indexOf('>')));
  });

  it('replaces an existing label and removes it when cleared', () => {
    const renamed = applySceneEdits(PAGE, IDS, new Map([[0, { label: 'Welcome' }]]))!;
    expect(renamed).toContain('<section data-scene="intro" data-duration="3" data-label="Welcome">');
    const cleared = applySceneEdits(PAGE, IDS, new Map([[0, { label: '  ' }]]))!;
    expect(cleared).toContain('<section data-scene="intro" data-duration="3">');
  });

  it('edits a scene with a bare data-scene attribute and clamps the length', () => {
    const out = applySceneEdits(PAGE, IDS, new Map([[2, { duration: 500 }]]))!;
    expect(out).toContain('<div data-scene data-duration="60"></div>');
  });

  it('adds data-duration to a self-closing tag that has none', () => {
    const page = '<div data-scene="a"/><div data-scene="b"></div>';
    expect(applySceneEdits(page, ['a', 'b'], new Map([[0, { duration: 2.5 }]]))).toBe(
      '<div data-scene="a" data-duration="2.5"/><div data-scene="b"></div>',
    );
  });

  it('refuses when the page no longer matches the scenes the player showed', () => {
    expect(applySceneEdits(PAGE, ['intro', 'chart'], new Map([[0, { duration: 2 }]]))).toBeNull();
    expect(applySceneEdits(PAGE, ['intro', 'other', 'scene-3'], new Map([[0, { duration: 2 }]]))).toBeNull();
  });
});

describe('helpers', () => {
  it('formats seconds with at most one decimal', () => {
    expect(formatSceneSeconds(3)).toBe('3');
    expect(formatSceneSeconds(2.46)).toBe('2.5');
  });

  it('totals the lengths after edits', () => {
    expect(totalAfterEdits([3, 4, 2], new Map([[1, { duration: 6 }]]))).toBe(11);
  });
});
