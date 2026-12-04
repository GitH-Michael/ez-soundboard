//! The mixer: sums the playing sounds into two buses, local (your speakers) and mic (the
//! virtual mic, not routed to a device yet).
//!
//! It runs on the output's thread. The engine talks to it through a command channel that
//! the mixer drains at the start of every buffer, so a stop takes effect in the next buffer.

use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::Arc;

use crate::mic_tap::MicTap;

/// Samples per frame on both buses: stereo, interleaved.
pub const CHANNELS: usize = 2;

/// Identifies one playing instance of a sound.
pub type VoiceId = u64;

/// Called from the output thread when the mixer has news for the engine (a sound ended,
/// the output went idle), so a window can repaint without a timer.
pub type Waker = Arc<dyn Fn() + Send + Sync>;

/// Where a voice's samples come from: stereo, interleaved, at the output rate.
pub enum Source {
    /// A clip decoded into memory.
    Clip(Arc<[f32]>),
    /// Chunks from a decoder thread; the stream ends when the thread hangs up.
    Stream(Receiver<Vec<f32>>),
}

pub(crate) enum Command {
    /// Start a voice at a gain of its own (1.0: as recorded), before the bus gains.
    Play(VoiceId, Source, f32),
    Stop(VoiceId),
    StopAll,
    SetGains(Gains),
}

/// How loud each bus plays: 1.0 is the sounds as they are, 0.0 silence.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gains {
    /// What you hear.
    pub local: f32,
    /// What the virtual mic gets.
    pub mic: f32,
}

impl Default for Gains {
    /// Both buses at full volume.
    fn default() -> Gains {
        Gains {
            local: 1.0,
            mic: 1.0,
        }
    }
}

/// What the mixer tells the engine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Event {
    /// The voice played to its end.
    Finished(VoiceId),
    /// Nothing has played for the idle time: the output may close.
    Idle,
}

struct Voice {
    id: VoiceId,
    source: Source,
    chunk: Vec<f32>,
    pos: usize,
    /// This sound's own volume, applied before the split into the buses.
    gain: f32,
    done: bool,
}

impl Voice {
    /// Adds this voice into `out`; marks it done at its end.
    fn mix_into(&mut self, out: &mut [f32], blocking: bool) {
        let mut written = 0;
        while written < out.len() {
            let samples: &[f32] = match &self.source {
                Source::Clip(clip) => clip,
                Source::Stream(_) => &self.chunk,
            };
            if self.pos >= samples.len() {
                match &self.source {
                    Source::Clip(_) => {
                        self.done = true;
                        return;
                    }
                    Source::Stream(rx) => {
                        let next = if blocking {
                            rx.recv().map_err(|_| TryRecvError::Disconnected)
                        } else {
                            rx.try_recv()
                        };
                        match next {
                            Ok(chunk) => {
                                self.chunk = chunk;
                                self.pos = 0;
                                continue;
                            }
                            Err(TryRecvError::Empty) => return, // late decoder: a gap, not an end
                            Err(TryRecvError::Disconnected) => {
                                self.done = true;
                                return;
                            }
                        }
                    }
                }
            }
            let n = (samples.len() - self.pos).min(out.len() - written);
            for (o, s) in out[written..written + n]
                .iter_mut()
                .zip(&samples[self.pos..self.pos + n])
            {
                *o += *s * self.gain;
            }
            self.pos += n;
            written += n;
        }
    }
}

/// The engine's end of a mixer.
pub(crate) struct MixerLink {
    pub commands: Sender<Command>,
    pub events: Receiver<Event>,
}

/// Renders the playing sounds. Lives on the output's thread.
pub struct Mixer {
    commands: Receiver<Command>,
    events: Sender<Event>,
    waker: Option<Waker>,
    voices: Vec<Voice>,
    /// The gains the last buffer ended on; a change ramps from these over one buffer.
    gains: Gains,
    target: Gains,
    rate: u32,
    blocking: bool,
    silent_frames: u64,
    idle_sent: bool,
    /// Where the mic bus goes besides the caller's buffer (the virtual mic).
    pub(crate) mic_tap: Option<MicTap>,
}

/// How long the mixer stays silent before it reports idle, so the last buffers reach the
/// speakers before the output closes.
const IDLE_SECONDS_NUM: u64 = 1;
const IDLE_SECONDS_DEN: u64 = 2;

impl Mixer {
    pub(crate) fn new(waker: Option<Waker>) -> (Mixer, MixerLink) {
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let (ev_tx, ev_rx) = mpsc::channel();
        let mixer = Mixer {
            commands: cmd_rx,
            events: ev_tx,
            waker,
            voices: Vec::with_capacity(64),
            gains: Gains::default(),
            target: Gains::default(),
            rate: 48_000,
            blocking: false,
            silent_frames: 0,
            idle_sent: false,
            mic_tap: None,
        };
        let link = MixerLink {
            commands: cmd_tx,
            events: ev_rx,
        };
        (mixer, link)
    }

    /// Sets the output rate (frames per second), used for the idle time.
    pub fn set_rate(&mut self, rate: u32) {
        self.rate = rate;
    }

    /// The output rate.
    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// Makes a streaming voice wait for its decoder instead of leaving a gap. For offline
    /// rendering only: a real-time output must never wait.
    pub fn set_blocking(&mut self, blocking: bool) {
        self.blocking = blocking;
    }

    /// Sets the bus gains at once, without a ramp: for a mixer that hasn't played yet.
    pub(crate) fn set_gains(&mut self, gains: Gains) {
        self.gains = gains;
        self.target = gains;
    }

    /// Renders the next buffer into both buses (stereo, interleaved, same length).
    pub fn render(&mut self, local: &mut [f32], mic: &mut [f32]) {
        debug_assert_eq!(local.len(), mic.len());
        self.apply_commands();
        local.fill(0.0);
        for voice in &mut self.voices {
            voice.mix_into(local, self.blocking);
        }
        self.apply_gains(local, mic);
        if let Some(tap) = &self.mic_tap {
            tap.push(mic, self.rate, !self.voices.is_empty());
        }

        let mut news = false;
        let events = &self.events;
        self.voices.retain(|v| {
            if v.done {
                let _ = events.send(Event::Finished(v.id));
                news = true;
            }
            !v.done
        });
        if self.voices.is_empty() {
            self.silent_frames += (local.len() / CHANNELS) as u64;
            let idle_after = u64::from(self.rate) * IDLE_SECONDS_NUM / IDLE_SECONDS_DEN;
            if !self.idle_sent && self.silent_frames >= idle_after {
                let _ = self.events.send(Event::Idle);
                self.idle_sent = true;
                news = true;
            }
        } else {
            self.silent_frames = 0;
            self.idle_sent = false;
        }
        if news {
            if let Some(wake) = &self.waker {
                wake();
            }
        }
    }

    /// Turns the sum in `local` into both buses at their gains. A gain that changed ramps
    /// over this buffer, so a moved slider doesn't click.
    fn apply_gains(&mut self, local: &mut [f32], mic: &mut [f32]) {
        let (from, to) = (self.gains, self.target);
        let frames = local.len() / CHANNELS;
        let step = |a: f32, b: f32, frame: usize| {
            if a == b {
                b
            } else {
                a + (b - a) * (frame + 1) as f32 / frames as f32
            }
        };
        for (frame, (l, m)) in local
            .as_chunks_mut::<CHANNELS>()
            .0
            .iter_mut()
            .zip(mic.as_chunks_mut::<CHANNELS>().0)
            .enumerate()
        {
            let (gl, gm) = (
                step(from.local, to.local, frame),
                step(from.mic, to.mic, frame),
            );
            for (l, m) in l.iter_mut().zip(m) {
                *m = *l * gm;
                *l *= gl;
            }
        }
        self.gains = to;
    }

    fn apply_commands(&mut self) {
        while let Ok(cmd) = self.commands.try_recv() {
            match cmd {
                Command::Play(id, source, gain) => self.voices.push(Voice {
                    id,
                    source,
                    chunk: Vec::new(),
                    pos: 0,
                    gain,
                    done: false,
                }),
                Command::Stop(id) => self.voices.retain(|v| v.id != id),
                Command::StopAll => self.voices.clear(),
                Command::SetGains(gains) => self.target = gains,
            }
        }
    }
}

impl Drop for Mixer {
    /// The output closed, maybe mid-sound: whatever played has stopped.
    fn drop(&mut self) {
        if let Some(tap) = &self.mic_tap {
            tap.stopped();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip(value: f32, frames: usize) -> Source {
        Source::Clip(vec![value; frames * CHANNELS].into())
    }

    fn render(m: &mut Mixer, frames: usize) -> (Vec<f32>, Vec<f32>) {
        let mut local = vec![9.0; frames * CHANNELS];
        let mut mic = vec![9.0; frames * CHANNELS];
        m.render(&mut local, &mut mic);
        (local, mic)
    }

    #[test]
    fn overlapping_voices_add_up_on_both_buses() {
        let (mut m, link) = Mixer::new(None);
        link.commands
            .send(Command::Play(1, clip(0.25, 3), 1.0))
            .unwrap();
        link.commands
            .send(Command::Play(2, clip(0.5, 2), 1.0))
            .unwrap();
        let (local, mic) = render(&mut m, 4);
        assert_eq!(local, [0.75, 0.75, 0.75, 0.75, 0.25, 0.25, 0.0, 0.0]);
        assert_eq!(mic, local);
        let events: Vec<_> = link.events.try_iter().collect();
        assert_eq!(events, [Event::Finished(1), Event::Finished(2)]);
    }

    #[test]
    fn each_bus_plays_at_its_own_gain() {
        let (mut m, link) = Mixer::new(None);
        m.set_gains(Gains {
            local: 0.0,
            mic: 0.5,
        });
        link.commands
            .send(Command::Play(1, clip(0.5, 10), 1.0))
            .unwrap();
        let (local, mic) = render(&mut m, 4);
        assert!(local.iter().all(|&s| s == 0.0));
        assert!(mic.iter().all(|&s| s == 0.25));
    }

    #[test]
    fn a_gain_change_ramps_over_one_buffer_then_holds() {
        let (mut m, link) = Mixer::new(None);
        link.commands
            .send(Command::Play(1, clip(1.0, 10), 1.0))
            .unwrap();
        link.commands
            .send(Command::SetGains(Gains {
                local: 0.0,
                mic: 1.0,
            }))
            .unwrap();
        let (local, mic) = render(&mut m, 4);
        assert_eq!(local, [0.75, 0.75, 0.5, 0.5, 0.25, 0.25, 0.0, 0.0]);
        assert!(mic.iter().all(|&s| s == 1.0));
        let (local, mic) = render(&mut m, 4);
        assert!(local.iter().all(|&s| s == 0.0));
        assert!(mic.iter().all(|&s| s == 1.0));
    }

    #[test]
    fn a_voice_gain_scales_only_that_voice_on_both_buses() {
        let (mut m, link) = Mixer::new(None);
        link.commands
            .send(Command::Play(1, clip(0.5, 4), 0.5))
            .unwrap();
        link.commands
            .send(Command::Play(2, clip(0.125, 4), 1.0))
            .unwrap();
        let (local, mic) = render(&mut m, 4);
        assert!(local.iter().all(|&s| s == 0.375), "{local:?}");
        assert_eq!(mic, local);
    }

    #[test]
    fn stop_and_stop_all_silence_the_next_buffer() {
        let (mut m, link) = Mixer::new(None);
        link.commands
            .send(Command::Play(1, clip(0.5, 100), 1.0))
            .unwrap();
        link.commands
            .send(Command::Play(2, clip(0.25, 100), 1.0))
            .unwrap();
        assert!(render(&mut m, 8).0.iter().all(|&s| s == 0.75));
        link.commands.send(Command::Stop(1)).unwrap();
        assert!(render(&mut m, 8).0.iter().all(|&s| s == 0.25));
        link.commands.send(Command::StopAll).unwrap();
        assert!(render(&mut m, 8).0.iter().all(|&s| s == 0.0));
    }

    #[test]
    fn a_stream_plays_its_chunks_then_finishes() {
        let (mut m, link) = Mixer::new(None);
        m.set_blocking(true);
        let (tx, rx) = mpsc::sync_channel(1);
        std::thread::spawn(move || {
            for v in [0.1, 0.2] {
                tx.send(vec![v; 2 * CHANNELS]).unwrap();
            }
        });
        link.commands
            .send(Command::Play(7, Source::Stream(rx), 1.0))
            .unwrap();
        let (local, _) = render(&mut m, 5);
        assert_eq!(local, [0.1, 0.1, 0.1, 0.1, 0.2, 0.2, 0.2, 0.2, 0.0, 0.0]);
        assert_eq!(link.events.try_recv(), Ok(Event::Finished(7)));
    }

    #[test]
    fn reports_idle_once_after_half_a_second_of_silence_and_wakes() {
        let woken = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let w = woken.clone();
        let (mut m, link) = Mixer::new(Some(Arc::new(move || {
            w.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        })));
        m.set_rate(1000);
        render(&mut m, 499);
        assert!(link.events.try_recv().is_err());
        render(&mut m, 1);
        assert_eq!(link.events.try_recv(), Ok(Event::Idle));
        render(&mut m, 1000);
        assert!(link.events.try_recv().is_err());
        assert_eq!(woken.load(std::sync::atomic::Ordering::SeqCst), 1);
    }
}
