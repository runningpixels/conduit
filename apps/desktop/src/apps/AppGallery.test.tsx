import { beforeEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { I18nProvider } from '../i18n';
import type { GalleryApp } from '../ipc/contracts';
import { AppsPage } from '../pages/AppsPage';

const ipc = vi.hoisted(() => ({
  listApps: vi.fn(async () => []),
  listAppInstalls: vi.fn(async () => []),
  galleryAvailable: vi.fn(),
  listGalleryApps: vi.fn(),
}));
vi.mock('../ipc/client', async (original) => ({ ...(await original<object>()), ...ipc }));

const APP: GalleryApp = {
  slug: 'focus-timer',
  name: 'Focus timer',
  category: 'tools',
  version: '1.1.0',
  author: 'Ana',
  hosts: [],
  updateAvailable: false,
};

function show(onGet = vi.fn(async () => {}), onOpen = vi.fn()) {
  render(
    <I18nProvider>
      <AppsPage
        openAppId={null}
        onOpenAppIdChange={onOpen}
        allowlist={[]}
        styledPreview={false}
        colorScheme="dark"
        onGetFromGallery={onGet}
      />
    </I18nProvider>,
  );
  return { onGet, onOpen };
}

beforeEach(() => {
  vi.clearAllMocks();
  ipc.galleryAvailable.mockResolvedValue(true);
});

describe('the Gallery tab', () => {
  it('makes no request until it is opened', async () => {
    ipc.listGalleryApps.mockResolvedValue([APP]);
    const { onGet } = show();
    const tab = await screen.findByRole('tab', { name: 'Gallery' });
    expect(ipc.listGalleryApps).not.toHaveBeenCalled();
    fireEvent.click(tab);
    fireEvent.click(await screen.findByRole('button', { name: /^Add.*Focus timer/ }));
    expect(onGet).toHaveBeenCalledWith('focus-timer');
  });

  it('offers an update and Open for an app the user has', async () => {
    ipc.listGalleryApps.mockResolvedValue([{ ...APP, appId: 'a1', updateAvailable: true }]);
    const { onGet, onOpen } = show();
    fireEvent.click(await screen.findByRole('tab', { name: 'Gallery' }));
    fireEvent.click(await screen.findByRole('button', { name: 'Update “Focus timer” to v1.1.0' }));
    expect(onGet).toHaveBeenCalledWith('focus-timer');
    fireEvent.click(screen.getByRole('button', { name: /^Open.*Focus timer/ }));
    expect(onOpen).toHaveBeenCalledWith('a1');
  });

  it('says why it could not load, and tries again', async () => {
    ipc.listGalleryApps.mockRejectedValueOnce('gallery-untrusted: bad signature').mockResolvedValue([APP]);
    show();
    fireEvent.click(await screen.findByRole('tab', { name: 'Gallery' }));
    expect((await screen.findByRole('alert')).textContent).toContain('signature');
    fireEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByText('Focus timer')).toBeTruthy();
    await waitFor(() => expect(screen.queryByRole('alert')).toBeNull());
  });

  it('is absent in a build without a gallery', async () => {
    ipc.galleryAvailable.mockResolvedValue(false);
    show();
    await waitFor(() => expect(ipc.galleryAvailable).toHaveBeenCalled());
    expect(screen.queryByRole('tab')).toBeNull();
  });
});
