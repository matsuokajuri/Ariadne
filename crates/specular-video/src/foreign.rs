//! Decoders (and container readers) an app brings for what this crate has none of its own
//! for (the operating system's, say). Installed once; the player asks here before it refuses
//! a track.

use std::borrow::Cow;
use std::fmt;
use std::sync::{Arc, OnceLock};

use specular_core::Source;
use specular_decode::DecodeError;
use specular_hwdec::video::VideoFrame;

use crate::extras::TrackInfo;
use crate::mp4::{self, AudioCodec, AudioTrack, Codec, Movie, Sample, VideoTrack};

/// Decodes one coded picture at a time.
pub trait Pictures: Send {
    /// The picture sample `data` shows; `None` when it is damaged or shows nothing.
    fn decode(&mut self, data: &[u8]) -> Result<Option<VideoFrame>, DecodeError>;
    /// [`Pictures::decode`] for a decoder that works on several pictures side by side: `next`
    /// gives the samples that follow (1 is the one right after), which it may start on. Their
    /// pictures are still given in turn, each when its own sample is decoded.
    fn decode_with<'a>(
        &mut self,
        data: &[u8],
        _next: &dyn Fn(usize) -> Option<Cow<'a, [u8]>>,
    ) -> Result<Option<VideoFrame>, DecodeError> {
        self.decode(data)
    }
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
    /// Takes over the tracks this crate read but can't play (the picture, the sound, or
    /// both), when the app has a decoder for them; the sound track asked for, if any.
    pub rescue: fn(&Source, &mut Movie, Trouble),
    /// Reads a file none of this crate's readers could (with its samples when asked), with
    /// the sound track asked for (an id from [`Decoders::tracks`]).
    pub last: fn(&Source, bool, Option<u64>) -> Option<mp4::Result<Movie>>,
    /// The sound tracks of a file [`Decoders::last`] reads.
    pub tracks: fn(&Source) -> Vec<TrackInfo>,
    /// The name of a coding of the app's own ([`OWN`]), from the track's configuration.
    pub name: fn(&[u8]) -> Option<String>,
}

/// The four-character code of a coding only the app knows: its configuration
/// ([`VideoTrack::config`], [`mp4::SoundExtra::head`]) says which.
pub const OWN: [u8; 4] = *b"own ";

/// What of a movie this crate can't play.
#[derive(Clone, Copy, Debug, Default)]
pub struct Trouble {
    pub picture: bool,
    pub sound: bool,
    /// The sound track asked for (an id from [`crate::extras::read`]).
    pub track: Option<u64>,
    /// Which of the file's sound tracks that is.
    pub nth: usize,
}

static DECODERS: OnceLock<Decoders> = OnceLock::new();

/// Installs the app's decoders; later calls change nothing.
pub fn install(d: Decoders) {
    let _ = DECODERS.set(d);
}

/// The decoders installed, if any.
pub fn get() -> Option<&'static Decoders> {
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

/// Whether this crate's decoder can't take the track although its codec is known, seen from
/// the first frame: the codecs whose rarer forms (lossless JPEG, H.263+) say so only there.
fn fails(data: &[u8], v: &VideoTrack) -> bool {
    let first = || v.sample_data(data, v.samples.iter().find(|s| s.sync)?);
    match v.codec {
        Some(Codec::Mjpeg) => first()
            .is_some_and(|b| !matches!(crate::mjpeg::MjpegDec::new(false).decode(&b), Ok(Some(_)))),
        Some(Codec::Apv) => first()
            .is_some_and(|b| !matches!(crate::apv::ApvDec::default().decode(&b), Ok(Some(_)))),
        // PTYPE's source format 7: the extended picture type.
        Some(Codec::H263) => first().is_some_and(|b| b.get(4).is_some_and(|x| x >> 2 & 7 == 7)),
        _ => false,
    }
}

/// Hands the tracks of `m` that can't play here to the app.
pub(crate) fn rescue(source: &Source, m: &mut Movie, track: Option<u64>) {
    let Some(d) = get() else { return };
    let encrypted = |c: &[u8; 4]| matches!(c, b"encr" | b"encv" | b"enca" | b"drms" | b"drmi");
    // A transport or programme stream leaves out the streams of a kind it does not know.
    let quiet = crate::ts::is_stream(source.bytes()) || crate::ps::sniff(source.bytes());
    let picture = m.video.as_ref().map_or(quiet, |v| {
        !matches!(&v.codec, Some(Codec::Other(c)) if encrypted(c))
            && (crate::session::unplayable(source.bytes(), v).is_some() || fails(source.bytes(), v))
    });
    let sound = m.audio.as_ref().map_or(quiet, |a| {
        !matches!(&a.codec, AudioCodec::Other(c, _) if encrypted(c))
            && matches!(
                crate::audio::playable_in(a, source.bytes()),
                Err(crate::audio::Silence::Unsupported(_))
            )
    });
    if picture || sound {
        let nth = track.filter(|_| sound).and_then(|id| {
            let all = crate::extras::audio_tracks(source.bytes());
            all.iter().position(|t| t.id == id)
        });
        let what = Trouble {
            picture,
            sound,
            track,
            nth: nth.unwrap_or(0),
        };
        (d.rescue)(source, m, what);
    }
}

/// The file as the app reads it, after this crate's readers failed with `why`; what is
/// refused for its protection stays refused.
pub(crate) fn last(
    source: &Source,
    samples: bool,
    track: Option<u64>,
    why: mp4::Error,
) -> mp4::Result<Movie> {
    let locked = |s: &str| {
        let s = s.to_ascii_lowercase();
        ["encrypt", "drm", "protect"].iter().any(|w| s.contains(w))
    };
    // Half of a WavPack recording is no recording.
    let half = |s: &str| s.contains("correction file");
    if matches!(&why, mp4::Error::Unsupported(s) if locked(s) || half(s)) {
        return Err(why);
    }
    match get().and_then(|d| (d.last)(source, samples, track)) {
        Some(Ok(m)) => Ok(m),
        // Not a file this crate knows, and the app says what went wrong with it.
        Some(Err(e)) if matches!(why, mp4::Error::Malformed(_)) => Err(e),
        _ => Err(why),
    }
}

/// The sound tracks of a file only the app can read, when there are several.
pub(crate) fn tracks(source: &Source) -> Vec<TrackInfo> {
    let Some(d) = get() else { return Vec::new() };
    if crate::parse_movie(source.bytes(), false).is_ok() {
        return Vec::new();
    }
    let all = (d.tracks)(source);
    if all.len() < 2 { Vec::new() } else { all }
}

/// The name of a video track's coding.
pub(crate) fn video_name(v: &VideoTrack) -> Option<String> {
    match v.codec? {
        Codec::Other(OWN) => (get()?.name)(&v.config),
        c => Some(c.name()),
    }
}

/// The name of a sound track's coding.
pub(crate) fn sound_name(a: &AudioTrack) -> String {
    let own = || match a.codec {
        AudioCodec::Other(OWN, _) => (get()?.name)(&a.extra.head),
        _ => None,
    };
    own().unwrap_or_else(|| a.codec.name())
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
