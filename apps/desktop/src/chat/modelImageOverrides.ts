import type { AppSettings, ModelImageInputOverride } from '../ipc/contracts';

/**
 * The user's per-model answer to "does this model accept images?"
 * (Settings → Chat, or the composer chip). Rust applies it first in
 * `AppState::model_sees_images`; these helpers only read and edit the list.
 */

/** The user's answer for this model, or `null` for automatic. */
export function imageOverrideFor(
  settings: Pick<AppSettings, 'modelImageInputOverrides'>,
  providerId: string,
  modelId: string,
): boolean | null {
  const provider = providerId.trim();
  const model = modelId.trim();
  const entry = (settings.modelImageInputOverrides ?? []).find(
    (o) => o.providerId === provider && o.modelId === model,
  );
  return entry ? entry.acceptsImages : null;
}

/** The list with this model set to `value`, or removed (automatic) for `null`. */
export function withImageOverride(
  overrides: ModelImageInputOverride[] | null | undefined,
  providerId: string,
  modelId: string,
  value: boolean | null,
): ModelImageInputOverride[] {
  const provider = providerId.trim();
  const model = modelId.trim();
  const rest = (overrides ?? []).filter((o) => !(o.providerId === provider && o.modelId === model));
  return value === null ? rest : [...rest, { providerId: provider, modelId: model, acceptsImages: value }];
}
