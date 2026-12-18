/// A saved app's OS abilities in its own window (installable apps phase 3):
/// answers the page's `conduit.os.*` calls, asking first when the ability
/// hasn't been decided for this version, and forwards what the OS does
/// (shortcut pressed, tray clicked) back to the page.
///
/// Rust enforces every rule (declared, allowed for this content hash, own
/// window, rate limits); this hook only holds the prompt and routes calls.

import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { isTauri } from '@tauri-apps/api/core';
import { getCurrentWebviewWindow } from '@tauri-apps/api/webviewWindow';
import { declaredCapabilityReasons } from '../artifacts/networkHosts';
import {
  OS_CAPABILITIES,
  osCapabilityFor,
  type OsCapabilityName,
  type PageBridgeOutcome,
  type PageOsEvent,
} from '../artifacts/pageBridge';
import type { PageOsBridgeHandler } from '../workspace/usePageBridge';
import {
  appOsDecide,
  appOsNotify,
  appOsRegisterShortcut,
  appOsRemoveTray,
  appOsSetAlwaysOnTop,
  appOsSetTray,
  appOsState,
  appOsUnregisterShortcut,
  bridgeErrorFromIpc,
} from '../ipc/client';
import type { AppOsState } from '../ipc/contracts';

export const APP_OS_EVENT = 'app-os-event';

export interface AppOsPromptState {
  capability: OsCapabilityName;
  /** The page's own reason from its declaration; may be empty. */
  reason: string;
}

export interface UseAppOs {
  state: AppOsState | null;
  /** The ability waiting on the user's answer, if any. */
  prompt: AppOsPromptState | null;
  answerPrompt: (allow: boolean) => void;
  /** Change an ability from Settings → Permissions. */
  setPermission: (capability: OsCapabilityName, decision: 'allow' | 'deny' | 'reset') => Promise<void>;
  /** Bridge handler for `os.*`; undefined outside the app's own window. */
  handler: PageOsBridgeHandler | undefined;
  /** The latest OS event for the page, `seq` bumped each time. */
  osEvent: { seq: number; event: PageOsEvent } | undefined;
}

export function useAppOs({
  appId,
  html,
  version,
  standalone,
  trayLabels,
}: {
  appId: string | null;
  html: string;
  /** The app's version: a change means new grants are needed. */
  version: string | null;
  standalone: boolean;
  trayLabels: { open: string; close: string };
}): UseAppOs {
  const [state, setState] = useState<AppOsState | null>(null);
  const [prompt, setPrompt] = useState<AppOsPromptState | null>(null);
  const [osEvent, setOsEvent] = useState<{ seq: number; event: PageOsEvent }>();
  const reasons = useMemo(() => declaredCapabilityReasons(html), [html]);
  const declaresOs = useMemo(() => OS_CAPABILITIES.some((c) => reasons.has(c)), [reasons]);
  // Waiting calls, per ability: one prompt answers them all.
  const waiting = useRef(new Map<OsCapabilityName, Array<(allowed: boolean) => void>>());
  const trayLabelsRef = useRef(trayLabels);
  trayLabelsRef.current = trayLabels;

  const refresh = useCallback(async () => {
    if (!appId || !declaresOs) {
      setState(null);
      return null;
    }
    try {
      const next = await appOsState(appId);
      setState(next);
      return next;
    } catch {
      return null;
    }
  }, [appId, declaresOs]);

  useEffect(() => {
    void refresh();
  }, [refresh, version]);

  // A new version or another app: questions about the old one are moot.
  useEffect(() => {
    for (const resolvers of waiting.current.values()) resolvers.forEach((r) => r(false));
    waiting.current.clear();
    setPrompt(null);
  }, [appId, version]);

  useEffect(() => {
    if (!standalone || !isTauri()) return;
    let stop: (() => void) | undefined;
    let cancelled = false;
    void getCurrentWebviewWindow()
      .listen<PageOsEvent>(APP_OS_EVENT, (e) => {
        setOsEvent((prev) => ({ seq: (prev?.seq ?? 0) + 1, event: e.payload }));
      })
      .then((unlisten) => {
        if (cancelled) unlisten();
        else stop = unlisten;
      });
    return () => {
      cancelled = true;
      stop?.();
    };
  }, [standalone]);

  const ask = useCallback(
    (capability: OsCapabilityName) =>
      new Promise<boolean>((resolve) => {
        const list = waiting.current.get(capability) ?? [];
        list.push(resolve);
        waiting.current.set(capability, list);
        setPrompt((current) => current ?? { capability, reason: reasons.get(capability) ?? '' });
      }),
    [reasons],
  );

  const ensureAllowed = useCallback(
    async (capability: OsCapabilityName): Promise<boolean> => {
      if (!appId) return false;
      const current = (await appOsState(appId)).permissions.find((p) => p.capability === capability);
      if (!current || current.permission === 'denied') return false;
      if (current.permission === 'allowed') return true;
      return ask(capability);
    },
    [appId, ask],
  );

  const answerPrompt = useCallback(
    (allow: boolean) => {
      const current = prompt;
      if (!current || !appId) return;
      void (async () => {
        let allowed = false;
        try {
          const next = await appOsDecide(appId, current.capability, allow ? 'allow' : 'deny');
          setState(next);
          allowed = allow;
        } catch {
          allowed = false;
        }
        const resolvers = waiting.current.get(current.capability) ?? [];
        waiting.current.delete(current.capability);
        resolvers.forEach((r) => r(allowed));
        // The next ability still waiting, if any.
        const [nextCap] = waiting.current.keys();
        setPrompt(nextCap ? { capability: nextCap, reason: reasons.get(nextCap) ?? '' } : null);
      })();
    },
    [prompt, appId, reasons],
  );

  const setPermission = useCallback(
    async (capability: OsCapabilityName, decision: 'allow' | 'deny' | 'reset') => {
      if (!appId) return;
      setState(await appOsDecide(appId, capability, decision));
    },
    [appId],
  );

  const handler = useMemo<PageOsBridgeHandler | undefined>(() => {
    if (!standalone || !appId) return undefined;
    return async (method, params): Promise<PageBridgeOutcome> => {
      try {
        const capability = osCapabilityFor(method, params);
        if (capability && !(await ensureAllowed(capability))) {
          return {
            ok: false,
            error: { code: 'not_granted', message: `The user didn't allow ${capability} for this app.` },
          };
        }
        switch (method) {
          case 'os.notify': {
            const { title, body } = params as { title: string; body: string };
            await appOsNotify(appId, title, body);
            break;
          }
          case 'os.setAlwaysOnTop':
            await appOsSetAlwaysOnTop(appId, (params as { on: boolean }).on);
            break;
          case 'os.registerShortcut':
            await appOsRegisterShortcut(appId, (params as { accelerator: string }).accelerator);
            break;
          case 'os.unregisterShortcut':
            await appOsUnregisterShortcut(appId, (params as { accelerator: string }).accelerator);
            break;
          case 'os.setTray':
            await appOsSetTray(appId, (params as { tooltip: string }).tooltip, trayLabelsRef.current);
            break;
          case 'os.removeTray':
            await appOsRemoveTray(appId);
            break;
          default:
            return { ok: false, error: { code: 'unavailable', message: 'Unknown request.' } };
        }
        if (method !== 'os.notify') void refresh();
        return { ok: true, result: null };
      } catch (e) {
        return { ok: false, error: bridgeErrorFromIpc(e) };
      }
    };
  }, [standalone, appId, ensureAllowed, refresh]);

  return { state, prompt, answerPrompt, setPermission, handler, osEvent };
}
