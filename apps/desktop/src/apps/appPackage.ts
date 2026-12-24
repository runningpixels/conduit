/// Shared apps (`.conduitapp` files), renderer side: the wording for Rust's
/// refusal codes (`app_package.rs`), and what counts as such a file.

const REFUSALS = new Set([
  'damaged',
  'newer',
  'too-large',
  'mismatch',
  'reserved-name',
  'mac',
  'link',
  'gallery-offline',
  'gallery-untrusted',
  'gallery-missing',
  'gallery-local-only',
  'gallery-unavailable',
  'blocked',
]);

/** Message key for a refused file, or null when the error isn't one of ours. */
export function packageErrorKey(error: unknown): string | null {
  const text = error instanceof Error ? error.message : String(error);
  const code = text.split(':')[0];
  return REFUSALS.has(code) ? `apps.package.error.${code}` : null;
}

export function packageErrorText(error: unknown, t: (key: string) => string): string {
  const key = packageErrorKey(error);
  return key ? t(key) : error instanceof Error ? error.message : String(error);
}

/** The first `.conduitapp` file among dropped paths. */
export function appPackagePath(paths: readonly string[]): string | null {
  return paths.find((p) => /\.conduitapp$/i.test(p)) ?? null;
}
