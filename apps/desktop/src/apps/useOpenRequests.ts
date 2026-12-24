/// Files and links that opened Conduit from outside (`open_requests.rs`).

import { useCallback, useEffect } from 'react';
import { isTauri } from '@tauri-apps/api/core';
import { OPEN_REQUEST_EVENT, useTauriEvent } from './appEvents';

/**
 * Call `take` whenever something may be waiting: when a request arrives, and
 * when `ready` turns true. While it is false (first-run setup, or an app
 * already on the Add screen) the request stays in Rust, so another one can't
 * replace the screen under the user's click.
 */
export function useOpenRequests(ready: boolean, take: () => void) {
  const takeIfReady = useCallback(() => {
    if (ready && isTauri()) take();
  }, [ready, take]);
  useTauriEvent(OPEN_REQUEST_EVENT, takeIfReady);
  useEffect(takeIfReady, [takeIfReady]);
}
