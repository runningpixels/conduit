/// The gallery: apps the project has reviewed, fetched when this is shown.
/// "Add" and "Update" open the Add screen (`AddAppPackageDialog`); nothing
/// happens to the user's apps from here.

import { useCallback, useEffect, useRef, useState } from 'react';
import { useLocale, useT } from '../i18n';
import { listGalleryApps } from '../ipc/client';
import type { GalleryApp } from '../ipc/contracts';
import { useSiteLabel } from '../workspace/ArtifactNetwork';
import { packageErrorText } from './appPackage';
import { useAppChanged } from './appEvents';
import { AppTile } from './AppTile';

export function AppGallery({
  revision,
  onOpenApp,
  onGet,
}: {
  /** Changes when the user's apps do, so Add turns into Open. */
  revision: unknown;
  onOpenApp: (id: string) => void;
  /** Show the Add (or update) screen for this app. */
  onGet: (slug: string) => Promise<void>;
}) {
  const t = useT();
  const { locale } = useLocale();
  const siteLabel = useSiteLabel();
  const [apps, setApps] = useState<GalleryApp[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [fetching, setFetching] = useState<string | null>(null);
  const latest = useRef(0);

  const load = useCallback(async () => {
    const mine = ++latest.current;
    try {
      const list = await listGalleryApps(locale);
      if (mine !== latest.current) return;
      setApps(list);
      setError(null);
    } catch (e) {
      if (mine === latest.current) setError(packageErrorText(e, t));
    }
  }, [locale, t]);

  useEffect(() => {
    void load();
    return () => {
      latest.current += 1;
    };
  }, [load, revision]);
  useAppChanged(() => void load());

  async function get(slug: string) {
    if (fetching) return;
    setFetching(slug);
    try {
      await onGet(slug);
    } finally {
      setFetching(null);
    }
  }

  return (
    <section className="apps-section" aria-labelledby="apps-gallery" aria-busy={apps == null && error == null}>
      <div className="apps-section-head">
        <h3 id="apps-gallery" className="apps-section-title">
          {t('apps.gallery.title')}
        </h3>
        <span className="apps-section-note">{t('apps.gallery.note')}</span>
      </div>
      {error && (
        <div className="apps-gallery-error" role="alert">
          <p>{error}</p>
          <button type="button" className="btn" onClick={() => void load()}>
            {t('apps.gallery.retry')}
          </button>
        </div>
      )}
      {!error && apps == null && <p className="apps-empty-note">{t('apps.gallery.loading')}</p>}
      {!error && apps?.length === 0 && <p className="apps-empty-note">{t('apps.gallery.empty')}</p>}
      {!error && apps && apps.length > 0 && (
        <ul className="apps-starters">
          {apps.map((app) => (
            <li key={app.slug} className="starter-card">
              <AppTile icon={app.icon} name={app.name} category={app.category} />
              <span className="starter-text">
                <span className="starter-name">{app.name}</span>
                {app.description && <span className="starter-blurb">{app.description}</span>}
                {app.author && <span className="starter-hosts">{t('apps.package.by', { author: app.author })}</span>}
                {app.hosts.length > 0 && (
                  <span className="starter-hosts" title={app.hosts.map(siteLabel).join(', ')}>
                    <span className="app-view-dot" data-tone="net" aria-hidden="true" />
                    {t('apps.card.usesInternet')}
                  </span>
                )}
              </span>
              <span className="gallery-actions">
                {(!app.appId || app.updateAvailable) && (
                  <button
                    type="button"
                    className="btn"
                    aria-label={
                      app.appId
                        ? t('apps.gallery.updateAriaLabel', { name: app.name, version: app.version })
                        : t('apps.card.addAriaLabel', { name: app.name })
                    }
                    disabled={fetching != null}
                    onClick={() => void get(app.slug)}
                  >
                    {t(app.appId ? 'apps.card.update' : 'apps.card.add')}
                  </button>
                )}
                {app.appId && (
                  <button
                    type="button"
                    className="btn app-card-open"
                    aria-label={t('apps.card.openAriaLabel', { name: app.name })}
                    onClick={() => onOpenApp(app.appId ?? '')}
                  >
                    {t('apps.card.open')}
                  </button>
                )}
              </span>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
