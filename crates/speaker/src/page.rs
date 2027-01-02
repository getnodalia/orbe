// SPDX-License-Identifier: MIT
//! Sound in a web page: blocks mixed a little ahead of the page's audio clock.

use crate::{Command, Desk, Speaker, BLOCK};
use std::sync::mpsc::{channel, Receiver, Sender};
use web_sys::{AudioContext, AudioContextState};

/// How far ahead of what is heard the mix goes, in seconds: more than a slow frame takes.
const AHEAD: f64 = 0.12;

pub(crate) struct Page {
    context: AudioContext,
    commands: Receiver<Command>,
    problems: Sender<String>,
    desk: Desk,
    rate: f32,
    /// When the last block handed over ends, on the context's clock.
    until: f64,
    block: Vec<f32>,
    side: Vec<f32>,
}

/// What the browser said when it refused something.
fn why(error: wasm_bindgen::JsValue) -> String {
    let said = js_sys::Error::from(error).message();
    String::from(said)
}

impl Page {
    /// Does what was asked for and keeps [`AHEAD`] seconds of sound waiting. A browser holds a
    /// page's sound back until the person touches it: the clock stands still until then, and so
    /// does this.
    pub(crate) fn pump(&mut self) {
        if self.context.state() == AudioContextState::Suspended {
            // Refused until there is a click or a key; asked again on the next frame.
            let _ = self.context.resume();
        }
        while let Ok(command) = self.commands.try_recv() {
            if let Err(problem) = self.desk.obey(command) {
                let _ = self.problems.send(problem);
            }
        }
        let now = self.context.current_time();
        if self.until < now {
            // Nothing was waiting: start a moment from now, so that the first block is whole.
            self.until = now + 0.01;
        }
        while !self.desk.mixer.is_idle() && self.until < now + AHEAD {
            self.desk.mix(&mut self.block);
            if let Err(error) = self.hand_over() {
                let _ = self.problems.send(format!("sound output: {}", why(error)));
                return;
            }
            self.until += BLOCK as f64 / f64::from(self.rate);
        }
    }

    fn hand_over(&mut self) -> Result<(), wasm_bindgen::JsValue> {
        let buffer = self.context.create_buffer(2, BLOCK as u32, self.rate)?;
        for channel in 0..2 {
            self.side.clear();
            let samples = self.block.iter().skip(channel).step_by(2);
            self.side.extend(samples);
            buffer.copy_to_channel(&self.side, channel as i32)?;
        }
        let source = self.context.create_buffer_source()?;
        source.set_buffer(Some(&buffer));
        source.connect_with_audio_node(&self.context.destination())?;
        source.start_with_when(self.until)
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        let _ = self.context.close();
    }
}

/// Opens the page's sound.
pub(crate) fn open() -> Result<Speaker, String> {
    let context = AudioContext::new().map_err(why)?;
    let rate = context.sample_rate();
    let (back, ended, levels) = crate::Back::new();
    let desk =
        Desk::new(rate as u32, back).ok_or_else(|| format!("the page plays at {rate} Hz"))?;
    let (commands, asked) = channel();
    let (tell, problems) = channel();
    Ok(Speaker {
        commands,
        problems,
        ended,
        levels,
        held: Default::default(),
        page: std::cell::RefCell::new(Page {
            context,
            commands: asked,
            problems: tell,
            desk,
            rate,
            until: 0.0,
            block: vec![0.0; BLOCK * 2],
            side: Vec::with_capacity(BLOCK),
        }),
    })
}
