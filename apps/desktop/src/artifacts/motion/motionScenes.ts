/// Editing a motion page's scenes from the player: a scene's length
/// (`data-duration`) and its name (`data-label`) are attributes on its
/// opening tag, so an edit rewrites just those attributes and leaves the rest
/// of the page byte for byte as the model wrote it.
///
/// Scene tags are found the way the runtime finds them (`[data-scene]`, in
/// page order), skipping `<script>`, `<style>`, `<template>` and comments,
/// where `data-scene` is text rather than markup. The caller checks that the
/// count matches the scenes the running page reported before offering edits.

import { MOTION_MAX_DURATION_S } from './motionMeta';

/** The longest one scene may run (the runtime clamps to the same). */
export const MOTION_MAX_SCENE_S = 60;
export const MOTION_MIN_SCENE_S = 0.1;

export interface SceneTag {
  /** Offset of `<` in the page. */
  start: number;
  /** Offset just past `>`. */
  end: number;
  /** The tag's text, `<section …>`. */
  text: string;
  /** `data-scene` as written (may be empty). */
  id: string;
}

export interface SceneEdit {
  /** Seconds. */
  duration?: number;
  /** An empty label removes `data-label` (the player then shows the id). */
  label?: string;
}

const SKIP = /<!--[\s\S]*?(?:-->|$)|<(script|style|template|textarea)\b[^>]*>[\s\S]*?(?:<\/\1\s*>|$)/gi;
const TAG = /<[a-zA-Z][\w-]*\b(?:"[^"]*"|'[^']*'|[^'">])*>/g;
const HAS_SCENE = /\sdata-scene(?:\s*=|[\s/>])/i;

function attrPattern(name: string): RegExp {
  return new RegExp(`(\\s)${name}(?:\\s*=\\s*(?:"[^"]*"|'[^']*'|[^\\s"'>]+))?(?=[\\s/>])`, 'i');
}

function readAttr(tag: string, name: string): string | null {
  const m = new RegExp(`\\s${name}(?:\\s*=\\s*(?:"([^"]*)"|'([^']*)'|([^\\s"'>]+)))?(?=[\\s/>])`, 'i').exec(tag);
  if (!m) return null;
  return m[1] ?? m[2] ?? m[3] ?? '';
}

/** The page's scene tags, in order. */
export function findSceneTags(html: string): SceneTag[] {
  const skipped: Array<[number, number]> = [];
  for (const m of html.matchAll(SKIP)) {
    // An opening <script> etc. is itself markup the runtime would see, but it
    // can't carry data-scene meaningfully; skip the whole block.
    skipped.push([m.index, m.index + m[0].length]);
  }
  const inSkipped = (i: number) => skipped.some(([a, b]) => i >= a && i < b);
  const tags: SceneTag[] = [];
  for (const m of html.matchAll(TAG)) {
    if (!HAS_SCENE.test(m[0]) || inSkipped(m.index)) continue;
    tags.push({ start: m.index, end: m.index + m[0].length, text: m[0], id: readAttr(m[0], 'data-scene') ?? '' });
  }
  return tags;
}

function escapeAttr(value: string): string {
  return value.replace(/&/g, '&amp;').replace(/"/g, '&quot;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
}

function setAttr(tag: string, name: string, value: string | null): string {
  const existing = attrPattern(name);
  if (value == null) return tag.replace(existing, '');
  const written = `${name}="${escapeAttr(value)}"`;
  if (existing.test(tag)) return tag.replace(existing, (_m, space: string) => `${space}${written}`);
  const close = tag.endsWith('/>') ? tag.length - 2 : tag.length - 1;
  const before = tag.slice(0, close).replace(/\s+$/, '');
  return `${before} ${written}${tag.slice(close)}`;
}

/** `3`, `2.5`, `0.8`: at most one decimal, no trailing zeros. */
export function formatSceneSeconds(seconds: number): string {
  return String(Math.round(seconds * 10) / 10);
}

export function clampSceneSeconds(seconds: number): number {
  if (!Number.isFinite(seconds)) return 3;
  return Math.min(MOTION_MAX_SCENE_S, Math.max(MOTION_MIN_SCENE_S, Math.round(seconds * 10) / 10));
}

/**
 * The page with the edits applied, keyed by scene index. Null when the page's
 * scene tags no longer line up with `expectedIds` (the page changed since the
 * player read it), so nothing is written over the wrong scene.
 */
export function applySceneEdits(
  html: string,
  expectedIds: readonly string[],
  edits: ReadonlyMap<number, SceneEdit>,
): string | null {
  const tags = findSceneTags(html);
  if (tags.length !== expectedIds.length) return null;
  for (let i = 0; i < tags.length; i++) {
    const id = tags[i].id || `scene-${i + 1}`;
    if (id !== expectedIds[i]) return null;
  }
  let out = '';
  let cursor = 0;
  tags.forEach((tag, i) => {
    const edit = edits.get(i);
    let text = tag.text;
    if (edit?.duration != null) text = setAttr(text, 'data-duration', formatSceneSeconds(clampSceneSeconds(edit.duration)));
    if (edit?.label != null) {
      const label = edit.label.trim();
      text = setAttr(text, 'data-label', label ? label : null);
    }
    out += html.slice(cursor, tag.start) + text;
    cursor = tag.end;
  });
  return out + html.slice(cursor);
}

/** The total after the edits, for the editor's "12.0 s in total" line. */
export function totalAfterEdits(
  durations: readonly number[],
  edits: ReadonlyMap<number, SceneEdit>,
): number {
  let total = 0;
  durations.forEach((d, i) => {
    const e = edits.get(i)?.duration;
    total += e != null ? clampSceneSeconds(e) : d;
  });
  return Math.min(MOTION_MAX_DURATION_S, total);
}
