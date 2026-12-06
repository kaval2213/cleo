/// What a module plays a song sample with beside its data: the song's settings over the file's.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SampleSettings {
    pub fine_tune_cents: f32,
    pub gain_db: f32,
    /// 0–11 from C; `None` without a key or with pitch shifting off.
    pub key: Option<u8>,
    pub tempo_bpm: Option<f32>,
}

/// A sample as its source holds it, planar at the source's rate, shared by `Arc` and never
/// changed.
#[derive(Debug, PartialEq)]
pub struct SampleData {
    fs: f64,
    frames: usize,
    depth: Depth,
    samples: Samples,
}

/// How the source coded its samples, so a song that includes the sample writes it back alike.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Depth {
    /// Integer samples of this many valid bits.
    Int(u8),
    Float,
}

#[derive(Debug, PartialEq)]
pub enum Samples {
    /// A 16-bit source; a value is `x as f32 * scale`.
    I16 {
        channels: Box<[Box<[i16]>]>,
        scale: f32,
    },
    F32(Box<[Box<[f32]>]>),
}

impl SampleData {
    pub fn new(fs: f64, depth: Depth, samples: Samples) -> Self {
        let lengths: Vec<usize> = match &samples {
            Samples::I16 { channels, .. } => channels.iter().map(|c| c.len()).collect(),
            Samples::F32(channels) => channels.iter().map(|c| c.len()).collect(),
        };
        let frames = lengths.first().copied().unwrap_or(0);
        assert!(
            lengths.iter().all(|&len| len == frames),
            "a sample's channels have one length",
        );
        Self {
            fs,
            frames,
            depth,
            samples,
        }
    }

    pub fn fs(&self) -> f64 {
        self.fs
    }

    pub fn frames(&self) -> usize {
        self.frames
    }

    pub fn depth(&self) -> Depth {
        self.depth
    }

    pub fn channel_count(&self) -> usize {
        match &self.samples {
            Samples::I16 { channels, .. } => channels.len(),
            Samples::F32(channels) => channels.len(),
        }
    }

    pub fn samples(&self) -> &Samples {
        &self.samples
    }
}
