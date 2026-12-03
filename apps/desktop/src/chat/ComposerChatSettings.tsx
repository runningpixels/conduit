import { useCallback, useEffect, useId, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import type { GenerationControls } from '@conduit/config-schema';
import {
  draftFromControls,
  emptyGenerationDraft,
  GenerationFields,
  parseGenerationDraft,
} from './GenerationFields';
import { useT } from '../i18n';
import type { ConversationProject } from '../ipc/contracts';
import { projectHasSettings } from './projectSummary';
import { useFocusTrap } from '../shell/useFocusTrap';

interface ComposerChatSettingsProps {
  open: boolean;
  streaming: boolean;
  defaults: { generationControls?: GenerationControls | null; userInstructions?: string | null };
  override: { generationControls?: GenerationControls | null; userInstructions?: string | null };
  /** The project the chat is in; what it adds is listed. */
  project?: ConversationProject | null;
  onOpenProjectSettings?: (folderId: string) => void;
  onClose: () => void;
  onSave: (
    generationControls: GenerationControls | null,
    userInstructions: string | null,
  ) => void;
  onOpenSettingsDefaults?: () => void;
}

/** Per-conversation generation + instructions dialog (t0-6).
 *
 * A dialog over the window, like the model picker, not a popover above the
 * composer: six fields with their hints ran taller than the corner it opened
 * in, so it scrolled inside a narrow box over the conversation.
 *
 * Generation controls fall back to the Settings defaults, so the form starts
 * from them. Instructions stack instead (Settings, then the project, then the
 * chat), so the field holds only the chat's own and the others are listed:
 * starting it from the Settings text would send that text twice once saved. */
export function ComposerChatSettings({
  open,
  streaming,
  defaults,
  override,
  project = null,
  onOpenProjectSettings,
  onClose,
  onSave,
  onOpenSettingsDefaults,
}: ComposerChatSettingsProps) {
  const t = useT();
  const [draft, setDraft] = useState(() =>
    draftFromControls(
      override.generationControls ?? defaults.generationControls,
      override.userInstructions ?? null,
    ),
  );
  const [error, setError] = useState<string | null>(null);
  const titleId = useId();
  const dialogRef = useRef<HTMLDivElement>(null);
  const close = useCallback(() => onClose(), [onClose]);

  useFocusTrap(dialogRef, open);
  useEffect(() => {
    if (open) dialogRef.current?.querySelector<HTMLElement>('input, textarea, select')?.focus();
  }, [open]);

  // Escape closes without saving. Capture phase and stopped, so it never
  // reaches the panels underneath (the document panel closes its artifact on
  // Escape) or the shell's stop-the-turn.
  useEffect(() => {
    if (!open) return;
    function onKeyDown(event: globalThis.KeyboardEvent) {
      if (event.key !== 'Escape') return;
      event.preventDefault();
      event.stopPropagation();
      close();
    }
    document.addEventListener('keydown', onKeyDown, true);
    return () => document.removeEventListener('keydown', onKeyDown, true);
  }, [open, close]);

  useEffect(() => {
    if (!open) return;
    setError(null);
    setDraft(
      draftFromControls(
        override.generationControls ?? defaults.generationControls,
        override.userInstructions ?? null,
      ),
    );
  }, [open, override.generationControls, override.userInstructions, defaults.generationControls]);

  if (!open) return null;

  const hasOverride = Boolean(override.generationControls || override.userInstructions);
  const fromSettings = Boolean(defaults.userInstructions?.trim());
  const fromProject = project && projectHasSettings(project) ? project : null;

  function save() {
    const parsed = parseGenerationDraft(draft);
    if (parsed.errorId) {
      setError(t(parsed.errorId, parsed.errorParams));
      return;
    }
    onSave(parsed.controls, parsed.userInstructions);
    onClose();
  }

  function useDefaults() {
    onSave(null, null);
    setDraft(emptyGenerationDraft());
    onClose();
  }

  const dialog = (
    <div
      className="cu-dialog-backdrop chat-settings-backdrop"
      role="presentation"
      onMouseDown={(event) => {
        if (event.target === event.currentTarget) close();
      }}
    >
      <div
        id="composer-chat-settings"
        ref={dialogRef}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        className="cu-dialog chat-settings-dialog"
      >
        <div className="chat-settings-head">
          <h2 className="cu-dialog-title" id={titleId}>
            {t('chat.composerSettings.ariaLabel')}
          </h2>
          <button
            type="button"
            className="iconbtn"
            aria-label={t('common.actions.close')}
            title={t('common.actions.close')}
            onClick={close}
          >
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth={1.8} strokeLinecap="round" aria-hidden="true">
              <path d="M6 6l12 12M18 6 6 18" />
            </svg>
          </button>
        </div>
        <div className="chat-settings-body scroll">
          <p className="chat-settings-pop-lead">
            {hasOverride ? t('chat.composerSettings.overrideLead') : t('chat.composerSettings.defaultLead')}
          </p>
          <GenerationFields draft={draft} onChange={setDraft} idPrefix="chat-gen" />
          {fromSettings || fromProject ? (
            <div className="chat-settings-pop-also">
              <p>{t('chat.composerSettings.alsoUsed')}</p>
              <ul>
                {fromSettings ? <li>{t('chat.composerSettings.fromSettings')}</li> : null}
                {fromProject?.userInstructions?.trim() ? (
                  <li>{t('chat.composerSettings.projectInstructions', { name: fromProject.name })}</li>
                ) : null}
                {fromProject && fromProject.collectionIds.length > 0 ? (
                  <li>
                    {t('chat.composerSettings.projectCollections', {
                      name: fromProject.name,
                      count: fromProject.collectionIds.length,
                    })}
                  </li>
                ) : null}
                {fromProject && fromProject.skillIds.length > 0 ? (
                  <li>
                    {t('chat.composerSettings.projectSkills', { name: fromProject.name, count: fromProject.skillIds.length })}
                  </li>
                ) : null}
              </ul>
              {fromProject && onOpenProjectSettings ? (
                <button
                  className="btn ghost"
                  type="button"
                  onClick={() => {
                    onClose();
                    onOpenProjectSettings(fromProject.folderId);
                  }}
                >
                  {t('shell.sidebar.folder.projectSettings')}
                </button>
              ) : null}
            </div>
          ) : null}
          {error ? (
            <p className="chat-settings-pop-error" role="alert">
              {error}
            </p>
          ) : null}
        </div>
        <div className="chat-settings-foot">
          {onOpenSettingsDefaults ? (
            <button
              className="btn ghost chat-settings-foot-aside"
              type="button"
              onClick={() => {
                onClose();
                onOpenSettingsDefaults();
              }}
            >
              {t('chat.composerSettings.defaultsInSettings')}
            </button>
          ) : null}
          <button className="btn ghost" type="button" onClick={onClose}>
            {t('common.actions.cancel')}
          </button>
          <button className="btn ghost" type="button" disabled={streaming} onClick={useDefaults}>
            {t('chat.composerSettings.useDefaults')}
          </button>
          <button className="btn primary" type="button" disabled={streaming} onClick={save}>
            {t('chat.composerSettings.save')}
          </button>
        </div>
      </div>
    </div>
  );

  // Portalled: the composer sits inside containers that clip and contain
  // layout, which would trap a fixed backdrop inside them.
  return createPortal(dialog, document.body);
}
