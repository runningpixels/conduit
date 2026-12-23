/// Reads what `savedAppPrompt` tells the model about a page that is a saved
/// app's source.

import { appPrincipal, artifactPrincipal, getArtifactNetworkState, listApps, pageStorageKeys } from '../ipc/client';
import type { SavedAppContext } from './savedAppPrompt';

/** The most keys named: enough to show the data's shape, never a wall. */
export const SAVED_APP_KEYS_CAP = 30;

/** The saved app whose source is `artifactId`, or undefined. Never throws:
 *  the turn goes on without it. */
export async function savedAppContextFor(artifactId: string): Promise<SavedAppContext | undefined> {
  try {
    const app = (await listApps()).find((a) => a.sourceArtifactId === artifactId);
    if (!app) return undefined;
    const storageKeys = app.storage
      ? (await pageStorageKeys(appPrincipal(app.id)).catch(() => [] as string[])).slice(0, SAVED_APP_KEYS_CAP)
      : [];
    return { name: app.name, version: app.version, storageKeys };
  } catch {
    return undefined;
  }
}

/** Whether the page holds an app somebody else made. Only words the prompt:
 *  what such a chat may do is held to by Rust (`imported_chat`). */
export async function isImportedPage(artifactId: string): Promise<boolean> {
  try {
    return (await getArtifactNetworkState(artifactPrincipal(artifactId))).imported === true;
  } catch {
    return false;
  }
}
