/// Motion pages in the chat prompt: when the model is taught the motion
/// contract (`prompts/motion-system.md`) and how a request for one is spotted.
///
/// The contract is about 1,200 tokens, so it is not part of the artifact
/// appendix every turn carries: it is added on a turn that asks for an
/// animation or a video, on a turn that revises a motion page (so an edit
/// keeps the header and the scenes), and on an app-authored prompt that says
/// so (`motion` on the send).

import motionSystemText from '../prompts/motion-system.md?raw';
import { promptText } from '../prompts/shared';
import { VIDEO_CREATION_REGEX } from './artifactPrompt';
import { isWindowsPlatform } from '../lib/shortcuts';

/** What the user can do with a finished animation: saving it as a video is
 *  on Windows only for now (`motion_export.rs`). */
export const MOTION_SAVE_WINDOWS =
  'The user can save the animation as an MP4 video or an animated GIF with "Save as video" in the player bar; mention it once when you finish, briefly.';
export const MOTION_SAVE_UNAVAILABLE =
  'Saving an animation as a video file is not available on this platform yet: do not offer it.';

/** The motion contract, appended to the system prompt on a motion turn. */
export function motionSystemAppendix(canSaveVideo: boolean = isWindowsPlatform()): string {
  return `${promptText(motionSystemText)}\n\n${canSaveVideo ? MOTION_SAVE_WINDOWS : MOTION_SAVE_UNAVAILABLE}`;
}

/** Wh-questions about animation ("what is motion graphics?") are answered in
 *  text: no contract, no document tools. */
const QUESTION_PREFIX_REGEX = /^(what|which|how|why|when|where|who|tell me about|explain)\b/i;

/** English: the deliverable is something to watch. A video, GIF or clip
 *  counts only as the thing being made (`VIDEO_CREATION_REGEX`): "write a
 *  script for my video" is not a motion request. */
const MOTION_EN_REGEX =
  /\b(animations?|animated|animate|animating|motion\s+graphics?|motion\s+design|kinetic\s+typography|explainer\s+videos?|title\s+sequences?|intro\s+sequences?|lower\s+thirds?)\b/i;

/** The same asks in the app's other languages. A word spelled as in English
 *  ("Animation", "video") is left to the English rule: this one decides
 *  whether a non-English request gets the document tools
 *  (`classifyDocumentTurnIntent`), so it holds only words no English prompt
 *  uses. No `\b` after an accented letter (JS counts it as a non-word
 *  character) and none around CJK words. */
export const MOTION_I18N_REGEX = new RegExp(
  [
    // de
    '\\b(animier\\w*|erkl[aä]rvideos?|animationsvideos?|animationen)\\b',
    // fr
    '\\banim(é|ée|és|ées|er)(?![\\p{L}])|\\bvid[ée]os? (anim|explicativ)',
    // es, pt-BR
    '\\b(animaci[oó]n|animaciones|anima[cç][aã]o|anima[cç][oõ]es|animad[oa]s?|animar)(?![\\p{L}])|\\bv[ií]deos? (animad|explicativ)|\\bvídeos?(?![\\p{L}])',
    // ja, ko, zh-CN
    'アニメーション|動画|モーショングラフィック|애니메이션|동영상|모션 그래픽|动画|视频|动态图形',
  ].join('|'),
  'iu',
);

/**
 * The turn asks for an animation or a video, in English or the app's other
 * languages: the motion contract goes into the system prompt. A question
 * about animation ("how do CSS animations work?") is not one.
 */
export function looksLikeMotionRequest(prompt: string): boolean {
  const text = prompt.trim();
  if (!text || QUESTION_PREFIX_REGEX.test(text)) return false;
  return MOTION_EN_REGEX.test(text) || VIDEO_CREATION_REGEX.test(text) || MOTION_I18N_REGEX.test(text);
}

/** The page declares itself a motion page (`<meta name="conduit-motion">`). */
export function isMotionDocument(html: string | null | undefined): boolean {
  return !!html && /<meta\b[^>]*\bname\s*=\s*["']?conduit-motion\b/i.test(html);
}

/**
 * Whether this turn gets the motion contract: the app said so (an
 * app-authored prompt), the turn asks for an animation, or the document the
 * turn revises is a motion page.
 */
export function isMotionTurn(
  prompt: string,
  followUpContent: string | null | undefined,
  override?: boolean,
): boolean {
  return override === true || looksLikeMotionRequest(prompt) || isMotionDocument(followUpContent);
}
