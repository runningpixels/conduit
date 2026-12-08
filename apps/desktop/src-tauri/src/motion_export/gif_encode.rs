//! Animated GIF from the export's frames: one 256-colour palette per frame
//! (NeuQuant, `color_quant`), looping forever. Frames that repeat the one
//! before (a scene holding still) become one longer frame, so a calm clip
//! stays small. Pure Rust, every platform.

use std::fs::File;
use std::io::BufWriter;
use std::path::Path;

use gif::{Encoder, Frame, Repeat};

/// NeuQuant sampling: 1 is best and slowest, 30 fastest. 10 is the crate's
/// own default for `from_rgba`, a good trade at 960 px.
const QUANT_SPEED: i32 = 10;
/// GIF delays are whole hundredths of a second, at most 655.35 s per frame.
const MAX_DELAY_CS: u32 = u16::MAX as u32;

/// The delay of frame `i` in hundredths of a second, chosen so the delays
/// add up to the exact time: at 15 fps the frames get 7, 6, 7, 7, 6, 7…
pub fn delay_cs(i: u32, fps: u32) -> u32 {
    let at = |k: u32| (k as u64 * 100 + fps as u64 / 2) / fps as u64;
    (at(i + 1) - at(i)) as u32
}

struct Pending {
    rgba: Vec<u8>,
    delay: u32,
}

/// One GIF being written. Frames arrive in order as RGBA at a fixed size.
pub struct GifWriter {
    encoder: Encoder<BufWriter<File>>,
    width: u16,
    height: u16,
    fps: u32,
    pending: Option<Pending>,
}

fn err(e: impl std::fmt::Display) -> String {
    format!("The GIF couldn't be written: {e}")
}

impl GifWriter {
    pub fn create(path: &Path, width: u32, height: u32, fps: u32) -> Result<Self, String> {
        let (w, h) = (
            u16::try_from(width).map_err(|_| err("too wide"))?,
            u16::try_from(height).map_err(|_| err("too tall"))?,
        );
        let file = File::create(path).map_err(err)?;
        let mut encoder = Encoder::new(BufWriter::new(file), w, h, &[]).map_err(err)?;
        encoder.set_repeat(Repeat::Infinite).map_err(err)?;
        Ok(Self {
            encoder,
            width: w,
            height: h,
            fps: fps.max(1),
            pending: None,
        })
    }

    /// Add frame `index` (RGBA, `width * height * 4` bytes).
    pub fn write(&mut self, index: u32, rgba: Vec<u8>) -> Result<(), String> {
        if rgba.len() != self.width as usize * self.height as usize * 4 {
            return Err("A frame had the wrong size.".to_string());
        }
        let delay = delay_cs(index, self.fps);
        if let Some(p) = self.pending.as_mut() {
            if p.rgba == rgba && p.delay + delay <= MAX_DELAY_CS {
                p.delay += delay;
                return Ok(());
            }
        }
        if let Some(p) = self.pending.replace(Pending { rgba, delay }) {
            self.emit(p)?;
        }
        Ok(())
    }

    fn emit(&mut self, mut p: Pending) -> Result<(), String> {
        let mut frame = Frame::from_rgba_speed(self.width, self.height, &mut p.rgba, QUANT_SPEED);
        frame.delay = p.delay as u16;
        self.encoder.write_frame(&frame).map_err(err)
    }

    /// Write the last frame and close the file.
    pub fn finish(mut self) -> Result<(), String> {
        if let Some(p) = self.pending.take() {
            self.emit(p)?;
        }
        let mut file = self.encoder.into_inner().map_err(err)?;
        std::io::Write::flush(&mut file).map_err(err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delays_add_up_to_the_exact_time() {
        let total = |fps: u32, frames: u32| (0..frames).map(|i| delay_cs(i, fps)).sum::<u32>();
        assert_eq!(total(15, 150), 1000);
        assert_eq!(total(15, 7), 47);
        assert_eq!(total(10, 10), 100);
        assert_eq!(total(24, 24), 100);
        assert_eq!(
            (0..6).map(|i| delay_cs(i, 15)).collect::<Vec<_>>(),
            vec![7, 6, 7, 7, 6, 7]
        );
    }

    fn solid(w: usize, h: usize, rgb: [u8; 3]) -> Vec<u8> {
        [rgb[0], rgb[1], rgb[2], 255].repeat(w * h)
    }

    #[test]
    fn a_looping_gif_with_held_frames_merged() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("clip.gif");
        let mut gif = GifWriter::create(&path, 32, 16, 10).unwrap();
        // Red for 3 frames, blue for 1, red again for 1.
        for (i, rgb) in [
            [255, 0, 0],
            [255, 0, 0],
            [255, 0, 0],
            [0, 0, 255],
            [255, 0, 0],
        ]
        .iter()
        .enumerate()
        {
            gif.write(i as u32, solid(32, 16, *rgb)).unwrap();
        }
        assert!(gif.write(5, vec![0; 3]).is_err());
        gif.finish().unwrap();

        let mut options = gif::DecodeOptions::new();
        options.set_color_output(gif::ColorOutput::RGBA);
        let mut decoder = options.read_info(File::open(&path).unwrap()).unwrap();
        assert_eq!((decoder.width(), decoder.height()), (32, 16));
        let mut frames = Vec::new();
        while let Some(frame) = decoder.read_next_frame().unwrap() {
            frames.push((frame.delay, frame.buffer[..4].to_vec()));
        }
        assert_eq!(
            frames,
            vec![
                (30, vec![255, 0, 0, 255]),
                (10, vec![0, 0, 255, 255]),
                (10, vec![255, 0, 0, 255]),
            ]
        );
    }
}
