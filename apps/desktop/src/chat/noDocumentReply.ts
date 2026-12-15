import { detectArtifactCandidates } from './artifactCandidates';
import type { DocumentTurnIntent } from './documentTurnIntent';
import { allToolCalls, type AssistantStreamState } from './streamState';

/** The tools that put a document on the page: write, rewrite or patch one. */
const DOCUMENT_TOOL_REGEX = /^((write|edit)_(html|markdown|text)_document|patch_document)$/;

const INLINE_DOCUMENT_KINDS: ReadonlySet<string> = new Set(['html', 'markdown', 'text']);

export function isDocumentMakingTool(name: string): boolean {
  return DOCUMENT_TOOL_REGEX.test(name);
}

/**
 * Whether a turn asked the model for a document: the message read as a request
 * to make or change one (or an app prompt said so), and the turn offered a
 * tool to do it. A turn that only has the edit tools because a document is in
 * scope ("thanks!", a question about it) is not asking, so it never gets the
 * notice.
 */
export function turnAsksForDocument(
  toolNames: readonly string[],
  scope: { toolIntent: DocumentTurnIntent | undefined; forceEdit: boolean; fromScope: boolean },
  classified: DocumentTurnIntent,
): boolean {
  if (!toolNames.some(isDocumentMakingTool)) return false;
  if (scope.forceEdit) return true;
  if (scope.fromScope) return false;
  const intent = scope.toolIntent ?? classified;
  return intent === 'create' || intent === 'edit';
}

/**
 * Whether a finished reply to a turn that asked for a document made none: it
 * ended normally, called no document tool and left no document in its text.
 *
 * Seen live: GLM-5 answered "I'll create a new artifact with a cleaner
 * design…" and ended its turn, twice, with no tool call. To the app that is a
 * finished answer, so the user saw nothing happen and no reason why. Judged
 * from what the turn did, not from its wording, so it holds in any language.
 *
 * A reply that ends on a question is the model asking before it acts, not a
 * miss. Errors, stops and the output limit have notices of their own.
 */
export function replyMadeNoDocument(state: AssistantStreamState): boolean {
  if (state.streaming || state.error || state.interrupted || state.askUser) return false;
  if (state.finishReason === 'length' || state.finishReason === 'cancelled') return false;
  if (allToolCalls(state).some((call) => isDocumentMakingTool(call.name))) return false;
  const text = state.blocks
    .filter((block) => block.blockKind !== 'thinking' && block.blockKind !== 'reasoning')
    .map((block) => block.content)
    .join('')
    .trim();
  if (/[?？]$/.test(text)) return false;
  // A document written out in the reply gets a card to save it: not nothing.
  if (detectArtifactCandidates(text).some((candidate) => INLINE_DOCUMENT_KINDS.has(candidate.kind))) return false;
  return true;
}
