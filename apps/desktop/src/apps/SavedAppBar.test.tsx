import { describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { SavedAppBar } from './SavedAppBar';
import type { AppSummary } from '../ipc/contracts';

const app: AppSummary = {
  id: 'a1',
  name: 'Rates',
  category: 'live-data',
  version: '1.0.0',
  origin: 'saved',
  hosts: [],
  storage: false,
  llm: false,
  sourceArtifactId: 'art1',
  sourceChanged: false,
  createdAt: '2026-12-01T00:00:00Z',
  updatedAt: '2026-12-01T00:00:00Z',
  inputs: [],
  inputsMissing: false,
};

describe('SavedAppBar', () => {
  it('names the app and offers no update while the page matches it', () => {
    const onOpenApp = vi.fn();
    render(<SavedAppBar app={app} onUpdate={vi.fn()} onOpenApp={onOpenApp} />);
    expect(screen.getByText(/This page is the app “Rates” \(v1\.0\.0\)/)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Update app' })).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: 'Open app' }));
    expect(onOpenApp).toHaveBeenCalledWith(app);
  });

  it('offers Update app once the page changed, and waits for a page still being written', async () => {
    const onUpdate = vi.fn(async () => {});
    const changed = { ...app, sourceChanged: true };
    const { rerender } = render(<SavedAppBar app={changed} writing onUpdate={onUpdate} onOpenApp={vi.fn()} />);
    expect(screen.getByRole('button', { name: 'Update app' })).toBeDisabled();
    rerender(<SavedAppBar app={changed} onUpdate={onUpdate} onOpenApp={vi.fn()} />);
    fireEvent.click(screen.getByRole('button', { name: 'Update app' }));
    await waitFor(() => expect(onUpdate).toHaveBeenCalledWith(changed));
  });
});
