// SPDX-License-Identifier: MIT
//! The default output device of Windows and macOS.

use crate::feed::Feed;
use crate::{run, Back, Command, Desk, Sink, Speaker};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample, Stream, StreamConfig};
use std::sync::mpsc::{channel, sync_channel, Receiver, Sender, SyncSender, TrySendError};
use std::time::{Duration, Instant};

/// Blocks waiting for the device (about 21 ms each).
const QUEUED: usize = 3;
/// How long a full queue may stay full before the device counts as gone.
const STUCK: Duration = Duration::from_secs(2);

struct Queue(SyncSender<Vec<f32>>);

impl Sink for Queue {
    fn write(&mut self, block: &[f32]) -> bool {
        let mut block = block.to_vec();
        let since = Instant::now();
        loop {
            match self.0.try_send(block) {
                Ok(()) => return true,
                Err(TrySendError::Disconnected(_)) => return false,
                Err(TrySendError::Full(back)) if since.elapsed() < STUCK => block = back,
                Err(TrySendError::Full(_)) => return false,
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

fn stream<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: StreamConfig,
    mut feed: Feed,
    problems: Sender<String>,
) -> Result<Stream, String> {
    let channels = usize::from(config.channels);
    device
        .build_output_stream(
            config,
            move |out: &mut [T], _| feed.fill(out, channels, T::from_sample),
            move |e| {
                let _ = problems.send(format!("sound output: {e}"));
            },
            None,
        )
        .map_err(|e| e.to_string())
}

/// Starts the default device, and says at what rate it plays.
fn start(problems: Sender<String>) -> Result<(Stream, Queue, u32), String> {
    let device = cpal::default_host()
        .default_output_device()
        .ok_or("no sound output device")?;
    let default = device.default_output_config().map_err(|e| e.to_string())?;
    let format = default.sample_format();
    let config: StreamConfig = default.into();
    let (blocks, queued) = sync_channel(QUEUED);
    let feed = Feed::new(queued);
    let rate = config.sample_rate;
    let stream = match format {
        SampleFormat::F32 => stream::<f32>(&device, config, feed, problems),
        SampleFormat::I32 => stream::<i32>(&device, config, feed, problems),
        SampleFormat::I16 => stream::<i16>(&device, config, feed, problems),
        SampleFormat::U16 => stream::<u16>(&device, config, feed, problems),
        other => Err(format!("the device wants {other} samples")),
    }?;
    stream.play().map_err(|e| e.to_string())?;
    Ok((stream, Queue(blocks), rate))
}

/// The thread that owns the device's stream (it may not leave it) and mixes into it.
fn serve(
    commands: Receiver<Command>,
    problems: Sender<String>,
    back: Back,
    opened: Sender<Result<(), String>>,
) {
    let (stream, mut queue, rate) = match start(problems.clone()) {
        Ok(started) => started,
        Err(e) => {
            let _ = opened.send(Err(e));
            return;
        }
    };
    let Some(desk) = Desk::new(rate, back) else {
        let _ = opened.send(Err(format!("the device plays at {rate} Hz")));
        return;
    };
    let _ = opened.send(Ok(()));
    run(commands, problems, desk, &mut queue);
    drop(stream);
}

/// Opens the default output device.
pub(crate) fn open() -> Result<Speaker, String> {
    let (commands, command_rx) = channel();
    let (problem_tx, problems) = channel();
    let (back, ended, levels) = Back::new();
    let (opened, answer) = channel();
    std::thread::Builder::new()
        .name("orbe-sound".into())
        .spawn(move || serve(command_rx, problem_tx, back, opened))
        .map_err(|e| e.to_string())?;
    answer
        .recv_timeout(Duration::from_secs(5))
        .map_err(|_| "the sound output did not answer".to_string())??;
    Ok(Speaker {
        commands,
        problems,
        ended,
        levels,
        held: Default::default(),
    })
}
