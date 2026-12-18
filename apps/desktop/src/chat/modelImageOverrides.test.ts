import { describe, expect, it } from 'vitest';
import { imageOverrideFor, withImageOverride } from './modelImageOverrides';
import { deliveryKeyFor } from './composerTypes';

describe('per-model image settings', () => {
  const list = [
    { providerId: 'ollama', modelId: 'qwen3.5:9b', acceptsImages: false },
    { providerId: 'lmstudio', modelId: 'llava', acceptsImages: true },
  ];

  it('reads the setting for one model, null when there is none', () => {
    expect(imageOverrideFor({ modelImageInputOverrides: list }, 'ollama', 'qwen3.5:9b')).toBe(false);
    expect(imageOverrideFor({ modelImageInputOverrides: list }, ' lmstudio ', 'llava')).toBe(true);
    expect(imageOverrideFor({ modelImageInputOverrides: list }, 'ollama', 'gemma3:4b')).toBeNull();
    expect(imageOverrideFor({ modelImageInputOverrides: null }, 'ollama', 'qwen3.5:9b')).toBeNull();
  });

  it('sets, replaces and clears one model without touching the others', () => {
    const on = withImageOverride(list, 'ollama', 'qwen3.5:9b', true);
    expect(on).toHaveLength(2);
    expect(imageOverrideFor({ modelImageInputOverrides: on }, 'ollama', 'qwen3.5:9b')).toBe(true);
    const cleared = withImageOverride(on, 'ollama', 'qwen3.5:9b', null);
    expect(cleared).toEqual([list[1]]);
    expect(withImageOverride(undefined, 'jan', 'm', false)).toEqual([
      { providerId: 'jan', modelId: 'm', acceptsImages: false },
    ]);
  });

  it('makes the delivery key change with the setting', () => {
    expect(deliveryKeyFor('ollama', 'm')).toBe('ollama/m');
    expect(deliveryKeyFor('ollama', 'm', true)).not.toBe(deliveryKeyFor('ollama', 'm', false));
    expect(deliveryKeyFor('ollama', 'm', null)).toBe('ollama/m');
  });
});
