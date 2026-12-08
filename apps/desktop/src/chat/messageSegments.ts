import type { ArtifactKind } from '../ipc/contracts';
import { isFenceClose, isFenceLine, matchFenceOpen } from '../artifacts/markdown/fenceLang';

export interface ArtifactCandidate {
  key: string;
  info: string;
  body: string;
  kind: ArtifactKind;
  title: string;
  mimeType: string;
}

const KIND_FROM_LANG: Record<string, ArtifactKind> = {
  markdown: 'markdown',
  md: 'markdown',
  text: 'text',
  txt: 'text',
  plain: 'text',
  plaintext: 'text',
  json: 'json',
  jsonc: 'json',
  html: 'html',
  htm: 'html',
};

export const CODE_LANG: Record<string, string> = {
  js: 'javascript',
  javascript: 'javascript',
  mjs: 'javascript',
  cjs: 'javascript',
  ts: 'typescript',
  typescript: 'typescript',
  tsx: 'tsx',
  jsx: 'jsx',
  rs: 'rust',
  rust: 'rust',
  py: 'python',
  python: 'python',
  go: 'go',
  golang: 'go',
  java: 'java',
  c: 'c',
  h: 'c',
  cpp: 'cpp',
  'c++': 'cpp',
  cc: 'cpp',
  cxx: 'cpp',
  hpp: 'cpp',
  cs: 'csharp',
  csharp: 'csharp',
  rb: 'ruby',
  ruby: 'ruby',
  php: 'php',
  sh: 'shell',
  bash: 'bash',
  shell: 'shell',
  zsh: 'zsh',
  fish: 'fish',
  sql: 'sql',
  yaml: 'yaml',
  yml: 'yaml',
  toml: 'toml',
  xml: 'xml',
  css: 'css',
  scss: 'scss',
  less: 'less',
  lua: 'lua',
  kt: 'kotlin',
  kotlin: 'kotlin',
  swift: 'swift',
  scala: 'scala',
  dart: 'dart',
  elixir: 'elixir',
  ex: 'elixir',
  exs: 'elixir',
  haskell: 'haskell',
  hs: 'haskell',
  clj: 'clojure',
  clojure: 'clojure',
  cljs: 'clojurescript',
  r: 'r',
  dockerfile: 'dockerfile',
  makefile: 'makefile',
  gradle: 'groovy',
  ps1: 'powershell',
  powershell: 'powershell',
  pwsh: 'powershell',
  graphql: 'graphql',
  gql: 'graphql',
  ini: 'ini',
  conf: 'ini',
  diff: 'diff',
  patch: 'diff',
};

const KIND_MIME: Record<ArtifactKind, string> = {
  markdown: 'text/markdown',
  text: 'text/plain',
  json: 'application/json',
  html: 'text/html',
  code: 'text/plain',
  // Unreachable via fence parsing (`resolveKind` below never returns 'image';
  // image artifacts come only from the `generate_image` tool) — present so
  // this exhaustive Record still compiles against the shared `ArtifactKind`.
  image: 'image/png',
  // Unreachable likewise: spreadsheets come only from the spreadsheet tools.
  spreadsheet: 'application/json',
  // And whiteboards only from the whiteboard tools.
  whiteboard: 'application/json',
};

const MIN_UNLABELED_BODY = 200;
const TITLE_MAX = 60;
const PREVIEW_MAX_CHARS = 120;

const KIND_LABEL: Record<ArtifactKind, string> = {
  markdown: 'Markdown',
  text: 'Text',
  code: 'Code',
  json: 'JSON',
  html: 'HTML',
  // Unreachable here — see the `image` note on `KIND_MIME` above.
  image: 'Image',
  spreadsheet: 'Spreadsheet',
  whiteboard: 'Whiteboard',
};

function firstInfoToken(info: string): string {
  return info.split(/\s+/)[0] ?? '';
}

function looksLikeJson(body: string): boolean {
  const trimmed = body.trim();
  if (!trimmed) return false;
  const first = trimmed[0];
  const last = trimmed[trimmed.length - 1];
  if (!((first === '{' || first === '[') && (last === '}' || last === ']'))) return false;
  try {
    JSON.parse(trimmed);
    return true;
  } catch {
    return false;
  }
}

function resolveKind(info: string, body: string): ArtifactKind | null {
  const lang = firstInfoToken(info).toLowerCase();
  if (lang) {
    const mapped = KIND_FROM_LANG[lang];
    if (mapped) return mapped;
    return 'code';
  }
  // Unlabeled fence. Sniff for structured artifacts (HTML / JSON) regardless of
  // size so a short unlabeled `<div>hi</div>` is still detected as a candidate
  // (previously it was dropped by the size gate, which made the "No artifact
  // content detected" warning fire even when the reply contained a fence). Keep
  // the size gate for the generic markdown fallback so incidental tiny
  // code/prose blocks (e.g. `let x=1`) are not promoted into artifacts.
  if (body.trim()) {
    if (looksLikeJson(body)) return 'json';
    if (/^\s*<(!doctype|html|[a-z][\w:-]*\b)/i.test(body)) return 'html';
    if (body.length > MIN_UNLABELED_BODY) return 'markdown';
  }
  return null;
}

function deriveMime(kind: ArtifactKind, info: string): string {
  if (kind === 'code') {
    const lang = firstInfoToken(info).toLowerCase();
    const normalized = CODE_LANG[lang] ?? (lang || undefined);
    return normalized ? `text/x-${normalized}` : 'text/plain';
  }
  return KIND_MIME[kind];
}

const NAMED_ENTITIES: Record<string, string> = {
  amp: '&',
  lt: '<',
  gt: '>',
  quot: '"',
  apos: "'",
  nbsp: ' ',
};

/// `<title>` is escapable raw text: the browser decodes character references
/// in it, so `Price &amp; Yield` is titled "Price & Yield". Reading it raw put
/// the literal `&amp;` on the card and the panel tab.
function decodeCharacterReferences(s: string): string {
  return s.replace(/&(#x[0-9a-f]+|#\d+|[a-z]+);/gi, (whole, ref: string) => {
    if (ref[0] === '#') {
      const code = ref[1] === 'x' || ref[1] === 'X' ? parseInt(ref.slice(2), 16) : parseInt(ref.slice(1), 10);
      return Number.isFinite(code) && code > 0 && code <= 0x10ffff ? String.fromCodePoint(code) : whole;
    }
    return NAMED_ENTITIES[ref.toLowerCase()] ?? whole;
  });
}

function extractHtmlTitle(body: string): string | null {
  const m = /<title[^>]*>([\s\S]*?)<\/title>/i.exec(body);
  if (!m) return null;
  const t = decodeCharacterReferences(m[1]).replace(/\s+/g, ' ').trim();
  if (!t) return null;
  return t.length > TITLE_MAX ? `${t.slice(0, TITLE_MAX)}…` : t;
}

function extractMarkdownHeading(body: string): string | null {
  const m = /^#{1,6}\s+(.+)$/m.exec(body);
  if (!m) return null;
  const t = m[1].trim();
  if (!t) return null;
  return t.length > TITLE_MAX ? `${t.slice(0, TITLE_MAX)}…` : t;
}

/**
 * The title the document names for itself — an HTML `<title>` or a markdown
 * heading — or `null` when `deriveTitle` would fall back to the first line.
 * A streaming fence has no `<title>` yet for its first few lines, and
 * "Writing “<!DOCTYPE html>”…" is worse than no title at all.
 */
export function explicitTitle(kind: ArtifactKind, body: string): string | null {
  if (kind === 'html') return extractHtmlTitle(body);
  if (kind === 'markdown') return extractMarkdownHeading(body);
  return null;
}

/// "JSON · root, parser, plugins" for an object, from its first three keys.
function jsonTitle(body: string): string | null {
  try {
    const value: unknown = JSON.parse(body);
    if (!value || typeof value !== 'object' || Array.isArray(value)) return null;
    const keys = Object.keys(value).slice(0, 3);
    return keys.length ? `JSON · ${keys.join(', ')}` : null;
  } catch {
    return null;
  }
}

function deriveTitle(kind: ArtifactKind, info: string, body: string): string {
  // Prefer explicit <title> for HTML artifacts
  if (kind === 'html') {
    const t = extractHtmlTitle(body);
    if (t) return t;
  }
  // Prefer first heading for markdown
  if (kind === 'markdown') {
    const t = extractMarkdownHeading(body);
    if (t) return t;
  }
  // Generic first non-empty line (existing behavior), skipping any fence
  // delimiter nested inside the body. A model that wraps its whole reply in a
  // ```markdown fence leaves ```mermaid as the first line, which titled the
  // card with punctuation instead of with anything a reader could act on.
  // JSON's first line is `{`: name it by its top-level keys instead.
  if (kind === 'json') {
    const t = jsonTitle(body);
    if (t) return t;
  }
  // Lines with nothing to read (`{`, `};`) are skipped, and a leading comment
  // marker is dropped: a card titled `// server.js — Todo API` or `{` was seen
  // live, where `server.js — Todo API` says what the fence is.
  const firstLine = body
    .split('\n')
    // A shebang says which interpreter runs the file, not what the file is:
    // live, a scraper's card was titled "!/usr/bin/env python3".
    .filter((l) => !l.trim().startsWith('#!'))
    .map((l) => l.trim().replace(/^(?:\/\/+|#+(?!\w)|\/\*+|\*+(?=\s)|<!--|--|;+)\s*/, '').replace(/\s*(?:\*\/|-->)$/, '').trim())
    .find((l) => /[\p{L}\p{N}]/u.test(l) && !isFenceLine(l));
  if (firstLine) {
    return firstLine.length > TITLE_MAX ? `${firstLine.slice(0, TITLE_MAX)}…` : firstLine;
  }
  const lang = firstInfoToken(info);
  if (lang) return `${lang} snippet`;
  return kind === 'markdown' ? 'Markdown artifact' : 'Text artifact';
}

export type MessageSegment =
  | { type: 'prose'; text: string }
  | { type: 'fence'; candidate: ArtifactCandidate; raw: string };

/// The markup that may sit in front of a leaked document argument: an
/// optional `<tool_call>name`, any complete short `<arg_key>…<arg_value>…`
/// pairs (the title), then the document's own key. Nothing else — prose in
/// that stretch means this is not a leaked call and the text is left alone.
const LEAKED_CALL_PREAMBLE =
  /^(?:<tool_call>\s*[\w.-]*\s*)?(?:<arg_key>[^<]{0,40}<\/arg_key>\s*<arg_value>[^<]{0,300}<\/arg_value>\s*)*(?:<arg_key>)?[\w-]{0,40}\s*<\/arg_key>\s*$/;
/// What closes a leaked call after the document: further short argument
/// pairs, then `</tool_call>`.
const LEAKED_CALL_TAIL =
  /^\s*(?:<arg_key>[^<]{0,40}<\/arg_key>\s*<arg_value>[^<]{0,300}<\/arg_value>\s*)*(?:<\/tool_call>)?/;
const DOCUMENT_START = /^\s*(?:<!doctype html|<html[\s>]|<svg[\s>])/i;

/**
 * Turn a tool call the model wrote as text back into the document it carried.
 *
 * Seen live with GLM 5.3 Flash on OpenRouter: offered `write_html_document`,
 * it emitted the call in its own markup inside the answer —
 * `content</arg_key><arg_value><!DOCTYPE html>…</arg_value></tool_call>` —
 * with the head of the call lost upstream. No tool ran, and the reader got
 * 9 kB of page source as prose, with no card, preview or Open. The document
 * inside is intact, so it becomes an `html` fence and takes the normal path
 * (card, streaming progress, auto-open). Only a whole HTML or SVG document
 * behind nothing but call markup qualifies; an unclosed call — still
 * streaming — becomes an open fence.
 */
export function salvageLeakedToolCall(text: string): string {
  let from = 0;
  while (text.includes('<arg_value>', from)) {
    const open = text.indexOf('<arg_value>', from);
    const bodyStart = open + '<arg_value>'.length;
    from = bodyStart;
    if (!DOCUMENT_START.test(text.slice(bodyStart, bodyStart + 40))) continue;
    const callStart = text.lastIndexOf('<tool_call>', open);
    const lineStart = text.lastIndexOf('\n', open) + 1;
    const start =
      callStart >= 0 && LEAKED_CALL_PREAMBLE.test(text.slice(callStart, open)) ? callStart : lineStart;
    if (!LEAKED_CALL_PREAMBLE.test(text.slice(start, open))) continue;

    const close = text.indexOf('</arg_value>', bodyStart);
    const body = (close < 0 ? text.slice(bodyStart) : text.slice(bodyStart, close))
      .replace(/^\s*\n/, '')
      .replace(/\s+$/, '');
    const before = text.slice(0, start);
    const lead = before && !before.endsWith('\n') ? `${before}\n` : before;
    if (close < 0) return `${lead}\`\`\`html\n${body}`;
    const rest = text.slice(close + '</arg_value>'.length).replace(LEAKED_CALL_TAIL, '');
    const fenced = `${lead}\`\`\`html\n${body}\n\`\`\`\n`;
    return fenced + salvageLeakedToolCall(rest.replace(/^[ \t]*\n?/, '\n'));
  }
  return text;
}

/**
 * The body of the fence opened at `lines[start]`, up to its closing line.
 *
 * Inside a markdown document fence, an opener with an info string starts a
 * nested example, and a bare close ends that example rather than the document.
 * Live, a README written as ```markdown with indented ```html examples inside
 * was cut at the first example's close: its tail became prose, the examples
 * became stray cards, and the closing remark was auto-opened as "the document".
 * CommonMark reads it the same broken way, but the intent is not in doubt.
 * When nesting leaves the document unclosed at the end of a finished message,
 * the plain reading is used — a lone ```js opener must not swallow the rest.
 */
function scanFence(
  lines: string[],
  start: number,
  open: { fence: string; info: string },
  streaming: boolean,
): { bodyLines: string[]; rawLines: string[]; j: number; depth: number } {
  const scan = (nest: boolean) => {
    const bodyLines: string[] = [];
    const rawLines: string[] = [lines[start]];
    let depth = 0;
    let j = start + 1;
    while (j < lines.length) {
      rawLines.push(lines[j]);
      const inner = nest ? matchFenceOpen(lines[j]) : null;
      if (inner && inner.info && inner.fence[0] === open.fence[0]) {
        depth += 1;
      } else if (isFenceClose(lines[j], open.fence)) {
        if (depth === 0) break;
        depth -= 1;
      }
      bodyLines.push(lines[j]);
      j++;
    }
    return { bodyLines, rawLines, j, depth };
  };
  if (!/^(markdown|md)$/i.test(firstInfoToken(open.info))) return scan(false);
  const nested = scan(true);
  // Unclosed at the end of the message, the nested reading is only trusted
  // while the message is still arriving with every example closed — the
  // document itself just has not closed yet, and splitting it at an example's
  // close would flicker. Finished, or mid-example, an unclosed document is the
  // lone-opener case: read it plainly.
  const unclosed = nested.j >= lines.length;
  if (unclosed && !(streaming && nested.depth === 0)) {
    const plain = scan(false);
    if (plain.j < lines.length) return plain;
  }
  return nested;
}

/// `streaming`: the message may still grow, so an unclosed fence is expected.
export function parseMessageSegments(content: string, options: { streaming?: boolean } = {}): MessageSegment[] {
  if (!content) return [];
  const src = salvageLeakedToolCall(content.replace(/\r\n?/g, '\n'));
  const lines = src.split('\n');
  const segments: MessageSegment[] = [];
  let proseLines: string[] = [];
  for (let i = 0; i < lines.length; i++) {
    const open = matchFenceOpen(lines[i]);
    if (!open) {
      proseLines.push(lines[i]);
      continue;
    }
    const { bodyLines, rawLines, j } = scanFence(lines, i, open, options.streaming ?? false);
    const body = bodyLines.join('\n');
    const raw = rawLines.join('\n');
    const kind = resolveKind(open.info, body);
    if (!body.trim() || !kind) {
      proseLines.push(lines[i]);
      for (let k = i + 1; k <= j && k < lines.length; k++) {
        proseLines.push(lines[k]);
      }
      i = j;
      continue;
    }
    if (proseLines.length > 0) {
      segments.push({ type: 'prose', text: proseLines.join('\n') });
      proseLines = [];
    }
    const candidate: ArtifactCandidate = {
      key: `cand-${i}`,
      info: open.info,
      body,
      kind,
      title: deriveTitle(kind, open.info, body),
      mimeType: deriveMime(kind, open.info),
    };
    segments.push({ type: 'fence', candidate, raw });
    i = j;
  }
  if (proseLines.length > 0) {
    segments.push({ type: 'prose', text: proseLines.join('\n') });
  }
  return segments;
}

function normalizePreviewWhitespace(s: string): string {
  return s.split(/\s+/).filter(Boolean).join(' ');
}

function truncatePreview(s: string, max: number): string {
  if (s.length <= max) return s;
  return `${s.slice(0, max)}…`;
}

/** One-line summary for a fenced artifact block (matches in-chat fence labels). */
export function summarizeFenceForPreview(candidate: ArtifactCandidate): string {
  const label = KIND_LABEL[candidate.kind] ?? candidate.kind;
  const lineCount = candidate.body.split('\n').length;
  const title = candidate.title.trim();
  const genericTitle =
    title === 'Markdown artifact' ||
    title === 'Text artifact' ||
    title.endsWith(' snippet');
  if (title && !genericTitle) {
    return `${label} artifact · ${title} · ${lineCount} lines`;
  }
  return `${label} artifact · ${lineCount} lines`;
}

/**
 * Produce a compact, artifact-aware preview for history rails and other
 * compact surfaces. Replaces fenced artifact bodies with one-line summaries.
 */
export function summarizeMessageContentForPreview(
  content: string,
  maxChars = PREVIEW_MAX_CHARS,
): string | null {
  const trimmed = content.trim();
  if (!trimmed) return null;

  const segments = parseMessageSegments(trimmed);
  const parts: string[] = [];
  for (const seg of segments) {
    if (seg.type === 'prose') {
      const prose = normalizePreviewWhitespace(seg.text);
      if (prose) parts.push(prose);
    } else {
      parts.push(summarizeFenceForPreview(seg.candidate));
    }
  }

  const joined = normalizePreviewWhitespace(parts.join(' '));
  if (!joined) return null;
  return truncatePreview(joined, maxChars);
}
