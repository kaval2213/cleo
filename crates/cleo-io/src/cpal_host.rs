use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};

use cleo_dsp::{DenormalGuard, written_buffer};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{
    BufferSize, DeviceId, ErrorKind, FromSample, Host, I24, OutputCallbackInfo, Sample,
    SampleFormat, SizedSample, StreamConfig, StreamInstant, SupportedBufferSize,
    SupportedStreamConfigRange,
};

use crate::audio::{
    Audio, AudioError, Device, DeviceInfo, MAX_CHANNELS, Process, RATES, StreamEvent,
    StreamRequest, Streams, Timing,
};
use crate::ring::{InputReader, InputWriter, input_ring};

/// The cpal backend: every host cpal was built with (ASIO, JACK and `PipeWire` by this crate's
/// features), each device at its default channel count and sample format.
pub struct Cpal;

impl Audio for Cpal {
    fn devices(&self) -> Vec<DeviceInfo> {
        let mut found = Vec::new();
        for id in cpal::available_hosts() {
            let Ok(host) = cpal::host_from_id(id) else {
                continue;
            };
            let Ok(devices) = host.devices() else {
                continue;
            };
            for device in devices {
                let (Ok(device_id), Ok(description)) = (device.id(), device.description()) else {
                    continue;
                };
                let inputs: Vec<SupportedStreamConfigRange> = device
                    .supported_input_configs()
                    .map_or_else(|_| Vec::new(), Iterator::collect);
                let outputs: Vec<SupportedStreamConfigRange> = device
                    .supported_output_configs()
                    .map_or_else(|_| Vec::new(), Iterator::collect);
                let default = device
                    .default_output_config()
                    .or_else(|_| device.default_input_config())
                    .ok();
                found.push(DeviceInfo {
                    host: id.name().to_owned(),
                    id: device_id.id().to_owned(),
                    name: description.name().to_owned(),
                    inputs: inputs
                        .iter()
                        .map(SupportedStreamConfigRange::channels)
                        .max()
                        .unwrap_or(0),
                    outputs: outputs
                        .iter()
                        .map(SupportedStreamConfigRange::channels)
                        .max()
                        .unwrap_or(0),
                    rates: RATES
                        .into_iter()
                        .filter(|&rate| {
                            inputs.iter().chain(&outputs).any(|c| c.contains_rate(rate))
                        })
                        .collect(),
                    default_rate: default.map(|c| c.sample_rate()),
                    block_frames: default.and_then(|c| match *c.buffer_size() {
                        SupportedBufferSize::Range { min, max } => Some(min..=max),
                        SupportedBufferSize::Unknown => None,
                    }),
                });
            }
        }
        found
    }

    fn open(&self, request: &StreamRequest, process: Process) -> Result<Streams, AudioError> {
        #[cfg(target_os = "linux")]
        crate::sigxcpu::ignore();
        let host = match &request.host {
            None => cpal::default_host(),
            Some(name) => cpal::available_hosts()
                .into_iter()
                .find(|id| id.name().eq_ignore_ascii_case(name))
                .and_then(|id| cpal::host_from_id(id).ok())
                .ok_or_else(|| AudioError::NoHost(name.clone()))?,
        };
        let output = find(&host, &request.output, false)?;
        let input = request
            .input
            .as_ref()
            .map(|choice| find(&host, choice, true))
            .transpose()?;
        let block = request.block_frames.max(1) as usize;
        let fs = f64::from(request.rate);
        let config = |channels| StreamConfig {
            channels,
            sample_rate: request.rate,
            buffer_size: BufferSize::Fixed(block as u32),
        };
        let xruns = Arc::new(AtomicU64::new(0));
        let (events, events_received) = mpsc::channel();

        let mut input_side = None;
        let mut reader = None;
        if let Some(device) = &input {
            let default = device.default_input_config().map_err(device_error)?;
            let channels = default.channels();
            let (writer, read) = input_ring(channels.into(), block, fs, Arc::clone(&xruns));
            reader = Some((read, usize::from(channels).min(MAX_CHANNELS)));
            input_side = Some((device, config(channels), default.sample_format(), writer));
        }

        let default = output.default_output_config().map_err(device_error)?;
        let channels = usize::from(default.channels());
        let outputs = channels.min(MAX_CHANNELS);
        let inputs = reader.as_ref().map_or(0, |&(_, views)| views);
        let duplex = Duplex {
            process,
            input: reader.map(|(read, _)| read),
            input_planar: written_buffer(inputs * block),
            output_planar: written_buffer(outputs * block),
            inputs,
            outputs,
            channels,
            block,
            fs,
            late: reports_no_output_xruns(&host).then(|| LateBlocks::new(fs)),
            xruns: Arc::clone(&xruns),
        };
        let output_stream = build_output(
            &output,
            config(default.channels()),
            default.sample_format(),
            duplex,
            on_error(&xruns, &events),
        )?;
        let input_stream = input_side
            .map(|(device, config, format, writer)| {
                build_input(device, config, format, writer, on_error(&xruns, &events))
            })
            .transpose()?;
        output_stream.play().map_err(device_error)?;
        if let Some(stream) = &input_stream {
            stream.play().map_err(device_error)?;
        }
        Ok(Streams {
            rate: request.rate,
            block_frames: block as u32,
            inputs,
            outputs,
            xruns,
            events: events_received,
            _handles: Box::new((output_stream, input_stream)),
        })
    }
}

fn find(host: &Host, choice: &Device, input: bool) -> Result<cpal::Device, AudioError> {
    match choice {
        Device::Default => if input {
            host.default_input_device()
        } else {
            host.default_output_device()
        }
        .ok_or(AudioError::NoDevice(None)),
        Device::Id(id) => host
            .device_by_id(&DeviceId::new(host.id(), id))
            .filter(|device| {
                if input {
                    device.supports_input()
                } else {
                    device.supports_output()
                }
            })
            .ok_or_else(|| AudioError::NoDevice(Some(id.clone()))),
    }
}

fn device_error(error: impl std::fmt::Display) -> AudioError {
    AudioError::Device(error.to_string())
}

/// WASAPI reports no output underrun (cpal 0.18 reports only the input's discontinuity); the
/// other hosts report theirs through the error callback.
fn reports_no_output_xruns(host: &Host) -> bool {
    #[cfg(target_os = "windows")]
    {
        host.id() == cpal::HostId::Wasapi
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = host;
        false
    }
}

fn on_error(
    xruns: &Arc<AtomicU64>,
    events: &Sender<StreamEvent>,
) -> impl FnMut(cpal::Error) + Send + 'static {
    let xruns = Arc::clone(xruns);
    let events = events.clone();
    move |error| {
        let event = match error.kind() {
            ErrorKind::Xrun => {
                xruns.fetch_add(1, Ordering::Relaxed);
                return;
            }
            ErrorKind::RealtimeDenied => StreamEvent::RealtimeDenied(error.to_string()),
            ErrorKind::DeviceNotAvailable | ErrorKind::StreamInvalidated => {
                StreamEvent::Lost(error.to_string())
            }
            _ => StreamEvent::Error(error.to_string()),
        };
        // A send fails only once the streams are closing.
        let _ = events.send(event);
    }
}

fn unsupported(format: SampleFormat) -> AudioError {
    AudioError::Device(format!("unsupported sample format {format}"))
}

fn build_output(
    device: &cpal::Device,
    config: StreamConfig,
    format: SampleFormat,
    duplex: Duplex,
    on_error: impl FnMut(cpal::Error) + Send + 'static,
) -> Result<cpal::Stream, AudioError> {
    fn build<T: SizedSample + FromSample<f32>>(
        device: &cpal::Device,
        config: StreamConfig,
        mut duplex: Duplex,
        on_error: impl FnMut(cpal::Error) + Send + 'static,
    ) -> Result<cpal::Stream, cpal::Error> {
        device.build_output_stream(
            config,
            move |data: &mut [T], info: &OutputCallbackInfo| duplex.output(data, info),
            on_error,
            None,
        )
    }
    match format {
        SampleFormat::I16 => build::<i16>(device, config, duplex, on_error),
        SampleFormat::I24 => build::<I24>(device, config, duplex, on_error),
        SampleFormat::I32 => build::<i32>(device, config, duplex, on_error),
        SampleFormat::F32 => build::<f32>(device, config, duplex, on_error),
        SampleFormat::F64 => build::<f64>(device, config, duplex, on_error),
        other => return Err(unsupported(other)),
    }
    .map_err(device_error)
}

fn build_input(
    device: &cpal::Device,
    config: StreamConfig,
    format: SampleFormat,
    writer: InputWriter,
    on_error: impl FnMut(cpal::Error) + Send + 'static,
) -> Result<cpal::Stream, AudioError> {
    fn build<T: SizedSample>(
        device: &cpal::Device,
        config: StreamConfig,
        mut writer: InputWriter,
        on_error: impl FnMut(cpal::Error) + Send + 'static,
    ) -> Result<cpal::Stream, cpal::Error>
    where
        f32: FromSample<T>,
    {
        device.build_input_stream(
            config,
            move |data: &[T], info: &cpal::InputCallbackInfo| {
                let _guard = DenormalGuard::new();
                writer.push(data, seconds(info.timestamp().capture));
            },
            on_error,
            None,
        )
    }
    match format {
        SampleFormat::I16 => build::<i16>(device, config, writer, on_error),
        SampleFormat::I24 => build::<I24>(device, config, writer, on_error),
        SampleFormat::I32 => build::<i32>(device, config, writer, on_error),
        SampleFormat::F32 => build::<f32>(device, config, writer, on_error),
        SampleFormat::F64 => build::<f64>(device, config, writer, on_error),
        other => return Err(unsupported(other)),
    }
    .map_err(device_error)
}

fn seconds(instant: StreamInstant) -> f64 {
    instant.as_nanos() as f64 * 1e-9
}

/// The output callback's state: the input ring's reader and the planar channels the process
/// callback gets, `block` frames a channel.
struct Duplex {
    process: Process,
    input: Option<InputReader>,
    input_planar: Vec<f32>,
    output_planar: Vec<f32>,
    inputs: usize,
    outputs: usize,
    /// The device's output channels, interleaved in its buffer.
    channels: usize,
    block: usize,
    fs: f64,
    late: Option<LateBlocks>,
    xruns: Arc<AtomicU64>,
}

impl Duplex {
    fn output<T: Sample + FromSample<f32>>(&mut self, data: &mut [T], info: &OutputCallbackInfo) {
        let _guard = DenormalGuard::new();
        let timestamp = info.timestamp();
        let playback_s = seconds(timestamp.playback);
        let frames = data.len() / self.channels;
        if self
            .late
            .as_mut()
            .is_some_and(|late| late.is_late(playback_s, frames))
        {
            self.xruns.fetch_add(1, Ordering::Relaxed);
        }
        let output_latency_frames = ((playback_s - seconds(timestamp.callback)) * self.fs)
            .round()
            .max(0.0) as usize;
        for (index, chunk) in data.chunks_mut(self.block * self.channels).enumerate() {
            let frames = chunk.len() / self.channels;
            let chunk_playback_s = playback_s + (index * self.block) as f64 / self.fs;
            let round_trip_frames = self.input.as_mut().map_or(0, |input| {
                input.read(&mut self.input_planar, frames, chunk_playback_s)
            });
            let mut inputs: [&[f32]; MAX_CHANNELS] = [&[]; MAX_CHANNELS];
            for (slot, channel) in inputs.iter_mut().zip(self.input_planar.chunks(self.block)) {
                *slot = &channel[..frames];
            }
            let mut outputs: [&mut [f32]; MAX_CHANNELS] =
                std::array::from_fn(|_| Default::default());
            for (slot, channel) in outputs
                .iter_mut()
                .zip(self.output_planar.chunks_mut(self.block))
            {
                channel.fill(0.0);
                *slot = &mut channel[..frames];
            }
            let timing = Timing {
                output_latency_frames,
                round_trip_frames,
            };
            (self.process)(
                &inputs[..self.inputs],
                &mut outputs[..self.outputs],
                frames,
                timing,
            );
            for (frame, samples) in chunk.chunks_mut(self.channels).enumerate() {
                for (channel, sample) in samples.iter_mut().enumerate() {
                    let value = if channel < self.outputs {
                        self.output_planar[channel * self.block + frame]
                    } else {
                        0.0
                    };
                    *sample = T::from_sample(value);
                }
            }
        }
    }
}

/// Counts an output callback whose first frame plays more than a buffer after the previous
/// callback's last: the device played silence between them.
struct LateBlocks {
    fs: f64,
    next_s: Option<f64>,
}

impl LateBlocks {
    fn new(fs: f64) -> Self {
        Self { fs, next_s: None }
    }

    fn is_late(&mut self, playback_s: f64, frames: usize) -> bool {
        let duration_s = frames as f64 / self.fs;
        let late = self
            .next_s
            .is_some_and(|next_s| (playback_s - next_s) > duration_s);
        self.next_s = Some(playback_s + duration_s);
        late
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_gap_in_the_playback_times_is_an_xrun() {
        let fs = 48000.0;
        let buffer_s = 480.0 / fs;
        let mut late = LateBlocks::new(fs);
        assert!(!late.is_late(1.0, 480), "the first callback");
        assert!(
            !late.is_late(1.0 + buffer_s * 1.9, 480),
            "jitter within a buffer"
        );
        assert!(
            late.is_late(1.0 + buffer_s * 4.0, 480),
            "a buffer of silence played"
        );
        assert!(!late.is_late(1.0 + buffer_s * 5.0, 480), "on time again");
    }
}
