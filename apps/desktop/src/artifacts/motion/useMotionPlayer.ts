/// Host side of motion playback: the clock the player bar shows and the seeks
/// it sends into the frame.
///
/// Playing means "seek to wall-clock time since play, every animation frame",
/// but never more than one seek in flight: while the frame is still painting
/// the last one, only the newest wanted time is kept. A slow page drops frames
/// instead of falling behind, and what you scrub is exactly what an export of
/// that time renders, since both go through the frame's one `seek`.
///
/// A page that used timers or frame callbacks (`stateful` in the frame's
/// reply) can't be wound back: a backward seek reloads the frame and seeks
/// forward to the time from the start.

import { useCallback, useEffect, useRef, useState } from 'react';
import { MOTION_MESSAGE, type MotionFrameMessage, type MotionInfo } from './motionMessages';

export interface MotionPlayerOptions {
  /** Posts a message into the frame (the renderer knows the window and origin). */
  post: (message: unknown) => void;
  /** Start paused on the poster frame instead of playing. */
  reduceMotion: boolean;
  /** Replace the frame with a fresh load of the same document. */
  reload: () => void;
}

export interface MotionPlayer {
  info: MotionInfo | null;
  /** The time of the frame on screen. */
  time: number;
  playing: boolean;
  loop: boolean;
  play: () => void;
  pause: () => void;
  toggle: () => void;
  seek: (t: number) => void;
  /** Moves by whole frames (negative = back); pauses. */
  step: (frames: number) => void;
  setLoop: (loop: boolean) => void;
  /** Feed every validated message from this frame. */
  onMessage: (message: MotionFrameMessage) => void;
  /** Call when the frame (re)loads. */
  onFrameLoad: () => void;
}

const EPS = 1e-6;

export function useMotionPlayer({ post, reduceMotion, reload }: MotionPlayerOptions): MotionPlayer {
  const [info, setInfo] = useState<MotionInfo | null>(null);
  const [time, setTime] = useState(0);
  const [playing, setPlaying] = useState(false);
  const [loop, setLoop] = useState(true);

  const postRef = useRef(post);
  postRef.current = post;
  const reloadRef = useRef(reload);
  reloadRef.current = reload;
  const reduceRef = useRef(reduceMotion);
  reduceRef.current = reduceMotion;

  const s = useRef({
    info: null as MotionInfo | null,
    shown: 0, // time of the frame on screen
    nextId: 1,
    pending: null as number | null, // seek in flight
    wanted: null as number | null, // newest time wanted while one is in flight
    stateful: false,
    playing: false,
    loop: true,
    startWall: 0,
    startT: 0,
    raf: 0,
    booted: false, // first info of this frame load handled
    resume: null as { t: number; play: boolean } | null, // after a reload
  });

  const send = useCallback((t: number) => {
    const st = s.current;
    // Until this frame load has said hello back, nothing is listening yet.
    if (!st.booted) {
      if (!st.resume) st.wanted = t;
      return;
    }
    if (st.pending != null) {
      st.wanted = t;
      return;
    }
    if (st.stateful && t < st.shown - EPS) {
      // Can't rewind this page: start it over and come forward.
      st.resume = { t, play: st.playing };
      st.wanted = null;
      st.booted = false;
      reloadRef.current();
      return;
    }
    const id = st.nextId++;
    st.pending = id;
    postRef.current({ type: MOTION_MESSAGE.seek, id, t });
  }, []);

  const stopTicking = useCallback(() => {
    const st = s.current;
    if (st.raf) cancelAnimationFrame(st.raf);
    st.raf = 0;
  }, []);

  const tick = useCallback(() => {
    const st = s.current;
    st.raf = 0;
    if (!st.playing || !st.info) return;
    const duration = st.info.duration;
    let target = st.startT + (performance.now() - st.startWall) / 1000;
    if (target >= duration) {
      if (st.loop && duration > 0) {
        st.startT = 0;
        st.startWall = performance.now();
        target = 0;
      } else {
        target = duration;
        st.playing = false;
        setPlaying(false);
      }
    }
    send(target);
    if (st.playing) st.raf = requestAnimationFrame(tick);
  }, [send]);

  const play = useCallback(() => {
    const st = s.current;
    if (!st.info) return;
    const atEnd = st.shown >= st.info.duration - EPS;
    st.startT = atEnd ? 0 : st.shown;
    st.startWall = performance.now();
    st.playing = true;
    setPlaying(true);
    stopTicking();
    st.raf = requestAnimationFrame(tick);
  }, [stopTicking, tick]);

  const pause = useCallback(() => {
    const st = s.current;
    st.playing = false;
    setPlaying(false);
    stopTicking();
  }, [stopTicking]);

  const toggle = useCallback(() => {
    if (s.current.playing) pause();
    else play();
  }, [pause, play]);

  const seek = useCallback(
    (t: number) => {
      const st = s.current;
      const duration = st.info?.duration ?? 0;
      const clamped = Math.max(0, Math.min(duration, t));
      if (st.playing) {
        st.startT = clamped;
        st.startWall = performance.now();
      }
      send(clamped);
    },
    [send],
  );

  const step = useCallback(
    (frames: number) => {
      const st = s.current;
      if (!st.info) return;
      pause();
      const base = st.wanted ?? st.shown;
      const frame = Math.round(base * st.info.fps) + frames;
      seek(frame / st.info.fps);
    },
    [pause, seek],
  );

  const onMessage = useCallback(
    (message: MotionFrameMessage) => {
      const st = s.current;
      if (message.kind === 'info') {
        st.info = message.info;
        setInfo(message.info);
        if (st.booted) return; // scenes changed under a running page
        st.booted = true;
        const resume = st.resume ?? (st.wanted != null ? { t: st.wanted, play: st.playing } : null);
        st.resume = null;
        st.shown = 0;
        st.pending = null;
        st.wanted = null;
        if (resume) {
          send(Math.min(resume.t, message.info.duration));
          if (resume.play) {
            st.startT = resume.t;
            st.startWall = performance.now();
          }
          return;
        }
        if (reduceRef.current) {
          send(message.info.poster);
        } else {
          send(0);
          play();
        }
        return;
      }
      if (message.id !== st.pending) return; // from a frame we've since replaced
      st.pending = null;
      st.shown = message.t;
      st.stateful = message.stateful;
      setTime(message.t);
      if (st.wanted != null) {
        const next = st.wanted;
        st.wanted = null;
        send(next);
      }
    },
    [play, send],
  );

  const onFrameLoad = useCallback(() => {
    const st = s.current;
    st.pending = null;
    st.wanted = null;
    st.booted = false;
    st.stateful = false;
    postRef.current({ type: MOTION_MESSAGE.hello });
  }, []);

  const setLoopBoth = useCallback((value: boolean) => {
    s.current.loop = value;
    setLoop(value);
  }, []);

  // A hidden window or panel stops playing (and stays stopped).
  useEffect(() => {
    const onVisibility = () => {
      if (document.hidden) pause();
    };
    document.addEventListener('visibilitychange', onVisibility);
    return () => document.removeEventListener('visibilitychange', onVisibility);
  }, [pause]);

  useEffect(() => stopTicking, [stopTicking]);

  return { info, time, playing, loop, play, pause, toggle, seek, step, setLoop: setLoopBoth, onMessage, onFrameLoad };
}
