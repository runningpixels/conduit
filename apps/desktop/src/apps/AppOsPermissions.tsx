/// The reader's side of a saved app's OS abilities: the header prompt on
/// first use, and the "This computer" list in the app's Settings →
/// Permissions.

import { useT } from '../i18n';
import type { OsCapabilityName } from '../artifacts/pageBridge';
import type { AppOsPermissionState } from '../ipc/contracts';
import type { AppOsPromptState } from './useAppOs';

export function AppOsPrompt({
  appName,
  prompt,
  onAnswer,
}: {
  appName: string;
  prompt: AppOsPromptState | null;
  onAnswer: (allow: boolean) => void;
}) {
  const t = useT();
  if (!prompt) return null;
  return (
    <div className="doc-banner hold app-os-prompt" role="alertdialog" aria-labelledby="app-os-prompt-text">
      <span className="app-os-prompt-text" id="app-os-prompt-text">
        <b>{t(`apps.os.prompt.${prompt.capability}`, { name: appName })}</b>
        {prompt.reason ? <span className="app-os-prompt-reason">{prompt.reason}</span> : null}
        <small>{t('apps.os.prompt.versionNote')}</small>
      </span>
      <div className="row">
        <button type="button" className="btn ghost" onClick={() => onAnswer(false)}>
          {t('apps.os.prompt.deny')}
        </button>
        <button type="button" className="btn primary" onClick={() => onAnswer(true)}>
          {t('apps.os.prompt.allow')}
        </button>
      </div>
    </div>
  );
}

export function AppOsPermissionList({
  permissions,
  standalone,
  onChange,
}: {
  permissions: AppOsPermissionState[];
  standalone: boolean;
  onChange: (capability: OsCapabilityName, decision: 'allow' | 'deny' | 'reset') => void;
}) {
  const t = useT();
  if (permissions.length === 0) return null;
  return (
    <>
      <h4>{t('apps.os.settings.title')}</h4>
      {!standalone && <p className="app-settings-empty">{t('apps.os.settings.ownWindowOnly')}</p>}
      <ul className="app-settings-list">
        {permissions.map((p) => {
          const label = t(`apps.os.settings.${p.capability}`);
          const value = p.permission === 'allowed' ? 'allow' : p.permission === 'denied' ? 'deny' : 'reset';
          return (
            <li key={p.capability} className="app-settings-row">
              <span className="app-settings-key">{label}</span>
              {p.active && <span className="app-settings-meta">{t('apps.os.settings.active')}</span>}
              <select
                className="sel"
                aria-label={label}
                value={value}
                onChange={(e) => onChange(p.capability, e.target.value as 'allow' | 'deny' | 'reset')}
              >
                <option value="reset">{t('apps.os.settings.ask')}</option>
                <option value="allow">{t('apps.os.settings.allow')}</option>
                <option value="deny">{t('apps.os.settings.deny')}</option>
              </select>
            </li>
          );
        })}
      </ul>
    </>
  );
}
