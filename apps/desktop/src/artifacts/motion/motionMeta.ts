/// Motion artifacts: an HTML artifact that declares itself an animation with
/// `<meta name="conduit-motion" content="size=16:9; fps=30; poster=2">`.
///
/// The header is the whole contract between the page and the app: it turns on
/// the player bar, injects the deterministic runtime (`motionRuntime.ts`) and
/// fixes the stage the page lays out on (and that an export renders at).
/// Anything missing or out of range falls back to a safe value rather than
/// failing, since the model wrote it.

export const MOTION_META_NAME = 'conduit-motion';

/** The three stage presets (v1): landscape, square and vertical. */
export const MOTION_PRESETS = {
  '16:9': { width: 1920, height: 1080 },
  '1:1': { width: 1080, height: 1080 },
  '9:16': { width: 1080, height: 1920 },
} as const;

export type MotionPreset = keyof typeof MOTION_PRESETS;

export const MOTION_FPS_CHOICES = [24, 25, 30, 60] as const;
export const MOTION_MAX_DURATION_S = 120;
export const MOTION_DEFAULT_DURATION_S = 10;
const MAX_SIDE = 3840;
const MIN_SIDE = 64;

export interface MotionMeta {
  width: number;
  height: number;
  fps: number;
  /** Seconds; the frame shown before playing and when motion is reduced. */
  poster: number;
  /** Seeds the page's `Math.random`, so every render draws the same numbers. */
  seed: number;
  /**
   * Seconds, only used when the page has no `data-scene` sections (scenes
   * carry their own durations and win when present).
   */
  duration: number;
}

const META_TAG = /<meta\b[^>]*>/gi;
const ATTR = (name: string) => new RegExp(`\\b${name}\\s*=\\s*(?:"([^"]*)"|'([^']*)'|([^\\s>]+))`, 'i');

/** The `content` of the page's `conduit-motion` meta tag, or null. */
export function findMotionMetaContent(html: string): string | null {
  for (const tag of html.match(META_TAG) ?? []) {
    const name = ATTR('name').exec(tag);
    const value = name ? (name[1] ?? name[2] ?? name[3] ?? '') : '';
    if (value.trim().toLowerCase() !== MOTION_META_NAME) continue;
    const content = ATTR('content').exec(tag);
    return content ? (content[1] ?? content[2] ?? content[3] ?? '') : '';
  }
  return null;
}

function evenWithin(n: number): number {
  const clamped = Math.min(MAX_SIDE, Math.max(MIN_SIDE, Math.round(n)));
  return clamped % 2 === 0 ? clamped : clamped - 1;
}

function parseSize(value: string): { width: number; height: number } | null {
  const v = value.trim().toLowerCase();
  if (v in MOTION_PRESETS) return { ...MOTION_PRESETS[v as MotionPreset] };
  const aliases: Record<string, MotionPreset> = {
    landscape: '16:9',
    wide: '16:9',
    square: '1:1',
    vertical: '9:16',
    portrait: '9:16',
  };
  if (v in aliases) return { ...MOTION_PRESETS[aliases[v] as MotionPreset] };
  const m = /^(\d{2,5})\s*[x×]\s*(\d{2,5})$/.exec(v);
  if (!m) return null;
  return { width: evenWithin(Number(m[1])), height: evenWithin(Number(m[2])) };
}

function finite(value: string | undefined): number | null {
  if (value == null) return null;
  const n = Number.parseFloat(value);
  return Number.isFinite(n) ? n : null;
}

/** Parses a `conduit-motion` content string. Never throws. */
export function parseMotionContent(content: string): MotionMeta {
  const fields = new Map<string, string>();
  for (const part of content.split(/[;,]/)) {
    const eq = part.indexOf('=');
    if (eq <= 0) continue;
    fields.set(part.slice(0, eq).trim().toLowerCase(), part.slice(eq + 1).trim());
  }
  const size = parseSize(fields.get('size') ?? '') ?? { ...MOTION_PRESETS['16:9'] };
  const fpsRaw = finite(fields.get('fps'));
  const fps = (MOTION_FPS_CHOICES as readonly number[]).includes(fpsRaw ?? -1) ? (fpsRaw as number) : 30;
  const durationRaw = finite(fields.get('duration'));
  const duration =
    durationRaw != null && durationRaw > 0 ? Math.min(MOTION_MAX_DURATION_S, durationRaw) : MOTION_DEFAULT_DURATION_S;
  const posterRaw = finite(fields.get('poster'));
  const poster = posterRaw != null && posterRaw >= 0 ? Math.min(MOTION_MAX_DURATION_S, posterRaw) : 0;
  const seedRaw = finite(fields.get('seed'));
  const seed = seedRaw != null ? Math.abs(Math.trunc(seedRaw)) % 2147483647 || 1 : 1;
  return { width: size.width, height: size.height, fps, poster, seed, duration };
}

/** The page's motion header, or null when it is an ordinary HTML artifact. */
export function parseMotionMeta(html: string): MotionMeta | null {
  const content = findMotionMetaContent(html);
  return content == null ? null : parseMotionContent(content);
}

/** `0:04.2` — the player's time readout. */
export function formatMotionTime(seconds: number): string {
  const s = Math.max(0, seconds);
  const minutes = Math.floor(s / 60);
  const rest = s - minutes * 60;
  const whole = Math.floor(rest);
  const tenth = Math.floor((rest - whole) * 10 + 1e-6);
  return `${minutes}:${String(whole).padStart(2, '0')}.${tenth}`;
}
