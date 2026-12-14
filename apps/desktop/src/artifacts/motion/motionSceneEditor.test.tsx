import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, fireEvent, render, waitFor } from '@testing-library/react';
import { HtmlArtifactRenderer } from '../HtmlArtifactRenderer';

const motionHtml =
  '<meta name="conduit-motion" content="size=16:9; fps=30">' +
  '<section data-scene="intro" data-duration="2" data-label="Intro"><h1>Hi</h1></section>' +
  '<section data-scene="chart" data-duration="3"><svg></svg></section>';

const SCENES = [
  { id: 'intro', label: 'Intro', start: 0, duration: 2 },
  { id: 'chart', label: '', start: 2, duration: 3 },
];

beforeEach(() => {
  vi.spyOn(window, 'requestAnimationFrame').mockImplementation(() => 1);
});
afterEach(() => vi.restoreAllMocks());

function renderReady(props: { html?: string; onSaveHtml?: (html: string) => Promise<void> } = {}) {
  const view = render(
    <HtmlArtifactRenderer html={props.html ?? motionHtml} allowlist={[]} onSaveHtml={props.onSaveHtml} />,
  );
  const iframe = view.container.querySelector('iframe')!;
  vi.spyOn(iframe.contentWindow!, 'postMessage').mockImplementation(() => {});
  fireEvent.load(iframe);
  act(() => {
    window.dispatchEvent(
      new MessageEvent('message', {
        data: {
          type: 'conduit:motion/info',
          info: { duration: 5, fps: 30, width: 1920, height: 1080, poster: 0, scenes: SCENES },
        },
        source: iframe.contentWindow,
      }),
    );
  });
  return view;
}

describe('the scene editor', () => {
  it('saves a new length and name into the page', async () => {
    const onSaveHtml = vi.fn(async (_html: string) => {});
    const view = renderReady({ onSaveHtml });
    fireEvent.click(view.getByRole('button', { name: /^Edit scenes/ }));
    const dialog = view.getByRole('dialog', { name: 'Scenes' });
    expect(dialog).toBeTruthy();
    expect(view.getByText('5 s in total')).toBeTruthy();

    fireEvent.change(view.getByLabelText('Length of scene 2 in seconds'), { target: { value: '6' } });
    fireEvent.change(view.getByLabelText('Name of scene 2'), { target: { value: 'Sales' } });
    expect(view.getByText('8 s in total')).toBeTruthy();
    fireEvent.click(view.getByRole('button', { name: 'Save' }));

    await waitFor(() => expect(onSaveHtml).toHaveBeenCalledTimes(1));
    const saved = onSaveHtml.mock.calls[0][0];
    expect(saved).toContain('<section data-scene="chart" data-duration="6" data-label="Sales">');
    expect(saved).toContain('<section data-scene="intro" data-duration="2" data-label="Intro">');
    await waitFor(() => expect(view.queryByRole('dialog')).toBeNull());
  });

  it('keeps Save off until something changes, and Escape closes it', () => {
    const view = renderReady({ onSaveHtml: vi.fn(async () => {}) });
    fireEvent.click(view.getByRole('button', { name: /^Edit scenes/ }));
    expect((view.getByRole('button', { name: 'Save' }) as HTMLButtonElement).disabled).toBe(true);
    fireEvent.keyDown(view.getByLabelText('Name of scene 1'), { key: 'Escape' });
    expect(view.queryByRole('dialog')).toBeNull();
  });

  it('writes nothing when the page no longer matches the scenes shown', async () => {
    const onSaveHtml = vi.fn(async (_html: string) => {});
    // The page has one scene, but the player reported two.
    const view = renderReady({
      html: '<meta name="conduit-motion" content="size=16:9"><section data-scene="intro" data-duration="2"></section>',
      onSaveHtml,
    });
    fireEvent.click(view.getByRole('button', { name: /^Edit scenes/ }));
    fireEvent.change(view.getByLabelText('Length of scene 1 in seconds'), { target: { value: '4' } });
    fireEvent.submit(view.getByRole('dialog', { name: 'Scenes' }));
    expect(await view.findByRole('alert')).toBeTruthy();
    expect(onSaveHtml).not.toHaveBeenCalled();
  });

  it('is not offered where the page cannot be saved', () => {
    const view = renderReady();
    expect(view.queryByRole('button', { name: /^Edit scenes/ })).toBeNull();
    expect(view.getByText('Intro')).toBeTruthy();
  });
});
