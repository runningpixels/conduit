/// Sandboxed HTML/JS artifact renderer (M6). Renders model-generated HTML in
/// a locked-down iframe so it CANNOT reach the app, the filesystem, the
/// network (beyond a user-managed passive-resource allowlist), or the parent
/// DOM. This is the one place model content is treated as HTML — by design,
/// contained by the layers below.
///
/// Layers (see docs/adr/adr-007-artifact-rendering-security.md):
/// 1. `sandbox="allow-scripts"` only — NO `allow-same-origin` (null origin →
///    no parent/ambient-DOM access, no same-origin requests to the app), NO
///    `allow-top-navigation`, `allow-popups`, `allow-forms`; `allow-modals`
///    only with full web access, and `allow-same-origin` only for such a page
///    on its own origin, never the app's (below).
/// 2. Strict CSP injected as the FIRST `<meta>` in `<head>`: `connect-src
///    'none'` (the exfiltration guard the sandbox alone doesn't provide),
///    `script-src 'unsafe-inline'` (inline only — never remote scripts),
///    `default-src 'none'`, `base-uri 'none'`, `form-action 'none'`,
///    `navigate-to 'none'`, `frame-ancestors 'none'`. Additional CSP metas in
///    model content can only further RESTRICT, never relax (CSP is monotonic).
/// 3. No Tauri bridge is injected → no `__TAURI__` / filesystem / shell / IPC.
/// 4. Served from the `conduit-artifact` scheme, not `srcdoc`, so the frame
///    doesn't inherit the app's CSP (which blocks every inline script in
///    release builds). Still sandboxed, so the origin stays opaque. Outside
///    Tauri it falls back to `srcdoc`; see `artifactFrameSource.ts`.
/// 5. `referrerpolicy="no-referrer"`.
/// 6. A trusted inline click interceptor posts http(s) link clicks to the
///    parent via `postMessage` so the app can confirm and open them in the
///    system browser. Sandbox flags stay unchanged — this is not a Tauri bridge.
///
/// The `allowlist` widens ONLY passive resource loads (img/font/style) and
/// only with validated http(s) origins; `script-src` and `connect-src` are
/// never widened. Empty allowlist → fully offline.
///
/// Full web access (`fullWebAccess`, ADR-007): a page the reader explicitly
/// allowed gets the `full` CSP (scripts, resources, frames and connections
/// from any https site) and `allow-modals`. Everything else above holds: no
/// popups or top navigation, no Tauri bridge, the link interceptor, the fetch
/// bridge. Without it, a trusted reporter tells the host what the CSP stopped
/// (`blockedLoads.ts`) so the reader can be asked.
///
/// Such a page with a known `principal` is served from its own origin on the
/// loopback page server (`http://<page id>.page.localhost:<port>`, Rust
/// `page_server`), and only that frame adds `allow-same-origin`: the page then
/// has a real origin of its own (a Referer, storage, cookies), never the
/// app's. Messages to it go to that exact origin, and messages from it are
/// taken only from that origin (and from the frame's window, as for every
/// page).
///
/// Residual risk (documented): a hostile artifact can hang its own frame / burn
/// CPU (DoS). Render-only means no bridge for a liveness heartbeat; mitigated
/// by the user closing the artifact. A watchdog is a future follow-up.

import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { buildArtifactCsp, FULL_ACCESS_ARTIFACT_CSP, OFFLINE_ARTIFACT_CSP } from './buildArtifactCsp';
import {
  ARTIFACT_BLOCKED_LOAD_SCRIPT,
  parseArtifactBlockedLoadMessage,
  type BlockedLoad,
} from './blockedLoads';
import { ARTIFACT_WEBRTC_BLOCK_SCRIPT } from './webrtcBlock';
import { useArtifactFrameSource } from './artifactFrameSource';
import {
  buildShortcutForwarderScript,
  parseArtifactShortcutMessage,
  replayShortcut,
} from './frameShortcuts';
import {
  ARTIFACT_EXTERNAL_LINK_MESSAGE_TYPE,
  parseArtifactExternalLinkMessage,
} from './externalUrl';
import {
  activeRendererTheming,
  readResolvedTokens,
  useThemeRevision,
  type ResolvedTokens,
} from '../themes/resolvedTokens';
import { useLocale, useT } from '../i18n';
import { markPlaceholdersInHtml } from '../chat/documentBuild';
import {
  ARTIFACT_RUNTIME_ERROR_SCRIPT,
  parseArtifactRuntimeErrorMessage,
  type ArtifactRuntimeError,
} from './runtimeError';
import { ARTIFACT_FORM_SUBMIT_SCRIPT } from './formSubmit';
import {
  ARTIFACT_FETCH_RESULT_MESSAGE_TYPE,
  ARTIFACT_FRAME_CLOSED,
  ARTIFACT_NETWORK_BRIDGE_SCRIPT,
  parseArtifactFetchAbortMessage,
  parseArtifactFetchMessage,
  type ArtifactNetworkHandler,
} from './networkBridge';
import {
  PAGE_BRIDGE_MESSAGE_TYPE,
  buildPageBridgeScript,
  parsePageBridgeRequest,
  type PageBridgeHandler,
  type PageOsEvent,
  type PageBridgeOutcome,
} from './pageBridge';
import { declaredCapabilities, declaredInputs } from './networkHosts';
import { parseMotionMeta, type MotionMeta } from './motion/motionMeta';
import { buildMotionRuntimeScript } from './motion/motionRuntime';
import { parseMotionFrameMessage } from './motion/motionMessages';
import { useMotionPlayer } from './motion/useMotionPlayer';
import { MotionPlayer } from './motion/MotionPlayer';
import { useMotionExport } from './motion/useMotionExport';
import { applySceneEdits, type SceneEdit } from './motion/motionScenes';
import type { SceneSaveResult } from './motion/MotionSceneEditor';

export type ArtifactColorScheme = 'light' | 'dark';

export interface HtmlArtifactRendererProps {
  /** The model-generated HTML document fragment (inserted into the iframe body). */
  html: string;
  /** The document's title: a motion page saved as a video is named after it. */
  title?: string;
  /** User-managed remote allowlist (validated http(s) origins only). */
  allowlist: string[];
  /** Whether to inject richer app-like baseline styles (typography etc.). */
  styledPreview?: boolean;
  /** Mirrors the app theme so artifact HTML can style itself for dark mode. */
  colorScheme?: ArtifactColorScheme;
  /** Called when the user clicks an http(s) link inside the sandboxed preview. */
  onExternalLink?: (url: string) => void;
  /** Offered when the page's own script throws: drafts a fix request. */
  onAskToFix?: (prompt: string) => void;
  /**
   * Makes the page's `fetch()` a request to this handler (ADR-010). Absent,
   * the page has no network at all — the streaming preview never gets one.
   */
  network?: ArtifactNetworkHandler;
  /**
   * Handles `window.conduit.storage` calls (ADR-012). The bridge script is
   * injected only when the page declares a capability and this is given; a
   * page shown without it (the streaming preview) has no `window.conduit`, so
   * it can feature-detect with `window.conduit?.storage`.
   */
  bridge?: PageBridgeHandler;
  /**
   * The page's launch input values (ADR-013), baked into the bridge script at
   * render — the first value for a given page load is what ships in the
   * srcdoc; later changes to this prop do NOT rebuild the srcdoc (a page
   * mid-session should not reload). Push a later change to the running page
   * with `inputsRevision` instead. Omitted or `undefined` when the page has
   * no inputs (or nothing has supplied values yet): `window.conduit.inputs`
   * is then absent, same convention as `bridge`/`storage`.
   */
  inputValues?: Record<string, unknown>;
  /**
   * Bump this (e.g. after a successful `setAppInputs`) to post the current
   * `inputValues` to the already-loaded frame as an `inputs-changed` message,
   * without rebuilding the srcdoc. A change to `inputValues` alone, with no
   * revision bump, is NOT pushed — that's what lets the initial bake-in
   * happen without immediately re-posting itself.
   */
  inputsRevision?: number;
  /**
   * Something the OS did for a saved app (a shortcut pressed, its tray icon
   * clicked), posted to the running page as an `os` event each time `seq`
   * moves. Only an app's own window supplies it.
   */
  osEvent?: { seq: number; event: PageOsEvent };
  /**
   * The reader gave this page full web access (ADR-007): the frame gets the
   * `full` CSP and `allow-modals`. A change reloads the page (the CSP is fixed
   * when the document loads).
   */
  fullWebAccess?: boolean;
  /**
   * Called with each https load the CSP stopped (deduped and capped in the
   * frame). Given, the page gets the reporter script; never in full mode.
   */
  onBlockedLoad?: (load: BlockedLoad) => void;
  /**
   * The page (`artifact:<id>` or `app:<id>`). With `fullWebAccess`, the page
   * is served from its own origin (see the module notes).
   */
  principal?: string;
  /**
   * Saves a changed page (motion: scene names and lengths from the player).
   * Absent where the page can't be changed by hand: the streaming preview, or
   * while a turn is editing it.
   */
  onSaveHtml?: (html: string) => Promise<void>;
}

/// Sandbox flags. NEVER add allow-top-navigation / allow-popups /
/// allow-forms — those would break containment. `allow-modals`
/// (alert/confirm/prompt) only for a page with full web access, and
/// `allow-same-origin` only for one served from its own origin on the page
/// server (`ownOrigin`) — never for `srcdoc` or the `conduit-artifact` scheme,
/// where it would share the app's origin or one origin across every page.
export function artifactSandbox(fullWebAccess: boolean, ownOrigin = false): string {
  if (!fullWebAccess) return 'allow-scripts';
  return ownOrigin ? 'allow-scripts allow-modals allow-same-origin' : 'allow-scripts allow-modals';
}

/// Minimal reset so the artifact's own CSS starts from a clean baseline. Kept
/// tiny on purpose — the artifact may bring its own styles (inline only).
const RESET_STYLE = [
  'html,body{margin:0;padding:0;color:inherit;background:transparent;font:inherit}',
  'img{max-width:100%}',
  // The frame is sandboxed srcdoc, so parent CSS cannot reach its scrollbar —
  // without this it renders the default chunky bar inside an otherwise quiet
  // panel. Literal colours because the frame has no access to our tokens. This
  // lives in the reset, not the styled baseline, so it applies even when the
  // "styled preview" pref is off.
  'html{scrollbar-width:thin;scrollbar-color:rgba(145,141,136,.45) transparent}',
].join('\n');

/// Richer baseline applied when `styledPreview` is true. Conservative set:
/// typography, spacing, code, tables, links — no heavy resets or JS.
const STYLED_STYLE_LIGHT = [
  'body{font:14px/1.65 var(--font-ui, system-ui, sans-serif); color:#111}',
  'h1,h2,h3{margin-top:1.4em;margin-bottom:.4em;font-weight:600}',
  'p{margin:.6em 0}',
  'pre,code{font-family:var(--font-mono, ui-monospace, SFMono-Regular, Menlo, monospace); background:#f6f7f9; padding:2px 6px; border-radius:4px}',
  'pre{padding:12px 14px; overflow:auto}',
  'table{border-collapse:collapse}',
  'th,td{border:1px solid #ddd; padding:6px 10px; text-align:left}',
  'a{color:#0066cc}',
  'ul,ol{padding-left:1.4em}',
].join('\n');

const STYLED_STYLE_DARK = [
  'body{font:14px/1.65 var(--font-ui, system-ui, sans-serif); color:#e9ebed}',
  'h1,h2,h3{margin-top:1.4em;margin-bottom:.4em;font-weight:600}',
  'p{margin:.6em 0}',
  'pre,code{font-family:var(--font-mono, ui-monospace, SFMono-Regular, Menlo, monospace); background:#191c1f; padding:2px 6px; border-radius:4px}',
  'pre{padding:12px 14px; overflow:auto}',
  'table{border-collapse:collapse}',
  'th,td{border:1px solid #24282d; padding:6px 10px; text-align:left}',
  'a{color:#5eead4}',
  'ul,ol{padding-left:1.4em}',
].join('\n');

/**
 * Token-built equivalent of RESET_STYLE + STYLED_STYLE_LIGHT/DARK, for when
 * `activeRendererTheming('iframe') === 'tokens'` (themes/resolvedTokens.ts):
 * a look × palette this srcdoc's hardcoded light/dark literals were never
 * written for (currently Amber Terminal) gets its preview coloured to match
 * instead of falling back to a fixed light/dark pair that may clash with it.
 *
 * Every value here already passed `resolvedTokens.ts`'s strict hex / font
 * grammar before reaching this function — nothing here re-validates, because
 * nothing here accepts anything else. Literal token values are embedded
 * directly rather than as `var(--font-ui)` references: this stylesheet lives
 * inside the sandboxed `srcdoc` document, which never shares custom
 * properties (or the bundled Geist files) with the app's own document, so a
 * `var()` reference here would silently and permanently resolve to nothing
 * but its fallback. Embedding the resolved stack directly (Geist included)
 * is harmless even though the iframe cannot load that face: an unavailable
 * font in a `font-family` list is normal browser fallback, not an error, so
 * it simply skips to the next name in the same stack.
 *
 * Returns `undefined` — the caller's cue to keep the existing literals —
 * if any token this needs is missing or failed validation.
 */
function buildTokensArtifactStyle(tokens: ResolvedTokens): { reset: string; styled: string } | undefined {
  const required = [tokens.bg, tokens.ink, tokens.link, tokens.card, tokens.line, tokens.fontUi, tokens.fontMono];
  if (required.some((v) => v === undefined)) return undefined;

  const scrollbarThumb = tokens.lineHi ?? (tokens.line as string);

  const reset = [
    'html,body{margin:0;padding:0;color:inherit;background:transparent;font:inherit}',
    'img{max-width:100%}',
    `html{scrollbar-width:thin;scrollbar-color:${scrollbarThumb} transparent}`,
  ].join('\n');

  const styled = [
    `body{font:14px/1.65 ${tokens.fontUi};color:${tokens.ink}}`,
    'h1,h2,h3{margin-top:1.4em;margin-bottom:.4em;font-weight:600}',
    'p{margin:.6em 0}',
    `pre,code{font-family:${tokens.fontMono};background:${tokens.card};padding:2px 6px;border-radius:4px}`,
    'pre{padding:12px 14px;overflow:auto}',
    'table{border-collapse:collapse}',
    `th,td{border:1px solid ${tokens.line};padding:6px 10px;text-align:left}`,
    `a{color:${tokens.link}}`,
    'ul,ol{padding-left:1.4em}',
  ].join('\n');

  return { reset, styled };
}

/// Trusted click interceptor (Conduit-owned, not model content). Captures
/// http(s) anchor clicks and posts them to the parent. In-page `#` anchors are
/// left alone. Not a Tauri bridge — no `__TAURI__`, no IPC inside the frame.
export const ARTIFACT_LINK_INTERCEPTOR_SCRIPT =
  `document.addEventListener('click',function(e){` +
  `var t=e.target;while(t&&t.nodeType===1&&t.tagName!=='A')t=t.parentElement;` +
  `if(!t||t.tagName!=='A')return;` +
  `var raw=t.getAttribute('href')||'';` +
  `if(raw.charAt(0)==='#')return;` +
  `var u;try{u=new URL(raw,document.baseURI);}catch(_){return;}` +
  `if(u.protocol!=='http:'&&u.protocol!=='https:')return;` +
  `e.preventDefault();e.stopPropagation();` +
  `parent.postMessage({type:'${ARTIFACT_EXTERNAL_LINK_MESSAGE_TYPE}',href:u.href},'*');` +
  `},true);`;

/// Assemble the full srcdoc: doctype + our CSP meta (FIRST in head) + reset
/// style + (optional styled baseline) + link interceptor + body with the model
/// HTML. Pure — exported for unit testing. `tokens`, when given, replaces the
/// reset/styled literals with `buildTokensArtifactStyle`'s output (falling
/// back to the existing light/dark literals if it can't fully build one);
/// omitted, this is byte-for-byte what it always was.
/// On Windows, WebView2 runs Tauri's init scripts in every frame (wry can't
/// scope them to the main frame there), so a page finds `__TAURI_INTERNALS__`
/// and `chrome.webview`. Tauri already refuses every call from this origin
/// (no capability grants it). This cuts the channel itself before any page
/// script runs: Tauri's `invoke` and wry's `ipc` are non-writable, but both
/// end in `chrome.webview.postMessage` (the custom-protocol path is blocked by
/// the page's `connect-src 'none'`), which is writable in the frame. Checked
/// live in a release build. ADR 007.
export const ARTIFACT_TAURI_BRIDGE_BLOCK_SCRIPT =
  '(function(){try{var w=window.chrome&&window.chrome.webview;if(w){w.postMessage=function(){};}}catch(e){}})();';

/// The interface language a page sees as `<html lang>` (ADR-013's starter
/// apps read it to pick their strings). Only a plain language tag is ever
/// written into the attribute.
const ARTIFACT_LANG_REGEX = /^[A-Za-z]{2,3}(-[A-Za-z0-9]{2,8}){0,2}$/;

export function assembleArtifactDoc(
  html: string,
  allowlist: string[],
  styledPreview = true,
  colorScheme: ArtifactColorScheme = 'light',
  tokens?: ResolvedTokens,
  network = false,
  capabilities: string[] = [],
  inputs: Record<string, unknown> | null = null,
  lang?: string,
  access: { fullWebAccess?: boolean; reportBlocked?: boolean } = {},
  motion: MotionMeta | null = null,
): string {
  const full = access.fullWebAccess === true;
  const csp = full
    ? (buildArtifactCsp(allowlist, 'full') ?? FULL_ACCESS_ARTIFACT_CSP)
    : (buildArtifactCsp(allowlist) ?? OFFLINE_ARTIFACT_CSP);
  // In the head, before any of the page's markup, so a CDN <script> at the
  // very top of the page is still heard.
  const reporter = !full && access.reportBlocked ? ARTIFACT_BLOCKED_LOAD_SCRIPT : '';
  const tokensStyle = tokens && buildTokensArtifactStyle(tokens);
  const reset = tokensStyle?.reset ?? RESET_STYLE;
  const styled = tokensStyle?.styled ?? (colorScheme === 'dark' ? STYLED_STYLE_DARK : STYLED_STYLE_LIGHT);
  const extra = styledPreview ? `<style>${styled}</style>` : '';
  const hasPageBridge = capabilities.length > 0 || inputs != null;
  return (
    `<!doctype html><html data-theme="${colorScheme}"${lang && ARTIFACT_LANG_REGEX.test(lang) ? ` lang="${lang}"` : ''}><head>` +
    `<meta http-equiv="Content-Security-Policy" content="${csp}">` +
    `<style>${reset}</style>` +
    extra +
    `<script>${ARTIFACT_TAURI_BRIDGE_BLOCK_SCRIPT}${reporter}${ARTIFACT_WEBRTC_BLOCK_SCRIPT}${ARTIFACT_RUNTIME_ERROR_SCRIPT}${ARTIFACT_LINK_INTERCEPTOR_SCRIPT}${ARTIFACT_FORM_SUBMIT_SCRIPT}${buildShortcutForwarderScript()}${network ? ARTIFACT_NETWORK_BRIDGE_SCRIPT : ''}${hasPageBridge ? buildPageBridgeScript(capabilities, inputs) : ''}</script>` +
    // A motion page (`motion/motionMeta.ts`): the clock and stage must be in
    // place before any of the page's own scripts run. Its own <script> so a
    // runtime failure can't take the trusted scripts above down with it.
    (motion ? `<script>${buildMotionRuntimeScript(motion)}</script>` : '') +
    `</head><body>${html}</body></html>`
  );
}

export function HtmlArtifactRenderer({
  html,
  title,
  allowlist,
  styledPreview = true,
  colorScheme = 'light',
  onExternalLink,
  onAskToFix,
  network,
  bridge,
  inputValues,
  inputsRevision,
  osEvent,
  fullWebAccess = false,
  onBlockedLoad,
  principal,
  onSaveHtml,
}: HtmlArtifactRendererProps) {
  const t = useT();
  const { locale } = useLocale();
  const themingKind = activeRendererTheming('iframe');
  // Neither the srcdoc's colours nor its own data-theme depend on React
  // props for a tokens-themed artifact, so nothing else forces a re-render
  // when the palette changes underneath it — this is that trigger.
  const themeRevision = useThemeRevision();
  const hasNetwork = network != null;
  const networkRef = useRef(network);
  networkRef.current = network;
  const bridgeRef = useRef(bridge);
  bridgeRef.current = bridge;
  const reportsBlocked = onBlockedLoad != null && !fullWebAccess;
  const onBlockedLoadRef = useRef(onBlockedLoad);
  onBlockedLoadRef.current = onBlockedLoad;
  // The script is only worth injecting when both the page asked for a
  // capability and something can actually answer it — a handler with nothing
  // declared would just be dead code in every other artifact's srcdoc.
  const capabilities = useMemo(() => (bridge ? declaredCapabilities(html) : []), [bridge, html]);
  // Whether the page declares any launch inputs at all (ADR-013) — independent
  // of `bridge`/`capabilities`, since a page can declare inputs without
  // declaring a capability.
  const declaresInputs = useMemo(() => declaredInputs(html).length > 0, [html]);
  // Baked in once per page load: `inputValues` at the moment `html` last
  // changed, kept across re-renders even when the prop changes underneath it.
  // A page must never reload just because its input values changed — later
  // changes reach the frame via the `inputsRevision` effect below instead.
  const lastHtmlRef = useRef(html);
  const bakedInputValuesRef = useRef(inputValues);
  if (html !== lastHtmlRef.current) {
    lastHtmlRef.current = html;
    bakedInputValuesRef.current = inputValues;
  }
  const bakedInputs = declaresInputs && bakedInputValuesRef.current != null ? bakedInputValuesRef.current : null;
  // A motion page (`<meta name="conduit-motion">`) gets the runtime and the
  // player bar. Keyed on the content string so a re-render doesn't rebuild.
  const motionKey = useMemo(() => {
    const meta = parseMotionMeta(html);
    return meta ? JSON.stringify(meta) : '';
  }, [html]);
  const motion = useMemo(() => (motionKey ? (JSON.parse(motionKey) as MotionMeta) : null), [motionKey]);
  const srcdoc = useMemo(
    () =>
      assembleArtifactDoc(
        markPlaceholdersInHtml(html, (name) => t('chat.documentBuild.pendingSection', { name })),
        allowlist,
        styledPreview,
        colorScheme,
        themingKind === 'tokens' ? readResolvedTokens() : undefined,
        hasNetwork,
        capabilities,
        bakedInputs,
        locale,
        { fullWebAccess, reportBlocked: reportsBlocked },
        motion,
      ),
    [html, allowlist, styledPreview, colorScheme, themingKind, themeRevision, t, hasNetwork, capabilities, bakedInputs, locale, fullWebAccess, reportsBlocked, motion],
  );
  const frameSource = useArtifactFrameSource(srcdoc, fullWebAccess, fullWebAccess ? principal : undefined);
  // The page's own origin, when it has one: messages go to it exactly and are
  // accepted only from it.
  const pageOrigin = frameSource.pageOrigin;
  const pageOriginRef = useRef(pageOrigin);
  pageOriginRef.current = pageOrigin;
  const [loaded, setLoaded] = useState(false);
  const iframeRef = useRef<HTMLIFrameElement>(null);
  const onExternalLinkRef = useRef(onExternalLink);
  onExternalLinkRef.current = onExternalLink;

  // Motion: a fresh frame of the same document when a page that used timers
  // must be wound back (`useMotionPlayer`).
  const [motionReload, setMotionReload] = useState(0);
  const motionPlayer = useMotionPlayer({
    post: (message) => iframeRef.current?.contentWindow?.postMessage(message, pageOriginRef.current ?? '*'),
    reduceMotion: document.documentElement.getAttribute('data-reduce-motion') === 'on',
    reload: () => setMotionReload((n) => n + 1),
  });
  const motionPlayerRef = useRef(motionPlayer);
  motionPlayerRef.current = motionPlayer;
  // The scene editor writes names and lengths into the page as the player
  // read it; a page that changed meanwhile (a turn rewrote it) is left alone.
  const htmlRef = useRef(html);
  htmlRef.current = html;
  const onSaveHtmlRef = useRef(onSaveHtml);
  onSaveHtmlRef.current = onSaveHtml;
  const editMotionScenes = useCallback(async (edits: Map<number, SceneEdit>): Promise<SceneSaveResult> => {
    const save = onSaveHtmlRef.current;
    const ids = (motionPlayerRef.current.info?.scenes ?? []).map((s) => s.id);
    const next = applySceneEdits(htmlRef.current, ids, edits);
    if (next == null || !save) return 'changed';
    if (next !== htmlRef.current) await save(next);
    return 'saved';
  }, []);
  // Saving as a video renders the document the player shows, built when asked
  // for: offline (no network bridge; the allowlist CSP still applies), with
  // no page bridge, since nothing answers it in the export window.
  const buildMotionExportDoc = useCallback(
    () =>
      assembleArtifactDoc(
        html,
        allowlist,
        styledPreview,
        colorScheme,
        themingKind === 'tokens' ? readResolvedTokens() : undefined,
        false,
        [],
        null,
        locale,
        {},
        motion,
      ),
    [html, allowlist, styledPreview, colorScheme, themingKind, locale, motion],
  );
  const motionExporter = useMotionExport(buildMotionExportDoc, title ?? '');
  const motionRef = useRef(motion);
  motionRef.current = motion;

  const handleLoad = useCallback(() => {
    setLoaded(true);
    if (motionRef.current) motionPlayerRef.current.onFrameLoad();
  }, []);
  // The first error the current page threw; a new document starts clean.
  const [runtimeError, setRuntimeError] = useState<ArtifactRuntimeError | null>(null);
  useEffect(() => setRuntimeError(null), [srcdoc]);

  // Pushing a later input-values change (ADR-013): `inputValues` always holds
  // the latest prop, read only once `inputsRevision` actually moves — a
  // revision-less change to `inputValues` (e.g. the initial bake landing a
  // render late) must NOT post anything on its own.
  const currentInputValuesRef = useRef(inputValues);
  currentInputValuesRef.current = inputValues;
  const lastPushedRevisionRef = useRef(inputsRevision);
  useEffect(() => {
    if (inputsRevision === undefined || inputsRevision === lastPushedRevisionRef.current) return;
    lastPushedRevisionRef.current = inputsRevision;
    const target = iframeRef.current?.contentWindow;
    if (!target) return;
    target.postMessage(
      { type: PAGE_BRIDGE_MESSAGE_TYPE, event: 'inputs-changed', inputs: currentInputValuesRef.current ?? {} },
      pageOriginRef.current ?? '*',
    );
  }, [inputsRevision]);

  const lastOsSeqRef = useRef(osEvent?.seq);
  useEffect(() => {
    if (!osEvent || osEvent.seq === lastOsSeqRef.current) return;
    lastOsSeqRef.current = osEvent.seq;
    iframeRef.current?.contentWindow?.postMessage(
      { type: PAGE_BRIDGE_MESSAGE_TYPE, event: 'os', detail: osEvent.event },
      pageOriginRef.current ?? '*',
    );
  }, [osEvent]);

  // The frame's requests still out, by the page's id, so the page giving up on
  // one (its fetch aborted) reaches the handler. A new document or an unmounted
  // frame abandons them all, with a reason that says the frame went away.
  const inFlightRef = useRef(new Map<number, AbortController>());
  useEffect(() => {
    const inFlight = inFlightRef.current;
    return () => {
      for (const controller of inFlight.values()) controller.abort(ARTIFACT_FRAME_CLOSED);
      inFlight.clear();
    };
  }, [frameSource.src, frameSource.srcDoc]);

  useEffect(() => {
    function onMessage(event: MessageEvent) {
      const frame = iframeRef.current;
      if (!frame || event.source !== frame.contentWindow) return;
      // A page with its own origin may navigate its frame elsewhere; only its
      // own origin speaks for it. Replies go to that origin only.
      const origin = pageOriginRef.current;
      if (origin && event.origin !== origin) return;
      const targetOrigin = origin ?? '*';
      if (motionRef.current) {
        const motionMessage = parseMotionFrameMessage(event.data);
        if (motionMessage) {
          motionPlayerRef.current.onMessage(motionMessage);
          return;
        }
      }
      const shortcut = parseArtifactShortcutMessage(event.data);
      if (shortcut) {
        replayShortcut(shortcut);
        return;
      }
      const blocked = parseArtifactBlockedLoadMessage(event.data);
      if (blocked) {
        onBlockedLoadRef.current?.(blocked);
        return;
      }
      const runtime = parseArtifactRuntimeErrorMessage(event.data);
      if (runtime) {
        setRuntimeError((current) => current ?? runtime);
        return;
      }
      const abortedId = parseArtifactFetchAbortMessage(event.data);
      if (abortedId != null) {
        const controller = inFlightRef.current.get(abortedId);
        inFlightRef.current.delete(abortedId);
        controller?.abort();
        return;
      }
      const request = parseArtifactFetchMessage(event.data);
      if (request) {
        const handler = networkRef.current;
        const target = frame.contentWindow;
        const inFlight = inFlightRef.current;
        // A page reusing an id it is still waiting on loses the first request.
        inFlight.get(request.id)?.abort(ARTIFACT_FRAME_CLOSED);
        const controller = new AbortController();
        inFlight.set(request.id, controller);
        const reply = (result: Awaited<ReturnType<ArtifactNetworkHandler['request']>>) => {
          // Aborted (the page stopped waiting, or its frame went away): the
          // page has already rejected its fetch, so there is no one to answer.
          if (inFlight.get(request.id) !== controller) return;
          inFlight.delete(request.id);
          // The page may have been replaced while the request was out.
          if (!target || iframeRef.current?.contentWindow !== target) return;
          if (result.ok) {
            const { ok: _ok, ...response } = result;
            target.postMessage({ type: ARTIFACT_FETCH_RESULT_MESSAGE_TYPE, id: request.id, ...response }, targetOrigin, [
              response.body,
            ]);
          } else {
            target.postMessage(
              { type: ARTIFACT_FETCH_RESULT_MESSAGE_TYPE, id: request.id, error: result.error },
              targetOrigin,
            );
          }
        };
        if (!handler) reply({ ok: false, error: 'This page has no network access.' });
        else void handler.request(request, controller.signal).then(reply, (error: unknown) => reply({ ok: false, error: String(error) }));
        return;
      }
      const bridgeRequest = parsePageBridgeRequest(event.data);
      if (bridgeRequest) {
        const handler = bridgeRef.current;
        const target = frame.contentWindow;
        const reply = (outcome: PageBridgeOutcome) => {
          // The page may have been replaced while the call was out.
          if (!target || iframeRef.current?.contentWindow !== target) return;
          target.postMessage({ type: PAGE_BRIDGE_MESSAGE_TYPE, id: bridgeRequest.id, ...outcome }, targetOrigin);
        };
        const unavailable = (): PageBridgeOutcome => ({
          ok: false,
          error: { code: 'unavailable', message: 'This page has no storage.' },
        });
        if (!handler) reply(unavailable());
        else {
          try {
            void handler(bridgeRequest.method, bridgeRequest.params).then(reply, () => reply(unavailable()));
          } catch {
            reply(unavailable());
          }
        }
        return;
      }
      const href = parseArtifactExternalLinkMessage(event.data);
      if (!href) return;
      onExternalLinkRef.current?.(href);
    }
    window.addEventListener('message', onMessage);
    return () => window.removeEventListener('message', onMessage);
  }, []);

  const frameArea = (
    <>
      {!loaded && (
        <div className="artifact-skeleton" style={{ position: 'absolute', inset: 0, zIndex: 1 }} />
      )}
      {/* Mounted once there is a document: an empty frame would load
          about:blank and fire onLoad, hiding the skeleton too early. */}
      {(frameSource.src || frameSource.srcDoc != null) && (
        <iframe
          // Sandbox flags apply from a frame's next navigation; a new frame
          // whenever the origin changes keeps them in step with its `src`.
          // A motion reload is a new frame of the same document.
          key={`${pageOrigin ?? 'opaque'}:${motionReload}`}
          ref={iframeRef}
          className="artifact-html-frame"
          title={t('artifacts.html.previewTitle')}
          // `allow-scripts` (plus `allow-modals` with full web access, and
          // `allow-same-origin` only on the page's own origin); see
          // artifactSandbox — never popups or top navigation.
          sandbox={artifactSandbox(fullWebAccess, pageOrigin != null)}
          referrerPolicy="no-referrer"
          src={frameSource.src}
          srcDoc={frameSource.srcDoc}
          onLoad={handleLoad}
          style={{ position: 'relative', zIndex: 2 }}
        />
      )}
      {runtimeError && (
        <div className="artifact-runtime-error" role="status">
          <span className="artifact-runtime-error-text" title={runtimeError.message}>
            {t('artifacts.html.runtimeError', { message: runtimeError.message })}
          </span>
          {onAskToFix && (
            <button
              type="button"
              className="btn ghost artifact-runtime-error-fix"
              onClick={() =>
                onAskToFix(
                  runtimeError.line
                    ? t('artifacts.html.fixPromptLine', { message: runtimeError.message, line: runtimeError.line })
                    : t('artifacts.html.fixPrompt', { message: runtimeError.message }),
                )
              }
            >
              {t('artifacts.html.askToFix')}
            </button>
          )}
          <button
            type="button"
            className="icon-btn artifact-runtime-error-dismiss"
            aria-label={t('common.actions.dismiss')}
            onClick={() => setRuntimeError(null)}
          >
            ×
          </button>
        </div>
      )}
    </>
  );

  if (!motion) {
    return (
      <div className="artifact-html-wrapper" style={{ position: 'relative', width: '100%', height: '100%' }}>
        {frameArea}
      </div>
    );
  }
  return (
    <div className="artifact-html-wrapper artifact-motion" style={{ width: '100%', height: '100%' }}>
      <div className="artifact-motion-stage" style={{ position: 'relative' }}>
        {frameArea}
      </div>
      <MotionPlayer
        player={motionPlayer}
        exporter={motionExporter}
        onEditScenes={onSaveHtml ? editMotionScenes : undefined}
      />
    </div>
  );
}
