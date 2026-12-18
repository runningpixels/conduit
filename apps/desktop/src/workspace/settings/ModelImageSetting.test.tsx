import { describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen } from '@testing-library/react';
import type { AppSettings } from '../../ipc/contracts';
import { ModelImageSetting } from './ModelImageSetting';

const settings = {
  activeProvider: 'lmstudio',
  activeModel: 'qwen2-7b',
  modelImageInputOverrides: [{ providerId: 'ollama', modelId: 'gemma3:4b', acceptsImages: true }],
} as unknown as AppSettings;

describe('Settings → Chat → Images', () => {
  it('sets the default model, keeping other models', () => {
    const save = vi.fn();
    render(<ModelImageSetting settings={settings} save={save} />);
    const select = screen.getByRole('combobox', { name: 'Images' });
    expect(select).toHaveValue('auto');
    fireEvent.change(select, { target: { value: 'off' } });
    expect(save).toHaveBeenCalledWith(
      expect.objectContaining({
        modelImageInputOverrides: [
          { providerId: 'ollama', modelId: 'gemma3:4b', acceptsImages: true },
          { providerId: 'lmstudio', modelId: 'qwen2-7b', acceptsImages: false },
        ],
      }),
    );
  });

  it('lists other models set before, and puts one back on automatic', () => {
    const save = vi.fn();
    render(<ModelImageSetting settings={settings} save={save} />);
    expect(screen.getByText('gemma3:4b')).toBeInTheDocument();
    expect(screen.getByText('ollama · accepts images')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Automatic' }));
    expect(save).toHaveBeenCalledWith(expect.objectContaining({ modelImageInputOverrides: [] }));
  });
});
