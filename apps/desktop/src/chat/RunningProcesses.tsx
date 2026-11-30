/// The chat's background commands (dev servers, watchers) above the composer:
/// each with its state, its output on demand, and Stop (or Dismiss once it
/// ended). Polled while the chat is open; empty means nothing shows.

import { useEffect, useState } from 'react';
import { listChatProcesses, stopChatProcess } from '../ipc/client';
import type { ChatProcess } from '../ipc/contracts';
import { useT } from '../i18n';

/** How often the list is read again. */
const POLL_MS = 2000;

export function RunningProcesses({ conversationId }: { conversationId: string }) {
  const t = useT();
  const [processes, setProcesses] = useState<ChatProcess[]>([]);
  const [open, setOpen] = useState<string | null>(null);

  useEffect(() => {
    let live = true;
    const read = () =>
      listChatProcesses(conversationId)
        .then((list) => live && setProcesses(list))
        .catch(() => undefined);
    void read();
    const timer = setInterval(() => void read(), POLL_MS);
    return () => {
      live = false;
      clearInterval(timer);
    };
  }, [conversationId]);

  if (processes.length === 0) return null;

  const act = async (id: string, dismiss: boolean) => {
    await stopChatProcess(id, dismiss).catch(() => undefined);
    setProcesses(await listChatProcesses(conversationId).catch(() => processes));
  };

  return (
    <section className="running-processes" aria-label={t('chat.processes.label')}>
      <p className="running-processes-head">{t('chat.processes.label')}</p>
      <ul>
        {processes.map((p) => {
          const running = p.state === 'running';
          const status = running
            ? t('chat.processes.running')
            : p.state === 'stopped'
              ? t('chat.processes.stopped')
              : t('chat.processes.exited', { code: p.exitCode ?? '?' });
          return (
            <li key={p.id} className={`running-process ${p.state}`}>
              <div className="running-process-row">
                <span className="running-process-dot" aria-hidden="true" />
                <code className="running-process-command" title={p.cwd}>
                  {p.command}
                </code>
                <span className="running-process-status">{status}</span>
                <button
                  type="button"
                  className="btn ghost"
                  aria-expanded={open === p.id}
                  onClick={() => setOpen(open === p.id ? null : p.id)}
                >
                  {t('chat.processes.output')}
                </button>
                <button type="button" className="btn ghost" onClick={() => void act(p.id, !running)}>
                  {running ? t('chat.processes.stop') : t('chat.processes.dismiss')}
                </button>
              </div>
              {open === p.id ? (
                <pre className="tool-command-output" aria-label={t('chat.commands.outputLabel')}>
                  {p.output || t('chat.processes.noOutput')}
                </pre>
              ) : null}
            </li>
          );
        })}
      </ul>
    </section>
  );
}
