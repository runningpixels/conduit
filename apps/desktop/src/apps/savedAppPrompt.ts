/// What the model is told when the page it may edit is a saved app's source:
/// the app's name and version, and the keys its stored data uses, so a
/// rewrite keeps reading and writing them and the user's data survives the
/// update. Pure: `savedAppContext` reads it from the backend.

export interface SavedAppContext {
  name: string;
  version: string;
  /** Empty when the app declares no storage or has stored nothing. */
  storageKeys: string[];
}

/** The line added to the edit prompt. */
export function savedAppPromptLine(app: SavedAppContext): string {
  const base = `- saved as the app "${app.name}" (v${app.version}); the user updates the app from this page when they choose.`;
  if (app.storageKeys.length === 0) return base;
  return `${base} Its stored data (window.conduit.storage) uses the keys: ${app.storageKeys.join(', ')}. Keep reading and writing those keys in the same shape, so the user's data survives the update.`;
}
