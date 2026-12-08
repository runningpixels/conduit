/// Saving a motion page as a video from its player bar (`export_motion_video`).
///
/// The document sent is the one the player shows, built on demand by the
/// renderer (`buildDocument`), so the video matches the app. The result is
/// shown in the bar itself: the renderer has no status line of its own.

import { useCallback, useEffect, useRef, useState } from 'react';
import { useT } from '../../i18n';
import { cancelMotionExport, exportMotionVideo } from '../../ipc/client';
import type { MotionExportFormat, MotionExportProgress } from '../../ipc/contracts';
import { isWindowsPlatform } from '../../lib/shortcuts';

export type MotionExportState =
  | { status: 'idle' }
  | { status: 'saving'; progress: MotionExportProgress | null }
  | { status: 'saved'; name: string }
  | { status: 'failed'; reason: string };

export interface MotionExporter {
  state: MotionExportState;
  save: (format: MotionExportFormat) => void;
  cancel: () => void;
}

/** How long "Saved …" or an error stays in the bar. */
const NOTICE_MS = 8000;

function newJobId(): string {
  return typeof crypto !== 'undefined' && 'randomUUID' in crypto
    ? crypto.randomUUID()
    : `job-${Date.now()}-${Math.random().toString(36).slice(2)}`;
}

/** The fraction saved, 0–1: frames written of all frames. */
export function exportFraction(progress: MotionExportProgress | null): number {
  if (!progress || progress.framesTotal <= 0) return 0;
  return Math.min(1, progress.framesDone / progress.framesTotal);
}

/**
 * Null where export isn't available (not Windows yet), so the bar shows no
 * button at all.
 */
export function useMotionExport(buildDocument: () => string, title: string): MotionExporter | null {
  const t = useT();
  const [state, setState] = useState<MotionExportState>({ status: 'idle' });
  const jobRef = useRef<string | null>(null);
  const buildRef = useRef(buildDocument);
  buildRef.current = buildDocument;
  const titleRef = useRef(title);
  titleRef.current = title;

  // A notice clears itself.
  useEffect(() => {
    if (state.status !== 'saved' && state.status !== 'failed') return;
    const timer = setTimeout(() => setState({ status: 'idle' }), NOTICE_MS);
    return () => clearTimeout(timer);
  }, [state]);

  // Leaving the page stops an export it started.
  useEffect(
    () => () => {
      if (jobRef.current) void cancelMotionExport(jobRef.current).catch(() => {});
    },
    [],
  );

  const save = useCallback((format: MotionExportFormat) => {
    if (jobRef.current) return;
    const jobId = newJobId();
    jobRef.current = jobId;
    setState({ status: 'saving', progress: null });
    void (async () => {
      try {
        const saved = await exportMotionVideo(
          jobId,
          buildRef.current(),
          format,
          titleRef.current,
          t(format === 'gif' ? 'artifacts.motion.saveGifDialog' : 'artifacts.motion.saveVideoDialog'),
          // Format names are not translated (D7).
          format === 'gif' ? 'GIF' : 'MP4',
          (progress) => {
            if (jobRef.current === jobId) setState({ status: 'saving', progress });
          },
        );
        if (jobRef.current !== jobId) return;
        setState(
          saved === null ? { status: 'idle' } : { status: 'saved', name: saved.split(/[\\/]/).pop() ?? saved },
        );
      } catch (error) {
        if (jobRef.current !== jobId) return;
        setState({ status: 'failed', reason: error instanceof Error ? error.message : String(error) });
      } finally {
        if (jobRef.current === jobId) jobRef.current = null;
      }
    })();
  }, [t]);

  const cancel = useCallback(() => {
    const jobId = jobRef.current;
    if (!jobId) return;
    void cancelMotionExport(jobId).catch(() => {});
  }, []);

  if (!isWindowsPlatform()) return null;
  return { state, save, cancel };
}
