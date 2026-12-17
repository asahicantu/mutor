//! Plays audio files through the engine so the result can be heard.
//!
//! Usage: play <file>... [--speed X] [--loop START_S END_S] [--reverse] [--mute N] [--solo N]

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process;
use std::str::FromStr;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use mutor_engine::{
    Command, Direction, Engine, LoopRegion, PlayState, decode_file, default_output_sample_rate,
};

const USAGE: &str =
    "usage: play <file>... [--speed X] [--loop START_S END_S] [--reverse] [--mute N] [--solo N]";

#[derive(Default, Debug, PartialEq)]
struct Args {
    files: Vec<PathBuf>,
    speed: Option<f32>,
    loop_secs: Option<(f64, f64)>,
    reverse: bool,
    mute: Vec<usize>,
    solo: Vec<usize>,
}

fn value<T: FromStr>(args: &mut impl Iterator<Item = String>, flag: &str) -> Result<T, String> {
    let raw = args.next().ok_or(format!("{flag} needs a value"))?;
    raw.parse()
        .map_err(|_| format!("{flag}: invalid value {raw:?}"))
}

fn parse_args(mut args: impl Iterator<Item = String>) -> Result<Args, String> {
    let mut out = Args::default();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--speed" => {
                let speed: f32 = value(&mut args, "--speed")?;
                if !(speed.is_finite() && speed > 0.0) {
                    return Err(format!("--speed must be positive, got {speed}"));
                }
                out.speed = Some(speed);
            }
            "--loop" => {
                let start: f64 = value(&mut args, "--loop START_S")?;
                let end: f64 = value(&mut args, "--loop END_S")?;
                if start < 0.0 || end <= start {
                    return Err("--loop needs 0 <= START_S < END_S".into());
                }
                out.loop_secs = Some((start, end));
            }
            "--reverse" => out.reverse = true,
            "--mute" => out.mute.push(value(&mut args, "--mute")?),
            "--solo" => out.solo.push(value(&mut args, "--solo")?),
            flag if flag.starts_with("--") => return Err(format!("unknown option {flag}")),
            _ => out.files.push(PathBuf::from(arg)),
        }
    }
    if out.files.is_empty() {
        return Err("no input files".into());
    }
    if let Some(&track) = out
        .mute
        .iter()
        .chain(&out.solo)
        .find(|&&t| t >= out.files.len())
    {
        return Err(format!(
            "track {track} does not exist ({} files)",
            out.files.len()
        ));
    }
    Ok(out)
}

fn run(args: &Args) -> Result<(), String> {
    let rate = default_output_sample_rate().map_err(|e| e.to_string())?;
    let mut tracks = Vec::new();
    for path in &args.files {
        let buffer =
            decode_file(Path::new(path), rate).map_err(|e| format!("{}: {e}", path.display()))?;
        tracks.push(Arc::new(buffer));
    }
    let len = tracks.iter().map(|t| t.frames()).max().unwrap_or(0);
    let to_frames = |secs: f64| (secs * rate as f64).round() as u64;

    let mut cmds = Vec::new();
    if let Some(speed) = args.speed {
        cmds.push(Command::SetSpeed(speed));
    }
    // Start inside the loop region, at its end when playing in reverse.
    let mut start_at = if args.reverse { len } else { 0 };
    if let Some((start, end)) = args.loop_secs {
        let region = LoopRegion {
            start: to_frames(start),
            end: to_frames(end),
        };
        start_at = if args.reverse {
            region.end
        } else {
            region.start
        };
        cmds.push(Command::SetLoop(Some(region)));
    }
    cmds.extend(args.mute.iter().map(|&t| Command::SetMute(t, true)));
    cmds.extend(args.solo.iter().map(|&t| Command::SetSolo(t, true)));
    if args.reverse {
        cmds.push(Command::Seek(start_at));
        cmds.push(Command::SetDirection(Direction::Reverse));
    } else if args.loop_secs.is_some() {
        cmds.push(Command::Seek(start_at));
    }
    cmds.push(Command::Play);

    let mut engine = Engine::start(tracks).map_err(|e| e.to_string())?;
    for cmd in cmds {
        engine.send(cmd).map_err(|e| e.to_string())?;
    }

    let len_s = len as f64 / rate as f64;
    let played_at = Instant::now();
    let mut was_playing = false;
    loop {
        if let Some(err) = engine.last_error() {
            println!();
            return Err(format!("audio stream error: {err}"));
        }
        let state = engine.state();
        was_playing |= state == PlayState::Playing;
        let pos_s = engine.position() as f64 / rate as f64;
        print!("\r{pos_s:.1}s / {len_s:.1}s");
        io::stdout().flush().ok();
        // Short files can end between polls, so also stop after 1 s.
        if state == PlayState::Stopped
            && (was_playing || played_at.elapsed() >= Duration::from_secs(1))
        {
            break;
        }
        thread::sleep(Duration::from_millis(200));
    }
    // Let the stretcher tail and the last device buffer play out.
    thread::sleep(Duration::from_millis(300));
    println!();
    Ok(())
}

fn main() {
    let args = match parse_args(std::env::args().skip(1)) {
        Ok(args) => args,
        Err(msg) => {
            eprintln!("error: {msg}\n{USAGE}");
            process::exit(2);
        }
    };
    if let Err(msg) = run(&args) {
        eprintln!("{msg}");
        process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(line: &str) -> Result<Args, String> {
        parse_args(line.split_whitespace().map(String::from))
    }

    #[test]
    fn parses_all_flags() {
        let a = parse("a.wav b.wav --speed 0.75 --loop 30 45 --reverse --mute 0 --solo 1").unwrap();
        assert_eq!(a.files.len(), 2);
        assert_eq!(a.speed, Some(0.75));
        assert_eq!(a.loop_secs, Some((30.0, 45.0)));
        assert!(a.reverse);
        assert_eq!(a.mute, vec![0]);
        assert_eq!(a.solo, vec![1]);
    }

    #[test]
    fn rejects_bad_arguments() {
        assert!(parse("").is_err());
        assert!(parse("a.wav --bogus").is_err());
        assert!(parse("a.wav --loop 5 5").is_err());
        assert!(parse("a.wav --speed 0").is_err());
        assert!(parse("a.wav --mute 1").is_err());
    }
}
