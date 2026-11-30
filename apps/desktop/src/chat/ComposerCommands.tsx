import type { CommandLevel } from '@conduit/config-schema';
import type { ChatCommands } from '../ipc/contracts';
import { useT } from '../i18n';
import { fitPopover } from './fitPopover';
import { CommandRuleList } from '../workflows/CommandRuleList';

interface ComposerCommandsProps {
  open: boolean;
  commands: ChatCommands;
  onClose: () => void;
  onChange: (level: CommandLevel) => void;
  /** Add or remove one of the folder's "always allow" rules; resolves true when saved. */
  onRuleChange?: (rule: string, add: boolean) => Promise<boolean>;
  /** What the last refused rule change said. */
  ruleError?: string | null;
}

/** Whether the chat's command picker shows at all: Settings lets chats run
 *  commands and the chat has a working folder. */
export function commandsPickerAvailable(commands: ChatCommands | null | undefined): commands is ChatCommands {
  return Boolean(commands && commands.allowed && commands.folder);
}

/** A chat's command level: Off, Ask first, Work in this folder, or Full access. */
export function ComposerCommands({ open, commands, onClose, onChange, onRuleChange, ruleError = null }: ComposerCommandsProps) {
  const t = useT();
  if (!open) return null;
  const options: { level: CommandLevel; label: string; hint: string }[] = [
    { level: 'off', label: t('chat.commands.level.off'), hint: t('chat.commands.level.offHint') },
    { level: 'ask', label: t('chat.commands.level.ask'), hint: t('chat.commands.level.askHint') },
    {
      level: 'folder',
      label: t('chat.commands.level.folder'),
      hint: t(commands.sandboxed ? 'chat.commands.level.folderHint' : 'chat.commands.level.folderHintNoSandbox'),
    },
    { level: 'full', label: t('chat.commands.level.full'), hint: t('chat.commands.level.fullHint') },
  ];
  return (
    <div
      id="composer-commands"
      role="dialog"
      aria-label={t('chat.commands.ariaLabel')}
      className="chat-settings-pop composer-commands-pop"
      ref={fitPopover}
    >
      <p className="chat-settings-pop-lead">{t('chat.commands.intro')}</p>
      <ul className="composer-skill-list composer-commands-list" role="radiogroup" aria-label={t('chat.commands.ariaLabel')}>
        {options.map((o) => (
          <li key={o.level}>
            <label className="composer-commands-option">
              <input
                type="radio"
                name="chat-commands-level"
                checked={commands.level === o.level}
                onChange={() => onChange(o.level)}
              />
              <span>
                <b>{o.label}</b>
                <small>{o.hint}</small>
              </span>
            </label>
          </li>
        ))}
      </ul>
      <p className="chat-settings-pop-lead">{t('chat.commands.card.folder', { folder: commands.folder ?? '' })}</p>
      {onRuleChange && commands.level !== 'off' ? (
        <CommandRuleList
          label={t('chat.commands.rules.label')}
          hint={t('chat.commands.rules.hint')}
          rules={commands.rules ?? []}
          busy={false}
          error={ruleError}
          // i18n-exempt: a command line, the same in every language
          placeholder="pnpm install *"
          onAdd={(rule) => onRuleChange(rule, true)}
          onRemove={(rule) => void onRuleChange(rule, false)}
        />
      ) : null}
      <div className="chat-settings-pop-actions">
        <button className="btn ghost" type="button" onClick={onClose}>
          {t('common.actions.close')}
        </button>
      </div>
    </div>
  );
}
