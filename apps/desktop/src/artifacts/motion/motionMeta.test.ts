import { describe, expect, it } from 'vitest';
import { findMotionMetaContent, formatMotionTime, parseMotionContent, parseMotionMeta } from './motionMeta';

describe('parseMotionMeta', () => {
  it('is null for an ordinary page', () => {
    expect(parseMotionMeta('<h1>Hi</h1>')).toBeNull();
    expect(parseMotionMeta('<meta name="viewport" content="width=device-width">')).toBeNull();
  });

  it('defaults to 16:9 at 30 fps', () => {
    expect(parseMotionMeta('<meta name="conduit-motion" content="">')).toEqual({
      width: 1920,
      height: 1080,
      fps: 30,
      poster: 0,
      seed: 1,
      duration: 10,
    });
  });

  it('finds the tag whatever the attribute order and quoting', () => {
    expect(findMotionMetaContent(`<meta content='size=1:1' name='conduit-motion'>`)).toBe('size=1:1');
    expect(findMotionMetaContent('<META NAME="Conduit-Motion" CONTENT="fps=60">')).toBe('fps=60');
    expect(findMotionMetaContent('<meta name=conduit-motion content=size=9:16>')).toBe('size=9:16');
  });

  it('reads the three presets and their aliases', () => {
    expect(parseMotionContent('size=9:16')).toMatchObject({ width: 1080, height: 1920 });
    expect(parseMotionContent('size=square')).toMatchObject({ width: 1080, height: 1080 });
    expect(parseMotionContent('size=vertical')).toMatchObject({ width: 1080, height: 1920 });
    expect(parseMotionContent('size = landscape ; fps = 24')).toMatchObject({ width: 1920, height: 1080, fps: 24 });
  });

  it('keeps explicit sizes even and within 4K', () => {
    expect(parseMotionContent('size=1281x721')).toMatchObject({ width: 1280, height: 720 });
    expect(parseMotionContent('size=9000x9000')).toMatchObject({ width: 3840, height: 3840 });
    expect(parseMotionContent('size=10x10')).toMatchObject({ width: 64, height: 64 });
    expect(parseMotionContent('size=huge')).toMatchObject({ width: 1920, height: 1080 });
  });

  it('falls back on fps outside the allowed set, caps duration and poster', () => {
    expect(parseMotionContent('fps=29.97').fps).toBe(30);
    expect(parseMotionContent('fps=60').fps).toBe(60);
    expect(parseMotionContent('duration=999').duration).toBe(120);
    expect(parseMotionContent('duration=-4').duration).toBe(10);
    expect(parseMotionContent('poster=2.5').poster).toBe(2.5);
    expect(parseMotionContent('poster=abc').poster).toBe(0);
  });

  it('turns the seed into a positive integer', () => {
    expect(parseMotionContent('seed=7').seed).toBe(7);
    expect(parseMotionContent('seed=-7.9').seed).toBe(7);
    expect(parseMotionContent('seed=0').seed).toBe(1);
  });
});

describe('formatMotionTime', () => {
  it('shows minutes, seconds and tenths', () => {
    expect(formatMotionTime(0)).toBe('0:00.0');
    expect(formatMotionTime(4.25)).toBe('0:04.2');
    expect(formatMotionTime(65.97)).toBe('1:05.9');
    expect(formatMotionTime(-3)).toBe('0:00.0');
  });
});
