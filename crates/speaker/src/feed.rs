// SPDX-License-Identifier: MIT
//! What a sound card's callback reads: the mixed blocks, frame by frame, and silence when there
//! is nothing.
#![cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]

use std::sync::mpsc::Receiver;

/// Stereo blocks arriving from the mixing thread, read one frame at a time.
pub(crate) struct Feed {
    blocks: Receiver<Vec<f32>>,
    block: Vec<f32>,
    at: usize,
}

impl Feed {
    pub(crate) fn new(blocks: Receiver<Vec<f32>>) -> Feed {
        Feed {
            blocks,
            block: Vec::new(),
            at: 0,
        }
    }

    /// Fills `out`, a buffer of frames of `channels` samples, each made with `sample`. A stereo
    /// frame goes to the first two channels, or is averaged into one; other channels are silent.
    pub(crate) fn fill<T: Copy>(
        &mut self,
        out: &mut [T],
        channels: usize,
        sample: impl Fn(f32) -> T,
    ) {
        for frame in out.chunks_mut(channels.max(1)) {
            let (left, right) = self.frame();
            let mono = frame.len() == 1;
            for (i, slot) in frame.iter_mut().enumerate() {
                *slot = sample(match i {
                    0 if mono => (left + right) / 2.0,
                    0 => left,
                    1 => right,
                    _ => 0.0,
                });
            }
        }
    }

    fn frame(&mut self) -> (f32, f32) {
        if self.at >= self.block.len() {
            self.block = self.blocks.try_recv().unwrap_or_default();
            self.at = 0;
        }
        match self.block.get(self.at..self.at + 2) {
            Some(&[left, right]) => {
                self.at += 2;
                (left, right)
            }
            _ => (0.0, 0.0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    #[test]
    fn blocks_fill_any_number_of_channels_and_silence_follows() {
        let (send, blocks) = channel();
        send.send(vec![0.5, -0.5, 0.25, 0.75]).unwrap();
        let mut feed = Feed::new(blocks);
        let mut surround = [9.0f32; 3];
        feed.fill(&mut surround, 3, |v| v);
        assert_eq!(surround, [0.5, -0.5, 0.0]);
        let mut mono = [9.0f32; 3];
        feed.fill(&mut mono, 1, |v| v);
        assert_eq!(mono, [0.5, 0.0, 0.0]);
    }
}
