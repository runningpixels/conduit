/// A chat's command asks on the tool row: the card for a command the assistant
/// wants to run (or to run again outside the sandbox). Answering sends Run or
/// Don't run to the running turn; the turn's `browserPromptResolved` event
/// takes the card away.

import { useEffect, useId, useRef, useState } from 'react';
import type { CommandAskReason, CommandRequest } from '@conduit/config-schema';
import { useT } from '../i18n';
import type { Translate } from '../i18n';
import { answerCommand } from '../ipc/client';
import { rejectionText } from '../workflows/CommandRuleList';
import '../styles/computer-card.css';

/** Why the card asks, in one plain sentence. */
export function commandReasonText(reason: CommandAskReason, t: Translate): string {
  switch (reason.code) {
    case 'everyCommand':
      return t('chat.commands.reason.everyCommand');
    case 'risky':
      return t('chat.commands.reason.risky', { word: reason.word });
    case 'readOutside':
      if (reason.web > 0 && reason.connector > 0) {
        return t('chat.commands.reason.readOutsideBoth', { web: reason.web, connector: reason.connector });
      }
      return reason.connector > 0
        ? t('chat.commands.reason.readOutsideConnector', { connector: reason.connector })
        : t('chat.commands.reason.readOutsideWeb', { web: reason.web });
    case 'importedApp':
      return t('chat.importedTool.reason');
    case 'notSandboxed':
      return t('chat.commands.reason.notSandboxed');
    case 'outsideSandbox':
      return t('chat.commands.reason.outsideSandbox');
    case 'needsInternet':
      return t('chat.commands.reason.needsInternet');
  }
}

export function CommandApprovalGate({ toolCallId, request }: { toolCallId: string; request: CommandRequest }) {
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

  const code = request.reason.code;
  const outside = code === 'outsideSandbox';
  const risky = code === 'risky' || outside || code === 'notSandboxed';
  const inSandbox = request.sandboxed && !outside;
  const internet = Boolean(request.internet);

  async function answer(run: boolean, always = false) {
    setSending(true);
    setFailed(null);
    try {
      await answerCommand(toolCallId, run, always);
    } catch (e) {
      if (alive.current) setFailed(t('workspace.workflows.action.failed', { error: rejectionText(e) }));
    } finally {
      if (alive.current) setSending(false);
    }
  }

  return (
    <div className={`consent browser-consent command-consent${risky ? ' cc-risky' : ''}`} role="group" aria-labelledby={headingId}>
      <p id={headingId} className="approval-sentence cc-headline">
        {request.why.trim() ? request.why : t('chat.commands.card.heading')}
      </p>
      <pre className="cc-term">{request.command}</pre>
      <p className="wf-muted cc-meta">
        {t('chat.commands.card.folder', { folder: request.cwd })}
        {request.shell ? ` · ${t('chat.commands.card.shell', { shell: request.shell })}` : ''}
      </p>
      <p className="cc-meta">{commandReasonText(request.reason, t)}</p>
      <p className="wf-muted cc-meta">
        {inSandbox
          ? t('chat.commands.card.inSandbox')
          : internet
            ? t('chat.commands.card.withInternet')
            : t('chat.commands.card.noSandbox')}
      </p>
      <div className="row">
        <button type="button" className={`btn${risky ? '' : ' primary'}`} disabled={sending} onClick={() => void answer(true)}>
          {outside
            ? t('chat.commands.card.runOutside')
            : internet
              ? t('chat.commands.card.runWithInternet')
              : t('chat.commands.card.run')}
        </button>
        {request.rule ? (
          <button type="button" className="btn ghost" disabled={sending} onClick={() => void answer(true, true)}>
            {t('chat.commands.card.always', { rule: request.rule })}
          </button>
        ) : null}
        <button type="button" className={`btn${risky ? ' primary' : ' ghost'}`} disabled={sending} onClick={() => void answer(false)}>
          {t('chat.commands.card.dontRun')}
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
