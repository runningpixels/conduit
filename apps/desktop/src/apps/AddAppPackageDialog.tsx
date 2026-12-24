/// Adding an app somebody shared: everything it can ask for, before it is
/// here. Adding grants nothing. The words in quotes and the author are the
/// file's own; the rest is drawn by Conduit.
///
/// Focus starts on Cancel: this is a stranger's code, so Enter doesn't add it.

import { useEffect, useId, useRef, useState } from 'react';
import { useFocusTrap } from '../shell/useFocusTrap';
import { useT } from '../i18n';
import { installAppPackage, updateAppFromGallery } from '../ipc/client';
import type { AppPackagePreview, AppSummary } from '../ipc/contracts';
import { useSiteLabel } from '../workspace/ArtifactNetwork';
import { AppPackageAccess } from './AppPackageAccess';
import { packageErrorText } from './appPackage';
import { AppTile } from './AppTile';

export function AddAppPackageDialog({
  preview,
  onClose,
  onAdded,
}: {
  preview: AppPackagePreview | null;
  onClose: () => void;
  /** `updated`: an app the user had was brought to this version. */
  onAdded: (app: AppSummary, updated: boolean) => void;
}) {
  const t = useT();
  const siteLabel = useSiteLabel();
  const titleId = useId();
  const dialogRef = useRef<HTMLDivElement>(null);
  const cancelRef = useRef<HTMLButtonElement>(null);
  const open = preview != null;
  useFocusTrap(dialogRef, open);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [showSource, setShowSource] = useState(false);

  useEffect(() => {
    if (!preview) return;
    setBusy(false);
    setError(null);
    setShowSource(false);
    cancelRef.current?.focus();
    function onKeyDown(event: KeyboardEvent) {
      if (event.key !== 'Escape') return;
      event.preventDefault();
      event.stopPropagation();
      onClose();
    }
    document.addEventListener('keydown', onKeyDown, true);
    return () => document.removeEventListener('keydown', onKeyDown, true);
  }, [preview, onClose]);

  if (!preview) return null;
  const { update } = preview;
  // A copy the user changed is never replaced.
  const replaces = update && !update.changed ? update : null;
  const news = update && [
    ...update.newSites.map((site) => t('apps.package.contact', { host: siteLabel(site) })),
    ...update.newAbilities.map((ability) => t(`apps.package.ability.${ability}`)),
  ];

  async function add() {
    if (!preview || busy) return;
    setBusy(true);
    setError(null);
    try {
      onAdded(
        replaces ? await updateAppFromGallery(replaces.appId, preview.token) : await installAppPackage(preview.token),
        replaces != null,
      );
    } catch (e) {
      setError(packageErrorText(e, t));
      setBusy(false);
    }
  }

  const facts = [
    preview.author && t('apps.package.by', { author: preview.author }),
    `v${preview.version}`,
    preview.license,
  ].filter(Boolean);

  return (
    <div
      className="consent-overlay app-details-overlay"
      role="presentation"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <div ref={dialogRef} className="app-details-dialog" role="dialog" aria-modal="true" aria-labelledby={titleId}>
        <div className="app-package-head">
          <AppTile icon={preview.icon} name={preview.name} category={preview.category} size="lg" />
          <div>
            <h2 id={titleId}>{update
                ? t('apps.package.updateTitle', { name: preview.name, version: preview.version })
                : t('apps.package.addTitle', { name: preview.name })}</h2>
            <p className="app-package-facts">{facts.join(' · ')}</p>
          </div>
        </div>
        {preview.description && <p className="app-package-desc">{preview.description}</p>}
        {preview.fromGallery ? (
          <p className="app-details-asks">{t('apps.package.reviewed')}</p>
        ) : (
          <p className="app-package-warning">{t('apps.package.notReviewed')}</p>
        )}

        {update && (
          <section className="app-package-section">
            <p className="app-details-asks">{t('apps.package.youHave', { version: update.fromVersion })}</p>
            {update.changes && <p className="app-details-asks">{update.changes}</p>}
            {news && news.length > 0 ? (
              <div className="app-package-warning">
                <p>{t('apps.package.newAsks')}</p>
                <ul>
                  {news.map((line) => (
                    <li key={line}>{line}</li>
                  ))}
                </ul>
              </div>
            ) : (
              <p className="app-details-asks">{t('apps.package.noNewAsks')}</p>
            )}
            <p className="app-details-asks">
              {t(update.changed ? 'apps.package.updateChanged' : 'apps.package.updateKeeps')}
            </p>
          </section>
        )}
        <section className="app-package-section">
          <h3>{t('apps.package.canAsk')}</h3>
          <AppPackageAccess sites={preview.sites} abilities={preview.abilities} />
          {preview.undeclaredSites.length > 0 && (
            <p className="app-details-asks">
              {t('apps.package.blockedSites', { hosts: preview.undeclaredSites.map(siteLabel).join(', ') })}
            </p>
          )}
        </section>
        <p className="app-details-asks">{t('apps.package.never')}</p>

        {showSource && (
          <textarea
            className="app-package-source"
            readOnly
            spellCheck={false}
            aria-label={t('apps.package.source')}
            value={preview.html}
          />
        )}
        {error && (
          <p className="app-details-error" role="alert">
            {error}
          </p>
        )}
        <div className="app-details-actions">
          <button
            type="button"
            className="btn ghost app-package-view"
            aria-expanded={showSource}
            onClick={() => setShowSource((v) => !v)}
          >
            {t(showSource ? 'apps.package.hideSource' : 'apps.package.viewSource')}
          </button>
          <button ref={cancelRef} type="button" className="btn ghost" onClick={onClose}>
            {t(update?.changed ? 'apps.package.keepMine' : 'common.actions.cancel')}
          </button>
          <button type="button" className="btn primary" disabled={busy} onClick={() => void add()}>
            {t(replaces ? 'apps.package.update' : update ? 'apps.package.addSeparate' : 'apps.package.add')}
          </button>
        </div>
      </div>
    </div>
  );
}
