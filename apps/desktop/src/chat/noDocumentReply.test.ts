import { describe, expect, it } from 'vitest';
import { replyMadeNoDocument, turnAsksForDocument } from './noDocumentReply';
import { createAssistantStreamState, type AssistantStreamState } from './streamState';

function reply(text: string, patch: Partial<AssistantStreamState> = {}): AssistantStreamState {
  const base = createAssistantStreamState('r1', null);
  return {
    ...base,
    streaming: false,
    finishReason: 'stop',
    blocks: text
      ? [{ blockId: 'b1', blockKind: 'text', content: text } as AssistantStreamState['blocks'][number]]
      : [],
    ...patch,
  };
}

function withCall(state: AssistantStreamState, name: string): AssistantStreamState {
  return {
    ...state,
    toolCalls: [
      {
        toolCallId: 't1',
        toolId: 't1',
        name,
        argumentsText: '{}',
        status: 'completed',
        complete: true,
      } as unknown as AssistantStreamState['toolCalls'][number],
    ],
  };
}

describe('replyMadeNoDocument', () => {
  // Live, twice in a row with GLM-5: the promise, then nothing.
  it('flags a reply that announced a document and ended', () => {
    expect(replyMadeNoDocument(reply("I'll create a new artifact with a cleaner, more visual design."))).toBe(true);
  });

  it('is quiet when a document tool ran', () => {
    const base = reply('Here is the new version.');
    expect(replyMadeNoDocument(withCall(base, 'write_html_document'))).toBe(false);
    expect(replyMadeNoDocument(withCall(base, 'edit_html_document'))).toBe(false);
    expect(replyMadeNoDocument(withCall(base, 'patch_document'))).toBe(false);
  });

  it('still flags a reply whose only call was a read', () => {
    expect(replyMadeNoDocument(withCall(reply('Let me rebuild it.'), 'read_document'))).toBe(true);
  });

  it('is quiet when the model asks before acting, in any script', () => {
    expect(replyMadeNoDocument(reply('Do you want a light or a dark theme?'))).toBe(false);
    expect(replyMadeNoDocument(reply('ライトとダーク、どちらにしますか？'))).toBe(false);
  });

  it('is quiet while streaming and when another notice covers the ending', () => {
    expect(replyMadeNoDocument(reply('Working', { streaming: true }))).toBe(false);
    expect(replyMadeNoDocument(reply('Partial', { finishReason: 'length' }))).toBe(false);
    expect(replyMadeNoDocument(reply('', { error: 'boom' }))).toBe(false);
    expect(replyMadeNoDocument(reply('Stopped', { interrupted: true }))).toBe(false);
  });

  it('is quiet when the reply wrote the document out inline', () => {
    expect(replyMadeNoDocument(reply('Here it is:\n\n```html\n<!doctype html><h1>Hi</h1>\n```'))).toBe(false);
  });
});

describe('turnAsksForDocument', () => {
  const writeTools = ['write_html_document', 'edit_html_document', 'patch_document'];
  const editTools = ['edit_html_document', 'patch_document'];

  it('asks when the message read as a request to make or change one', () => {
    expect(turnAsksForDocument(writeTools, { toolIntent: undefined, forceEdit: false, fromScope: false }, 'create')).toBe(true);
    expect(turnAsksForDocument(editTools, { toolIntent: 'edit', forceEdit: true, fromScope: false }, 'edit')).toBe(true);
  });

  it('does not ask on a turn that has the edit tools only because a document is open', () => {
    expect(turnAsksForDocument(editTools, { toolIntent: 'edit', forceEdit: false, fromScope: true }, 'general')).toBe(false);
  });

  it('does not ask when the turn offered no document tool', () => {
    expect(turnAsksForDocument(['web_search'], { toolIntent: undefined, forceEdit: false, fromScope: false }, 'create')).toBe(
      false,
    );
  });
});
