//! What is on a disc: `cargo run -p specular-video --example disc -- FOLDER|IMAGE [TITLE]`.

use std::path::Path;

use specular_video::disc::{Disc, is_disc};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let path = Path::new(&args[1]);
    println!("a disc: {}", is_disc(path));
    let disc = match Disc::open(path) {
        Ok(d) => d,
        Err(e) => return println!("refused: {e:?}"),
    };
    println!("{:?} {:?}, main title {}", disc.kind, disc.label, disc.main);
    for (i, t) in disc.titles.iter().enumerate() {
        let (at, of) = (t.angle, t.angles);
        println!(
            "{i}: title {} angle {at} of {of}, {:.2} s, {} chapters, {:?} {:?}",
            t.number,
            t.length_us as f64 / 1e6,
            t.chapters(),
            t.sounds,
            t.words
        );
    }
    let n = args.get(2).map_or(disc.main, |n| n.parse().unwrap());
    let source = match disc.source(n, path) {
        Ok(s) => s,
        Err(e) => return println!("title {n} refused: {e:?}"),
    };
    let short = specular_video::parse_movie(source.bytes(), false);
    println!("in short: {:?}", short.map(|m| m.duration_us));
    let m = specular_video::parse_movie(source.bytes(), true).unwrap();
    let v = m.video.as_ref().unwrap();
    println!(
        "{:?} {}x{} ({:?}) {} pictures, {:?} µs, sound {:?}",
        v.codec,
        v.width,
        v.height,
        v.pixel_aspect,
        v.samples.len(),
        m.duration_us,
        m.audio.as_ref().map(|a| (&a.codec, a.samples.len()))
    );
    // Holes and overlaps on the timeline.
    let mut times: Vec<i64> = v.samples.iter().map(|s| v.us(s.cts)).collect();
    times.sort_unstable();
    let gaps: Vec<_> = times
        .windows(2)
        .filter(|w| !(10_000..60_000).contains(&(w[1] - w[0])))
        .collect();
    println!(
        "from {} to {}, uneven: {gaps:?}",
        times[0],
        times[times.len() - 1]
    );
    let x = specular_video::extras::read(source.bytes());
    for t in &x.audio {
        println!("sound {t:?}");
    }
    for s in &x.subtitles {
        let private = String::from_utf8_lossy(&s.private);
        let times: Vec<i64> = s.packets.iter().map(|p| p.start_us / 1000).collect();
        println!("words {:?} {private:?} {times:?}", s.info);
    }
    for c in &x.chapters {
        println!("chapter {}", c.start_us);
    }
}
