/// Sharing an app as a file and adding one: what the two dialogs say, and that
/// nothing is added or saved without the click.

import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { I18nProvider } from '../i18n';
import type { AppPackagePreview, AppShareCheck, AppSummary } from '../ipc/contracts';
import { routeNativeDrop } from '../workspace/useKnowledgeDrop';
import { AddAppPackageDialog } from './AddAppPackageDialog';
import { packageErrorKey } from './appPackage';
import { ShareAppDialog, canShareApp } from './ShareAppDialog';

const ipc = vi.hoisted(() => ({ installAppPackage: vi.fn(), updateAppFromGallery: vi.fn(), checkAppShare: vi.fn(), shareApp: vi.fn() }));
vi.mock('../ipc/client', async (original) => ({ ...(await original<object>()), ...ipc }));

const APP: AppSummary = {
  id: 'a1',
  name: 'Focus timer',
  category: 'tools',
  version: '1.2.0',
  origin: 'saved',
  hosts: [],
  storage: false,
  llm: false,
  sourceChanged: false,
  createdAt: '',
  updatedAt: '',
  inputs: [],
  inputsMissing: false,
};
const PREVIEW: AppPackagePreview = {
  token: 'tok',
  name: 'Focus timer',
  category: 'tools',
  version: '1.2.0',
  author: 'Ana',
  license: 'MIT',
  sites: [{ origin: 'https://api.example.com', reason: 'daily quotes' }],
  abilities: [{ name: 'tray' }],
  undeclaredSites: ['https://tracker.example.net'],
  fromGallery: false,
  html: '<p>the page</p>',
};
const CHECK: AppShareCheck = {
  sites: PREVIEW.sites,
  abilities: [],
  undeclaredSites: [],
  broadAccess: false,
  secrets: [],
  personal: [],
};

const wrap = (node: React.ReactNode) => render(<I18nProvider>{node}</I18nProvider>);

beforeEach(() => {
  vi.clearAllMocks();
});

describe('AddAppPackageDialog', () => {
  it('lists what the app can ask for and adds only on the click', async () => {
    ipc.installAppPackage.mockResolvedValue(APP);
    const onAdded = vi.fn();
    wrap(<AddAppPackageDialog preview={PREVIEW} onClose={() => {}} onAdded={onAdded} />);
    expect(screen.getByRole('dialog', { name: /Focus timer/ })).toBeTruthy();
    expect(screen.getByText('Contact api.example.com')).toBeTruthy();
    expect(screen.getByText('daily quotes')).toBeTruthy();
    expect(screen.getByText(/tray icon/)).toBeTruthy();
    expect(screen.getByText(/tracker\.example\.net/)).toBeTruthy();
    expect(screen.getByText(/Nobody has reviewed it/)).toBeTruthy();
    expect(document.activeElement).toBe(screen.getByRole('button', { name: 'Cancel' }));
    expect(ipc.installAppPackage).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole('button', { name: 'Add app' }));
    await waitFor(() => expect(onAdded).toHaveBeenCalledWith(APP, false));
    expect(ipc.installAppPackage).toHaveBeenCalledWith('tok');
  });

  it('shows the source as text, never as a page', () => {
    wrap(<AddAppPackageDialog preview={PREVIEW} onClose={() => {}} onAdded={() => {}} />);
    fireEvent.click(screen.getByRole('button', { name: 'View source' }));
    expect(screen.getByLabelText<HTMLTextAreaElement>(/source code/).value).toBe('<p>the page</p>');
    expect(screen.queryByText('the page')).toBeNull();
  });

  it('closes on Escape', () => {
    const onClose = vi.fn();
    wrap(<AddAppPackageDialog preview={PREVIEW} onClose={onClose} onAdded={() => {}} />);
    fireEvent.keyDown(document, { key: 'Escape' });
    expect(onClose).toHaveBeenCalled();
  });
});

describe('a gallery app', () => {
  const UPDATE: AppPackagePreview = {
    ...PREVIEW,
    fromGallery: true,
    undeclaredSites: [],
    update: {
      appId: 'a1',
      fromVersion: '1.0.0',
      changed: false,
      newSites: ['https://api.example.com'],
      newAbilities: ['tray'],
      changes: 'Adds quotes.',
    },
  };

  it('says it was reviewed instead of warning', () => {
    wrap(<AddAppPackageDialog preview={{ ...UPDATE, update: undefined }} onClose={() => {}} onAdded={() => {}} />);
    expect(screen.queryByText(/Nobody has reviewed it/)).toBeNull();
    expect(screen.getByText(/read this version’s code/)).toBeTruthy();
    expect(screen.getByRole('button', { name: 'Add app' })).toBeTruthy();
  });

  it('shows what an update adds and replaces the copy only on the click', async () => {
    ipc.updateAppFromGallery.mockResolvedValue(APP);
    const onAdded = vi.fn();
    wrap(<AddAppPackageDialog preview={UPDATE} onClose={() => {}} onAdded={onAdded} />);
    const news = screen.getByText(/New in this version/).parentElement!;
    expect(news.textContent).toContain('Contact api.example.com');
    expect(news.textContent).toContain('tray icon');
    expect(screen.getByText('Adds quotes.')).toBeTruthy();
    expect(ipc.updateAppFromGallery).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole('button', { name: 'Update app' }));
    await waitFor(() => expect(onAdded).toHaveBeenCalledWith(APP, true));
    expect(ipc.updateAppFromGallery).toHaveBeenCalledWith('a1', 'tok');
    expect(ipc.installAppPackage).not.toHaveBeenCalled();
  });

  it('never replaces a copy the user changed', async () => {
    ipc.installAppPackage.mockResolvedValue(APP);
    const onAdded = vi.fn();
    const changed = { ...UPDATE, update: { ...UPDATE.update!, changed: true } };
    wrap(<AddAppPackageDialog preview={changed} onClose={() => {}} onAdded={onAdded} />);
    expect(screen.queryByRole('button', { name: 'Update app' })).toBeNull();
    expect(screen.getByRole('button', { name: 'Keep mine' })).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: 'Add as a separate app' }));
    await waitFor(() => expect(onAdded).toHaveBeenCalledWith(APP, false));
    expect(ipc.updateAppFromGallery).not.toHaveBeenCalled();
  });
});

describe('ShareAppDialog', () => {
  it('warns about a key in the page, and saves with the credit given', async () => {
    ipc.checkAppShare.mockResolvedValue({ ...CHECK, secrets: ['sk-proj-ab…'], broadAccess: true });
    ipc.shareApp.mockResolvedValue(true);
    const onShared = vi.fn();
    wrap(<ShareAppDialog app={APP} onClose={() => {}} onShared={onShared} />);
    expect((await screen.findByRole('alert')).textContent).toContain('sk-proj-ab…');
    expect(screen.getByText(/access to any site/)).toBeTruthy();
    fireEvent.change(screen.getByLabelText('Made by'), { target: { value: ' Ana ' } });
    fireEvent.click(screen.getByRole('button', { name: 'Save file…' }));
    await waitFor(() => expect(onShared).toHaveBeenCalled());
    expect(ipc.shareApp.mock.calls[0].slice(0, 3)).toEqual(['a1', 'Ana', 'MIT']);
  });

  it('keeps the credit and license of an app somebody else made, and stays open on cancel', async () => {
    ipc.checkAppShare.mockResolvedValue({ ...CHECK, author: 'Bo', license: 'GPL-3.0' });
    ipc.shareApp.mockResolvedValue(false);
    const onShared = vi.fn();
    wrap(<ShareAppDialog app={APP} onClose={() => {}} onShared={onShared} />);
    await waitFor(() => expect(screen.getByLabelText<HTMLInputElement>('Made by').value).toBe('Bo'));
    fireEvent.click(screen.getByRole('button', { name: 'Save file…' }));
    await waitFor(() => expect(ipc.shareApp).toHaveBeenCalled());
    expect(ipc.shareApp.mock.calls[0].slice(0, 3)).toEqual(['a1', 'Bo', 'GPL-3.0']);
    expect(onShared).not.toHaveBeenCalled();
  });

  it('is offered for every app but an untouched starter', () => {
    expect(canShareApp(APP)).toBe(true);
    expect(canShareApp({ ...APP, origin: 'imported' })).toBe(true);
    expect(canShareApp({ ...APP, origin: 'starter' })).toBe(false);
    expect(canShareApp({ ...APP, origin: 'starter', sourceArtifactId: 'x' })).toBe(true);
  });
});

describe('shared app files', () => {
  it('a dropped app goes to the Add screen wherever it lands', () => {
    const [docs, composer, add] = [vi.fn(), vi.fn(), vi.fn()];
    for (const attaches of [true, false]) {
      routeNativeDrop(['C:\\Downloads\\Timer.ConduitApp'], attaches, docs, composer, add);
    }
    expect(add).toHaveBeenCalledTimes(2);
    expect(docs).not.toHaveBeenCalled();
    expect(composer).not.toHaveBeenCalled();
  });

  it('knows its own refusals', () => {
    expect(packageErrorKey('newer: format 2')).toBe('apps.package.error.newer');
    expect(packageErrorKey(new Error('That app no longer exists.'))).toBeNull();
  });
});
