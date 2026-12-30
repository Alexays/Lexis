//! Saves the first seconds of a live channel, and says how long they took to come:
//! `cargo run --example live -- <address of its playlist> <seconds> <file>`

use lexis_core::source::Outlook;
use std::time::{Duration, Instant};

/// Of the clock of the file.
const SECOND: i64 = 90_000;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [address, seconds, path] = &args[..] else {
        return Err("usage: live <address> <seconds> <file>".into());
    };
    let seconds = seconds.parse::<i64>()? * SECOND;
    let from = Instant::now();
    let mut stream = lexis_core::live::open(address)?;
    println!("first bytes: {} ms", from.elapsed().as_millis());

    let mut file = Vec::new();
    let mut block = vec![0; 512 << 10];
    let (mut whole, mut keys, mut failing) = (0, 0, None);
    // how much later than it decodes the first picture is shown, and until when those that came are,
    // by the times they decode and by those they are shown
    let (mut delay, mut decoded, mut shown) = (None, 0, 0);
    // a second more to end where no picture is missing before the last one
    while decoded < seconds || (decoded + delay.unwrap_or(0) != shown && decoded < seconds + SECOND)
    {
        match stream.read_some(file.len() as u64, &mut block) {
            Ok(0) => {
                println!("the channel changed");
                break;
            }
            Ok(count) => {
                file.extend_from_slice(&block[..count]);
                failing = None;
            }
            Err(e) => {
                println!("{:?}: {e}", Outlook::of(&e));
                let since = *failing.get_or_insert_with(Instant::now);
                if Outlook::of(&e) == Outlook::Definite || since.elapsed().as_secs() > 60 {
                    break;
                }
                std::thread::sleep(Duration::from_millis(500));
            }
        }
        let word = |at: usize| Some(u32::from_be_bytes(*file.get(at..)?.first_chunk()?));
        let whole_box = |at: usize| word(at).map(|size| at + size as usize);
        while let Some(next) = whole_box(whole).filter(|&next| next <= file.len()) {
            // a fragment and its data
            let Some(next) = (match &file[whole + 4..whole + 8] {
                b"moof" => whole_box(next).filter(|&next| next <= file.len()),
                _ => Some(next),
            }) else {
                break;
            };
            // the picture's part comes first: its time, then the duration, the size, the flags and
            // the shift of each sample
            let field = |at: usize| i64::from(word(whole + at).unwrap_or(0));
            if &file[whole + 4..whole + 8] == b"moof" && field(44) == 1 {
                decoded = field(60) << 32 | field(64);
                for sample in (0..field(80) as usize).map(|n| 88 + 16 * n) {
                    let shift = i64::from(field(sample + 12) as i32);
                    delay = delay.or(Some(shift));
                    shown = shown.max(decoded + shift + field(sample));
                    decoded += field(sample);
                    if field(sample + 8) == 0x200_0000 {
                        keys += 1;
                        if keys == 2 {
                            println!("first group: {} ms", from.elapsed().as_millis());
                        }
                    }
                }
            }
            whole = next;
        }
    }
    let lasts = shown as f64 / SECOND as f64;
    println!(
        "{lasts:.1} s, {whole} bytes in {} ms",
        from.elapsed().as_millis()
    );
    std::fs::write(path, &file[..whole])?;
    Ok(())
}
