/// A file or link from outside is taken when the page can show it, not before.

import { act, renderHook } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { packageErrorKey } from './appPackage';
import { useOpenRequests } from './useOpenRequests';

const tauri = vi.hoisted(() => ({ fire: null as null | (() => void) }));
vi.mock('@tauri-apps/api/core', async (original) => ({ ...(await original<object>()), isTauri: () => true }));
vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn(async (_name: string, on: (e: { payload: null }) => void) => {
    tauri.fire = () => on({ payload: null });
    return () => {};
  }),
}));

beforeEach(() => {
  tauri.fire = null;
});

describe('useOpenRequests', () => {
  it('waits until ready, then takes what the launch left', () => {
    const take = vi.fn();
    const { rerender } = renderHook(({ ready }) => useOpenRequests(ready, take), { initialProps: { ready: false } });
    expect(take).not.toHaveBeenCalled();
    rerender({ ready: true });
    expect(take).toHaveBeenCalledTimes(1);
  });

  it('leaves a request alone while the Add screen is open and takes it after', async () => {
    const take = vi.fn();
    const { rerender } = renderHook(({ ready }) => useOpenRequests(ready, take), { initialProps: { ready: true } });
    await act(async () => {});
    take.mockClear();
    act(() => tauri.fire?.());
    expect(take).toHaveBeenCalledTimes(1);
    rerender({ ready: false });
    act(() => tauri.fire?.());
    expect(take).toHaveBeenCalledTimes(1);
    rerender({ ready: true });
    expect(take).toHaveBeenCalledTimes(2);
  });

  it('says why a link was not opened', () => {
    expect(packageErrorKey("link: this version can't open it")).toBe('apps.package.error.link');
  });
});
