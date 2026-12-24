//! Prints the subtitles inside movies, cue by cue.
//!
//! `cargo run -p specular-subs --example inside -- movie.ts…`

use specular_subs::{Body, decode_stream};

fn main() {
    for path in std::env::args().skip(1) {
        let data = std::fs::read(&path).expect("readable file");
        let x = specular_video::extras::read(&data);
        println!("{path}: picture from {} us", x.picture_start_us);
        for s in &x.subtitles {
            let i = &s.info;
            println!(
                "  {:#x} {} {:?} {:?}{}",
                i.id,
                i.codec,
                i.lang,
                s.private,
                if i.hearing_impaired { " SDH" } else { "" }
            );
            let packets = s
                .packets
                .iter()
                .map(|p| (p.start_us, p.dur_us, p.data.as_slice()));
            let track = match decode_stream(&i.codec, &s.private, packets) {
                Ok(t) => t,
                Err(e) => {
                    println!("    {e}");
                    continue;
                }
            };
            for c in &track.cues {
                let (a, b) = (c.start_us as f64 / 1e6, c.end_us as f64 / 1e6);
                match &c.body {
                    Body::Text(t) => {
                        let colours: Vec<_> = t.lines.iter().flatten().map(|s| s.colour).collect();
                        println!(
                            "    {a:.2}-{b:.2} {:?} at {} {colours:?}",
                            t.plain_text(),
                            t.align
                        );
                    }
                    Body::Bitmap(m) => println!(
                        "    {a:.2}-{b:.2} {}x{} at {},{} of {:?}",
                        m.w, m.h, m.x, m.y, m.canvas
                    ),
                }
            }
        }
    }
}
