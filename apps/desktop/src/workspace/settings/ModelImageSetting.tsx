import type { AppSettings } from '../../ipc/contracts';
import { useT } from '../../i18n';
import { imageOverrideFor, withImageOverride } from '../../chat/modelImageOverrides';

/**
 * Settings → Chat: whether the default model accepts images. Automatic uses
 * what the provider reports (OpenRouter, Ollama) or the model's name; the
 * other two choices are for servers that report nothing (LM Studio,
 * llama.cpp, vLLM, Jan) or report it wrong. Other models the user set are
 * listed below so a choice made from the composer chip can be undone here.
 */
export function ModelImageSetting({
  settings,
  save,
}: {
  settings: AppSettings;
  save: (next: AppSettings) => void;
}) {
  const t = useT();
  const provider = settings.activeProvider;
  const model = settings.activeModel;
  const current = imageOverrideFor(settings, provider, model);
  const set = (providerId: string, modelId: string, value: boolean | null) =>
    save({
      ...settings,
      modelImageInputOverrides: withImageOverride(settings.modelImageInputOverrides, providerId, modelId, value),
    });
  const others = (settings.modelImageInputOverrides ?? []).filter(
    (o) => !(o.providerId === provider.trim() && o.modelId === model.trim()),
  );

  return (
    <>
      <div className="srow">
        <span className="srow-text">
          <b>{t('shell.settingsSheet.chat.modelImages.label')}</b>
          <small>{t('shell.settingsSheet.chat.modelImages.help', { model })}</small>
        </span>
        <select
          className="sel"
          aria-label={t('shell.settingsSheet.chat.modelImages.label')}
          value={current === null ? 'auto' : current ? 'on' : 'off'}
          onChange={(e) => set(provider, model, e.target.value === 'auto' ? null : e.target.value === 'on')}
        >
          <option value="auto">{t('shell.settingsSheet.chat.modelImages.auto')}</option>
          <option value="on">{t('shell.settingsSheet.chat.modelImages.on')}</option>
          <option value="off">{t('shell.settingsSheet.chat.modelImages.off')}</option>
        </select>
      </div>
      {others.map((o) => (
        <div className="srow" key={`${o.providerId}/${o.modelId}`}>
          <span className="srow-text">
            <b>{o.modelId}</b>
            <small>
              {o.acceptsImages
                ? t('shell.settingsSheet.chat.modelImages.otherOn', { provider: o.providerId })
                : t('shell.settingsSheet.chat.modelImages.otherOff', { provider: o.providerId })}
            </small>
          </span>
          <button type="button" className="btn ghost" onClick={() => set(o.providerId, o.modelId, null)}>
            {t('shell.settingsSheet.chat.modelImages.reset')}
          </button>
        </div>
      ))}
    </>
  );
}
