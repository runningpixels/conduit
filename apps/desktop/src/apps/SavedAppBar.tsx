/// The bar over a chat's page when that page is a saved app's source: says
/// which app, and once the page changed, offers "Update app". The update is
/// always the user's click (never automatic): the model's edit can be broken
/// or half done.

import { useState } from 'react';
import { useT } from '../i18n';
import type { AppSummary } from '../ipc/contracts';
import { AppsIcon, RetryIcon } from '../icons';

export interface SavedAppBarProps {
  app: AppSummary;
  /** The model is still writing the page: updating now would copy half of it. */
  writing?: boolean;
  onUpdate: (app: AppSummary) => Promise<void>;
  onOpenApp: (app: AppSummary) => void;
}

export function SavedAppBar({ app, writing = false, onUpdate, onOpenApp }: SavedAppBarProps) {
  const t = useT();
  const [busy, setBusy] = useState(false);
  const changed = app.sourceChanged;
  return (
    <div className={changed ? 'doc-banner warn saved-app-bar' : 'doc-banner hold saved-app-bar'} role="status">
      <span className="saved-app-bar-text">
        {changed
          ? t('apps.chatBar.changed', { name: app.name, version: app.version })
          : t('apps.chatBar.same', { name: app.name, version: app.version })}
      </span>
      <div className="row">
        <button type="button" className="btn ghost" onClick={() => onOpenApp(app)}>
          <AppsIcon />
          {t('apps.chatBar.open')}
        </button>
        {changed && (
          <button
            type="button"
            className="btn primary"
            disabled={busy || writing}
            title={writing ? t('apps.chatBar.writing') : undefined}
            onClick={() => {
              setBusy(true);
              void onUpdate(app).finally(() => setBusy(false));
            }}
          >
            <RetryIcon />
            {t('apps.chatBar.update')}
          </button>
        )}
      </div>
    </div>
  );
}
