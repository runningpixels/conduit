//! H.264 MP4 through Media Foundation's sink writer (Windows). Hardware
//! encoders are used when present. Frames go in as top-down BGRA.

use std::path::Path;

use windows::core::HSTRING;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

use super::ExportSpec;

/// One video being written. Create, `write` every frame in order, `finish`.
/// Lives on one thread: COM and Media Foundation are started for it there.
pub struct Mp4Writer {
    writer: IMFSinkWriter,
    stream: u32,
    spec: ExportSpec,
    /// Set once started, so `Drop` undoes only what `create` did.
    com: bool,
    mf: bool,
}

fn err(what: &str) -> impl Fn(windows::core::Error) -> String + '_ {
    move |e| format!("The video encoder failed ({what}): {e}")
}

impl Mp4Writer {
    /// Start an MP4 at `path`. The container is set explicitly, so the path
    /// need not end in `.mp4` (the export writes to a partial file first).
    pub fn create(path: &Path, spec: &ExportSpec) -> Result<Self, String> {
        unsafe {
            // S_FALSE (already initialised here) is fine; a mode clash is not
            // ours to undo.
            let com = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
            if let Err(e) = MFStartup(MF_VERSION, MFSTARTUP_FULL) {
                if com {
                    CoUninitialize();
                }
                return Err(err("start")(e));
            }
            let mut this = Self::open(path, spec).inspect_err(|_| {
                let _ = MFShutdown();
                if com {
                    CoUninitialize();
                }
            })?;
            this.com = com;
            this.mf = true;
            Ok(this)
        }
    }

    unsafe fn open(path: &Path, spec: &ExportSpec) -> Result<Self, String> {
        let mut attrs: Option<IMFAttributes> = None;
        MFCreateAttributes(&mut attrs, 2).map_err(err("attributes"))?;
        let attrs = attrs.ok_or("The video encoder failed (attributes).")?;
        attrs
            .SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)
            .map_err(err("attributes"))?;
        attrs
            .SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4)
            .map_err(err("attributes"))?;
        let writer = MFCreateSinkWriterFromURL(&HSTRING::from(path.as_os_str()), None, &attrs)
            .map_err(err("file"))?;

        let size = ((spec.width as u64) << 32) | spec.height as u64;
        let rate = ((spec.fps as u64) << 32) | 1;
        let square = (1u64 << 32) | 1;

        let out = MFCreateMediaType().map_err(err("format"))?;
        let set_out = || -> windows::core::Result<()> {
            out.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            out.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)?;
            out.SetUINT32(&MF_MT_AVG_BITRATE, spec.bitrate())?;
            out.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            out.SetUINT64(&MF_MT_FRAME_SIZE, size)?;
            out.SetUINT64(&MF_MT_FRAME_RATE, rate)?;
            out.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, square)
        };
        set_out().map_err(err("format"))?;
        let stream = writer.AddStream(&out).map_err(err("format"))?;

        let input = MFCreateMediaType().map_err(err("input"))?;
        let set_in = || -> windows::core::Result<()> {
            input.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            input.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
            input.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            input.SetUINT64(&MF_MT_FRAME_SIZE, size)?;
            input.SetUINT64(&MF_MT_FRAME_RATE, rate)?;
            input.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, square)?;
            // A positive stride means top-down rows, as the PNGs give them.
            input.SetUINT32(&MF_MT_DEFAULT_STRIDE, spec.width * 4)
        };
        set_in().map_err(err("input"))?;
        writer
            .SetInputMediaType(stream, &input, None)
            .map_err(err("input"))?;
        writer.BeginWriting().map_err(err("start"))?;
        Ok(Self {
            writer,
            stream,
            spec: *spec,
            com: false,
            mf: false,
        })
    }

    /// Write frame `index` (BGRA, `width * height * 4` bytes).
    pub fn write(&mut self, index: u32, bgra: &[u8]) -> Result<(), String> {
        let len = self.spec.width * self.spec.height * 4;
        if bgra.len() != len as usize {
            return Err("A frame had the wrong size.".to_string());
        }
        unsafe {
            let buffer = MFCreateMemoryBuffer(len).map_err(err("frame"))?;
            let mut ptr: *mut u8 = std::ptr::null_mut();
            buffer.Lock(&mut ptr, None, None).map_err(err("frame"))?;
            std::ptr::copy_nonoverlapping(bgra.as_ptr(), ptr, len as usize);
            buffer.Unlock().map_err(err("frame"))?;
            buffer.SetCurrentLength(len).map_err(err("frame"))?;
            let sample = MFCreateSample().map_err(err("frame"))?;
            sample.AddBuffer(&buffer).map_err(err("frame"))?;
            // Exact times in 100 ns units: frame k starts at k * 10^7 / fps.
            let fps = self.spec.fps as i64;
            let start = index as i64 * 10_000_000 / fps;
            let end = (index as i64 + 1) * 10_000_000 / fps;
            sample.SetSampleTime(start).map_err(err("frame"))?;
            sample
                .SetSampleDuration(end - start)
                .map_err(err("frame"))?;
            self.writer
                .WriteSample(self.stream, &sample)
                .map_err(err("frame"))
        }
    }

    /// Close the file. Without this the MP4 is unreadable.
    pub fn finish(self) -> Result<(), String> {
        unsafe { self.writer.Finalize() }.map_err(err("finish"))
    }
}

impl Drop for Mp4Writer {
    fn drop(&mut self) {
        unsafe {
            if self.mf {
                let _ = MFShutdown();
            }
            if self.com {
                CoUninitialize();
            }
        }
    }
}

/// Read an MP4 back: (frames, last frame time in s, width, height). For tests
/// and the live check.
pub fn probe(path: &Path) -> Result<(u32, f64, u32, u32), String> {
    unsafe {
        let com = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        MFStartup(MF_VERSION, MFSTARTUP_FULL).map_err(err("start"))?;
        let result = (|| -> windows::core::Result<(u32, f64, u32, u32)> {
            let reader = MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), None)?;
            let stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
            let size = reader
                .GetNativeMediaType(stream, 0)?
                .GetUINT64(&MF_MT_FRAME_SIZE)?;
            let (mut frames, mut last) = (0u32, 0i64);
            loop {
                let (mut flags, mut ts) = (0u32, 0i64);
                let mut sample: Option<IMFSample> = None;
                reader.ReadSample(
                    stream,
                    0,
                    None,
                    Some(&mut flags),
                    Some(&mut ts),
                    Some(&mut sample),
                )?;
                if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                    break;
                }
                if sample.is_some() {
                    frames += 1;
                    last = ts;
                }
            }
            Ok((frames, last as f64 / 1e7, (size >> 32) as u32, size as u32))
        })();
        let _ = MFShutdown();
        if com {
            CoUninitialize();
        }
        result.map_err(err("read back"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A real encode: 45 frames of a moving bar at 320x180, read back.
    #[test]
    fn frames_become_a_playable_mp4_of_the_right_length() {
        let spec = ExportSpec {
            width: 320,
            height: 180,
            fps: 30,
            frames: 45,
        };
        let dir = tempfile::tempdir().unwrap();
        // Not an .mp4 name: the container is set explicitly.
        let path = dir.path().join(".clip.mp4.partial");
        let mut writer = Mp4Writer::create(&path, &spec).unwrap();
        for i in 0..spec.frames {
            let mut bgra = vec![40u8; (spec.width * spec.height * 4) as usize];
            for y in 0..spec.height {
                for x in (i * 6)..(i * 6 + 20).min(spec.width) {
                    let p = ((y * spec.width + x) * 4) as usize;
                    bgra[p..p + 4].copy_from_slice(&[60, 110, 255, 255]);
                }
            }
            writer.write(i, &bgra).unwrap();
        }
        writer.finish().unwrap();
        let (frames, last, w, h) = probe(&path).unwrap();
        assert_eq!((frames, w, h), (45, 320, 180));
        assert!((last - 44.0 / 30.0).abs() < 0.01, "last frame at {last}");
    }

    #[test]
    fn a_frame_of_the_wrong_size_is_refused() {
        let spec = ExportSpec {
            width: 64,
            height: 64,
            fps: 30,
            frames: 1,
        };
        let dir = tempfile::tempdir().unwrap();
        let mut writer = Mp4Writer::create(&dir.path().join("x.mp4"), &spec).unwrap();
        assert!(writer.write(0, &[0; 10]).is_err());
    }
}
