//! Decoders (and container readers) an app brings for what this crate has none of its own
//! for (the operating system's, say). Installed once; the player asks here before it refuses
//! a track.

use std::borrow::Cow;
use std::fmt;
use std::sync::{Arc, OnceLock};

use specular_decode::DecodeError;
use specular_hwdec::video::VideoFrame;

use crate::mp4::{self, AudioTrack, Movie, Sample, VideoTrack};

/// Decodes one coded picture at a time.
pub trait Pictures: Send {
    /// The picture sample `data` shows; `None` when it is damaged or shows nothing.
    fn decode(&mut self, data: &[u8]) -> Result<Option<VideoFrame>, DecodeError>;
    /// Forgets everything (decoding goes on from a keyframe).
    fn reset(&mut self);
}

/// Decodes one coded sound sample at a time to interleaved f32.
pub trait Sounds: Send {
    fn decode(&mut self, data: &[u8], out: &mut Vec<f32>) -> Result<(), String>;
    /// The end of the track: what the decoder still holds.
    fn flush(&mut self, out: &mut Vec<f32>);
    fn reset(&mut self);
    /// Samples to decode before the one wanted after a seek.
    fn preroll(&self) -> usize;
    /// Frames the output lags behind the samples given.
    fn lag(&self) -> u64 {
        0
    }
}

/// Puts a sample together from the pieces an app's container (or codec) keeps it in.
pub trait Gather: Send + Sync {
    /// The coded bytes of `s` in the movie's bytes `data`.
    fn read<'a>(&self, data: &'a [u8], s: &Sample) -> Option<Cow<'a, [u8]>>;
}

/// [`Gather`] as a track's [`mp4::Layout`].
#[derive(Clone)]
pub struct Gathered(pub Arc<dyn Gather>);

impl fmt::Debug for Gathered {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Gathered")
    }
}

impl PartialEq for Gathered {
    fn eq(&self, other: &Gathered) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for Gathered {}

/// A sound decoder with the channels (WAVE order) and the rate it gives.
pub type Opened = (Box<dyn Sounds>, u16, u32);

/// What [`Decoders::sounds`] gives.
pub type Heard = Option<Result<Opened, String>>;

pub struct Decoders {
    /// Reads a movie in a container of the app's own (with its samples when asked), before
    /// this crate's readers; `None` when it is none of those.
    pub movie: fn(&[u8], bool) -> Option<mp4::Result<Movie>>,
    /// Completes the tracks of a movie this crate read, for codecs of the app's own.
    pub complete: fn(&[u8], &mut Movie),
    /// Whether [`Decoders::pictures`] knows a codec ([`crate::mp4::Codec::Other`]).
    pub shows: fn([u8; 4]) -> bool,
    pub pictures: fn(&VideoTrack) -> Result<Box<dyn Pictures>, String>,
    /// The decoder of a track, given the movie's bytes and whether more than two channels
    /// are wanted; `None` when the codec is not one of these.
    pub sounds: fn(&AudioTrack, &[u8], bool) -> Heard,
}

static DECODERS: OnceLock<Decoders> = OnceLock::new();

/// Installs the app's decoders; later calls change nothing.
pub fn install(d: Decoders) {
    let _ = DECODERS.set(d);
}

pub(crate) fn get() -> Option<&'static Decoders> {
    DECODERS.get()
}

pub(crate) fn movie(data: &[u8], samples: bool) -> Option<mp4::Result<Movie>> {
    get().and_then(|d| (d.movie)(data, samples))
}

pub(crate) fn complete(data: &[u8], m: &mut Movie) {
    if let Some(d) = get() {
        (d.complete)(data, m);
    }
}

/// Whether an installed decoder shows this codec.
pub fn shows(c: [u8; 4]) -> bool {
    get().is_some_and(|d| (d.shows)(c))
}

/// [`Sounds`] as one of this crate's decoders.
pub(crate) struct Foreign(pub Box<dyn Sounds>);

impl crate::audio::SoundDecoder for Foreign {
    fn decode(&mut self, sample: &[u8], out: &mut Vec<f32>) -> Result<(), String> {
        self.0.decode(sample, out)
    }
    fn reset(&mut self) {
        self.0.reset();
    }
    fn flush(&mut self, out: &mut Vec<f32>) {
        self.0.flush(out);
    }
    fn preroll(&self) -> usize {
        self.0.preroll()
    }
    fn lag(&self) -> u64 {
        self.0.lag()
    }
}
