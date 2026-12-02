use crate::audio::{AudioOutput, AudioSpecification, OpenOutputStream};
use crate::cpal::cpal_config::CpalConfiguration;
use anyhow::{Result, bail};
use cpal::Stream;
use cpal::traits::{DeviceTrait, StreamTrait};
use log::{debug, warn};
use rb::{Producer, RB, RbConsumer, RbInspector, RbProducer, SpscRb};
use rubato::{FftFixedIn, Resampler};
use std::panic::catch_unwind;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
#[cfg(target_os = "macos")]
use std::sync::{Mutex, mpsc};
use std::time::{Duration, Instant};
use symphonia::core::audio::SignalSpec;

// Create a 50ms Buffer Size for playback, this should be short enough to ensure there aren't
// any obvious delays when playing samples.
const BUFFER_SIZE: usize = 50;

pub(crate) struct CpalPlayback {
    stream: Option<Stream>,
    stream_closed: Arc<AtomicBool>,

    buffer: Arc<SpscRb<f32>>,
    buffer_producer: Producer<f32>,

    // Resampler Related Variables..
    resampler: Option<CpalResampler>,

    // On macOS the stream isn't held above, and isn't closed when playback stops.
    #[cfg(target_os = "macos")]
    kept: Option<KeptStream>,
}

struct CpalResampler {
    resampler: FftFixedIn<f32>,
    input_buffer: Vec<f32>,
    input: Vec<Vec<f32>>,
    output: Vec<Vec<f32>>,
    interleaved: Vec<f32>,
}

// A stream which has been started, with what's needed to play through it.
struct StartedStream {
    stream: Stream,
    stream_closed: Arc<AtomicBool>,
    buffer: Arc<SpscRb<f32>>,
    sample_rate: u32,
}

// What passes between a running stream and whatever is playing through it.
struct StreamControl {
    // Set to have the stream fade out what it's playing, and drop whatever else it has been given.
    cut_short: AtomicBool,

    // When the stream last asked for audio, in milliseconds since `started`.
    last_asked: AtomicU64,
    started: Instant,
}

impl StreamControl {
    fn new() -> Self {
        Self {
            cut_short: AtomicBool::new(false),
            last_asked: AtomicU64::new(0),
            started: Instant::now(),
        }
    }
}

/// A stream on macOS, which is left running when the playback using it ends, and plays silence
/// until the next playback takes it up.
///
/// Opening a stream for each sample and closing it afterwards starts and stops the device every
/// time. Starting it holds up the sample, and when it stops, a device which passes its audio on
/// to another (as Loopback's do) loses whatever is still on its way, which is heard as a click.
///
/// A stream can't be handed from one thread to another, so each has a thread of its own, which
/// closes the stream when `_holder` is dropped.
#[cfg(target_os = "macos")]
struct KeptStream {
    device: Option<String>,
    sample_rate: u32,

    stream_closed: Arc<AtomicBool>,
    buffer: Arc<SpscRb<f32>>,
    control: Arc<StreamControl>,

    // The value of `RELEASES` when the stream was started.
    releases: u64,

    _holder: mpsc::Sender<()>,
}

// The streams which nothing is playing through at the moment.
#[cfg(target_os = "macos")]
static IDLE_STREAMS: Mutex<Vec<KeptStream>> = Mutex::new(Vec::new());

// How many times the kept streams have been released. A stream started before the last release,
// which was still playing when it happened, is closed when it finishes rather than kept.
#[cfg(target_os = "macos")]
static RELEASES: AtomicU64 = AtomicU64::new(0);

/// Closes the streams kept running between playbacks, and any still playing when they finish.
/// While a stream runs its device is in use, which keeps macOS from sleeping when idle.
#[cfg(target_os = "macos")]
pub(crate) fn release_kept_streams() {
    RELEASES.fetch_add(1, Ordering::Relaxed);

    let released = match IDLE_STREAMS.lock() {
        Ok(mut idle) => std::mem::take(&mut *idle),
        Err(_) => return,
    };

    if !released.is_empty() {
        debug!("Closing {} Kept Playback Stream(s)", released.len());
    }
}

#[cfg(target_os = "macos")]
impl KeptStream {
    /// Takes the idle stream for the device, or starts one if there isn't one.
    fn open(device: Option<String>, spec: SignalSpec) -> Result<Self> {
        if let Ok(mut idle) = IDLE_STREAMS.lock() {
            // Dropping a stream closes it. That's done for any which have stopped running, and
            // for any on this device at a sample rate other than the one wanted now.
            idle.retain(|kept| {
                kept.is_running() && (kept.device != device || kept.sample_rate == spec.rate)
            });

            if let Some(position) = idle.iter().position(|kept| kept.device == device) {
                return Ok(idle.swap_remove(position));
            }
        }

        debug!("Starting Playback Stream on {:?}", device);
        Self::start(device, spec)
    }

    fn start(device: Option<String>, spec: SignalSpec) -> Result<Self> {
        let releases = RELEASES.load(Ordering::Relaxed);
        let control = Arc::new(StreamControl::new());
        let (started, starting) = mpsc::channel();
        let (holder, held) = mpsc::channel::<()>();

        let (stream_device, stream_control) = (device.clone(), control.clone());
        std::thread::spawn(
            move || match start_stream(stream_device, spec, stream_control) {
                Ok(StartedStream {
                    stream,
                    stream_closed,
                    buffer,
                    sample_rate,
                }) => {
                    let _ = started.send(Ok((stream_closed, buffer, sample_rate)));

                    // This returns when the other end is dropped, and the stream is then closed.
                    let _ = held.recv();
                    drop(stream);
                }
                Err(error) => {
                    let _ = started.send(Err(error));
                }
            },
        );

        let (stream_closed, buffer, sample_rate) = starting.recv()??;
        Ok(Self {
            device,
            sample_rate,

            stream_closed,
            buffer,
            control,

            releases,

            _holder: holder,
        })
    }

    /// Whether the stream is still asking for audio. A playback would wait forever on one which
    /// isn't, because its device has gone or for any other reason.
    fn is_running(&self) -> bool {
        let now = self.control.started.elapsed().as_millis() as u64;
        let last_asked = self.control.last_asked.load(Ordering::Relaxed);

        !self.stream_closed.load(Ordering::Relaxed) && now.saturating_sub(last_asked) < 250
    }

    /// Has the stream fade out what it's playing, and drop the rest of what it has been given.
    /// Returns false if the stream doesn't do so, which it would if it were running.
    fn cut_short(&self) -> bool {
        if self.buffer.is_empty() {
            return true;
        }

        self.control.cut_short.store(true, Ordering::Relaxed);

        let asked = Instant::now();
        while self.control.cut_short.load(Ordering::Relaxed) {
            if self.stream_closed.load(Ordering::Relaxed)
                || asked.elapsed() > Duration::from_millis(100)
            {
                self.control.cut_short.store(false, Ordering::Relaxed);
                return false;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        true
    }

    /// Puts the stream back when a playback has finished with it, ready for the next.
    fn release(self) {
        // There is only audio still waiting when playback was stopped part way through, and it
        // mustn't be left to be heard at the start of whatever plays next.
        if self.cut_short()
            && self.is_running()
            && self.releases == RELEASES.load(Ordering::Relaxed)
            && let Ok(mut idle) = IDLE_STREAMS.lock()
        {
            idle.push(self);
        }
    }
}

/// Opens a stream on the device and starts it. It plays whatever is written to the buffer which
/// is returned with it, and silence when there is nothing there.
fn start_stream(
    device: Option<String>,
    spec: SignalSpec,
    control: Arc<StreamControl>,
) -> Result<StartedStream> {
    let device = match catch_unwind(|| CpalConfiguration::get_device(device, false)) {
        Ok(Ok(device)) => device,
        Ok(Err(e)) => bail!("Error Fetching Device: {}", e),
        Err(e) => bail!("PANIC attempting to Fetch Device! {:#?}", e),
    };

    let config = if cfg!(target_os = "windows") {
        // Windows expects the file to be resampled to the output config, so we can't use the
        // input audio. Instead, we gotta resample.
        match catch_unwind(|| device.default_output_config()) {
            Ok(Ok(output)) => output.config(),
            Ok(Err(e)) => bail!("Unable to get Default Stream: {}", e),
            Err(e) => bail!("PANIC Attempting to Default Stream: {:#?}", e),
        }
    } else {
        // MacOS will resample inside CoreAudio, so we send the samples directly.
        cpal::StreamConfig {
            channels: spec.channels.count() as cpal::ChannelCount,
            sample_rate: cpal::SampleRate(spec.rate),

            // The stream asks for this many frames at a time, here every 5ms. With the 64 this
            // used to be, there's so little time to hand them over that it's sometimes missed,
            // which is heard as a click.
            buffer_size: cpal::BufferSize::Fixed(256),
        }
    };

    // Before we go any further, is the channel count of the audio correct?
    if spec.channels.count() != 2 {
        bail!("Only stereo audio is supported");
    }

    // Calculate the buffer size based on the sample count in BUFFER_SIZE milliseconds..
    let size = (BUFFER_SIZE * config.sample_rate.0 as usize) / 1000;
    let buffer_length = size * config.channels as usize;

    // Create the Actual Buffer
    let buffer = Arc::new(SpscRb::<f32>::new(buffer_length));
    let buffer_consumer = buffer.consumer();

    // Prepare a bool to close the reader if CPAL throws an error..
    let stream_closed = Arc::new(AtomicBool::new(false));
    let stream_closed_inner = stream_closed.clone();

    let channels = config.channels as usize;

    let stream = device.build_output_stream(
        &config,
        move |data: &mut [f32], _: &cpal::OutputCallbackInfo| {
            let now = control.started.elapsed().as_millis() as u64;
            control.last_asked.store(now, Ordering::Relaxed);

            // Read from the ring buffer, and write them to the data array
            let written = buffer_consumer.read(data).unwrap_or(0);

            // Data expects a certain number of samples, if we didn't get enough from above,
            // mute anything afterwards as we're probably EoS
            data[written..].iter_mut().for_each(|s| *s = 0.0);

            // When playback is cut short, fade out what was just read so that it doesn't end
            // with a click, and drop the rest of what's waiting.
            if control.cut_short.load(Ordering::Relaxed) {
                let frames = (written / channels).max(1) as f32;
                for (index, frame) in data[..written].chunks_mut(channels).enumerate() {
                    let volume = 1.0 - index as f32 / frames;
                    frame.iter_mut().for_each(|s| *s *= volume);
                }

                let _ = buffer_consumer.skip_pending();
                control.cut_short.store(false, Ordering::Relaxed);
            }
        },
        move |e| {
            warn!("Error on Playback Stream, Stopping.. {}", e);
            stream_closed_inner.store(true, Ordering::Relaxed);
        },
        Some(Duration::from_millis(500)),
    )?;
    stream.play()?;

    Ok(StartedStream {
        stream,
        stream_closed,
        buffer,
        sample_rate: config.sample_rate.0,
    })
}

impl OpenOutputStream for CpalPlayback {
    fn open(spec: AudioSpecification) -> Result<Box<dyn AudioOutput>> {
        #[cfg(target_os = "macos")]
        let (stream, kept) = (None, KeptStream::open(spec.device, spec.spec)?);
        #[cfg(target_os = "macos")]
        let (stream_closed, buffer, sample_rate) = (
            kept.stream_closed.clone(),
            kept.buffer.clone(),
            kept.sample_rate,
        );

        #[cfg(not(target_os = "macos"))]
        let (stream, stream_closed, buffer, sample_rate) = {
            let control = Arc::new(StreamControl::new());
            let started = start_stream(spec.device, spec.spec, control)?;
            (
                Some(started.stream),
                started.stream_closed,
                started.buffer,
                started.sample_rate,
            )
        };

        // Do we need to resample?
        let resampler = if spec.spec.rate != sample_rate {
            debug!(
                "Creating Resampler from {} to {} using Buffer: {}",
                spec.spec.rate, sample_rate, spec.buffer
            );

            // Create a resampler..
            let resampler = FftFixedIn::<f32>::new(
                spec.spec.rate as usize,
                sample_rate as usize,
                spec.buffer,
                2,
                spec.spec.channels.count(),
            )?;

            // Create a buffer to hold samples until we can resample..
            let input_buffer = Vec::with_capacity(spec.buffer * spec.spec.channels.count());

            // Allocate the Input and Output Buffers..
            let input = vec![vec![0_f32; spec.buffer]; spec.spec.channels.count()];
            let output = Resampler::output_buffer_allocate(&resampler, true);

            Some(CpalResampler {
                resampler,
                input_buffer,
                input,
                output,
                interleaved: vec![],
            })
        } else {
            None
        };

        Ok(Box::new(Self {
            stream,
            stream_closed,

            buffer_producer: buffer.producer(),
            buffer,

            resampler,

            #[cfg(target_os = "macos")]
            kept: Some(kept),
        }))
    }
}

impl AudioOutput for CpalPlayback {
    fn write(&mut self, samples: &[f32]) -> Result<()> {
        if self.stream_closed.load(Ordering::Relaxed) {
            bail!("Stream has been closed");
        }

        // Do nothing if there are no samples sent..
        if samples.is_empty() {
            return Ok(());
        }

        let out_samples = if let Some(resampler) = &mut self.resampler {
            // First thing we need to do, is append these samples to the input buffer..
            //dst.extend(src.iter().map(|&s| s.into_sample()));
            resampler.input_buffer.extend(samples);

            let required_samples = resampler.input[0].capacity() * resampler.input.len();
            if resampler.input_buffer.len() < required_samples {
                // Don't do anything with these samples, we're not ready.
                return Ok(());
            }

            // So, first problem we run into here, is that our samples are already
            // interleaved, and our resampler expects them to not be, so lets split them.
            resampler.input[0] = resampler.input_buffer.iter().step_by(2).copied().collect();
            resampler.input[1] = resampler
                .input_buffer
                .iter()
                .skip(1)
                .step_by(2)
                .copied()
                .collect();

            // Attempt to perform the resample
            let result = resampler.resampler.process_into_buffer(
                &resampler.input,
                &mut resampler.output,
                None,
            );

            // Regardless of whether this works or not, we should clear our buffer, lest we get stuck.
            resampler.input_buffer.clear();

            match result {
                Ok(resample_result) => {
                    // We need to re-interleave the results, channels * channel length
                    let channels = resampler.output.len();

                    // Get the 'needed_len' from the resample result, it tells us how many samples
                    // are coming out of the result, then multiply by channels.
                    let length = resample_result.1 * channels;

                    if resampler.interleaved.len() != length {
                        resampler.interleaved.resize(length, 0_f32);
                    }

                    // Iterate over each frame, and replace the samples
                    for (i, frame) in resampler.interleaved.chunks_exact_mut(channels).enumerate() {
                        for (channel, sample) in frame.iter_mut().enumerate() {
                            *sample = resampler.output[channel][i];
                        }
                    }

                    // Send back the result as a slice
                    resampler.interleaved.as_slice()
                }
                Err(err) => {
                    debug!("Resampling Failed: {}, falling back", err);
                    samples
                }
            }
        } else {
            // No resampler needed, send back the samples
            samples
        };

        let mut position = 0;
        while let Some(written) = self
            .buffer_producer
            .write_blocking(out_samples.split_at(position).1)
        {
            position += written;
        }

        Ok(())
    }

    fn flush(&mut self) {
        if let Some(resampler) = &mut self.resampler {
            let length = resampler.input_buffer.len();
            let capacity = resampler.input_buffer.capacity();

            if length != 0 {
                // There's some stuff left in the buffer, fill the buffer to capacity to
                // flush it through to the output buffer.
                let filling_samples = vec![0.; capacity - length];
                let _ = self.write(&filling_samples);
            }
        }

        // Make sure the playback buffer is empty, to prevent premature pausing at
        // the end of playback
        while !self.buffer.is_empty() {
            // Make sure the Stream hasn't closed while handling the buffer..
            if self.stream_closed.load(Ordering::Relaxed) {
                return;
            }

            // Wait briefly for samples to flush
            std::thread::sleep(Duration::from_millis(5));
        }

        if let Some(stream) = &self.stream {
            let _ = stream.pause();
        }
    }

    fn stop(&mut self) {
        // The stream carries on running, so it's only this use of it which is closed.
        #[cfg(target_os = "macos")]
        if let Some(kept) = self.kept.take() {
            self.stream_closed = Arc::new(AtomicBool::new(true));
            kept.release();
            return;
        }

        // We're going to take the stream and drop it, this should stop playback immediately.
        self.stream_closed.store(true, Ordering::Relaxed);
        self.stream.take();
    }

    #[cfg(target_os = "macos")]
    fn cut_short(&mut self) {
        if let Some(kept) = &self.kept {
            kept.cut_short();
        }
    }
}
