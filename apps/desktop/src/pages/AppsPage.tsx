/// Apps: the mini-apps saved from chats, and one open app at a time.
///
/// An app is a copy of an HTML page from a chat. It opens here without the
/// chat, and keeps the network access it was given (principal `app:<id>`).
/// Saving happens from the document panel (⋯ → Save as app).

import { useExampleItems } from '../examples/useExampleItems';
import { ExampleChip } from '../examples/ExampleChip';
import { useCallback, useEffect, useRef, useState } from 'react';
import { ConfirmDialog } from '@conduit/ui';
import { useT } from '../i18n';
import { PageEmpty, PageFrame } from '../shell/PageFrame';
import type { ArtifactColorScheme } from '../artifacts/HtmlArtifactRenderer';
import { deleteApp, galleryAvailable, listAppInstalls, listApps } from '../ipc/client';
import { AppGallery } from '../apps/AppGallery';
import { updateAppFromSource } from '../apps/updateFromSource';
import type { AppSummary, StarterAppInfo } from '../ipc/contracts';
import { AppDetailsDialog, type AppDetailsTarget } from '../apps/AppDetailsDialog';
import { AppTile } from '../apps/AppTile';
import { AppView } from '../apps/AppView';
import { useAppChanged } from '../apps/appEvents';
import { refreshInstalledApp } from '../apps/appInstall';
import { withLocalStarterNames } from '../apps/starterNames';
import { useSiteLabel } from '../workspace/ArtifactNetwork';
import { sweepPageSiteData } from '../artifacts/pageSiteData';

export interface AppsPageProps {
  /** Open this app on mount (from the new-chat row or a "Saved" toast). */
  openAppId: string | null;
  onOpenAppIdChange: (id: string | null) => void;
  allowlist: string[];
  styledPreview: boolean;
  colorScheme: ArtifactColorScheme;
  networkPolicyKey?: string;
  /** The apps changed (saved, edited, deleted) — for the new-chat row. */
  onAppsChanged?: () => void;
  /** Ready-made apps bundled with Conduit. */
  starters?: readonly StarterAppInfo[];
  onAddStarter?: (starter: StarterAppInfo) => void;
  /** "Add app from file…": pick a `.conduitapp` file. */
  onAddFromFile?: () => void;
  /** Fetch a gallery app and show its Add or update screen. */
  onGetFromGallery?: (slug: string) => Promise<void>;
  onStatus?: (message: string) => void;
  /** "Change app": open the chat holding the app's page. */
  onChangeApp?: (app: AppSummary) => void;
}

// One array, so effects that watch the starters don't run on every render.
const NO_STARTERS: readonly StarterAppInfo[] = [];

type AppsTab = 'mine' | 'gallery';
const APPS_TABS: readonly AppsTab[] = ['mine', 'gallery'];

export function AppsPage({
  openAppId,
  onOpenAppIdChange,
  allowlist,
  styledPreview,
  colorScheme,
  networkPolicyKey,
  onAppsChanged,
  starters = NO_STARTERS,
  onAddStarter,
  onAddFromFile,
  onGetFromGallery,
  onStatus,
  onChangeApp,
}: AppsPageProps) {
  const t = useT();
  const { isExample } = useExampleItems();
  const siteLabel = useSiteLabel();
  const [apps, setApps] = useState<AppSummary[] | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [editing, setEditing] = useState<AppDetailsTarget | null>(null);
  const [deleting, setDeleting] = useState<AppSummary | null>(null);
  const [revision, setRevision] = useState(0);
  // Opening the Gallery tab makes a request, so it is never the first one shown.
  const [tab, setTab] = useState<AppsTab>('mine');
  const [hasGallery, setHasGallery] = useState(false);
  useEffect(() => {
    let live = true;
    galleryAvailable()
      .then((yes) => live && setHasGallery(yes))
      .catch(() => {});
    return () => {
      live = false;
    };
  }, []);
  const showGallery = hasGallery && onGetFromGallery != null;
  // Ids of apps installed as OS apps, for the "Installed" chip.
  const [installedIds, setInstalledIds] = useState<ReadonlySet<string>>(new Set());
  const refreshInstalls = useCallback(async () => {
    try {
      setInstalledIds(new Set((await listAppInstalls()).map((s) => s.appId)));
    } catch {
      setInstalledIds(new Set());
    }
  }, []);
  useEffect(() => {
    void refreshInstalls();
  }, [refreshInstalls, openAppId]);
  // Changes made elsewhere too (an app's own window): the list follows, the
  // open app reloads after an edit and closes after a delete. (The hook calls
  // the latest handler, so it sees this render's props.)
  useAppChanged((event) => {
    void refreshInstalls();
    if (event.kind === 'installed') return;
    if (event.id === openAppId) {
      if (event.kind === 'deleted') onOpenAppIdChange(null);
      else setRevision((r) => r + 1);
    }
    void refresh();
    onAppsChanged?.();
  });

  // Read through a ref: the default `[]` is a new array every render.
  const startersRef = useRef(starters);
  startersRef.current = starters;
  const refresh = useCallback(async () => {
    try {
      setApps(await withLocalStarterNames(await listApps(), startersRef.current, t));
      setLoadError(null);
    } catch (e) {
      setLoadError(e instanceof Error ? e.message : String(e));
      setApps([]);
    }
  }, [t]);

  // Reload when an app opens or closes, and when a starter is added (the
  // starter list changes identity), so My apps shows it straight away.
  useEffect(() => {
    void refresh();
  }, [refresh, openAppId, starters]);

  const changed = useCallback(async () => {
    setRevision((r) => r + 1);
    await refresh();
    onAppsChanged?.();
  }, [refresh, onAppsChanged]);

  const updateFromSource = useCallback(
    async (app: AppSummary) => {
      if (!app.sourceArtifactId) return;
      try {
        const updated = await updateAppFromSource(app);
        onStatus?.(t('apps.status.updated', { name: updated.name, version: updated.version }));
        await changed();
      } catch (e) {
        onStatus?.(e instanceof Error ? e.message : String(e));
      }
    },
    [changed, onStatus, t],
  );

  const confirmDelete = useCallback(async () => {
    const app = deleting;
    setDeleting(null);
    if (!app) return;
    try {
      await deleteApp(app.id);
      // What the app kept on its own origin (full web access) goes with it.
      void sweepPageSiteData();
      if (openAppId === app.id) onOpenAppIdChange(null);
      onStatus?.(t('apps.status.deleted', { name: app.name }));
      await changed();
    } catch (e) {
      onStatus?.(e instanceof Error ? e.message : String(e));
    }
  }, [deleting, openAppId, onOpenAppIdChange, onStatus, changed, t]);

  const dialogs = (
    <>
      <AppDetailsDialog
        target={editing}
        onClose={() => setEditing(null)}
        onSaved={(app, mode) => {
          setEditing(null);
          // An installed app's entries carry its name and icon: keep them in step.
          if (mode === 'edit') void refreshInstalledApp(app).then(() => refreshInstalls());
          void changed();
        }}
      />
      <ConfirmDialog
        open={deleting != null}
        title={t('apps.delete.title', { name: deleting?.name ?? '' })}
        description={t('apps.delete.description')}
        confirmLabel={t('apps.delete.confirm')}
        cancelLabel={t('common.actions.cancel')}
        onCancel={() => setDeleting(null)}
        onConfirm={() => void confirmDelete()}
      />
    </>
  );

  if (openAppId) {
    return (
      <>
        <AppView
          appId={openAppId}
          allowlist={allowlist}
          styledPreview={styledPreview}
          colorScheme={colorScheme}
          networkPolicyKey={networkPolicyKey}
          revision={revision}
          onBack={() => onOpenAppIdChange(null)}
          onOpenedElsewhere={() => onOpenAppIdChange(null)}
          onEdit={(app) => setEditing({ mode: 'edit', app })}
          onUpdateFromSource={(app) => void updateFromSource(app)}
          onChangeApp={onChangeApp}
          onDelete={setDeleting}
          onStatus={onStatus}
        />
        {dialogs}
      </>
    );
  }

  return (
    <PageFrame
      destination="manage"
      title={t('apps.page.title')}
      subtitle={t('apps.page.subtitle')}
      className="apps-page"
      actions={
        onAddFromFile && (
          <button type="button" className="btn" onClick={onAddFromFile}>
            {t('apps.page.addFromFile')}
          </button>
        )
      }
    >
      {showGallery && (
        <div className="library-tabs apps-tabs" role="tablist" aria-label={t('apps.page.title')}>
          {APPS_TABS.map((id) => (
            <button
              key={id}
              type="button"
              role="tab"
              id={`apps-tab-${id}`}
              aria-selected={tab === id}
              tabIndex={tab === id ? 0 : -1}
              className="library-tab"
              onClick={() => setTab(id)}
              onKeyDown={(e) => {
                if (e.key !== 'ArrowLeft' && e.key !== 'ArrowRight') return;
                e.preventDefault();
                const other = id === 'mine' ? 'gallery' : 'mine';
                setTab(other);
                document.getElementById(`apps-tab-${other}`)?.focus();
              }}
            >
              {t(id === 'mine' ? 'apps.gallery.tabMine' : 'apps.gallery.title')}
            </button>
          ))}
        </div>
      )}
      {showGallery && tab === 'gallery' ? (
        <AppGallery revision={starters} onOpenApp={onOpenAppIdChange} onGet={onGetFromGallery} />
      ) : (
        <>
      {loadError && (
        <p className="apps-error" role="alert">
          {loadError}
        </p>
      )}
      {apps && apps.length === 0 && !loadError && starters.length === 0 ? (
        <PageEmpty title={t('apps.page.emptyTitle')} body={t('apps.page.emptyBody')} />
      ) : null}
      {apps && apps.length === 0 && !loadError && starters.length > 0 ? (
        <p className="apps-empty-note">{t('apps.page.emptyBody')}</p>
      ) : null}
      {apps && apps.length > 0 && (
        <section className="apps-section" aria-labelledby="apps-mine">
          <h3 id="apps-mine" className="apps-section-title">
            {t('apps.page.mine', { count: apps.length })}
          </h3>
          <ul className="apps-grid">
            {apps.map((app) => (
              <li key={app.id} className="app-card">
                <div className="app-card-top">
                  <AppTile icon={app.icon} name={app.name} category={app.category} />
                  <span className="app-card-category">
                    {t(`apps.category.${app.category}`)}
                    {isExample('app', app.id) && <ExampleChip />}
                  </span>
                </div>
                <div className="app-card-text">
                  <span className="app-card-name" title={app.name}>
                    {app.name}
                  </span>
                  <span className="app-card-desc">{app.description ?? ''}</span>
                </div>
                <div className="app-card-chips">
                  {installedIds.has(app.id) && (
                    <span className="app-chip app-card-installed">{t('apps.card.installed')}</span>
                  )}
                  {app.hosts.length === 0 ? (
                    <span className="app-chip">
                      <span className="app-view-dot" data-tone="off" aria-hidden="true" />
                      {t('apps.card.offline')}
                    </span>
                  ) : (
                    app.hosts.slice(0, 2).map((host) => (
                      <span key={host} className="app-chip" title={siteLabel(host)}>
                        <span className="app-view-dot" data-tone="net" aria-hidden="true" />
                        {siteLabel(host)}
                      </span>
                    ))
                  )}
                  {app.hosts.length > 2 && (
                    <span className="app-chip">{t('apps.card.moreHosts', { count: app.hosts.length - 2 })}</span>
                  )}
                </div>
                <div className="app-card-foot">
                  <button
                    type="button"
                    className="btn app-card-open"
                    aria-label={t('apps.card.openAriaLabel', { name: app.name })}
                    onClick={() => onOpenAppIdChange(app.id)}
                  >
                    {t('apps.card.open')}
                  </button>
                  {app.sourceChanged && (
                    <button type="button" className="app-card-update" onClick={() => void updateFromSource(app)}>
                      {t('apps.card.update')}
                    </button>
                  )}
                  <span className="app-card-version">v{app.version}</span>
                </div>
              </li>
            ))}
          </ul>
        </section>
      )}
      {starters.length > 0 && (
        <section className="apps-section" aria-labelledby="apps-starters">
          <div className="apps-section-head">
            <h3 id="apps-starters" className="apps-section-title">
              {t('apps.page.starters')}
            </h3>
            <span className="apps-section-note">{t('apps.page.startersNote')}</span>
          </div>
          <ul className="apps-starters">
            {starters.map((starter) => {
              const name = t(`ideas.item.${starter.ideaId}.title`);
              return (
                <li key={starter.id} className="starter-card">
                  <AppTile icon={starter.icon} name={name} category={starter.category} />
                  <span className="starter-text">
                    <span className="starter-name">{name}</span>
                    <span className="starter-blurb">{t(`ideas.item.${starter.ideaId}.blurb`)}</span>
                    {starter.hosts.length > 0 && (
                      <span className="starter-hosts" title={starter.hosts.map(siteLabel).join(', ')}>
                        <span className="app-view-dot" data-tone="net" aria-hidden="true" />
                        {t('apps.card.usesInternet')}
                      </span>
                    )}
                  </span>
                  {starter.installedAppId ? (
                    <button
                      type="button"
                      className="btn app-card-open"
                      aria-label={t('apps.card.openAriaLabel', { name })}
                      onClick={() => onOpenAppIdChange(starter.installedAppId ?? null)}
                    >
                      {t('apps.card.open')}
                    </button>
                  ) : (
                    <button
                      type="button"
                      className="btn"
                      aria-label={t('apps.card.addAriaLabel', { name })}
                      disabled={!onAddStarter}
                      onClick={() => onAddStarter?.(starter)}
                    >
                      {t('apps.card.add')}
                    </button>
                  )}
                </li>
              );
            })}
          </ul>
        </section>
      )}
        </>
      )}
      {dialogs}
    </PageFrame>
  );
}
