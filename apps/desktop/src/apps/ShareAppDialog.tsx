/// Share app: what goes into the `.conduitapp` file and what doesn't, a
/// warning when the page seems to hold a key or something personal, and who
/// to credit. Saving opens the system's save dialog.

import { useEffect, useId, useRef, useState, type FormEvent } from 'react';
import { useFocusTrap } from '../shell/useFocusTrap';
import { useT } from '../i18n';
import { checkAppShare, shareApp } from '../ipc/client';
import type { AppShareCheck, AppSummary } from '../ipc/contracts';
import { useSiteLabel } from '../workspace/ArtifactNetwork';
import { AppPackageAccess } from './AppPackageAccess';
import { packageErrorText } from './appPackage';
import { AppTile } from './AppTile';

const LICENSES = ['MIT', 'Apache-2.0', 'CC0-1.0'];
const MAX_AUTHOR = 60;

/** Starters come with Conduit; one the user changed is theirs to pass on. */
export function canShareApp(app: AppSummary): boolean {
  return app.origin !== 'starter' || app.sourceArtifactId != null;
}

export function ShareAppDialog({
  app,
  onClose,
  onShared,
}: {
  app: AppSummary | null;
  onClose: () => void;
  onShared: (app: AppSummary) => void;
}) {
  const t = useT();
  const siteLabel = useSiteLabel();
  const titleId = useId();
  const dialogRef = useRef<HTMLFormElement>(null);
  const authorRef = useRef<HTMLInputElement>(null);
  const id = app?.id ?? null;
  useFocusTrap(dialogRef, id != null);
  const [check, setCheck] = useState<AppShareCheck | null>(null);
  const [author, setAuthor] = useState('');
  const [license, setLicense] = useState('MIT');
  const [busy, setBusy] = useState(false);
  // As it came: worded when drawn, so a language change doesn't check again
  // and drop what the user typed.
  const [error, setError] = useState<unknown>(null);

  useEffect(() => {
    if (!id) return;
    let cancelled = false;
    setCheck(null);
    setError(null);
    setBusy(false);
    setAuthor('');
    setLicense('MIT');
    checkAppShare(id)
      .then((result) => {
        if (cancelled) return;
        setCheck(result);
        // An app that came from somebody else keeps their credit and license.
        if (result.author) setAuthor(result.author);
        if (result.license) setLicense(result.license);
      })
      .catch((e) => {
        if (!cancelled) setError(e);
      });
    return () => {
      cancelled = true;
    };
  }, [id]);

  useEffect(() => {
    if (!id) return;
    authorRef.current?.focus();
    function onKeyDown(event: KeyboardEvent) {
      if (event.key !== 'Escape') return;
      event.preventDefault();
      event.stopPropagation();
      onClose();
    }
    document.addEventListener('keydown', onKeyDown, true);
    return () => document.removeEventListener('keydown', onKeyDown, true);
  }, [id, onClose]);

  if (!app) return null;

  async function submit(event: FormEvent) {
    event.preventDefault();
    if (!app || !check || busy) return;
    setBusy(true);
    setError(null);
    try {
      const saved = await shareApp(app.id, author.trim() || null, license || null, {
        title: t('apps.share.title', { name: app.name }),
        filter: t('apps.package.fileType'),
      });
      if (saved) onShared(app);
      else setBusy(false);
    } catch (e) {
      setError(e);
      setBusy(false);
    }
  }

  const licenses = LICENSES.includes(license) || !license ? LICENSES : [license, ...LICENSES];
  return (
    <div
      className="consent-overlay app-details-overlay"
      role="presentation"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <form
        ref={dialogRef}
        className="app-details-dialog"
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        onSubmit={(e) => void submit(e)}
      >
        <div className="app-package-head">
          <AppTile icon={app.icon} name={app.name} category={app.category} size="lg" />
          <div>
            <h2 id={titleId}>{t('apps.share.title', { name: app.name })}</h2>
            <p className="app-package-facts">v{app.version}</p>
          </div>
        </div>
        <p className="app-package-desc">{t('apps.share.intro')}</p>
        <p className="app-details-asks">{t('apps.share.leavesOut')}</p>

        {check && (check.secrets.length > 0 || check.personal.length > 0) && (
          <div className="app-package-warning" role="alert">
            {check.secrets.length > 0 && (
              <p>{t('apps.share.secrets', { found: check.secrets.join(', ') })}</p>
            )}
            {check.personal.length > 0 && (
              <p>{t('apps.share.personal', { found: check.personal.join(', ') })}</p>
            )}
          </div>
        )}

        {check && (
          <section className="app-package-section">
            <h3>{t('apps.package.canAsk')}</h3>
            <AppPackageAccess sites={check.sites} abilities={check.abilities} />
            {check.undeclaredSites.length > 0 && (
              <p className="app-details-asks">
                {t('apps.share.undeclared', { hosts: check.undeclaredSites.map(siteLabel).join(', ') })}
              </p>
            )}
            {check.broadAccess && <p className="app-details-asks">{t('apps.share.broadAccess')}</p>}
          </section>
        )}

        <label className="app-field">
          <span className="app-field-label">{t('apps.share.author')}</span>
          <input
            ref={authorRef}
            value={author}
            maxLength={MAX_AUTHOR}
            placeholder={t('apps.share.authorPlaceholder')}
            onChange={(e) => setAuthor(e.target.value)}
          />
        </label>
        <label className="app-field">
          <span className="app-field-label">{t('apps.share.license')}</span>
          <select value={license} onChange={(e) => setLicense(e.target.value)}>
            {licenses.map((name) => (
              <option key={name} value={name}>
                {name === 'MIT' ? t('apps.share.licenseMit') : name}
              </option>
            ))}
            <option value="">{t('apps.share.licenseNone')}</option>
          </select>
        </label>

        {error != null && (
          <p className="app-details-error" role="alert">
            {packageErrorText(error, t)}
          </p>
        )}
        <div className="app-details-actions">
          <button type="button" className="btn ghost" onClick={onClose}>
            {t('common.actions.cancel')}
          </button>
          <button type="submit" className="btn primary" disabled={!check || busy}>
            {t('apps.share.save')}
          </button>
        </div>
      </form>
    </div>
  );
}
