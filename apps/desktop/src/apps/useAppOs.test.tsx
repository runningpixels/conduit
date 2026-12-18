import { beforeEach, describe, expect, it, vi } from 'vitest';
import { act, fireEvent, render, renderHook, screen, waitFor } from '@testing-library/react';
import type { AppOsState } from '../ipc/contracts';
import { declaredCapabilityReasons } from '../artifacts/networkHosts';
import { useAppOs } from './useAppOs';
import { AppOsPermissionList, AppOsPrompt } from './AppOsPermissions';

vi.mock('../ipc/client', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../ipc/client')>()),
  appOsState: vi.fn(),
  appOsDecide: vi.fn(),
  appOsNotify: vi.fn().mockResolvedValue(undefined),
  appOsSetAlwaysOnTop: vi.fn().mockResolvedValue(undefined),
  appOsRegisterShortcut: vi.fn().mockResolvedValue(undefined),
  appOsUnregisterShortcut: vi.fn().mockResolvedValue(undefined),
  appOsSetTray: vi.fn().mockResolvedValue(undefined),
  appOsRemoveTray: vi.fn().mockResolvedValue(undefined),
}));

import { appOsDecide, appOsNotify, appOsSetAlwaysOnTop, appOsSetTray, appOsState } from '../ipc/client';

const HTML =
  '<meta name="conduit-capability" content="notify — when a timer ends; float; tray — keep counting">';

function stateWith(permission: 'allowed' | 'denied' | 'ask'): AppOsState {
  return {
    permissions: [
      { capability: 'notify', permission, active: false },
      { capability: 'float', permission, active: false },
      { capability: 'tray', permission, active: false },
    ],
  };
}

const labels = { open: 'Open Timer', close: 'Close Timer' };

beforeEach(() => {
  vi.mocked(appOsState).mockReset();
  vi.mocked(appOsDecide).mockReset();
  vi.mocked(appOsNotify).mockClear();
  vi.mocked(appOsSetAlwaysOnTop).mockClear();
  vi.mocked(appOsSetTray).mockClear();
});

describe('useAppOs', () => {
  it('asks on first use, then does it once allowed', async () => {
    vi.mocked(appOsState).mockResolvedValue(stateWith('ask'));
    vi.mocked(appOsDecide).mockResolvedValue({
      permissions: [{ capability: 'notify', permission: 'allowed', active: false }],
    });
    const { result } = renderHook(() =>
      useAppOs({ appId: 'a1', html: HTML, version: '1.0.0', standalone: true, trayLabels: labels }),
    );
    let outcome: Promise<unknown> | undefined;
    act(() => {
      outcome = result.current.handler!('os.notify', { title: 'Done', body: 'Timer ended' });
    });
    await waitFor(() => expect(result.current.prompt).toEqual({ capability: 'notify', reason: 'when a timer ends' }));
    expect(appOsNotify).not.toHaveBeenCalled();

    act(() => result.current.answerPrompt(true));
    await expect(outcome).resolves.toEqual({ ok: true, result: null });
    expect(appOsDecide).toHaveBeenCalledWith('a1', 'notify', 'allow');
    expect(appOsNotify).toHaveBeenCalledWith('a1', 'Done', 'Timer ended');
    await waitFor(() => expect(result.current.prompt).toBeNull());
  });

  it("doesn't ask again once it was refused", async () => {
    vi.mocked(appOsState).mockResolvedValue(stateWith('denied'));
    const { result } = renderHook(() =>
      useAppOs({ appId: 'a1', html: HTML, version: '1.0.0', standalone: true, trayLabels: labels }),
    );
    const outcome = await result.current.handler!('os.setTray', { tooltip: 'Timer' });
    expect(outcome).toMatchObject({ ok: false, error: { code: 'not_granted' } });
    expect(result.current.prompt).toBeNull();
    expect(appOsSetTray).not.toHaveBeenCalled();
  });

  it('lets go without asking, and sends the tray its words', async () => {
    vi.mocked(appOsState).mockResolvedValue(stateWith('allowed'));
    const { result } = renderHook(() =>
      useAppOs({ appId: 'a1', html: HTML, version: '1.0.0', standalone: true, trayLabels: labels }),
    );
    await result.current.handler!('os.setAlwaysOnTop', { on: false });
    expect(appOsSetAlwaysOnTop).toHaveBeenCalledWith('a1', false);
    await result.current.handler!('os.setTray', { tooltip: 'Timer' });
    expect(appOsSetTray).toHaveBeenCalledWith('a1', 'Timer', labels);
  });

  it('has no handler outside the app’s own window', () => {
    vi.mocked(appOsState).mockResolvedValue(stateWith('allowed'));
    const { result } = renderHook(() =>
      useAppOs({ appId: 'a1', html: HTML, version: '1.0.0', standalone: false, trayLabels: labels }),
    );
    expect(result.current.handler).toBeUndefined();
  });
});

describe('permission UI', () => {
  it('the prompt names the app and the page’s reason, and answers', () => {
    const onAnswer = vi.fn();
    render(<AppOsPrompt appName="Timer" prompt={{ capability: 'tray', reason: 'keep counting' }} onAnswer={onAnswer} />);
    expect(screen.getByText(/Timer wants a tray icon/)).toBeInTheDocument();
    expect(screen.getByText('keep counting')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Don’t allow' }));
    expect(onAnswer).toHaveBeenCalledWith(false);
  });

  it('the settings list changes one ability', () => {
    const onChange = vi.fn();
    render(
      <AppOsPermissionList
        permissions={[{ capability: 'float', permission: 'allowed', active: true }]}
        standalone
        onChange={onChange}
      />,
    );
    expect(screen.getByText('In use')).toBeInTheDocument();
    fireEvent.change(screen.getByRole('combobox', { name: 'Stay on top' }), { target: { value: 'deny' } });
    expect(onChange).toHaveBeenCalledWith('float', 'deny');
  });
});

describe('declaredCapabilityReasons', () => {
  it('keeps each declared ability with its reason', () => {
    const reasons = declaredCapabilityReasons(HTML);
    expect([...reasons.entries()]).toEqual([
      ['notify', 'when a timer ends'],
      ['float', ''],
      ['tray', 'keep counting'],
    ]);
  });
});
