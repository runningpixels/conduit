/// In a chat that holds an app somebody else made, tools that run on their own
/// elsewhere (files, web pages, clipboard, memory) wait for the user: the card
/// on the tool row. Rust decides (`imported_chat`); the turn's
/// `browserPromptResolved` event takes the card away.

import { useEffect, useId, useRef, useState } from 'react';
import type { ToolApprovalRequest } from '@conduit/config-schema';
import { useT } from '../i18n';
import type { Translate } from '../i18n';
import { answerCommand } from '../ipc/client';
import { rejectionText } from '../workflows/CommandRuleList';
import '../styles/computer-card.css';

function headline(tool: string, t: Translate): string {
  switch (tool) {
    case 'web_fetch':
    case 'open_page':
      return t('chat.importedTool.web');
    case 'workspace_read':
    case 'workspace_glob':
    case 'workspace_grep':
      return t('chat.importedTool.readFiles');
    case 'workspace_write':
    case 'workspace_edit':
      return t('chat.importedTool.changeFile');
    case 'clipboard_read':
      return t('chat.importedTool.readClipboard');
    case 'clipboard_write':
      return t('chat.importedTool.writeClipboard');
    default:
      return t('chat.importedTool.memory');
  }
}

export function ImportedToolGate({ toolCallId, request }: { toolCallId: string; request: ToolApprovalRequest }) {
  const t = useT();
  const headingId = useId();
  const alive = useRef(true);
  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, []);
  const [sending, setSending] = useState(false);
  const [failed, setFailed] = useState<string | null>(null);
  const web = request.tool === 'web_fetch' || request.tool === 'open_page';

  async function answer(allow: boolean) {
    setSending(true);
    setFailed(null);
    try {
      await answerCommand(toolCallId, allow, false);
    } catch (e) {
      if (alive.current) setFailed(t('workspace.workflows.action.failed', { error: rejectionText(e) }));
    } finally {
      if (alive.current) setSending(false);
    }
  }

  return (
    <div className="consent browser-consent command-consent cc-risky" role="group" aria-labelledby={headingId}>
      <p id={headingId} className="approval-sentence cc-headline">
        {headline(request.tool, t)}
      </p>
      {request.detail ? <pre className="cc-term">{request.detail}</pre> : null}
      <p className="cc-meta">{t('chat.importedTool.reason')}</p>
      {web ? <p className="wf-muted cc-meta">{t('chat.importedTool.webNote')}</p> : null}
      <div className="row">
        <button type="button" className="btn" disabled={sending} onClick={() => void answer(true)}>
          {t('chat.importedTool.allow')}
        </button>
        <button type="button" className="btn primary" disabled={sending} onClick={() => void answer(false)}>
          {t('chat.importedTool.dontAllow')}
        </button>
      </div>
      {failed ? (
        <p className="wf-error" role="alert">
          {failed}
        </p>
      ) : null}
    </div>
  );
}
