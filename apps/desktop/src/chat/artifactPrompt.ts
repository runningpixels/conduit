/// Artifact prompt helpers for teaching the model the Conduit artifact contract.
///
/// The model must emit labeled fenced code blocks to create artifacts. Verbal
/// confirmation alone ("Created a new HTML artifact...") does not create one.
/// This module provides the system-level instructions and a lightweight intent
/// detector. The system appendix alone teaches the artifact contract; we no
/// longer inject a per-turn creation developer prompt, since a false-positive
/// intent match there would pressure the model into creating an artifact.
/// Intent is now used only to gate tool visibility and the post-hoc warning.

import { appName } from '../brand';
import type { AppSettings } from '../ipc/contracts';

/// Whether pages written this turn can reach the internet (ADR-010): the
/// Settings switch is on and local-only mode is off. Rust enforces the same.
export function artifactNetworkAvailable(settings: Pick<AppSettings, 'artifactNetworkEnabled' | 'localOnly'>): boolean {
  return settings.artifactNetworkEnabled !== false && !settings.localOnly;
}

/**
 * The artifact contract, for the tools this turn actually offers.
 *
 * It used to name write_*_document, edit_*_document and patch_document on
 * every turn, and they are only offered when the prompt reads as a document
 * request. "Make me a pomodoro timer" and "turn this into a dashboard" do not,
 * so GLM 5.3 Flash was told about tools it had not been given and called them
 * anyway: once as a structured call the loop refused as undeclared (the turn
 * ended in an error, no dashboard), once as its own call markup written into
 * the answer as text (9 kB of page source as prose). Without document tools the
 * appendix says so, and names none.
 */
export function CONDUIT_ARTIFACT_SYSTEM_APPENDIX(
  toolNames: readonly string[] = [],
  options: { network?: boolean } = {},
): string {
  const offersDocumentTools = toolNames.some((name) => /^(write|edit)_\w+_document$|^patch_document$/.test(name));
  const offersSpreadsheetTools = toolNames.some((name) => name === 'create_spreadsheet' || name === 'update_cells');
  const offersWhiteboardTools = toolNames.some((name) => name === 'create_whiteboard' || name === 'edit_whiteboard');
  return [
    'Fenced code blocks in assistant replies render inline in chat first.',
    'Use labeled fences: html/htm, markdown/md, json, text, or a language tag for code.',
    'Put the full body inside the fence; a one-line confirmation without a fence does not create content.',
    'Users promote inline blocks to artifacts when they want editing, preview, or export in the document panel.',
    ...(offersDocumentTools
      ? [
          'Only call write_*_document or edit_*_document when the user explicitly asked to create or revise a document.',
          `For new documents, omit artifact_id — ${appName()} assigns IDs; do not invent slug-like ids.`,
          'Create at most one document per request; after write_*_document returns an artifact_id, revise with patch_document or edit_*_document — do not call write_* again for the same document.',
        ]
      : offersSpreadsheetTools
        ? ['Make a spreadsheet, workbook or Excel file with the spreadsheet tools (create_spreadsheet, or update_cells and the other spreadsheet tools for one already in the chat), never as a fence or a CSV in the reply.']
        : offersWhiteboardTools
          ? []
          : ['No document tools are available for this message: write any page, app or document as a single labeled fence in the reply.']),
    // Wording tried on cheap models in the whiteboard spike (W0): every board
    // came out valid with it.
    ...(offersWhiteboardTools
      ? [
          `Whiteboards: boards of boxes, sticky notes, frames and arrows, shown in a panel beside the chat. Make a whiteboard, flowchart, mind map, retro or brainstorm board or architecture diagram with create_whiteboard, and change one already in the chat with edit_whiteboard; never as a Mermaid fence in the reply.`,
          `- Give structure, never positions: ${appName()} lays the board out.`,
          '- Flowcharts: pill for start/end, box for steps, diamond for decisions with labelled arrows ("Yes"/"No").',
          '- Architecture: one frame per layer or system, boxes inside, cylinder for databases, arrows labelled with what flows.',
          '- Retros and brainstorms: a frame per column or theme, one sticky per idea, no arrows.',
          '- Mind maps: direction LR, the main idea first, arrows from each idea to its sub-ideas.',
          '- Keep item text short (a few words) and in the language the user writes in. Choose readable ids you can refer to later.',
          '- When editing, keep everything the user made unless they ask otherwise, and reuse existing ids.',
          "- After a whiteboard tool call, tell the user in one or two sentences what you drew or changed. Don't repeat the board in text.",
        ]
      : []),
    'Answer capability and explanatory questions in prose; do not create or edit artifacts to demonstrate.',
    ...(offersDocumentTools
      ? ['When a document artifact is already in scope and the user asks to revise it, prefer patch_document (or edit_*_document for a rewrite) over creating a new document.']
      : []),
    options.network
      ? // ADR-010: fetch() reaches public https APIs once the reader allows each
        // site. ADR-007: a page that loads code or media from other sites asks the
        // reader once for full web access.
        'HTML artifacts render in a sandboxed iframe. A page may use libraries from public CDNs (cdnjs.cloudflare.com, cdn.jsdelivr.net, unpkg.com) and remote images, fonts and media; the reader is asked once to give the page full web access. Load a library by major version so the URL always resolves (e.g. https://cdn.jsdelivr.net/npm/chart.js@4) rather than guessing an exact release. A page may call fetch() to public https APIs that need no key; use an API you know exists and returns what the page needs, and the reader is asked to allow each site first. Declare every site the page fetches from in the head as <meta name="conduit-network" content="api.example.com — why the page needs it">. Handle a refused or failed load or fetch with a clear message and useful fallback content, never a blank page. Never put API keys or credentials in a page. User-clicked http(s) links may open in the system browser after confirmation — emit real href attributes for sources.'
      : 'HTML artifacts render in a sandboxed iframe with no network access (no fetch/XHR). Do not rely on client-side fetching for live data; embed any needed information directly in the artifact. User-clicked http(s) links may open in the system browser after confirmation — emit real href attributes for sources.',
    // ADR-012: the sandbox has no ambient storage at all, so a habit tracker
    // or budget app needs the bridge, not the Web Storage APIs it would
    // normally reach for.
    'localStorage, sessionStorage, IndexedDB and cookies do not work in an HTML artifact — the sandbox blocks them. To keep data between launches, declare <meta name="conduit-capability" content="storage — why the page needs it"> and use window.conduit.storage: await window.conduit.storage.get(key) to read, .set(key, jsonValue) to write, .delete(key) to remove one, and .keys(prefix?) to list them — all async, all promises, values must be JSON (at most 1 MB per value, 5 MB total per page). Feature-detect with window.conduit?.storage before calling it, since a page that has not declared the capability has no window.conduit at all.',
    // ADR-013: a page never draws its own settings screen for a handful of
    // launch inputs (a city, units, a currency pair) — Conduit draws the form
    // and hands the values to the page instead.
    `For a few simple launch settings a saved app should ask for (a city, units, a currency pair — never a secret or credential), declare a <script type="application/conduit-inputs+json"> block that is never executed, holding a JSON array of at most 20 objects: { "id": "city", "label": "City", "type": "string", "default": "Paris", "required": true }. type is one of string (up to 500 characters), number, boolean, enum (add "options": [...], 1-50 short strings) or date ("YYYY-MM-DD"); id is 1-40 characters of letters, digits, - and _, unique per page; label is shown in the form ${appName()} draws. Read the current values from window.conduit.inputs (a plain frozen object keyed by id) once at start, and listen for window.addEventListener("conduit:inputs-changed", e => ...) to react when the reader changes them later — e.detail holds the new values, and the page never reloads for this. window.conduit.inputs is only present once the page is saved as an app and the reader has values for it; feature-detect with window.conduit?.inputs and fall back to the declared defaults (or the page's own hardcoded ones) when it is absent, which is normal in a chat preview.`,
    // ADR-014: a page that wants to summarize, classify, or generate short
    // text from what the user typed into it can ask the user's own model,
    // rather than shipping its own API key or going without.
    'To ask the user\'s own AI model a question from inside a page (summarize some text, classify input, draft a short reply — never a secret or credential), declare <meta name="conduit-capability" content="llm — why the page needs it"> and call await window.conduit.llm.complete({ prompt, system, maxTokens, json }), which resolves to { text }. prompt is required and must be a non-empty string; system, maxTokens (default 1024, max 2048) and json (true to ask for a JSON-only reply) are optional. This is a single text-in, text-out call with no tools, no chat history and no memory of earlier calls — not a conversation. The reader is asked to allow it the first time, naming the provider and whether the call leaves the device; a page must feature-detect with window.conduit?.llm (absent without the declared capability) and handle a rejected promise (e.code is one of not_granted, unavailable, rate_limited, invalid or timeout) with a clear fallback, since the reader may decline. Pass slot: \'quick\' for short, cheap calls (a label, a one-line summary); leave it out otherwise. Keep prompts short and specific — there is no way to send it more context than the prompt and system strings carry.',
    // Installable apps phase 3: OS abilities, only in a saved app's own
    // window and only after the reader allows each one.
    'A saved app opened in its own window can also ask for operating-system abilities. Declare each one you use in the conduit-capability meta, with a reason, e.g. content="notify — when a timer ends; shortcut — start or pause from anywhere". notify: await window.conduit.os.notify(title, body) shows a system notification (at most one every 10 seconds). shortcut: await window.conduit.os.shortcuts.register("Ctrl+Shift+K") (a modifier plus one key, at most 5) and listen with window.addEventListener("conduit:shortcut", e => ...) where e.detail.accelerator is the shortcut pressed; .unregister(accel) releases one. float: await window.conduit.os.window.setAlwaysOnTop(true|false). tray: await window.conduit.os.tray.set({ tooltip }) shows a tray icon and keeps the app running after its window closes; listen for "conduit:tray-click"; .remove() takes it away. The reader is asked the first time each is used and may say no: every call can reject with err.code "not_granted" or "unavailable" (always so in a chat preview or the main window), so feature-detect with window.conduit?.os, catch errors, and keep the page useful without them. Declare only what the app really needs.',
  ].join(' ');
}

/** Wh-questions and "tell me about / explain" are informational regardless of
 * which keywords appear later. Phrased-as-a-question ability requests such as
 * "can you create an artifact?" are NOT informational (they start with "can you")
 * and should still route to creation. Keep this narrow: the broad interrogative
 * set lives in documentTurnIntent for the info classifier, which defers to this
 * function, so adding words here would re-introduce the misroute we fixed. */
const INFORMATIONAL_QUESTION_PREFIX_REGEX =
  /^(what|which|how|why|when|where|who|tell me about|explain)\b/i;

const INTENT_REGEX =
  /\b(create|make|new|generate)\b.*\bartifact\b|\bartifact\b.*\b(html|markdown|json|code|text)\b/i;

/**
 * A creation verb followed by something that is plainly a document. Without
 * this, "Create an HTML document titled …" never mentioned "artifact", got no
 * document tools, and the model wrote a workspace file instead — three minutes
 * with no document panel. Plain writing requests with no document noun
 * ("write a poem", "draft an email") stay general.
 */
const DOCUMENT_CREATION_REGEX =
  /\b(create|make|build|generate|write|draft|design|produce|put\s+together|turn\b.*\binto)\b.*\b(documents?|web\s?pages?|landing\s+pages?|html\s+pages?|one[- ]pagers?|pages?|reports?|guides?|cheat\s?sheets?|infographics?|brochures?|flyers?|newsletters?|html|markdown|dashboards?|(web\s?)?apps?|games?|calculators?|converters?|timers?|trackers?|viewers?|explorers?|monitors?|checkers?|finders?|lookups?|tickers?|quiz(zes)?|flash\s?cards?|visuali[sz]ations?|simulators?|animations?|explainers?|motion\s+graphics?|spinners?|widgets?|kanban|sortable\s+tables?|interactive\s+\w+|pitch\s+decks?|slide\s?decks?|presentations?|templates?|websites?|forms?)\b/i;

/**
 * "…and save it as a document" names the deliverable without a creation verb
 * ("give their findings to Writer for a one-page comparison, and save it as a
 * document"), which left the turn without document tools. Saving *to* or
 * *as* a document/page/report is a creation request; "saved as" covers the
 * passive form ("…a buying guide, saved as a document").
 */
const DOCUMENT_SAVE_REGEX =
  /\b(save|saved|keep|kept|put|store|stored)\s+(?:(?:it|this|that|them|these|those|the\s+\w+(?:\s+\w+)?|everything|all)\s+)?(?:as|in|into)\s+(?:a|an|the|one)\s+(?:new\s+)?(?:documents?|docs?|pages?|reports?)\b/i;
/* The second half used to stop at document nouns. "Make a weather dashboard",
 * "make this a sortable table" and "make me a CSS-only loading spinner" were
 * then general turns without document tools, and GLM called one anyway — a
 * call the provider swallowed whole, so each reply was its intro sentence and
 * nothing else (1,200 output tokens generated, 20 delivered). Offered the
 * tools, the same model wrote these through them without trouble. */

/**
 * A video, GIF or clip as the thing being made ("make a 30-second explainer
 * video", "turn this into a short animated clip"): a motion page. Only the
 * object of the verb counts, so "write a script for my video" and "make a
 * summary of this video" stay what they were.
 */
export const VIDEO_CREATION_REGEX =
  /\b(?:make|create|build|generate|produce|render|design|turn\b.{0,60}\binto)\s+(?:me\s+|us\s+)?(?:(?:a|an|one|some|short|quick|simple|little|animated|explainer|promo|intro|\d+[- ]?(?:s|sec|second|min|minute)s?)[\s,-]+)*(?:videos?|gifs?|mp4s?|clips?)\b/i;

/**
 * Returns true when the user prompt indicates intent to create an artifact.
 * Matches phrases like "create a new artifact html" or "artifact json", but
 * returns false for informational questions ("what is an html artifact?") so
 * they are not misrouted into artifact-creation prompting.
 */
export function looksLikeArtifactCreationRequest(prompt: string): boolean {
  const trimmed = prompt.trim();
  if (!trimmed) return false;
  if (INFORMATIONAL_QUESTION_PREFIX_REGEX.test(trimmed)) return false;
  return (
    INTENT_REGEX.test(trimmed) ||
    DOCUMENT_CREATION_REGEX.test(trimmed) ||
    DOCUMENT_SAVE_REGEX.test(trimmed) ||
    VIDEO_CREATION_REGEX.test(trimmed)
  );
}
