import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, fireEvent, render } from '@testing-library/react';
import type { MotionExportProgress } from '../../ipc/contracts';
import { OFFLINE_ARTIFACT_CSP } from '../buildArtifactCsp';
import { HtmlArtifactRenderer } from '../HtmlArtifactRenderer';
import { exportFraction } from './useMotionExport';

const exportMotionVideo = vi.fn();
const cancelMotionExport = vi.fn(async (_jobId: string) => {});
vi.mock('../../ipc/client', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../../ipc/client')>()),
  exportMotionVideo: (...args: unknown[]) => exportMotionVideo(...args),
  cancelMotionExport: (jobId: string) => cancelMotionExport(jobId),
}));

const motionHtml =
  '<meta name="conduit-motion" content="size=16:9; fps=30">' +
  '<section data-scene="a" data-duration="2"><h1>Hi</h1></section>';

let platform = 'Win32';
beforeEach(() => {
  platform = 'Win32';
  vi.spyOn(navigator, 'platform', 'get').mockImplementation(() => platform);
  vi.spyOn(window, 'requestAnimationFrame').mockImplementation(() => 1);
  exportMotionVideo.mockReset();
  cancelMotionExport.mockClear();
});
afterEach(() => vi.restoreAllMocks());

/** Open the save menu and pick a format. */
function saveAs(view: ReturnType<typeof render>, item: 'MP4 video' | 'Animated GIF' = 'MP4 video') {
  fireEvent.click(view.getByRole('button', { name: 'Save as video' }));
  fireEvent.click(view.getByRole('menuitem', { name: item }));
}

/** A motion page whose frame has reported its info, so the bar is ready. */
function renderReady(props: { title?: string; allowlist?: string[] } = {}) {
  const view = render(<HtmlArtifactRenderer html={motionHtml} allowlist={props.allowlist ?? []} title={props.title} />);
  const iframe = view.container.querySelector('iframe')!;
  vi.spyOn(iframe.contentWindow!, 'postMessage').mockImplementation(() => {});
  fireEvent.load(iframe);
  act(() => {
    window.dispatchEvent(
      new MessageEvent('message', {
        data: {
          type: 'conduit:motion/info',
          info: { duration: 2, fps: 30, width: 1920, height: 1080, poster: 0, scenes: [] },
        },
        source: iframe.contentWindow,
      }),
    );
  });
  return view;
}

describe('saving a motion page as a video', () => {
  it('sends the document the player shows, offline, named after the page', async () => {
    exportMotionVideo.mockResolvedValue('C:\\Videos\\Tides.mp4');
    const view = renderReady({ title: 'Tides', allowlist: ['https://cdn.example.com'] });
    const { findByText } = view;
    saveAs(view);
    expect(exportMotionVideo).toHaveBeenCalledTimes(1);
    const [jobId, doc, format, title, dialogTitle, filter] = exportMotionVideo.mock.calls[0] as string[];
    expect(format).toBe('mp4');
    expect(jobId).toBeTruthy();
    expect(doc).toContain('__conduitMotion');
    expect(doc).toContain('"w":1920,"h":1080');
    expect(doc).toContain('https://cdn.example.com');
    // No network bridge and no page bridge: nothing answers them there.
    expect(doc).not.toContain('conduit:artifact-fetch');
    expect(doc).not.toContain('window.conduit=');
    expect(title).toBe('Tides');
    expect(dialogTitle).toBe('Save the animation as a video');
    expect(filter).toBe('MP4');
    expect(await findByText('Saved Tides.mp4')).toBeTruthy();
  });

  it('shows progress while saving and stops when asked', async () => {
    let report: (p: MotionExportProgress) => void = () => {};
    let finish: (v: string | null) => void = () => {};
    exportMotionVideo.mockImplementation(
      (...args: unknown[]) => {
        const onProgress = args[6] as (p: MotionExportProgress) => void;
        report = onProgress;
        return new Promise((resolve) => (finish = resolve));
      },
    );
    const view = renderReady();
    const { getByRole, getByText, queryByRole } = view;
    saveAs(view);
    expect(getByText('Preparing the video…')).toBeTruthy();
    act(() => report({ phase: 'rendering', framesDone: 30, framesTotal: 60 }));
    expect(getByText('Saving the video… 50%')).toBeTruthy();
    expect(queryByRole('button', { name: 'Save as video' })).toBeNull();
    fireEvent.click(getByRole('button', { name: 'Stop saving' }));
    const jobId = exportMotionVideo.mock.calls[0][0];
    expect(cancelMotionExport).toHaveBeenCalledWith(jobId);
    // A cancelled export resolves null: the bar goes back to its button.
    await act(async () => finish(null));
    expect(getByRole('button', { name: 'Save as video' })).toBeTruthy();
    expect(queryByRole('status')).toBeNull();
  });

  it('says why when saving fails', async () => {
    exportMotionVideo.mockRejectedValue(new Error('This animation is longer than 120 seconds.'));
    const view = renderReady();
    saveAs(view);
    expect(await view.findByText("Couldn't save the video. This animation is longer than 120 seconds.")).toBeTruthy();
  });

  it('an export still running when the page goes away is stopped', () => {
    exportMotionVideo.mockReturnValue(new Promise(() => {}));
    const view = renderReady();
    saveAs(view);
    view.unmount();
    expect(cancelMotionExport).toHaveBeenCalledWith(exportMotionVideo.mock.calls[0][0]);
  });

  it('offers no button where a video cannot be saved yet', () => {
    platform = 'MacIntel';
    const { queryByRole, getByRole } = renderReady();
    expect(getByRole('group', { name: 'Animation controls' })).toBeTruthy();
    expect(queryByRole('button', { name: 'Save as video' })).toBeNull();
  });

  it('the CSP of an ordinary motion page is the offline one', () => {
    exportMotionVideo.mockResolvedValue(null);
    saveAs(renderReady());
    expect(exportMotionVideo.mock.calls[0][1]).toContain(OFFLINE_ARTIFACT_CSP);
  });

  it('saves a GIF from the same menu', async () => {
    exportMotionVideo.mockResolvedValue('C:\\Videos\\Tides.gif');
    const view = renderReady({ title: 'Tides' });
    saveAs(view, 'Animated GIF');
    const [, , format, , dialogTitle, filter] = exportMotionVideo.mock.calls[0] as string[];
    expect([format, dialogTitle, filter]).toEqual(['gif', 'Save the animation as a GIF', 'GIF']);
    expect(await view.findByText('Saved Tides.gif')).toBeTruthy();
  });
});

describe('exportFraction', () => {
  it('is frames written over all frames, 0 before anything is known', () => {
    expect(exportFraction(null)).toBe(0);
    expect(exportFraction({ phase: 'preparing', framesDone: 0, framesTotal: 0 })).toBe(0);
    expect(exportFraction({ phase: 'rendering', framesDone: 15, framesTotal: 60 })).toBe(0.25);
    expect(exportFraction({ phase: 'finishing', framesDone: 60, framesTotal: 60 })).toBe(1);
  });
});
